#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Run the native-only Chromium runtime and V8 development images in QEMU."""
import argparse
import os
from pathlib import Path
import subprocess
import time

root = Path(__file__).resolve().parents[1]
work = root / "build/ports/chromium"
env = dict(os.environ, MODE="console", NET="", DISK="", OVMF_VARS="")


def boot(image, log, markers, timeout=240, memory="1536M"):
    command = ["./scripts/run-qemu.sh", "build/" + image, "-display", "none",
               "-nic", "none", "-m", memory]
    path = work / log
    with path.open("wb") as stream:
        qemu = subprocess.Popen(command, cwd=root, env=env, stdin=subprocess.DEVNULL,
                                stdout=stream, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                text = path.read_bytes()
                if b"PANIC" in text or b"kernel panic" in text:
                    break
                if all(marker in text for marker in markers):
                    print(image, "passed", flush=True)
                    return
                if (b"[vfs] initrd: file too large" in text or
                        b"[Sefar] browser launch failed" in text or
                        b"[Sefar] browser exit " in text or
                        text.count(b"Network service crashed or was terminated") >= 2):
                    break
                if qemu.poll() is not None or b"sefar login:" in text:
                    break
                time.sleep(0.5)
        finally:
            if qemu.poll() is None:
                qemu.terminate()
                try:
                    qemu.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    qemu.kill()
                    qemu.wait()
    raise SystemExit(f"{image} failed or timed out, see {path}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    tests = parser.add_mutually_exclusive_group()
    tests.add_argument("--display-only", action="store_true",
                       help="Test Sefar browser display transport with the desktop server")
    tests.add_argument("--headless-only", action="store_true",
                       help="Run the Sefar browser CSS and JavaScript test")
    tests.add_argument("--ipc-only", action="store_true",
                       help="Run the Chromium Mojo and pixmap image only")
    tests.add_argument("--http-only", action="store_true",
                       help="Run the Chromium URLRequest image only")
    args = parser.parse_args()
    if args.display_only:
        boot("sefar-display-test.iso", "display-boot.log",
             [b"[Sefar] display frames, resize, input and close passed",
              b"[Sefar] display exit Ok(0)"])
        raise SystemExit(0)
    if args.headless_only:
        boot("sefar-headless-test.iso", "headless-boot.log",
             [b"[Sefar] starting browser layout test",
              b'<output id="result">Sefar layout 42</output>',
              b"[Sefar] browser exit Ok(0)"], timeout=600, memory="3072M")
        raise SystemExit(0)
    if args.http_only:
        boot("sefar-http-test.iso", "http-boot.log",
             [b"[Sefar] Chromium URLRequest HTTP 200 passed",
              b"[c-test] sefar-http-test exited 0"])
        raise SystemExit(0)
    if args.ipc_only:
        boot("sefar-ipc-test.iso", "ipc-boot.log",
             [b"[Sefar] Mojo and NativePixmap IPC passed",
              b"[Sefar] worker termination and reap passed",
              b"[Sefar] SAU1 stereo PCM passed",
              b"[c-test] sefar-ipc-test exited 0"])
        raise SystemExit(0)
    boot("sefar-runtime-test.iso", "runtime-boot.log",
         [b"[Sefar] read-only shared view passed",
          b"[Sefar] cross-process shared buffer passed",
          b"[Sefar] restricted worker checks passed",
          b"[Sefar] invalid spawn mappings rejected",
          b"[Sefar] file and directory realpath passed",
          b"[Sefar] processor count passed",
          b"[Sefar] main and pthread stack bounds passed",
          b"[Sefar Rust] HashMap, mutex, condvar, TLS passed",
          b"[Sefar] epoll + eventfd passed",
          b"[Sefar] SO_PEERCRED passed",
          b"[Sefar] NETINFO and numeric address passed",
          b"[Sefar] TCP MSG_PEEK passed",
          b"[c-test] sefar-runtime-test exited 0"])
    boot("sefar-d8-demo.iso", "d8-sefar-boot.log",
         [b"Sefar V8 ", b" / JS result 42", b"[d8] exit: Ok(0)"])
