#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Boot the native Settings ISO on macOS and navigate all 72 page/theme/language combinations.
Run from the worktree root with QEMU and sips installed. No host drives attached.
Pass --functions for the two-boot persistence check (needs mkfs.fat and mtools).
The VM writes to a disposable FAT32 image, never to a physical drive.
"""
from pathlib import Path
import subprocess as sp, time, sys, tempfile
wait = time.sleep
log = Path('build/settings.serial')
log.write_text('')
probe = '--functions' in sys.argv
vm = ['qemu-system-x86_64', '-machine', 'q35', '-cpu', 'max', '-m', '3G', '-smp', '2',
      '-drive', 'if=pflash,format=raw,readonly=on,file=/opt/homebrew/share/qemu/edk2-x86_64-code.fd',
      '-cdrom', 'build/sefar-settings-0.66.2-test.iso', '-display', 'none', '-serial', 'file:' + str(log),
      '-monitor', 'stdio', '-no-reboot']
if probe:
    work = tempfile.TemporaryDirectory(dir='build')
    disk = work.name + '/settings.img'
    sp.run(['mkfs.fat', '-F', '32', '-n', 'SEFAR', '-C', disk, '65536'], check=True)
    sp.run(['mcopy', '-i', disk, 'docs/settings-plan.md', '::/test.md'], check=True)
    sp.run(['mcopy', '-i', disk, 'docs/design/settings-pages/icons/update.svg', '::/update.svg'], check=True)
    vm.extend(['-drive', f'file={disk},format=raw,if=none,id=d0', '-device', 'virtio-blk-pci,drive=d0'])

def launch():
    return sp.Popen(vm, stdin=sp.PIPE, stdout=sp.DEVNULL, text=True)

q = launch()

def mon(c, d=0.15):
    q.stdin.write(c + '\n')
    q.stdin.flush()
    wait(d)

def move(x, y, home=True):
    if home:
        for i in range(20):
            mon('mouse_move -100 -100', 0.024)
    while x or y:
        a, b = [max(-60, min(60, i)) for i in (x, y)]
        mon(f'mouse_move {a} {b}', 0.024)
        x -= a
        y -= b
    wait(0.25)

def click(x, y, d=0.6, home=True):
    move(x, y, home)
    mon('mouse_button 1')
    mon('mouse_button 0', d)

def shot(n='now'):
    mon('screendump build/check.ppm', 0.25)
    sp.run(['sips', '-s', 'format', 'png', 'build/check.ppm', '--out', 'build/' + n + '.png'], check=True, stdout=sp.DEVNULL)

def lines():
    return [l for l in log.read_text(errors='replace').splitlines() if '[settings]' in l]
pages = [8, 4, 6, 7, 9, 10, 11, 12, 13, 1, 14, 15, 16, 17, 5, 0, 3, 2]

def test(ar, light):
    x = 980 if ar else 265
    name = ('ar' if ar else 'en') + ('-light' if light else '-dark')
    previous = None
    for i, n in enumerate(pages):
        if i == 14:
            click(920 if ar else 355, 686, 0.8)
            previous = None
        y = 173 + 34 * (i if i < 14 else i - 4) + 13 * sum((i >= k for k in (5, 9, 11, 14)))
        num = len(lines())
        expected = f'[settings] page {n} ar={str(ar).lower()} light={str(light).lower()}'
        for attempt in range(2):
            if previous is not None and (not attempt):
                mon(f'mouse_move 0 {y - previous}', 0.14)
                mon('mouse_button 1', 0.12)
                mon('mouse_button 0', 0.4)
            else:
                click(x, y, 0.6)
            for _ in range(40):
                if expected in lines()[num:]:
                    break
                wait(0.1)
            if expected in lines()[num:]:
                break
        else:
            shot('fail')
            raise AssertionError((name, i, expected, lines()[-1:]))
        previous = y
        mon('screendump build/verified-' + name + str(n) + '.ppm', 0.18)
        print(name, n, 'PASS')
    click(1040 if ar else 238, 686)

def matrix():
    test(False, True)
    click(260, 208)
    click(760, 236, 3)
    test(False, False)
    click(260, 505)
    click(1034, 212, 2)
    test(True, False)
    click(980, 208)
    click(740, 236, 3)
    test(True, True)
    from hashlib import sha256
    for lang in ('en', 'ar'):
        left = 433 if lang == 'en' else 182
        for mode in ('light', 'dark'):
            titles = set()
            for n in pages:
                f = Path(f'build/verified-{lang}-{mode}{n}.ppm')
                header, width, depth, data = f.read_bytes().split(b'\n', 3)
                assert (header, width, depth) == (b'P6', b'1280 800', b'255')
                assert len(data) == 1280 * 800 * 3
                region = b''.join((data[(y * 1280 + left) * 3:(y * 1280 + left + 630) * 3] for y in range(110, 150)))
                titles.add(sha256(region).digest())
            assert len(titles) == len(pages), (lang, mode, len(titles))
    assert 'SEFAR STOPPED' not in log.read_text(errors='replace')
    print('MATRIX COMPLETE')
def boot():
    for i in range(240):
        if 'took over the screen' in log.read_text(errors='replace'):
            break
        assert q.poll() is None
        wait(1)
    else:
        raise TimeoutError('desktop did not start')
    print('boot', i)
    wait(6)
    shot('welcome')
    click(385, 538, 2)
    click(206, 116, 1)
    click(126, 85, 1)
    click(790, 756, 3)
    move(1180, 390)
    shot()
    print('ready')

def options():
    # Only a disposable 64 MiB image is attached. Never accept a consent sheet.
    click(265, 620, 3)
    shot('fat-storage')
    click(267, 538)
    click(1024, 483)
    click(1046, 526)
    click(266, 356)
    click(1046, 273)
    click(1046, 218)
    shot('fat-controls')
    for x,y,level in [(895,430,1),(958,433,2),(1034,450,3),(750,470,0),(895,430,1)]:
        click(x,y,1)
        assert lines()[-1] == f'[settings] text level {level}', lines()[-3:]
        shot(f'reading-level-{level}')
    click(265, 207, 1)
    click(765, 241, 8)
    shot('single-night')
    click(536, 230, 8)
    shot('single-day')
    assert 'SEFAR STOPPED' not in log.read_text(errors='replace')

def check_saved():
    cfg = sp.check_output(['mtype', '-i', disk, '::/desktop.cfg'], text=True).splitlines()
    for option in ['reading=1', 'seconds=1', 'clock12=1', 'contrast=1', 'reduced=1']:
        assert option in cfg, (option, cfg)

try:
    boot()
    if probe:
        options()
        q.terminate()
        q.wait()
        check_saved()
        log.write_text('')
        q = launch()
        boot()
        click(266, 356)
        shot('after-reboot')
        click(804,430,1)
        assert lines()[-1] == '[settings] text level 0', lines()[-3:]
        # Switches should still be on. Switching back must persist zeros.
        click(1046, 273)
        click(1046, 218)
        click(267, 538)
        click(1024, 483)
        click(1046, 526)
        wait(2)
        q.terminate()
        q.wait()
        cfg = sp.check_output(['mtype', '-i', disk, '::/desktop.cfg'], text=True).splitlines()
        for option in ['reading=0', 'seconds=0', 'clock12=0', 'contrast=0', 'reduced=0']:
            assert option in cfg, (option, cfg)
        print('PASS: toggles persisted through a second ISO boot')
    else:
        matrix()
finally:
    if q.poll() is None:
        q.terminate()
        q.wait()
    if probe:
        work.cleanup()
