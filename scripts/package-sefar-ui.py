# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Bundle the trusted browser toolbar so first paint needs one file read."""
import base64
import hashlib
from pathlib import Path
import sys


def source_hash(text):
    digest = hashlib.sha256(text.encode("utf-8")).digest()
    return "'sha256-" + base64.b64encode(digest).decode("ascii") + "'"


def bundle(ui):
    html, css, js = ((ui / name).read_text(encoding="utf-8")
                     for name in ("index.html", "theme.css", "app.js"))
    if "</script" in js.lower() or "</style" in css.lower():
        raise ValueError("Unexpected closing tag in bundled source")
    # Preserve the network, framing and form restrictions. Permit exactly
    # these inline resources, without allowing arbitrary inline script.
    replacements = [
        ("default-src 'self';", "default-src 'self'; script-src " + source_hash(js)
         + "; style-src " + source_hash(css) + ";"),
        ('<link rel="stylesheet" href="theme.css">', "<style>" + css + "</style>"),
        ('<script defer src="app.js"></script>', ""),
        ("</html>", "<script>" + js + "</script></html>"),
    ]
    for original, replacement in replacements:
        if html.count(original) != 1:
            raise ValueError("Unexpected UI template for " + original)
        html = html.replace(original, replacement)
    return html


if __name__ == "__main__":
    root = Path(__file__).resolve().parents[1]
    Path(sys.argv[1]).write_text(bundle(root / "ports/chromium/ui"), encoding="utf-8")
