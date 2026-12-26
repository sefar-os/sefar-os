# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Read a browser's first TLS flight, log its size, then close without replying.

usage: python3 -I hello_listener.py PORT LOGFILE
Each connection: collect what arrives for up to 5 s, log the total and the
TLS record and handshake lengths, wait until 10 s after accept, then close
(a FIN with no reply), as a server whose ClientHello never completed does.
"""
import socket
import sys
import threading
import time

port, path = int(sys.argv[1]), sys.argv[2]
log = open(path, "a", buffering=1)


def handle(c, n):
    t0 = time.time()
    data = b""
    c.settimeout(0.5)
    while time.time() - t0 < 5:
        try:
            chunk = c.recv(65536)
        except socket.timeout:
            continue
        if not chunk:
            break
        data += chunk
    line = f"conn {n}: {len(data)} bytes received"
    if len(data) >= 9 and data[0] == 0x16:
        rec = int.from_bytes(data[3:5], "big")
        hs = int.from_bytes(data[6:9], "big")
        line += (f"; TLS record length {rec} (+5 header = {rec + 5});"
                 f" handshake type {data[5]} length {hs}")
    log.write(line + "\n")
    time.sleep(max(0.0, 10 - (time.time() - t0)))
    c.close()
    log.write(f"conn {n}: closed with no reply after {time.time() - t0:.1f} s\n")


srv = socket.socket()
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", port))
srv.listen(8)
log.write(f"listening on 127.0.0.1:{port}\n")
n = 0
while True:
    c, _ = srv.accept()
    n += 1
    threading.Thread(target=handle, args=(c, n), daemon=True).start()
