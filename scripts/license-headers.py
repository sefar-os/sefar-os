#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""The two licence lines at the top of every source file of ours.

  license-headers.py            add them where they are missing
  license-headers.py --check    only say where they are missing (make lint)

LICENSING.md says which part has which licence; SDK, PORTS and OTHERS here
are that table. Files that belong to others, or that become somebody else's,
are left alone. Generators write the lines into what they generate.
"""
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OWNER = "Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI."
# What the SDK carries, and our own files in other projects.
SDK = ("userspace/sdk/", "userspace/gui/", "userspace/libsefar/", "userspace/calculator/",
       "crates/sefar-gpu/", "crates/sefar-3d/", "crates/manifest/", "tools/ssdk/", "examples/")
PORTS = ("ports/",)
OTHERS = (
    "docs/",                          # drawings and pages
    "third_party/",
    "tools/ssdk/templates/",          # becomes the app of whoever runs `ssdk new`
    "crates/sefar-vk/src/vk.rs",      # the Khronos Group's names, with their notice
    "rootfs/share/django-demo/",      # from Django's project template
    # Named in ports/LICENSE instead. A build script hashes them, and one line
    # more would make it build the C library, and so the whole browser, again.
    "ports/relibc/overlay/", "ports/relibc/headers/", "ports/relibc/cxa-thread-atexit.c",
    "scripts/build-relibc.sh", "scripts/build-libcxx.sh", "scripts/build-chromium.sh",
    "scripts/fetch-chromium.py",
)
SLASHES = {".rs", ".c", ".h", ".cc", ".cpp", ".js", ".mojom", ".frag", ".vert"}
HASHES = {".py", ".sh", ".gn", ".gni"}
STARS = {".css", ".ld"}


def lines_for(path):
    """The two lines for this file, or None if it gets none."""
    if path.startswith(OTHERS) or re.fullmatch(r"ports/chromium/[^/]+\.(gn|gni|sh|cc)", path):
        return None
    licence = "MIT OR Apache-2.0" if path.startswith(SDK + PORTS) else "MPL-2.0"
    text = (OWNER, "SPDX-License-Identifier: " + licence)
    kind = os.path.splitext(path)[1]
    if kind in SLASHES:
        return "".join(f"// {t}\n" for t in text)
    if kind in HASHES or path == "Makefile":
        return "".join(f"# {t}\n" for t in text)
    if kind in STARS:
        return f"/* {text[0]}\n * {text[1]} */\n"
    return None


def main():
    check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not check:
        sys.exit(__doc__)
    files = subprocess.run(["git", "ls-files", "-co", "--exclude-standard"], cwd=ROOT,
                           check=True, capture_output=True, text=True).stdout.splitlines()
    missing = 0
    for path in sorted(set(files)):
        head = lines_for(path)
        full = os.path.join(ROOT, path)
        if head is None or not os.path.isfile(full) or os.path.islink(full):
            continue
        with open(full, encoding="utf-8", newline="") as f:
            text = f.read()
        first = re.match(r"#![^\[\n]*\n", text)  # "#!/usr/bin/...", not Rust's "#![...]"
        at = first.end() if first else 0
        if not text or text.startswith(head, at):
            continue
        missing += 1
        print(("no licence lines: " if check else "added: ") + path)
        if not check:
            with open(full, "w", encoding="utf-8", newline="") as f:
                f.write(text[:at] + head + ("" if first else "\n") + text[at:])
    if check and missing:
        sys.exit(f"{missing} files; run scripts/license-headers.py")


if __name__ == "__main__":
    main()
