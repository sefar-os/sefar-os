# Intel Wi-Fi firmware (Centrino Advanced-N 6235 and the 6000g2b family)

`iwlwifi-6000g2b-6.ucode`, version 18.168.6.1, from Linux's firmware repository
(https://git.kernel.org/pub/scm/linux/kernel/git/firmware/linux-firmware.git,
`intel/iwlwifi/iwlwifi-6000g2b-6.ucode`), downloaded 2026-12-04.

SHA-256: 49f2408828b9b8ea3818f487a7c0b736d13879d4fcd21cf1082d41e03fb00e4f

It runs on the Wi-Fi card, not on the computer's processor: the driver only
copies it into the card. Intel's licence (`LICENCE.iwlwifi_firmware`, from the
same repository's `LICENSES/`) allows redistributing it unmodified with that
notice. It is not part of Sefar OS's own code, and is not covered by its licence.
