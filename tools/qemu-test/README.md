# Tools for testing Sefar OS in QEMU

Written on 2026-12-18 and 19 to test Sefar Browser in QEMU. They are not part of `make test`.

| File | What it does |
|---|---|
| `drive.py` | Drives QEMU through its monitor socket: `at:X,Y`, `click`, `dbl`, `key:NAME`, `type:TEXT` (US keyboard), `shot:PATH` and `wait:S`. |
| `cycle.sh` | One round: open the browser, then Google News, then close it, with `/proc/sefar-mem` written to the serial log. |
| `hello_listener.py` | A server on the Mac that records the size of the browser's first TLS message, then closes the connection after 10 seconds without an answer. This is how 1805 bytes and `net_error -100` were measured. |
| `server.py` | Test pages over http: a plain page, a 302 redirect, and a COOP header. |
| `symbolize.py` | Names return addresses (PCs) from lld's link map (`-Map`). |

## Running your own QEMU

Run only one QEMU with 4G of memory or more at a time. Stop only your own: through your own monitor socket or by its process number.

```bash
qemu-system-x86_64 -machine q35 -cpu max -m 3584M -smp 2 -drive if=pflash,format=raw,readonly=on,file=/opt/homebrew/share/qemu/edk2-x86_64-code.fd -cdrom build/sefar-browser.iso -netdev user,id=net0 -device virtio-net-pci,disable-legacy=off,netdev=net0,romfile= -display none -serial file:/PATH/serial.log -monitor unix:/PATH/mon.sock,server,nowait -no-reboot
```

```bash
python3 -I tools/qemu-test/drive.py /PATH/mon.sock "at:300,538" click
```

```bash
bash tools/qemu-test/cycle.sh /PATH/mon.sock /PATH/serial.log /PATH/shots 1
```

```bash
python3 -I tools/qemu-test/hello_listener.py 18443 /PATH/hello.log
```

Inside QEMU the guest reaches the Mac's `127.0.0.1` at `10.0.2.2`, so open for example `https://10.0.2.2:18443/` in the browser. Pick a port on the Mac that no other program uses.

To stop your QEMU, send `quit` to its monitor socket:

```bash
python3 -I -c "import socket,sys,time; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); time.sleep(0.3); s.recv(4096); s.sendall(b'quit\n'); time.sleep(1)" /PATH/mon.sock
```

## Notes

- From a terminal inside Sefar OS, `echo X > /dev/console` writes to the serial log. The same way: `cat /proc/sefar-mem > /dev/console`, `cat /proc/sefar-net > /dev/console`, or `ps > /dev/console`.
- The places clicked in `cycle.sh` are for a 1280x800 screen as it looked on 2026-12-19. If the design changes, take a picture with `shot:` and correct them.
- In zsh a variable such as `$D` is not split into words. That is why `cycle.sh` uses a function.
