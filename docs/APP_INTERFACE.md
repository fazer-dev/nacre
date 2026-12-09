# Writing a Nacre application, and how its frames reach the screen

## The interface

An application is plain data that implements `glass_app::Program` (crates/glass-app/src/lib.rs); `glass_app::run`
gives it a window, draws it and turns input into calls. Nothing in a `Program` needs a display, so it can be tested
directly (see any crate's `tests/`).

| Call | Meaning |
|---|---|
| `app_id`, `title`, `initial_size` | Wayland app id (matches the desktop entry), window title, first size in logical units |
| `theme(&Settings)` | Settings changed (also once at the start): colours, glass, fonts, pointer theme |
| `render(&mut Canvas)` | Draw at the canvas's logical size. Call `c.clear()` first; register each clickable thing with `c.cursor_area(rect, "pointer")` (text boxes `"text"`) |
| `pointer_move`, `press`, `release`, `wheel`, `key`, `paste` | Input, in logical units |
| `tick() -> (redraw, next_call)` | Background work |
| `dropped`, `focus`, `close` | Files dropped, focus, asked to close |
| `requests()` | What the app wants done: `Quit`, `Spawn(argv)`, `Copy(text)`, `Paste` |

Drawing uses `glass_ui::Canvas` (tiny-skia on the processor). Pictures, fonts and icons come from `glass_ui`.

### When an app is drawn
- On any input that is not plain pointer movement, on `tick` returning `true`, and when settings change.
- Pointer movement inside the same controls (the same `cursor_area`s, no button held) is **not** drawn at once: it is
  drawn when the pointer rests for 50 ms, or every 250 ms while it goes on. Register controls with `cursor_area` and
  hover effects follow the pointer straight away when it crosses from one to another.

## From a frame to the screen (display session)
1. libinput events reach the compositor's single thread (crates/glass-compositor/src/kms_gl.rs). Pointer movement
   updates the position; the desktop is only drawn again if something under the pointer changed
   (`Desktop::pointer_changes_picture`), otherwise shortly after it rests.
2. A new frame from an app (a GPU-held surface of the same size) only sets `content`: the desktop's own layers are kept
   and the frame is composed over them on the graphics card, without drawing the desktop again
   (`Compositor::render_gpu_with`).
3. When the desktop is drawn (`Desktop::frame`), it records layers (`Canvas::begin_recording`); layers are uploaded when
   their pixels changed and composed with the glass blur on the GPU (`gl/scene.rs`).
4. The pointer is a separate hardware plane (or drawn last): it is never part of the glass.

## Seeing where the time goes
- Settings → General → About → **Speed**: *Show frame times* draws the numbers at the top right of the screen; the same
  numbers are in Settings and printed as `frames:` lines every five seconds in the session log.
- *Desktop drawing* (processor), *Composing* (graphics card), *Showing* (handing to the screen), *Pointer wait* (pointer
  moved to the screen being told).
- *Moving a window*: drawing and composing counted only while a window is carried, and the megabytes of layer pixels
  sent to the graphics card a frame. The line stays until another window is moved.
- While a window is carried, windows are drawn on whole screen pixels, and a window whose drawing cannot have changed
  (same size, page, title, focus; not an app whose pixels the desktop copies) is put down again from the last frame,
  moved, instead of being drawn (`Desktop::drawing_key`, `Canvas::push_moved`). Such a drawing is redrawn at least
  every 250 ms, so clocks and pages that fill in still move on.
- Start-up: the session log (`~/.local/state/glass-desktop/session.log`) has `startup:` lines: when each step finished
  since the program began (`graphics ready`, `first picture shown`, `services ready, starting the login apps`) and how
  long each service took (`polkit`, `bluetooth`, `tray service`, ...). Services that talk to other programs start on
  threads and attach when ready, so the first picture does not wait for them. If signing in is slow, the biggest gap
  between two `startup:` lines (or before the first one, which is the login manager and the session bus) says where.
- The same on a test GPU, at any size:
  `GLASS_BENCH_SIZE=3840x2160 cargo test --release -p glass-compositor --test e2e -- --ignored --nocapture bench_desktop`
  (`GLASS_BENCH_BARE=1`: no Settings window).

Measured on an RTX 3060, 4K, pointer moving over the desktop, a redraw each time:

| | Desktop drawing | Composing | Pointer wait |
|---|---|---|---|
| Before | 2.6 ms bare, 14.9 ms with Settings open | 5.3 / 6.5 ms | 7.9 / 21.5 ms |
| After | 0.9 ms bare, 7.4 ms with Settings open | 0.2 / 0.9 ms | 1.2 / 8.3 ms |

Later changes: large see-through boxes are blended in a straight loop (a 2400×1500 box 9.5 → 1.6 ms, wide vector
instructions when the processor has them); apps send a picture only if it differs from the last, and only the changed
region; the display loop sleeps up to 25 ms when idle and is woken by clients (Settings → About → Speed shows
"Wake-ups a second"); apps of minimized windows get their frame callbacks every half second.
