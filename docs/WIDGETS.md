# Widgets

Widgets are small glass cards on the desktop (clock, calendar, system, notifications). Right-click one to resize or remove it; right-click the desktop → **Edit widgets** (or **Super+W**) to drag them around a grid, add more from the gallery, resize (↗ handle) or remove (✕). Settings → **Widgets** turns them on or off and adds them too. The layout is saved to `~/.config/glass-desktop/widgets.txt` (`kind col row size` per line, cells counted from the top-right of the work area). A widget that does not fit a smaller screen is hidden, not lost.

## Writing a widget (for apps and future packages)
Implement `glass_shell::Widget` (see `crates/glass-shell/src/widgets.rs`) and register a factory:

```rust
struct Weather;
impl Widget for Weather {
    fn kind(&self) -> &'static str { "weather" }          // saved in the layout
    fn title(&self) -> &'static str { "Weather" }         // gallery name
    fn about(&self) -> &'static str { "Current conditions" }
    fn sizes(&self) -> &'static [(u8, u8)] { &[(2, 2), (3, 2)] } // grid cells; the first is the default
    fn draw(&mut self, c: &mut Canvas, r: Rect, size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        c.text(r.x, r.y + 20.0, "21°", 34.0, true, cx.t.text);
        cx.clicked_in(r).then_some(WidgetAction::OpenApp(AppKind::Notes))
    }
}
registry.register("weather", || Box::new(Weather));
```
- Draw only inside `r` (the padded content area of the glass card the shell draws). Use `cx.t` (theme tokens) for colours so light/dark/accent just work; sizes are in layout units, so UI scaling is automatic.
- `cx.mouse` / `cx.clicked` are already off-screen/false when the widget is covered, in edit mode, or a menu is open; use `cx.hover(rect)` / `cx.clicked_in(rect)`.
- Return a `WidgetAction` (`OpenCalendar`, `OpenPage`, `OpenApp`, `Launch`) to ask the shell to do something.
- `cx` also carries `now`, `h24`, the system state (battery, volume, Wi-Fi), notification history and CPU/memory load.
- Widgets keep their own state in the struct (the calendar remembers the month you paged to).
