#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Measure Sefar OS httpd from the host: sequential latency and parallel throughput.

Usage: bench-http.py PORT [N]
"""
import sys, time, socket, threading, statistics

port = int(sys.argv[1]); n = int(sys.argv[2]) if len(sys.argv) > 2 else 50

def get(path="/status"):
    t = time.perf_counter()
    s = socket.create_connection(("127.0.0.1", port), timeout=10)
    s.sendall(f"GET {path} HTTP/1.0\r\nHost: x\r\n\r\n".encode())
    data = b""
    while True:
        d = s.recv(65536)
        if not d:
            break
        data += d
    s.close()
    assert data.startswith(b"HTTP/1.0 200"), data[:40]
    return (time.perf_counter() - t) * 1000

get()  # warm-up
lat = [get() for _ in range(n)]
print(f"sequential: {n} requests, median {statistics.median(lat):.1f} ms, p90 {sorted(lat)[int(n*0.9)-1]:.1f} ms")

done = []
def worker():
    for _ in range(10):
        get("/"); done.append(1)
t = time.perf_counter()
ths = [threading.Thread(target=worker) for _ in range(8)]
[x.start() for x in ths]; [x.join() for x in ths]
dt = time.perf_counter() - t
print(f"parallel: 8 clients x 10 requests = {len(done)} in {dt:.2f} s -> {len(done)/dt:.0f} req/s")
