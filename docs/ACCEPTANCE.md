# Roadmap acceptance criteria (items 7–9; 1–6 done, see artifacts/INDEX.md)
Order: 8 (product features) -> 7 (supervisor, independent) -> 9 (install/recovery/accessibility/hardware).
Each item needs: passing automated checks, a log, and (if visible) inspected real screenshots under artifacts/releases/.

## 8a Notifications  [visible]
- Desktop::notify(title, body) shows a glass toast stack top-right; auto-dismiss after 5 s; click dismisses; max 4 shown.
- "Do not disturb" setting (persisted) suppresses toasts. Reduced motion = no slide animation.
## 8b Settings expansion  [visible]
- Settings window has pages (sidebar): Appearance, Notifications, Accessibility. All values persist and reload; old settings files still load.
- Accessibility page: text scale (small/normal/large) applied to shared text; high-contrast toggle.
## 8c Files app  [visible]
- Lists a real directory (dirs first, sorted), navigates into folders/up, shows sizes, keyboard Up/Down/Enter/Backspace; never writes or deletes.
- Verified against a fixture directory; screenshots never show personal files.
## 8d Basic document editing  [visible]
- Notes: Save/Open plain-text files (atomic write), caret movement (Left/Right/Home/End), dirty marker, opening a .txt from Files opens it in Notes.
- Round-trip test: save then reopen yields identical text incl. unicode.
## 7 Bounded continuation supervisor  [no UI]
- Verified CLI interfaces recorded (claude -p, --resume, --model, --max-budget-usd). Script has explicit enable switch (default off), daily window, cooldown, retry cap, lock against overlap, error classification (quota / auth / build / network / unknown), stops on unknown, honours reset info only if the CLI reports it.
- Tested ONLY against a fake `claude` stub; no claim of real automatic resumption.
## 9a Install + recovery
- `tools/install.sh --prefix P` installs binary + .desktop entry, `--uninstall` removes only what it installed; tested with temp prefix (host untouched).
- Corrupt settings: backed up to settings.json.bak and defaults used; `--reset-settings` flag; tested.
## 9b Accessibility
- Automated WCAG contrast test (>=4.5:1 text on glass/opaque over worst-case wallpaper), high-contrast mode, full keyboard reach of launcher/dock/windows, reduced motion verified.
## 9c Broader hardware
- Only this machine is available. Test other viewports (1024x600, 1920x1080, 2560x1440, HiDPI-like) in software; record that other GPUs/hosts are BLOCKED (no hardware access).
