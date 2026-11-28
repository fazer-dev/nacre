#!/usr/bin/env python3
"""An X11 (GTK 3) program for the clipboard end-to-end test.
  copy       puts a picture on the clipboard once its window is up, then stays
  paste      then prints the clipboard's text"""
import sys
import gi
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("GdkPixbuf", "2.0")
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk

mode = sys.argv[1]
window = Gtk.Window(title="X11 clipboard")
window.set_default_size(300, 200)
done, ticks = [False], [0]

def act():
    ticks[0] += 1
    # given a moment to be mapped and focused first
    if done[0] or ticks[0] < 8:
        return True
    clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
    if mode == "copy":
        picture = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, False, 8, 20, 10)
        picture.fill(0x3366ccff)
        clipboard.set_image(picture)
        done[0] = True
        print("COPIED", flush=True)
    else:
        text = clipboard.wait_for_text()
        if text is None:
            return True
        done[0] = True
        print("PASTED " + text, flush=True)
    return True

window.show_all()
GLib.timeout_add(250, act)
GLib.timeout_add_seconds(60, Gtk.main_quit)
Gtk.main()
