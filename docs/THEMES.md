# Themes

**Settings → Appearance → Themes** changes the whole look with one click: wallpaper, light or dark palette, accent and colour tint,
the glass material, taskbar style and layout, window corners, buttons and shadows, icons, animations, interface font,
lock screen and the desktop widgets.

There are 38 presets on four shelves:

| Shelf | Themes |
|---|---|
| Nacre | Nacre, Aurora, Ember, Gilded, Rosewater, Ultraviolet, Emerald City, Deep Lagoon, Crimson Tide, Afterglow, Glacier, Candy Pop, Solar Flare, Mother of Pearl, Obsidian |
| Light | Daylight, Paper, Blossom, Mint Morning, Citrus, Sandstone, Sage Studio, Lavender Haze, Cloud Nine |
| Familiar | Orchard, Panes, Activities, Harbour, Classic |
| Moods | Terminal, Synthwave, Forest Cabin, Midnight Oil, Northern Lights, Nebula, Deep Focus, Dashboard, Roomy |

## What a theme leaves alone
Text size, high contrast, reduced motion and solid surfaces (accessibility), pinned applications, sounds, keyboard,
power, privacy and every other setting that is not about looks. **Sticky notes and shortcut widgets are never
removed**; the other widgets are replaced by the theme's. Widgets that do not fit a small screen are left out.

## Going back
When a theme replaces a look you arranged yourself, that look (settings and widget layout) is saved to
`my-look.json` in the Nacre configuration folder, and **Your own look → Restore** appears at the top of the page.
Trying several themes in a row keeps the look you started from.

## Fonts
Most themes name a Google font. If it is not on the computer it is downloaded the first time the theme is chosen
(the same download as Settings → Fonts; it needs a network). Until it arrives, or if it cannot be fetched, the built-in
font is used.

## Adding one
One entry in `crates/glass-ui/src/presets.rs`. The tests there check that its wallpaper exists, its font can be
downloaded, its values are in range and it differs from the others.
