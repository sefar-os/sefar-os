# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

# Run by the kernel tests with CPython: python3 py-test.py
# Prints "ok: <what>" per check and "py: all ok" at the end.
import sys
import time

failures = 0


def check(ok, what):
    global failures
    print(("ok" if ok else "FAIL") + ": " + what, flush=True)
    if not ok:
        failures += 1


def attempt(what, fn):
    t = time.monotonic()
    try:
        ok = fn()
    except Exception as e:  # report and go on with the other checks
        ok, what = False, "%s (%s: %s)" % (what, type(e).__name__, e)
    check(ok, "%s [%d ms]" % (what, (time.monotonic() - t) * 1000))


check(sys.version_info[:2] == (3, 12), "version " + sys.version.split()[0])


def stdlib():
    import collections, dataclasses, datetime, decimal, fractions, hashlib, itertools, json, re

    @dataclasses.dataclass
    class P:
        x: int
        y: int = 0

    c = collections.Counter("abracadabra")
    return (
        json.loads(json.dumps({"a": [1, 2, {"b": None}]})) == {"a": [1, 2, {"b": None}]}
        and re.findall(r"\d+", "a1b22c333") == ["1", "22", "333"]
        and c.most_common(1) == [("a", 5)]
        and P(1) == P(1, 0)
        and decimal.Decimal("0.1") + decimal.Decimal("0.2") == decimal.Decimal("0.3")
        and fractions.Fraction(1, 3) * 3 == 1
        and list(itertools.accumulate([1, 2, 3])) == [1, 3, 6]
        and datetime.date(2026, 11, 27).isoweekday() == 5
        and hashlib.sha256(b"abc").hexdigest().startswith("ba7816bf")
    )


attempt("stdlib: json, re, collections, dataclasses, decimal, datetime, hashlib", stdlib)


def unicode():
    s = "مرحبا بالعالم"
    return len(s) == 13 and s.encode("utf-8").decode("utf-8") == s and s[::-1][0] == "م"


attempt("unicode: Arabic text", unicode)


def files():
    import os, pathlib, shutil, tempfile

    d = tempfile.mkdtemp(dir="/tmp")
    p = pathlib.Path(d, "sub", "f.txt")
    p.parent.mkdir(parents=True)
    p.write_text("hello\n")
    shutil.copy(p, pathlib.Path(d, "g.txt"))
    names = sorted(f for _, _, fs in os.walk(d) for f in fs)
    shutil.rmtree(d)
    return names == ["f.txt", "g.txt"] and not os.path.exists(d)


attempt("files: pathlib, tempfile, shutil, os.walk", files)


def large_file():
    import os

    block = bytes(range(256)) * 4096  # 1 MiB
    with open("/tmp/big.bin", "wb") as f:
        for _ in range(16):
            f.write(block)
    size = os.path.getsize("/tmp/big.bin")
    ok = True
    with open("/tmp/big.bin", "rb") as f:
        f.seek(5 * len(block) + 1000)
        ok = f.read(4) == bytes([232, 233, 234, 235])
        f.seek(0)
        n = 0
        while chunk := f.read(1 << 20):
            ok = ok and chunk == block
            n += len(chunk)
    os.remove("/tmp/big.bin")
    return ok and size == n == 16 << 20


attempt("large file: 16 MiB written, sought and read back", large_file)


def threads():
    import queue, threading

    q = queue.Queue()
    lock = threading.Lock()
    total = [0]

    def work(n):
        for i in range(n):
            with lock:
                total[0] += 1
        q.put(n)

    ts = [threading.Thread(target=work, args=(2000,)) for _ in range(4)]
    for t in ts:
        t.start()
    for t in ts:
        t.join()
    return total[0] == 8000 and sorted(q.get() for _ in range(4)) == [2000] * 4


attempt("threads: 4 threads, a lock and a queue", threads)


def subproc():
    import subprocess

    r = subprocess.run(["/bin/busybox", "echo", "from a child"], capture_output=True)
    r2 = subprocess.run(["/bin/busybox", "sh", "-c", "exit 3"])
    return r.stdout == b"from a child\n" and r.returncode == 0 and r2.returncode == 3


attempt("subprocess: run a program, read its output and exit code", subproc)


def sockets():
    import socket, threading

    srv = socket.socket()
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", 0))
    srv.listen()
    port = srv.getsockname()[1]

    def serve():
        c, _ = srv.accept()
        c.sendall(c.recv(100).upper())
        c.close()

    t = threading.Thread(target=serve)
    t.start()
    with socket.create_connection(("127.0.0.1", port)) as s:
        s.sendall(b"over loopback")
        got = s.recv(100)
    t.join()
    srv.close()
    return got == b"OVER LOOPBACK"


attempt("socket: a server thread and a client on loopback", sockets)


def asyncio_check():
    import asyncio

    async def echo(reader, writer):
        writer.write((await reader.readline()).upper())
        await writer.drain()
        writer.close()

    async def main():
        server = await asyncio.start_server(echo, "127.0.0.1", 0)
        port = server.sockets[0].getsockname()[1]
        reader, writer = await asyncio.open_connection("127.0.0.1", port)
        writer.write(b"asyncio\n")
        line = await reader.readline()
        writer.close()
        server.close()
        await server.wait_closed()
        results = await asyncio.gather(*(asyncio.sleep(0.01, i) for i in range(5)))
        return line == b"ASYNCIO\n" and results == list(range(5))

    return asyncio.run(main())


attempt("asyncio: a server, a client and gather", asyncio_check)


def http():
    import http.server, threading, urllib.request

    class H(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            body = b"served by CPython"
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *a):
            pass

    srv = http.server.HTTPServer(("127.0.0.1", 0), H)
    t = threading.Thread(target=srv.handle_request)
    t.start()
    body = urllib.request.urlopen("http://127.0.0.1:%d/" % srv.server_port).read()
    t.join()
    srv.server_close()
    return body == b"served by CPython"


attempt("http: http.server answers urllib", http)


def speed():
    import time

    t = time.perf_counter()
    n = sum(i * i for i in range(300000))
    ms = (time.perf_counter() - t) * 1000
    print("    300000 squares in %.0f ms" % ms)
    return n == 8999955000050000


attempt("speed: a loop of 300000 steps", speed)

print("py: all ok" if not failures else "py: %d failed" % failures)
sys.exit(1 if failures else 0)
