# Status (2026-11-23)
Roadmap 1-13 worked through in dependency order; every item below has evidence under artifacts/releases/ (index: artifacts/INDEX.md).

VERIFIED (tests + inspected screenshots/logs): milestone 1; 8a notifications; 8b settings pages; 8c Files; 8d Notes save/open;
9a install/uninstall + settings recovery; 9b accessibility (adaptive WCAG-AA legibility, keyboard reach, reduced motion);
9c viewports 1024x600-4K + window fitting; 10 liquid-glass optics (CPU); 10b GPU shader (software GPU only); 11 spring motion;
12 customization (presets, opacity, dock position) + docs/UX.md; 13a/b compositor hosting real Wayland clients (own client, wev, kitty); 13d launcher for installed apps;
7 supervisor (tested against a fake claude ONLY).

NOT DONE / BLOCKED (each needs the owner or other hardware):
- 13c standalone login session (DRM/KMS+libseat): untestable here without taking a VT from the live GNOME session; no session entry shipped. Decision needed: test on a spare VT/machine?
- Real GPU execution: NVIDIA driver/library mismatch on the host (reboot/driver fix = host change, not made). Shell still renders on the CPU (~90-150 ms/frame while animating; idle is free).
- Other hardware/hosts (9c): unavailable. HiDPI scaling, screen reader (AT-SPI), icon themes, popups/clipboard for clients, project licence choice: not implemented.
- Supervisor against the real service: unverified; do not rely on automatic resumption.

Resume: `cd ~/Projects/glass-desktop && cat STATUS.md docs/ACCEPTANCE.md && cargo test --release`
Next suggested objective (if continuing): GPU compositing path in glass-compositor (needs a working adapter) or HiDPI scale factor.
Host notes: sudo needs a password (no system packages installed); grim cannot capture Mutter (evidence is framebuffer captures of our own surface). Screenshots of the real home directory must never be kept (a viewport capture leaked folder names once; deleted and fixed).
Model/budget: session began on Opus 5.5 (could not self-switch), continued on Sonnet 5.5; no teammates were used; no usage/quota information was ever reported to this session; 60 s cooldowns were observed between objectives.
