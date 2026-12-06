# Screenshots

| Keys | What happens |
|---|---|
| **Print** | The whole screen is captured at once. |
| **Super+Shift+S** | The screen freezes and dims. A bar at the top offers **Area** (drag a rectangle), **Window** (click a window), **Screen** (click) and ✕. Enter keeps what is outlined, Esc leaves. |

Every capture is saved to `~/Pictures` (or `$XDG_PICTURES_DIR`) as `Nacre-<time>.png`, put on the clipboard as a picture
(paste it into a chat or an editor; Super+V shows it in the clipboard history), and announced with a notification.
Both shortcuts can be changed in Settings → Keyboard → Shortcuts.

How it works: the display session reads the composed screen (`ShotKind::Whole` keeps it, `ShotKind::Choose` hands it to
the desktop, `Desktop::begin_snip`, crates/glass-shell/src/snip_ui.rs). The overlay draws the frozen picture, so what is
kept is what was on screen when the keys were pressed, not the overlay. The result goes back to the session
(`Desktop::take_shot` → `Compositor::finish_shot`). Tests: `print_takes_the_whole_screen_and_super_shift_s_an_area…`
and `gpu_snipping…` in crates/glass-compositor/tests/e2e.rs.

Not covered: screenshots from the nested window session (the host's own keys apply there).
