# Fonts

Settings → Appearance → **Font**.
- **Font themes** (one click): Glass (built-in Noto Sans), Modern (Inter), Friendly (Nunito), Geometric (Poppins), Humanist (Open Sans), Technical (IBM Plex Sans), Editorial (Source Serif 4). A theme whose family is not installed is **downloaded from Google Fonts first** and applied when it arrives.
- **Choose…** opens the picker: *On this computer* lists every installed family (from fontconfig plus the folder below) with live search; clicking one applies it immediately everywhere in Glass and saves it. *Google Fonts* lists 40 popular families (fixed list, so it works offline); **Install** downloads the Regular and Medium weights (static TTFs through Google's public CSS API, no key, via `curl`) into `~/.local/share/glass-desktop/fonts/<Family>/`.
- Characters a family does not have (arrows, symbols, other scripts) fall back to the built-in Noto Sans, so nothing turns into boxes.
- Downloaded fonts are plain files: delete the folder to remove them. A chosen family that disappears falls back to the built-in font.

## Limits
Variable fonts use their default weight (no Medium); Bold/italic are not used by the interface. Apps hosted in Glass draw with their own fonts (only Glass's own UI and Glass apps change). No per-element font choice, no size/weight sliders, no font preview in the picker list (names are drawn in the interface font), no uninstall button. Needs `curl` and a network only for downloading.

Tests: `fonts::` unit tests; `focused::fonts_system_google_and_themes` (picker, live apply, persistence, fallback, theme back to default); `cargo test -p glass-ui -- --ignored google_download` downloads real Inter and uses it (needs a network).
