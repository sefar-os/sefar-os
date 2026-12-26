#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Test pages for the Sefar Browser white-page bug. Loopback only.

/            plain page, links to the others
/coop        200 with Cross-Origin-Opener-Policy: same-origin-allow-popups
/redir       302 (no COOP) to /plain2
/gnews       302 like Google News (application/binary + COOP) to /coop2
"""
import http.server
import sys

LINKS = [("/coop", "#7b2fbe", "A: COOP PAGE"),
         ("/redir", "#2b5ca8", "B: REDIRECT"),
         ("/gnews", "#d49f19", "C: GOOGLE-LIKE (302 + COOP)"),
         ("/", "#1e6e3a", "D: HOME (PLAIN)")]
COOP = ("Cross-Origin-Opener-Policy", "same-origin-allow-popups")


def page(title, color):
    bands = "".join(
        f'<a href="{href}" style="background:{bg}">{label}</a>'
        for href, bg, label in LINKS)
    return f"""<!doctype html><html><head><meta charset="utf-8">
<title>{title}</title><style>
body{{margin:0;font:28px sans-serif}}
h1{{margin:0;height:110px;line-height:110px;padding-left:40px;color:#fff;background:{color}}}
a{{display:block;height:110px;line-height:110px;padding-left:40px;color:#fff;text-decoration:none}}
</style></head><body><h1>{title}</h1>{bands}</body></html>""".encode()


PAGES = {
    "/": ("Plain test page", "#c0392b", []),
    "/plain2": ("REDIRECT OK", "#0f8a8a", []),
    "/coop": ("COOP PAGE OK", "#7b2fbe", [COOP]),
    "/coop2": ("GOOGLE-LIKE OK", "#e67e22", [COOP]),
}
REDIRECTS = {
    "/redir": ("/plain2", [("Content-Type", "text/html")]),
    "/gnews": ("/coop2", [("Content-Type", "application/binary"), COOP]),
}


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split("?")[0]
        if path in REDIRECTS:
            target, headers = REDIRECTS[path]
            self.send_response(302)
            self.send_header("Location", target)
            for name, value in headers:
                self.send_header(name, value)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if path not in PAGES:
            self.send_error(404)
            return
        title, color, headers = PAGES[path]
        body = page(title, color)
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
