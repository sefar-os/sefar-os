# Which license covers what

Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.

| Part | License |
|---|---|
| The system: `kernel`, `boot`, `userspace`, `crates`, `apps`, `scripts` and everything not named below | [MPL-2.0](LICENSE) |
| What the SDK carries, so that apps and drivers can be built under any license: `userspace/sdk`, `userspace/gui`, `userspace/libsefar`, `crates/sefar-gpu`, `crates/sefar-3d`, `crates/manifest`, the `ssdk` tool (`tools/ssdk`), and the examples (`examples`, `userspace/calculator`) | [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option |
| Our own files in `ports`, which are built into other projects | MIT or Apache-2.0, at your option, unless the file or [ports/LICENSE](ports/LICENSE) says otherwise |
| Third-party parts | their own licenses: [THIRD_PARTY.md](THIRD_PARTY.md) |
| The name and the logo | not licensed: [TRADEMARK.md](TRADEMARK.md) |

In short, and without replacing the text of the license: whoever distributes the system with changed MPL files makes the source of those files available under the MPL and keeps the notices. Files of their own beside them may have any license. Apps and drivers built with the SDK may have any license, open or closed.

Every source file of ours names its license in its first lines (`SPDX-License-Identifier`); `scripts/license-headers.py` adds them. The notice of the MPL, for every file it covers here:

> This Source Code Form is subject to the terms of the Mozilla Public
> License, v. 2.0. If a copy of the MPL was not distributed with this
> file, You can obtain one at https://mozilla.org/MPL/2.0/.
