# Contributing to Sefar OS

Thank you for your interest. Sefar OS is a young project; the most useful help today is testing on real hardware ([HARDWARE.md](HARDWARE.md)), reporting bugs, and small, well-tested changes.

## Before you start

- **Open an issue first** for anything larger than a small fix, so the approach can be agreed before you write code. For a large change, say in the issue what will change and how it will be tested.
- Read [CHANGELOG.md](CHANGELOG.md) and the [decisions](docs/decisions) about the area you touch. Some comments and changelog entries name files such as `docs/audio-plan.md`: those are the team's working plans, which are not part of this repository.

## Rules for code

- **Write it yourself.** Do not copy code from GPL projects (Linux drivers included). Public specifications and other projects may be read for facts (register values, start-up order); say in the file's header which reference you used.
- **Native first.** New features go to the native platform (`.sr` apps, the Sefar ABI), not to the Linux compatibility layer.
- **Keep the security rules:** no memory that is writable and executable at once (W^X); no path that skips TLS certificate checks; never log passwords, keys or Wi-Fi secrets; drivers stay outside the kernel and signed.
- A new source file starts with the two licence lines: run `scripts/license-headers.py`.
- Third-party code goes in [THIRD_PARTY.md](THIRD_PARTY.md) with its licence, and its notice goes into the image.

## Before a pull request

```sh
make lint       # licence lines, rustfmt and clippy
make test-host  # the tests that need only Rust and Python: some minutes
make test       # those, then the whole system in QEMU: an hour or more
```

- GitHub runs the first two on every pull request; the QEMU tests are started by hand.
- Say how you tested: in QEMU only, or on which computer.
- Add a line to [CHANGELOG.md](CHANGELOG.md) for anything a user would notice.
- Keep commits focused, with a message that says what changed and why.

## Licence of contributions

Unless you say otherwise, a contribution you submit is licensed under the license of the part it changes ([LICENSING.md](LICENSING.md): MPL-2.0 for the system, MIT OR Apache-2.0 for what the SDK carries), without additional terms. Changes to third-party files (for example Chromium's, in `ports/chromium`) are under those files' licences.

## Security

Do not report vulnerabilities in public issues: see [SECURITY.md](SECURITY.md).
