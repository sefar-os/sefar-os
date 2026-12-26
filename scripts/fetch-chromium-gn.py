# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Fetch missing Chromium build metadata, verifying blobs against the pinned Git tree."""
import base64
import posixpath
import os
import hashlib
from pathlib import Path
import re
import subprocess
import sys
import time

if sys.platform == "darwin" and Path("/Library/Developer/CommandLineTools").is_dir():
    os.environ.setdefault("DEVELOPER_DIR", "/Library/Developer/CommandLineTools")

REV = '898886e262c2e43ef3558ca73b7d988b67b82b51'
WORK = Path('build/ports/chromium')
ROOT = WORK / 'full'
TREE = WORK / 'upstream'
blobs = {}
for line in subprocess.check_output(['git', '-C', str(TREE), 'ls-tree', '-r', REV],
                                    text=True).splitlines():
    metadata, _, name = line.partition('\t')
    if name.endswith(('.gn', '.gni', '.gritdeps', '.grd', '.grdp', '.h')) and metadata.startswith('100644 blob '):
        blobs[name] = metadata.split()[-1]


def install(name, data):
    dest = ROOT / name
    if hashlib.sha1(f'blob {len(data)}\0'.encode() + data).hexdigest() != blobs[name]:
        raise ValueError('Git blob mismatch: ' + name)
    if not dest.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError(name)
    dest.parent.mkdir(parents=True, exist_ok=True)
    if not dest.exists():
        dest.write_bytes(data)


def batch(names):
    # Request only exact object IDs from the pinned Chromium tree.
    git = ['git', '-C', str(TREE)]
    ids = ''.join(blobs[name] + '\n' for name in names).encode()
    env = dict(os.environ, GIT_NO_LAZY_FETCH='1', GIT_TERMINAL_PROMPT='0')
    known = subprocess.check_output(git + ['cat-file', '--batch-check'], input=ids, env=env)
    missing = {line.split()[0] for line in known.splitlines() if line.endswith(b' missing')}
    if missing:
        subprocess.run(git + ['fetch', '--no-tags', '--no-write-fetch-head',
                              '--no-recurse-submodules', '--filter=blob:none',
                              '--stdin', 'origin'], input=b'\n'.join(sorted(missing)) + b'\n',
                       check=True, env=env, timeout=150)
    import io
    result = io.BytesIO(subprocess.check_output(git + ['cat-file', '--batch'], input=ids, env=env))
    for name in names:
        sha, kind, size = result.readline().split()
        if kind != b'blob' or sha.decode() != blobs[name]:
            raise ValueError(name)
        install(name, result.read(int(size)))
        if result.read(1) != b'\n':
            raise ValueError('Invalid Git batch response')
    print('Verified', len(names), 'files through', names[-1], flush=True)


def fetch(name):
    dest = ROOT / name
    if dest.exists():
        return
    if name not in blobs or not dest.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError(name)
    url = f'https://chromium.googlesource.com/chromium/src/+/{REV}/{name}?format=TEXT'
    payload = subprocess.check_output(['curl', '-fsSL', '--max-time', '45', '--retry', '5', '--retry-delay', '15', url])
    data = base64.b64decode(payload, validate=True)
    install(name, data)
    print(name, len(data), flush=True)


queue = set(sys.argv[1:] or ['.gn', 'BUILD.gn'])
if '--batch' in queue:
    queue.remove('--batch')
    names = sorted(name for name in blobs if name.endswith(('.gn', '.gni'))
                   and not (ROOT / name).exists()
                   and (not queue or any(name.startswith(prefix) for prefix in queue)))
    # Prioritize metadata referenced by locally available build files.
    refs = set()
    imports = set()
    for name in blobs:
        path = ROOT / name
        if name.endswith('/BUILD.gn') and path.is_file():
            contents = path.read_text()
            imports.update(re.findall(r'^\s*import\("//([^"$]+)"\)', contents, re.M))
            for label in re.findall(r'"//([a-zA-Z0-9_/-]+)(?::[^"]+)?"', contents):
                refs.add(label + '/BUILD.gn')
    names.sort(key=lambda n: (n not in imports, n not in refs,
                             n.startswith(('chrome/', 'ios/', 'android_', 'ash/')), n))
    print('Pending files:', len(names), flush=True)
    for start in range(0, len(names), 64):
        group = names[start:start + 64]
        try:
            batch(group)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            print('Falling back to verified Gitiles blobs', flush=True)
            for name in group:
                fetch(name)
                time.sleep(1)
    sys.exit(0)
if '--local-imports' in queue:
    queue.remove('--local-imports')
    for key in blobs:
        if key.endswith('/BUILD.gn') and (ROOT / key).is_file():
            queue.add(key)
if '--direct' in queue:
    queue.remove('--direct')
    # Read direct labels once, without recursively downloading the entire tree.
    for name in sorted(queue):
        if name not in blobs or not (ROOT / name).is_file():
            raise ValueError('Need a local BUILD.gn: ' + name)
        contents = (ROOT / name).read_text()
        for label in re.findall(r'"//([a-zA-Z0-9_/-]+)(?::[^"]+)?"', contents):
            key = label + '/BUILD.gn'
            if key in blobs and not (ROOT / key).exists():
                queue.add(key)
seen = set()
while queue:
    seen.update(queue)
    more = set()
    for name in sorted(queue):
        if name not in blobs:
            if (ROOT / name).is_file():
                continue
            print('external or absent:', name, flush=True)
            continue
        path = ROOT / name
        if not path.exists():
            fetch(name)
            time.sleep(1)
        for dep in re.findall(r'^\s*import\("([^"$]+)"\)', path.read_text(), re.M):
            if dep.startswith('//'):
                more.add(dep[2:])
            else:
                more.add(posixpath.normpath(posixpath.join(posixpath.dirname(name), dep)))
    queue = more - seen
