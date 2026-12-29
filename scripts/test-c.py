#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Native C programs on relibc (docs/c1-libc-plan.md): boot an ISO made with
the `c-test` word; init runs each program in /lib/c-tests and prints how it
ended. Checks each program's own output and its exit code.
Usage: test-c.py ISO
"""
import os, subprocess, sys, threading, time

iso = sys.argv[1]
env = dict(os.environ, MODE="console")
q = subprocess.Popen(["./scripts/run-qemu.sh", iso, "-display", "none"], env=env,
                     stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = bytearray()
def reader():
    for chunk in iter(lambda: q.stdout.read1(4096), b""):
        out.extend(chunk)
threading.Thread(target=reader, daemon=True).start()

def wait_for(text, timeout=90):
    end = time.time() + timeout
    while time.time() < end:
        if text.encode() in out:
            return True
        time.sleep(0.2)
    return False

failures = []
def check(ok, what):
    print(("PASS" if ok else "FAIL") + ": c: " + what)
    if not ok: failures.append(what)

try:
    done = wait_for("[c-test] done")
    check(done, "init ran the C programs")
    text = out.decode("utf-8", "replace")
    # c-hello: printf, malloc/free, strings, argv, exit code 0.
    check("[c-hello] native C on Sefar, argc=3 argv0=c-hello" in text,
          "c-hello: printf, malloc, strcpy, argc and argv")
    check("[c-test] c-hello exited 0" in text, "c-hello: exit code 0")
    # c-files (files, directories, time), c-threads, c-waits (short timeouts): each step prints ok/FAILED.
    for prog in ("c-files", "c-threads", "c-waits", "c-signals", "c-sqlite", "cxx-basic"):
        for line in text.splitlines():
            if line.startswith(f"[{prog}] ok: ") or line.startswith(f"[{prog}] FAILED: "):
                check(line.startswith(f"[{prog}] ok: "), prog + ": " + line.split(": ", 1)[1])
        check(f"[{prog}] 0 failed" in text and f"[c-test] {prog} exited 0" in text,
              prog + ": every step passed, exit code 0")
    # c-numbers: numbers written with %g and %e, and read back.
    check("[c-test] c-numbers exited 0" in text and "[c-numbers] FAILED" not in text,
          "c-numbers: digits as asked for, nothing lost when read back")
    # AVX registers of several threads. (c-bigfile, c-mapbig and c-llm need a
    # large disk of their own and say "skipped" here.)
    check("[c-test] c-avx exited 0" in text, "c-avx: no AVX register lost between threads")
finally:
    if os.environ.get("C_TEST_SERIAL"):  # keep the serial output for a closer look
        open(os.environ["C_TEST_SERIAL"], "wb").write(bytes(out))
    q.terminate()
    try: q.wait(timeout=10)
    except subprocess.TimeoutExpired: q.kill()
    if failures:
        sys.stdout.write("\n--- serial (last 3000 bytes) ---\n" + out.decode("utf-8", "replace")[-3000:] + "\n")

sys.exit(1 if failures else 0)
