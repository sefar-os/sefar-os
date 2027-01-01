#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Boot the ISO in server mode (headless) and drive it over the serial port.

Checks: init reports server mode and starts httpd; the shell answers on the
serial console; Ctrl+C (byte 0x03) stops a running command; httpd is
reachable from the host through the forwarded port.
Usage: test-server-mode.py ISO
"""
import os, socket, subprocess, sys, tempfile, threading, time, urllib.request

iso = sys.argv[1]
def free_port():
    s = socket.socket(); s.bind(("127.0.0.1", 0)); p = s.getsockname()[1]; s.close(); return p

http_port = free_port()
disk = os.path.join(tempfile.mkdtemp(), "server-disk.img")
subprocess.run(["./scripts/make-disk.sh", disk], check=True, stdout=subprocess.DEVNULL)
# The whole server-mode run uses an Intel e1000 as the only network card.
# A non-default subnet proves the address comes from DHCP, not a constant.
env = dict(os.environ, MODE="server", DISK=disk, NO_SERVER_TTY="1", NET="1", NIC_DEVICE="e1000",
           NET_OPTS="net=192.168.76.0/24,dhcpstart=192.168.76.50",
           NET_FWD_PORT=str(free_port()), NET_HTTP_PORT=str(http_port))
q = subprocess.Popen(["./scripts/run-qemu.sh", iso, "-display", "none"], env=env,
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()
def reader():
    for chunk in iter(lambda: q.stdout.read1(4096), b""):
        out.extend(chunk)
threading.Thread(target=reader, daemon=True).start()

def wait_for(text, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        if text.encode() in out:
            return True
        time.sleep(0.2)
    return False

def send(data, delay=0.05):
    for b in data:
        q.stdin.write(bytes([b])); q.stdin.flush(); time.sleep(delay)

failures = []
def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": server mode: " + what)
    if not ok: failures.append(what)

try:
    check(wait_for("[boot] mode: server"), "kernel booted with mode=server")
    check(b"[net] e1000" in out, "network card is the Intel e1000")
    check(wait_for("DHCP: 192.168.76.50"), "address leased by DHCP on a custom subnet")
    check(wait_for("Server mode: no graphical session"), "init entered server mode")
    check(wait_for("init: started httpd"), "httpd started by init")
    # First boot: no root password yet, so login asks for one.
    check(wait_for("sefar login: "), "login prompt (no shell before login)")
    send(b"root\r")
    check(wait_for("Choose one now"), "first boot asks for a root password")
    send(b"rootpw-42\r"); wait_for("Repeat it: "); send(b"rootpw-42\r")
    check(wait_for("Password saved.") and wait_for("root@sefar:/$ "), "root password saved; shell after login")
    send(b"date\r")
    import datetime
    check(wait_for(datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")), "`date` shows today's date (RTC)")
    send(b"echo serial-ok\r")
    check(wait_for("\r\nserial-ok"), "command typed over serial runs")
    send(b"upper\r"); time.sleep(1.0)
    mark = len(out)
    send(b"\x03")
    check(wait_for("^C (process") and len(out) > mark, "Ctrl+C over serial stops the command")
    send(b"echo after-ctrl-c\r")
    check(wait_for("\r\nafter-ctrl-c"), "shell still works after Ctrl+C")
    body = urllib.request.urlopen(f"http://127.0.0.1:{http_port}/status", timeout=15).read().decode()
    check('"os":"Sefar OS"' in body, "httpd reachable from the host")
    # Add a user, log out, and log in as that user.
    send(b"passwd -a alice\r"); wait_for("New password for alice: ")
    send(b"alicepw-7\r"); wait_for("Repeat it: "); send(b"alicepw-7\r")
    check(wait_for("Password updated."), "`passwd -a` adds a user")
    def login(name, pw, logout=True):
        """Leave the current shell (if any) and log in again."""
        mark = len(out)
        if logout:
            send(b"exit\r")
        end = time.time() + 30
        while logout and time.time() < end and b"login: " not in out[mark:]:
            time.sleep(0.2)
        mark2 = len(out)
        send(name + b"\r")
        while time.time() < end and b"Password: " not in out[mark2:]:
            time.sleep(0.2)
        send(pw + b"\r")
        return mark
    mark = login(b"alice", b"wrong")
    check(wait_for("Login incorrect") and b"Welcome" not in out[mark:], "wrong password is refused")
    time.sleep(0.5)  # the next login prompt follows
    login(b"alice", b"alicepw-7", logout=False)
    check(wait_for("Welcome, alice."), "alice logs in")
    mark = len(out)
    send(b"id\r")
    check(wait_for("uid=1000(alice)"), "`id` shows the new user")
    mark = len(out)
    send(b"ps\r"); send(b"lspci -n\r")
    send(b"echo session-ok\r")
    check(wait_for("\r\nsession-ok"), "ordinary session responds")
    listing = bytes(out[mark:])
    check(b"TID  PID" in listing and b" sh " in listing and b"httpd" not in listing,
          "ordinary ps is scoped to the account")
    check(b"8086:100e" in listing, "ordinary lspci sees the network adapter")
    send(b"upper\r"); time.sleep(1.0)
    mark = len(out)
    send(b"\x03")
    send(b"echo alice-can-interrupt\r")
    check(wait_for("\r\nalice-can-interrupt", 8) and b"^C (process" in out[mark:],
          "Ctrl+C ends the ordinary user's foreground command")
    if failures:
        sys.exit(1)
    mark = len(out)
    send(b"cat /disk/shadow\r"); send(b"cat /disk/SHADOW\r")
    send(b"echo x > /disk/system.cfg\r"); send(b"shutdown\r")
    send(b"echo mine > /disk/home/alice/a.txt\r"); send(b"cat /disk/home/alice/a.txt\r")
    send(b"echo done-alice\r"); wait_for("\r\ndone-alice")
    tail = bytes(out[mark:])
    check(tail.count(b"permission denied") >= 4, "user cannot read hashes, change settings or power off")
    check(b"\r\nmine" in tail, "user can write in their home")
    mark = len(out)
    send(b"perm /disk/home/alice\r"); send(b"perm /disk/home/alice/a.txt\r")
    send(b"echo done-perm\r"); wait_for("\r\ndone-perm")
    tail = bytes(out[mark:])
    check(b"rwx--- 700 alice" in tail and b"rw---- 600 alice" in tail,
          "home is private to its user (0700) and new files are 0600")
    mark = login(b"root", b"rootpw-42")
    check(wait_for("Welcome, root."), "root logs in with the saved password")
    # Owners survive a reboot only if /disk/perms holds them; root reads it.
    send(b"cat /disk/perms\r"); send(b"echo done-db\r"); wait_for("\r\ndone-db")
    check(b"1000 700 /disk/home/alice" in bytes(out[mark:]), "owners and modes saved in /disk/perms")
    send(b"shutdown\r")
    try:
        q.wait(timeout=30)
        check(True, "`shutdown` powers the machine off (ACPI S5)")
    except subprocess.TimeoutExpired:
        check(False, "`shutdown` powers the machine off (ACPI S5)")
    shadow = subprocess.run(["mtype", "-i", disk, "::/SHADOW"], capture_output=True).stdout
    check(shadow.startswith(b"root:200000:") and b"rootpw" not in shadow and b"alice:200000:" in shadow,
          "/disk/shadow holds PBKDF2 hashes, not passwords")
finally:
    q.kill(); q.wait()
    if failures:
        sys.stdout.write(out.decode(errors="replace")[-3000:])
sys.exit(1 if failures else 0)
