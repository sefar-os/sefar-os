#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Updating an installed system without installing again, in QEMU
(docs/system-update-plan.md). The power cuts and what is refused are tried in
the kernel's own tests (kernel/src/update.rs); here it is the whole way.

prepare  installs ISO on two blank disks: 9 GiB (a boot partition for two
         versions) and 600 MiB (for one, once a file fills it). A root password and a file on each
         partition are made on both.
usb      starts NEWER_ISO and updates both disks: the big one keeps the
         version before, the small one does not; accounts and files stay.
file     the big disk updates itself from a signed .update file; a changed
         file is refused. Then the new one starts; with the space bar the one
         before; and by itself the one before, once the new one is damaged.

old      installs an older ISO, also one from before all this or one with
         Limine, and updates it from NEWER_ISO. TEST_BUS=sata: a SATA disk.

usb and file can run at the same time, after prepare; so can old.

Usage: test-system-update.py ISO NEWER_ISO prepare|usb|file|old
Both ISOs: LOADER=sefar BOOT_MENU=none, with SEFAR_VERSION=0.62.0
and 0.63.0. Needs build/dev-system.key and the SDK's ssdk (make sdk).
"""
import concurrent.futures, gzip, hashlib, io, os, re, shutil, socket, struct, subprocess, sys, tarfile, tempfile, threading, time, zlib

iso, newer, stage = sys.argv[1:4]
DIR = "build/update-test"
# Names of this run's files: "old" can run for two images at the same time.
RUN = stage + "-" + os.path.basename(iso).removesuffix(".iso") if stage == "old" else stage
# TEST_BUS=sata (for "old"): the disk is a SATA one.
SATA = os.environ.get("TEST_BUS") == "sata"
DISK = "sata0" if SATA else "nvme0"
RUN += "-sata" * SATA
PASSWORD = "rootpw-42"  # only this test's
OVMF = "/opt/homebrew/share/qemu/edk2-x86_64-code.fd"
fails = 0
tmp = tempfile.mkdtemp(prefix="sefar-update-")


def check(ok, what):
    global fails
    print(("PASS" if ok else "FAIL") + f": system update ({stage}): {what}", flush=True)
    fails += not ok


machines = []


class Machine:
    """QEMU with `disks` as NVMe drives nvme0, nvme1..., and the CD `cd`."""

    n = 0

    def __init__(self, disks, cd=None, mem="1G"):
        Machine.n += 1
        machines.append(self)
        self.name = f"{RUN}-{Machine.n}"
        self.log_file, self.sock = f"{DIR}/{self.name}.log", f"{tmp}/{Machine.n}"
        self.mark = 0
        # Without one, OVMF keeps its boot entries on the first disk.
        shutil.copy(OVMF.replace("x86_64-code", "i386-vars"), f"{self.sock}.vars")
        args = ["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", mem, "-smp", "2", "-nic", "none",
                "-drive", f"if=pflash,format=raw,readonly=on,file={OVMF}",
                "-drive", f"if=pflash,format=raw,file={self.sock}.vars", "-display", "none", "-no-reboot",
                "-chardev", f"socket,id=s,path={self.sock}.tty,server=on,wait=off,logfile={self.log_file}",
                "-serial", "chardev:s", "-monitor", f"unix:{self.sock}.mon,server,nowait"]
        if cd:
            # First: the firmware would start an installed disk before a CD.
            args += ["-drive", f"file={cd},format=raw,if=none,id=cd,media=cdrom,readonly=on",
                     "-device", "ide-cd,bus=ide.2,drive=cd,bootindex=0"]
        for i, d in enumerate(disks):
            device = f"ide-hd,bus=ide.{i},drive=d{i}" if SATA else f"nvme,serial=sefar{i},drive=d{i}"
            args += ["-drive", f"file={d},format=raw,if=none,id=d{i}", "-device", device]
        self.q = subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1)
        self.tty = socket.socket(socket.AF_UNIX)
        self.tty.connect(self.sock + ".tty")
        # Read it all: QEMU stops the serial port when nobody does.
        threading.Thread(target=lambda: all(iter(lambda: self.tty.recv(65536), b"")), daemon=True).start()

    def log(self):
        return open(self.log_file, "rb").read().decode("utf-8", "replace")

    def wait(self, text, timeout=60):
        """`text` in what came after the last `send`."""
        end = time.time() + timeout
        while time.time() < end and self.q.poll() is None:
            if text in self.log()[self.mark:]:
                return True
            time.sleep(0.2)
        return text in self.log()[self.mark:]

    def send(self, line):
        self.mark = len(self.log())
        for b in (line + "\r").encode():
            self.tty.sendall(bytes([b]))
            time.sleep(0.02)

    def run(self, line, want, timeout=60):
        self.send(line)
        return self.wait(want, timeout)

    def key(self, name):
        with socket.socket(socket.AF_UNIX) as s:
            s.connect(self.sock + ".mon")
            s.sendall(f"sendkey {name}\n".encode())
            time.sleep(0.3)

    def login(self, first=False):
        ok = self.wait("sefar login: ", 90)
        if not ok:
            raise SystemExit(f"FAIL: {self.name}: no login prompt")
        self.run("root", "Choose one now" if first else "assword")
        self.send(PASSWORD)
        if first:
            self.wait("Repeat it: ")
            self.send(PASSWORD)
        return ok and self.wait("root@sefar:/$ ")

    def stop(self):
        self.send("shutdown")
        try:
            self.q.wait(timeout=40)
        except subprocess.TimeoutExpired:
            check(False, "it shuts down")
            self.kill()

    def kill(self):
        self.q.kill()
        self.q.wait()


# ----- The disks, from this computer -----


def part(disk, n):
    """Partition `n`: (offset, size) in bytes."""
    with open(disk, "rb") as f:
        f.seek(1024 + 128 * n + 32)
        first, last = struct.unpack("<QQ", f.read(16))
    return first * 512, (last - first + 1) * 512


def get(disk, path, n=0):
    r = subprocess.run(["mcopy", "-n", "-i", f"{disk}@@{part(disk, n)[0]}", f"::/{path}", "-"], capture_output=True)
    return r.stdout if r.returncode == 0 else None


def put(disk, path, data, n=0):
    subprocess.run(["mcopy", "-o", "-i", f"{disk}@@{part(disk, n)[0]}", "-", f"::/{path}"], input=data, check=True)


MENUS = "boot/sefar/boot.conf", "boot/limine/limine.conf"


def menu(disk):
    return next(m for m in (get(disk, p) for p in MENUS) if m).decode()


def server(disk):
    """The installed menu starts the desktop: here, a shell on the serial port."""
    path = next(p for p in MENUS if get(disk, p))
    put(disk, path, menu(disk).replace("mode=desktop", "mode=server").encode())


def from_iso(image, path):
    out = f"{tmp}/{os.path.basename(path)}-{abs(hash(image))}"
    if not os.path.exists(out):
        subprocess.run(["xorriso", "-osirrox", "on", "-indev", image, "-extract", path, out], check=True, capture_output=True)
        os.chmod(out, 0o644)
    return open(out, "rb").read()


def in_initrd(initrd, name):
    with tarfile.open(fileobj=io.BytesIO(initrd), mode="r:gz") as t:
        m = next(m for m in t if m.name.lstrip("./") == name)
        return t.extractfile(m).read()


def with_version(initrd, version):
    """The same initrd as version `version`: as an update a day later."""
    # The tar, and after it the programs packed one by one: these stay as they are.
    first = zlib.decompressobj(31)
    data = bytearray(first.decompress(initrd))
    with tarfile.open(fileobj=io.BytesIO(bytes(data))) as t:
        m = next(m for m in t if m.name.lstrip("./") == "share/install/version")
    new = version.encode() + b"\n"
    assert len(new) == m.size
    data[m.offset_data:m.offset_data + m.size] = new
    return gzip.compress(bytes(data), 1) + first.unused_data


def server_cd(image):
    """The ISO's menu starts the desktop: a copy with a shell on the serial
    port instead (the same length, so nothing in the ISO moves)."""
    out = f"{DIR}/{RUN}-{os.path.basename(image)}"
    data = open(image, "rb").read()
    # A file starts at a sector; the kernel has this text too, elsewhere.
    text = b"timeout: 0\ndefault_entry: [0-9]\n"
    at = next((m.start() for m in re.finditer(text, data) if m.start() % 2048 == 0), None)
    if at is None or b"mode=desktop" not in data[at:at + 2048].split(b"cmdline:")[1]:
        return image  # a menu that starts the shell already
    head = data[at:at + 2048].replace(b"mode=desktop", b"mode=server ")
    open(out, "wb").write(data[:at] + head + data[at + 2048:])
    return out


def prepare():
    shutil.rmtree(DIR, ignore_errors=True)
    os.makedirs(DIR)
    big, small = f"{DIR}/big.img", f"{DIR}/small.img"
    for path, mib in ((big, 9 << 10), (small, 600)):
        with open(path, "wb") as f:
            f.truncate(mib << 20)
    m = Machine([big, small], server_cd(iso))
    m.login(first=True)
    for d in ("nvme0", "nvme1"):
        check(m.run(f"install --yes {d}", f"Done. Sefar OS is installed on {d}.", 90), f"installed on {d}")
    m.stop()
    check(part(big, 0)[1] == 1 << 30 and part(small, 0)[1] == 256 << 20, "boot partitions of 1 GiB and 256 MiB")
    for d in (big, small):
        check("path: boot():/boot/a/kernel" in menu(d) and "version: 0.62.0" in menu(d), "the first version is in a")
        check(get(d, "boot/a/kernel") == from_iso(iso, "/boot/kernel"), "its kernel, byte for byte")
        check(get(d, "boot/a/initrd.tar.gz") == from_iso(iso, "/boot/initrd.tar.gz"), "its initrd, byte for byte")
        server(d)
    at_once(first_start, big, small)


def at_once(do, *disks):
    """`do` for each disk, each in a QEMU of its own."""
    with concurrent.futures.ThreadPoolExecutor() as pool:
        list(pool.map(do, disks))


def first_start(d):
    m = Machine([d])
    check(m.login(first=True), "the installed system starts")
    m.run("echo mine > /disk/mine.txt", "$ ")
    m.run("echo mine > /data/mine.txt", "$ ")
    m.stop()


def same_person(m, version):
    ok = m.login()
    check(ok, f"{version}: the same root password")
    check(m.run("cat /share/install/version", version), f"{version} runs")
    for p in ("/disk/mine.txt", "/data/mine.txt"):
        check(m.run(f"cat {p}", "\nmine"), f"{version}: {p} is there")


def clone(name):
    subprocess.run(["cp", "-c", f"{DIR}/{name}.img", f"{DIR}/{name}-{stage}.img"], check=True)
    return f"{DIR}/{name}-{stage}.img"


def usb():
    big, small = clone("big"), clone("small")
    # Room for one version only, as with the browser in it (155 MB): beside
    # the installed one, half of what the new one needs, however large it is.
    size = lambda image: sum(len(from_iso(image, f"/boot/{f}")) for f in ("kernel", "initrd.tar.gz"))
    put(small, "filler", bytes(part(small, 0)[1] - size(iso) - size(newer) // 2))
    m = Machine([big, small], server_cd(newer))
    # Its /disk is the first disk's: the root password is the one made there.
    m.login()
    check(m.run("install", "can be updated instead"), "`install` says so")
    for d in ("nvme0", "nvme1"):
        t = time.time()
        check(m.run(f"install --yes --update {d}", "Done. The new version starts", 200), f"{d} updated ({time.time() - t:.0f} s)")
    m.stop()
    kernel, initrd = from_iso(newer, "/boot/kernel"), from_iso(newer, "/boot/initrd.tar.gz")
    a, b = menu(big), menu(small)
    check(a.index("/boot/b/kernel") < a.index("previous: yes") < a.index("/boot/a/kernel"), "two versions in the big one's menu")
    check("version: 0.63.0" in b and "previous" not in b, "one in the small one's")
    check(get(big, "boot/b/kernel") == kernel and get(big, "boot/b/initrd.tar.gz") == initrd, "the new files, byte for byte")
    check(get(small, "boot/b/kernel") == kernel and get(small, "boot/b/initrd.tar.gz") == initrd and
          get(small, "boot/a/kernel") is None, "in the small one too")
    server(big), server(small)
    at_once(updated, big, small)


def old():
    """A disk installed by any older image (ISO: also one from before all
    this, with Sefar Boot or Limine, files in /boot, no version) gets NEWER
    from USB."""
    disk = f"{DIR}/{RUN}.img"
    with open(disk, "wb") as f:
        f.truncate(9 << 30)
    m = Machine([disk], server_cd(iso), mem="1536M")
    m.login(first=True)
    check(m.run(f"install --yes {DISK}", f"Done. Sefar OS is installed on {DISK}.", 120), "installed by the old image")
    m.stop()
    # /boot in the images from before 0.62.0, /boot/a since then.
    place = "boot" if get(disk, "boot/kernel") else "boot/a"
    before = [hashlib.sha256(get(disk, f"{place}/{f}")).digest() for f in ("kernel", "initrd.tar.gz")]
    server(disk)
    m = Machine([disk], mem="1536M")
    check(m.login(first=True), "the old system starts")
    m.run("echo mine > /disk/mine.txt", "$ ")
    m.run("echo mine > /data/mine.txt", "$ ")
    m.stop()
    m = Machine([disk], server_cd(newer))
    m.login()
    check(m.run(f"install --yes --update {DISK}", "Done. The new version starts", 200), "updated")
    m.stop()
    text = menu(disk)
    print(text)
    check(get(disk, MENUS[1]) is None, "only Sefar Boot's menu is there")
    kept = "previous: yes" in text
    if kept:
        check(before == [hashlib.sha256(get(disk, f"{place}/{f}")).digest() for f in ("kernel", "initrd.tar.gz")], "the old version's files stay")
    server(disk)
    updated(disk)
    if kept:
        m = Machine([disk], mem="1536M")
        m.wait("[sefar-boot] starting", 40)
        for k in ("spc", "spc"):
            m.key(k)
        m.wait("space bar: choosing", 30)
        time.sleep(1)
        m.key("down")
        m.key("ret")
        check(m.login(), "the old version starts from the space bar's menu")
        check(m.run("cat /disk/mine.txt", "\nmine"), "with its files")
        m.stop()


def updated(d):
    m = Machine([d])
    same_person(m, re.search("version: (.*)", menu(d))[1])  # its first entry's
    m.stop()


def file():
    big = clone("big")
    initrd = with_version(from_iso(newer, "/boot/initrd.tar.gz"), "0.64.0")
    parts = {"kernel": from_iso(newer, "/boot/kernel"), "initrd": initrd,
             "conf": in_initrd(initrd, "share/install/boot.conf").replace(b"mode=desktop", b"mode=server")}
    for name, data in parts.items():
        open(f"{tmp}/{name}", "wb").write(data)
    out = f"{tmp}/new.update"
    subprocess.run(["build/sefar-sdk/bin/ssdk", "system-update", "0.64.0", "1", f"{tmp}/conf", f"{tmp}/kernel",
                    f"{tmp}/initrd", "build/dev-system.key", out], check=True)
    data = open(out, "rb").read()
    put(big, "new.update", data, 1)
    put(big, "bad.update", data[:40] + bytes([data[40] ^ 1]) + data[41:], 1)
    put(big, "worse.update", data[:-1] + bytes([data[-1] ^ 1]), 1)
    m = Machine([big])
    same_person(m, "0.62.0")
    check(m.run("install --yes --file /disk/bad.update", "not signed by Sefar OS, or was changed"), "a changed description is refused")
    check(m.run("install --yes --file /disk/worse.update", "the file is damaged", 200), "a changed file is refused")
    check(m.run("cat /disk/audit.log", "failed (Inval)"), "and audited")
    t = time.time()
    check(m.run("install --yes --file /disk/new.update", "Done. The new version starts", 200), f"updated from the file ({time.time() - t:.0f} s)")
    m.stop()
    check(get(big, "boot/b/initrd.tar.gz") == initrd, "the new initrd, byte for byte")
    m = Machine([big])
    same_person(m, "0.64.0")
    check(m.run("install --yes --file /disk/new.update", "the same or newer"), "the same version is refused")
    m.stop()
    # The space bar while it loads: the third choice.
    m = Machine([big])
    m.wait("[sefar-boot] starting", 40)
    for k in ("spc", "spc"):
        m.key(k)
    check(m.wait("space bar: choosing", 30), "the space bar offers more")
    time.sleep(1)
    m.key("down")
    m.key("ret")
    same_person(m, "0.62.0")
    m.stop()
    # A kernel that is cut short: the one before starts by itself.
    put(big, "boot/b/kernel", parts["kernel"][:1 << 20])
    m = Machine([big])
    check(m.wait("starting the previous version", 60), "a damaged kernel is noticed")
    same_person(m, "0.62.0")
    m.stop()


try:
    {"prepare": prepare, "usb": usb, "file": file, "old": old}[stage]()
finally:
    for m in machines:
        if m.q.poll() is None:
            m.kill()
    shutil.rmtree(tmp, ignore_errors=True)
sys.exit(1 if fails else 0)
