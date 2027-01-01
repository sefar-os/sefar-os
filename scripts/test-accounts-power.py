#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The power goes while an account file is written: is each of them whole?

/disk/passwd, /disk/shadow and /disk/admins say who may log in. An empty one
would lock everybody out, or let whoever sits at the computer choose the
administrator's password.

1. Server mode, with password records of an older version (20,000 rounds):
   two people log in (their records are made stronger), root changes a
   password and adds a person. QEMU writes down every write to the disk;
   from that the disk is put together as it would be found if the power had
   gone after any of them, or with any of those since the last flush missing.
   In each of them every file must be the one before or the one after.
2. The machine starts from such disks: with the new file whole but not named
   yet, with it cut short, and with a password file damaged some other way.
3. With LOGIN.iso: the same for the first run on the desktop. Either the
   setup is shown again, or the account and its password are both there.

Usage: test-accounts-power.py SERVER.iso [LOGIN.iso]
"""
import atexit, hashlib, os, random, shutil, socket, subprocess, sys, tempfile, threading, time

sys.path.insert(0, "scripts")
from disk_replay import Disk, fat_folder, states, writes

server, desktop = (sys.argv[1:] + [None])[:2]
work = tempfile.mkdtemp(prefix="sefar-accounts-")
ovmf = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                        "/usr/share/ovmf/OVMF.fd", "/usr/share/qemu/OVMF.fd"] if os.path.isfile(p))
FILES = ["passwd", "shadow", "admins"]
fails, machines = 0, []


@atexit.register
def stopped():
    for m in machines:
        if m.poll() is None:
            m.kill()
    shutil.rmtree(work, ignore_errors=True)


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "accounts: " + what, flush=True)
    fails += not ok
    return ok


def record(name, password, rounds):
    salt = hashlib.sha256(name.encode()).digest()[:16]
    return f"{name}:{rounds}:{salt.hex()}:{hashlib.pbkdf2_hmac('sha256', password.encode(), salt, rounds).hex()}\n"


def volume(name, files):
    path = f"{work}/{name}.img"
    subprocess.run(["mkfs.fat", "-F", "32", "-n", "SEFAR", "-C", path, "65536"], check=True, stdout=subprocess.DEVNULL)
    for f, data in files.items():
        with open(f"{work}/{name}.tmp", "wb") as t:
            t.write(data)
        subprocess.run(["mcopy", "-i", path, f"{work}/{name}.tmp", f"::/{f}"], check=True)
    return path


class Machine:
    def __init__(self, iso, disk, logged=False, args=("-m", "256M")):
        drive = ["-blockdev", f"driver=file,node-name=f0,filename={disk}"]
        if logged:
            open(disk + ".log", "wb").close()
            drive += ["-blockdev", f"driver=file,node-name=l0,filename={disk}.log",
                      "-blockdev", "driver=blklogwrites,node-name=d0,file=f0,log=l0"]
        self.q = subprocess.Popen(
            ["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", *args, "-display", "none", "-no-reboot",
             "-drive", f"if=pflash,format=raw,readonly=on,file={ovmf}", "-cdrom", iso, *drive,
             "-device", f"virtio-blk-pci,drive={'d0' if logged else 'f0'}", "-serial", "stdio"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        machines.append(self.q)
        self.disk, self.out, self.at = disk, bytearray(), 0
        threading.Thread(target=self.reader, daemon=True).start()

    def reader(self):
        for chunk in iter(lambda: self.q.stdout.read1(4096), b""):
            self.out.extend(chunk)

    def wait(self, *texts, timeout=60):
        """The first of `texts` that comes after what was said last."""
        end = time.time() + timeout
        while time.time() < end and self.q.poll() is None:
            for t in texts:
                if t.encode() in self.out[self.at:]:
                    return t
            time.sleep(0.05)
        return None

    def say(self, text):
        self.at = len(self.out)
        for b in text.encode() + b"\r":
            self.q.stdin.write(bytes([b]))
            self.q.stdin.flush()
            time.sleep(0.03)

    def login(self, name, password):
        self.say(name)
        if self.wait("Password: ", "damaged", "Choose one now") != "Password: ":
            return False
        self.say(password)
        return self.wait(f"Welcome, {name}.", "Login incorrect") == f"Welcome, {name}." and bool(self.wait("$ ", timeout=20))

    def leave(self):
        self.say("exit")
        return self.wait("login: ")

    def set_password(self, command, password):
        self.say(command)
        ok = self.wait("New password")
        self.say(password)
        ok = ok and self.wait("Repeat it: ")
        self.say(password)
        return bool(ok and self.wait("Password updated."))

    def quiet(self):
        """Wait until nothing was written for a while; how much was by then."""
        last, since = -1, time.time()
        while time.time() - since < 1.5:
            now = os.path.getsize(self.disk + ".log")
            if now != last:
                last, since = now, time.time()
            time.sleep(0.1)
        return len(writes(self.disk + ".log"))

    def off(self):
        self.q.kill()
        self.q.wait()


def accounts(d):
    found = fat_folder(d, "")
    return {f: found.get(f) for f in FILES}


def after(base, all_writes, n):
    d = Disk(base)
    for w in all_writes[:n]:
        if w:
            d.put(*w)
    return d


def picture(d, name):
    """The disk `d` as an image to start from."""
    data = bytearray(d.image)
    for sector, s in d.over.items():
        data[sector * 512:sector * 512 + 512] = s
    with open(f"{work}/{name}.img", "wb") as f:
        f.write(data)
    return f.name


def powercuts():
    """Part 1; a disk on which the new file and the old one's name lead to the
    same place."""
    disk = volume("old", OLD)
    base = open(disk, "rb").read()
    m = Machine(server, disk, logged=True)
    if not check(m.wait("login: ", timeout=120), "server mode starts"):
        return None
    marks = [m.quiet()]
    steps = [
        ("alice logs in", lambda: m.login("alice", "alicepw-7") and m.leave()),
        ("root logs in", lambda: m.login("root", "rootpw-42")),
        ("a password is changed", lambda: m.set_password("passwd alice", "another-9")),
        ("a person is added", lambda: m.set_password("passwd -a bob", "bobpw-55")),
    ]
    for what, step in steps:
        check(step(), what)
        marks.append(m.quiet())
    m.off()
    all_writes = writes(disk + ".log")
    halfway = None
    for (what, _), start, end in zip(steps, marks, marks[1:]):
        old, new = (accounts(after(base, all_writes, n)) for n in (start, end))
        changed = [f for f in FILES if old[f] != new[f]]
        check(changed, f"{what}: changes {' and '.join(changed) or 'nothing'}")
        count, wrong, was = 0, {}, {"old": 0, "new": 0}
        for name, d in states(base, all_writes[:end], start, random.Random(1)):
            count += 1
            try:
                now = accounts(d)
            except Exception as e:  # noqa: a folder that cannot be read
                now = {f: repr(e).encode() for f in FILES}
            for f in FILES:
                if now[f] not in (old[f], new[f]):
                    size = "gone" if now[f] is None else f"{len(now[f])} bytes of neither"
                    wrong.setdefault(f"{f}: {size}", []).append(name)
                elif f in changed:
                    was["old" if now[f] == old[f] else "new"] += 1
            if "written" in name and "some" not in name:
                at = fat_folder(d, "", places=True)
                beside = at.get("shadow.new")
                if beside and beside == at["shadow"]:
                    halfway = halfway or picture(d, "halfway")
        for how, at in wrong.items():
            print(f"  {how}: {len(at)} times, first: {at[0]}")
        check(not wrong, f"{what}: each file is the old one or the new, whole, in all of {count} states ({was['old']} old, {was['new']} new)")
    names = [l.split(b":")[:2] for l in new["shadow"].splitlines()]
    check(sorted(names) == [[n, b"200000"] for n in (b"alice", b"bob", b"root")], f"in the end all three have strong records ({names})")
    return halfway


def starts_again(what, disk):
    """Everybody still logs in, the next save works, the volume is sound."""
    m = Machine(server, disk)
    ok = bool(m.wait("login: ", timeout=120)) and m.login("root", "rootpw-42") and m.set_password("passwd alice", "third-123")
    ok = ok and bool(m.leave()) and m.login("alice", "third-123")
    check(ok, f"{what}: root logs in, changes a password, and it is taken")
    time.sleep(1)
    m.off()
    found = fat_folder(Disk(open(disk, "rb").read()), "")
    check("shadow.new" not in found and found["shadow"].count(b"\n") == 2, f"{what}: one password file is left, with both people")
    r = subprocess.run(["fsck.fat", "-n", disk], capture_output=True, text=True)
    bad = [l for l in r.stdout.splitlines() if any(w in l.lower() for w in ("share", "bad", "contains", "exceeds", "start cluster"))]
    check(not bad, f"{what}: no two files lead to the same place on the volume {bad or ''}")


def damaged():
    strong = record("root", "rootpw-42", 200000).encode()
    m = Machine(server, volume("empty", {"passwd": b"root:0:/\n", "shadow": b""}))
    m.wait("login: ", timeout=120)
    m.say("root")
    check(m.wait("is damaged", "Choose one now") == "is damaged", "an empty password file: nobody is asked to choose root's password")
    m.off()
    m = Machine(server, volume("nobody", {"passwd": b"", "shadow": strong}))
    m.wait("login: ", timeout=120)
    check(m.login("root", "rootpw-42"), "an empty list of people: root logs in with the password there is")
    m.off()


def first_run():
    """Part 3."""
    disk, sock = volume("first", {}), f"{work}/mon"
    base = open(disk, "rb").read()
    m = Machine(desktop, disk, logged=True, args=("-m", "1G", "-smp", "2", "-monitor", f"unix:{sock},server,nowait"))
    if not check(m.wait("took over the screen", timeout=240), "the desktop starts"):
        return
    time.sleep(8)
    start = m.quiet()
    names = {"\n": "ret", "\t": "tab"}
    with socket.socket(socket.AF_UNIX) as s:
        s.connect(sock)
        for c in "mimi\ttest1234\ttest1234\n":
            s.sendall(f"sendkey {names.get(c, c)}\n".encode())
            time.sleep(0.3)
        check(m.wait("first run: account mimi created"), "the first account is made")
    end = m.quiet()
    m.off()
    count, wrong, setup = 0, {}, 0
    all_writes = writes(disk + ".log")
    for name, d in states(base, all_writes[:end], start, random.Random(1)):
        count += 1
        now = accounts(d)
        if now["passwd"] is None:
            setup += 1  # the setup is shown again, and writes all three anew
            continue
        people = [l.split(b":")[0] for l in now["passwd"].splitlines()]
        with_password = sorted(l.split(b":")[0] for l in (now["shadow"] or b"").splitlines() if l.count(b":") == 3)
        if b"mimi" not in people or with_password != [b"mimi", b"root"] or now["admins"] != b"mimi\n":
            wrong.setdefault(f"people {people}, passwords {with_password}, admins {now['admins']}", []).append(name)
    for how, at in wrong.items():
        print(f"  {how}: {len(at)} times, first: {at[0]}")
    check(not wrong and 0 < setup < count, f"first run: in each of {count} states the setup is shown again ({setup}) or the account is whole")


OLD = {
    "passwd": b"root:0:/\nalice:1000:/disk/home/alice\n",
    "shadow": (record("root", "rootpw-42", 20000) + record("alice", "alicepw-7", 20000)).encode(),
    "admins": b"alice\n",
}
together = [threading.Thread(target=damaged)]
if desktop:
    together.append(threading.Thread(target=first_run))
for t in together:
    t.start()
short = threading.Thread(target=starts_again, args=("cut short", volume("short", OLD | {"shadow.new": OLD["shadow"][:90]})))
short.start()
together.append(short)
halfway = powercuts()
if check(halfway, "there is a moment when both names lead to one file"):
    starts_again("caught between the names", halfway)
for t in together:
    t.join()
print(f"accounts: {fails} failed")
sys.exit(fails > 0)
