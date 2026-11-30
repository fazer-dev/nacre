# Round 39 — welcome setup, pointer packs, Firefox, graphics and login pictures

- Firefox: told when it is maximized or split, so it fills the space with its buttons showing (`firefox-before.jpg`,
  `firefox-after.jpg`: real Firefox, isolated profile, headless GPU session).
- Pointer themes and shapes (docs/CURSORS.md, `pointer-settings.jpg`).
- Welcome app (docs/WELCOME.md, `welcome.jpg`), Wi-Fi in the installers, lock and login screen pictures.
- `tools/check.sh` tests only what changed.

## Verification
`tools/check.sh` over the round: every changed crate and the install and image scripts passed; the one failure was the
sound test run with sound off, which passes with sound on. Of the desktop's long scenarios only the lock screen and
mouse ones were run.

## Not tested
Real hardware (driver installation, pointer feel, frame lag), a new installation from rebuilt images, the real login
screen, the real network from the installers.
