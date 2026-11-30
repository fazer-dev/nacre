# Pointer
Settings → Mouse & Touchpad → **Pointer**: theme, size, preview, **Install a cursor pack** and remove. Packs are XCursor
themes (`.tar.gz`/`.tar.xz`/`.zip` with a `cursors` folder), which is what KDE store packs are; they go to
`~/.local/share/icons`. Plasma-only SVG cursor themes are not supported.

The pointer is a hand over buttons, a text bar over text boxes and a resize arrow on window corners, taken from the
chosen pack (Adwaita when none is chosen; the built-in arrow stays the default). Apps launched by the desktop get the
same pack (`XCURSOR_THEME`). Over an app window the app chooses the shape. Animated shapes show their first picture.
