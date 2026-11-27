# An old-style X11 tray icon (the XEmbed protocol), as GTK 3 programs and Wine make them. Prints what happens to it.
import gi
gi.require_version('Gtk', '3.0')
from gi.repository import Gtk, GdkPixbuf, GLib

def picture(rgba):
    p = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, True, 8, 32, 32)
    p.fill(rgba)
    return p

icon = Gtk.StatusIcon.new_from_pixbuf(picture(0xf01e1eff))
icon.set_title('Legacy tray')
icon.set_visible(True)

def activate(*_):
    print('ACTIVATE', flush=True)
    icon.set_from_pixbuf(picture(0x14e63cff))

icon.connect('activate', activate)
icon.connect('popup-menu', lambda i, button, time: print('MENU', button, flush=True))
icon.connect('button-press-event', lambda i, e: print('PRESS', int(e.button), int(e.x_root), int(e.y_root), flush=True) or False)

def embedded():
    if icon.is_embedded():
        print('EMBEDDED', flush=True)
        return False
    return True

GLib.timeout_add(100, embedded)
GLib.timeout_add_seconds(60, Gtk.main_quit)
Gtk.main()
