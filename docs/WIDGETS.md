# Widgets

Sticky notes are one of the widgets (see STICKY_NOTES.md).

Widgets are small glass cards on the desktop (clock, calendar, system, notifications). **Resize** one to any size by dragging its left edge, bottom edge or bottom-left corner (the mark appears under the pointer; a size within a few units of whole grid cells snaps to them). Right-click one for its preset sizes, removal and the editor. Right-click the desktop → **Edit widgets** (or **Super+W**) to drag them around the grid, resize, add more from the gallery, step through preset sizes (↗) or remove (✕); in the editor a right click offers adding widgets and **Done editing**. Settings → **Widgets** turns them on or off and adds them too. The layout is saved to `~/.config/glass-desktop/widgets.txt` (`kind col row width height` per line: grid cell from the top-right of the work area, size in layout units). A widget that does not fit a smaller screen is hidden, not lost.

## Writing a widget (for apps and future packages)
Implement `glass_shell::Widget` (see `crates/glass-shell/src/widgets.rs`) and register a factory:

```rust
struct Weather;
impl Widget for Weather {
    fn kind(&self) -> &'static str { "weather" }          // saved in the layout
    fn title(&self) -> &'static str { "Weather" }         // gallery name
    fn about(&self) -> &'static str { "Current conditions" }
    fn sizes(&self) -> &'static [(u8, u8)] { &[(2, 2), (3, 2)] } // preset sizes in grid cells; the first is the default
    // fn min_size(&self) -> (f32, f32) { ... }                   // smallest it may be resized to
    fn draw(&mut self, c: &mut Canvas, r: Rect, size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        c.text(r.x, r.y + 20.0, "21°", 34.0, true, cx.t.text);
        cx.clicked_in(r).then_some(WidgetAction::OpenApp(AppKind::Notes))
    }
}
registry.register("weather", || Box::new(Weather));
```
- The user can give a widget any size, so lay out from `r` (`size` is the largest preset that fits in it).
- Draw only inside `r` (the padded content area of the glass card the shell draws). Use `cx.t` (theme tokens) for colours so light/dark/accent just work; sizes are in layout units, so UI scaling is automatic.
- `cx.mouse` / `cx.clicked` are already off-screen/false when the widget is covered, in edit mode, or a menu is open; use `cx.hover(rect)` / `cx.clicked_in(rect)`.
- Return a `WidgetAction` (`OpenCalendar`, `OpenPage`, `OpenApp`, `Launch`) to ask the shell to do something.
- `cx` also carries `now`, `h24`, the system state (battery, volume, Wi-Fi), notification history and CPU/memory load.
- Widgets keep their own state in the struct (the calendar remembers the month you paged to).

## When widgets are paused
A widget completely behind solid windows is neither drawn nor updated, and an animated wallpaper pauses when no part
of the desktop shows. See-through (glass) windows, gaps around windows and the widget editor keep them visible.
Fullscreen applications hide them as before. Glass's own applications count as glass unless solid surfaces are chosen.

## Time and day
*Add* puts it on a card; *No card* draws it straight on the wallpaper. Right-click it for **Show card / Hide card**
and sizes. Resize it like any widget; the digits grow with it.

## Lettering
Every widget's font, text size and weight can be set, for all of them or one at a time (right-click, or Settings →
Widgets). See FONTS.md.

## Now playing and Visualizer
*Now playing* controls the player that is running (any app offering MPRIS: browsers, Spotify, VLC...). Covers are
shown when the player gives a file on this computer. The *Visualizer* draws what the computer is playing (the output,
never a microphone) with `parec` or `pw-record`; right-click it for **Style** (Bars, Mirrored bars, Wave, Ring) and
**Hide card**. Both stop working in the background while hidden, covered or locked. Media keys control the player.

## Shortcut
Opens an application or a web address. Adding one asks which; right-click → **Edit shortcut…** to change it. The
icon is the application's own (a globe for addresses) or one of Glass's icons in a colour.
