# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Collect missing Chromium source inputs to an existing headless Ninja graph."""
from collections import defaultdict
from pathlib import Path
import base64
import hashlib
import os
import re
import runpy
import subprocess
import sys
import tarfile

deps = runpy.run_path(str(Path(__file__).with_name('fetch-v8-deps.py')))
work, root = deps['work'], deps['root']
sha = deps['rev']
env = dict(os.environ, GIT_NO_LAZY_FETCH='1')
if sys.platform == 'darwin':
    env.setdefault('DEVELOPER_DIR', '/Library/Developer/CommandLineTools')
tree = {}
for line in subprocess.check_output(['git', '-C', str(work / 'upstream'), 'ls-tree', '-r', sha],
                                    env=env, text=True).splitlines():
    meta, name = line.split('\t', 1)
    tree[name] = (meta[:6], meta.split()[-1])
ninja = os.environ.get('NINJA', 'build/tools/cmake-venv/bin/ninja')
files = subprocess.check_output([ninja, '-C', str(root / 'out/headless'), '-t', 'inputs',
                                 'headless_shell'], text=True).splitlines()
archives = {}
single = []
other = defaultdict(list)
modules = set()
for line in files:
    src = line.strip("'")
    if not src.startswith('../../'):
        continue
    name = src[6:]
    if '..' in Path(name).parts or (root / name).exists():
        continue
    if name in tree:
        if len(Path(name).parts) < 3:
            single.append(name)
        else:
            key = '/'.join(name.split('/')[:2])
            archives[key] = f"{deps['host']}/chromium/src/+archive/{sha}/{key}"
        continue
    for parent in Path(name).parents:
        key = parent.as_posix()
        if tree.get(key, ('',))[0] == '160000':
            modules.add(key)
            break
    else:
        other['/'.join(name.split('/')[:3])].append(name)

manifest = (root / 'DEPS').read_text()
for key in sorted(modules):
    if key in ('third_party/devtools-frontend/src', 'third_party/ffmpeg'):
        continue  # managed node_modules and platform configuration
    match = re.search(r"'src/" + re.escape(key) +
                      r"':\s*(?:\{\s*'url':\s*)?Var\('(chromium_git|skia_git)'\)\s*\+\s*'(/[a-zA-Z0-9_./+-]+)'", manifest)
    if not match:
        print('External dependency:', key, flush=True)
        continue
    host = deps['host'] if match[1] == 'chromium_git' else 'https://skia.googlesource.com'
    url = host + match[2].removesuffix('.git') + '/+archive/' + tree[key][1]
    if key == 'third_party/tflite/src':
        for sub in ('tensorflow/lite', 'tensorflow/compiler/mlir/lite', 'third_party/xla/xla/tsl'):
            archives[key + '/' + sub] = url + '/' + sub
    else:
        archives[key] = url

print(len(archives), 'directories,', len(single), 'individual files', flush=True)
print('Other inputs:', {key: len(v) for key, v in other.items()}, flush=True)
if '--fetch' not in sys.argv:
    sys.exit(0)
failed = []
for key, url in sorted(archives.items()):
    try:
        deps['fetch']((key, url))
    except (subprocess.CalledProcessError, ValueError, tarfile.TarError) as err:
        print(key, err, flush=True)
        failed.append(key)
for name in sorted(single):
    url = f"{deps['host']}/chromium/src/+/{sha}/{name}?format=TEXT"
    data = base64.b64decode(subprocess.check_output(['curl', '-fsSL', '--retry', '3',
                                                    '--max-time', '60', url]), validate=True)
    if hashlib.sha1(f'blob {len(data)}\0'.encode() + data).hexdigest() != tree[name][1]:
        raise ValueError(name)
    dest = root / name
    if not dest.resolve().is_relative_to(root.resolve()):
        raise ValueError(name)
    dest.parent.mkdir(parents=True, exist_ok=True)
    if not dest.exists():
        dest.write_bytes(data)
    print(name, len(data), flush=True)
if failed:
    raise SystemExit('Incomplete: ' + ', '.join(failed))
