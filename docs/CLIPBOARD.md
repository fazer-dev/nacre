# Clipboard

* Everything an application offers when it copies (text, pictures, rich text, web apps' own formats) is read and kept, so
  it can still be pasted after that application closes.
* The **Clipboard** app (**Super+V**, the launcher or search) lists the last ten copies. Choosing one puts it back on the
  clipboard; press Ctrl+V where you want it. Each can be removed, or all of them cleared.
* X11 applications (through Xwayland) and Wayland applications paste from each other, pictures included.
* The history is held in memory only and ends with the session. What a password manager marks as secret is neither
  remembered nor kept after it goes. Limits: 24 MB per format, 48 MB per copy, 160 MB in all.
* In the nested window this is the window's own clipboard: it is not shared with the host desktop.
