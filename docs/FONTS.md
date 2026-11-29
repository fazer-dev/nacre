# Fonts

## The system font
Settings → Appearance → **Fonts**.
- **Font themes** (one click): Glass (built-in Noto Sans), Modern (Inter), Friendly (Nunito), Geometric (Poppins),
  Humanist (Open Sans), Technical (IBM Plex Sans), Editorial (Source Serif 4).
- **Choose…** opens the picker. *On this computer* lists every installed family with live search. *Google Fonts*
  searches **the whole catalogue** (1,961 families in the bundled list), filtered by kind (sans serif, serif, display,
  handwriting, monospace); pressing a family downloads it and uses it. **Update list** fetches Google's current list.
  A family newer than the list can be fetched by typing its exact name.
- Downloads use Google's public CSS service with `curl` (no key, no account): the weight nearest regular and, where the
  family has one, a medium or bolder one; italic-only families give their italic. Files go to
  `~/.local/share/glass-desktop/fonts/<Family>/`; delete the folder to remove one.
- Families without Latin letters are marked. Characters a family lacks fall back to Noto Sans.

## Widget fonts
Settings → Desktop & Taskbar → **Widgets**.
- **All widgets:** a font of their own (or the same as the system), text size (80–130%) and bold.
- **Each widget:** its own font from the same page, or right-click it: **Font…**, **Larger text**, **Smaller text**,
  **Bold text / Normal weight**, **Default lettering**. Sticky notes follow too (their bold, italic and code text keep
  the standard faces). Choices are saved with the widget layout.

Themes set their own system font and reset widget lettering (your look can be restored; see THEMES.md).

## Limits
Variable fonts use their default weight. Apart from widget bold, the interface uses only regular and medium. Apps hosted
in Nacre draw with their own fonts. The big clock cannot grow past its box, so a larger text size does not enlarge it
(resize the widget instead). No uninstall button.

Tests: `fonts::` and `lettering_tests` in glass-ui; `desktop::fonts_ui::tests` (picker, downloads through a stand-in,
widget lettering, saved layout); `cargo test -p glass-ui -- --ignored google_download` downloads real families (needs a
network).
