# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Rebuild two Skia objects in a separate directory, leaving GN's objects intact."""
from pathlib import Path
import re
import shlex
import subprocess

def page_objects(root, base, dest, toolchain, inputs):
    build = (base / 'obj/skia/skia_core_and_effects.ninja').read_text()
    flags = []
    for key in ('defines','include_dirs','cflags','cflags_cc'):
        flags += shlex.split(re.search(rf'^ *{key} = (.*)$',build,re.M)[1])
    for name, call, attempt in [
        ('SkBlitter_ARGB32','SkOpts::rect_memset32(device, fPMColor, width, rowBytes, height);',
         'sefar_page::Fill(device, fPMColor, width, rowBytes, height)'),
        ('SkRasterPipelineBlitter','SkOpts::rect_memset32(dst->writable_addr32(x,y), c, w, dst->rowBytes(), h);',
         'sefar_page::Fill(dst->writable_addr32(x,y), static_cast<uint32_t>(c), w, dst->rowBytes(), h)')]:
        original = base.parents[1] / 'third_party/skia/src/core' / (name+'.cpp')
        old = 'obj/third_party/skia/src/core/skia_core_and_effects.'+name+'.cpp.o'
        text = original.read_text()
        if text.count(call)!=1 or inputs.count(old)!=1:
            raise RuntimeError('Skia layout changed: '+name)
        source = dest / (name+'.cpp')
        out = dest / (name+'.o')
        source.write_text(text.replace(call, 'if ('+attempt+') return;\n                '+call))
        subprocess.run([toolchain,'cxx',*flags,'-DSEFAR_PAGE_RASTER=1',
                        '-include',root/'ports/chromium/browser/sefar_page_raster.h',
                        '-I',original.parent,'-c',source,'-o',out],cwd=base,check=True)
        inputs[inputs.index(old)] = shlex.quote(str(out))
