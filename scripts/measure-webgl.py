#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Measure WebGL on another computer: `python3 scripts/measure-webgl.py [PORT]`,
then open the address it prints in that computer's browser. The page measures
for about a minute and sends its table back, which is printed and kept in
build/measurements/. /webgl measures drawing instead of waits, /trace only changes
a small square, for a trace, and sends the file of it. Only these are served, to this network, until Ctrl+C.
"""
import http.server, os, socket, sys, time

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PAGES = {"/": "measure-waits.html", "/waits": "measure-waits.html", "/webgl": "measure-webgl.html",
         "/trace": "measure-trace.html"}
kept = f"{root}/build/measurements"
MOST = 16384  # bytes of a table
MOST_TRACE = 64 << 20


class Handler(http.server.BaseHTTPRequestHandler):
    timeout = 20

    def answer(self, code, body=b""):
        self.send_response(code)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path not in PAGES:
            return self.answer(404)
        with open(f"{root}/scripts/{PAGES[self.path]}", "rb") as f:
            self.answer(200, f.read())

    def do_POST(self):
        size = self.headers.get("Content-Length", "")
        if self.path == "/trace" and size.isdigit() and 0 < int(size) <= MOST_TRACE:
            os.makedirs(kept, exist_ok=True)
            name = f"{kept}/trace-{time.strftime('%Y%m%d-%H%M%S')}.pftrace"
            with open(name, "xb") as f:
                f.write(self.rfile.read(int(size)))
            print(f"\na trace is kept in {name}", flush=True)
            return self.answer(200)
        if self.path != "/result" or not size.isdigit() or int(size) > MOST:
            return self.answer(400)
        # Only plain text: it goes to a terminal.
        text = self.rfile.read(int(size)).decode("utf-8", "replace")
        text = "".join(c for c in text if c == "\n" or c.isprintable())
        os.makedirs(kept, exist_ok=True)
        name = f"{kept}/webgl-{time.strftime('%Y%m%d-%H%M%S')}.txt"
        with open(name, "x") as f:
            f.write(text)
        print(f"\n{text}\nkept in {name}", flush=True)
        self.answer(200)

    def log_message(self, *_):
        pass


port = int(sys.argv[1]) if len(sys.argv) > 1 else 8899
server = http.server.ThreadingHTTPServer(("", port), Handler)
try:
    # No packet is sent: this only asks which of our addresses leads outside.
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.connect(("192.0.2.1", 9))
        here = s.getsockname()[0]
except OSError:
    here = "localhost"
print(f"open on the other computer:  http://{here}:{port}\nstop with Ctrl+C", flush=True)
try:
    server.serve_forever()
except KeyboardInterrupt:
    pass
