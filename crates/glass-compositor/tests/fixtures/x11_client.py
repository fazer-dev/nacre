#!/usr/bin/env python3
"""A tiny pure-X11 (Tk) client for the Xwayland end-to-end test: a coloured canvas that reports clicks, optionally a
pop-up menu (an override-redirect window) and fullscreen. Prints one line per event."""
import sys, tkinter as tk

root = tk.Tk()
root.title("X11 Test Window")
root.geometry("400x300+0+0")
canvas = tk.Canvas(root, width=400, height=300, highlightthickness=0, bg="#dc2828")
canvas.pack()
canvas.create_rectangle(0, 0, 40, 40, fill="#28dc50", width=0)
if "--fullscreen" in sys.argv:
    root.attributes("-fullscreen", True)

def click(e):
    print(f"CLICK {e.x} {e.y}", flush=True)
canvas.bind("<Button-1>", click)

menu = tk.Menu(root, tearoff=0)
menu.add_command(label="Alpha item")
menu.add_command(label="Beta item")

def post_menu():
    # a Tk menu is an override-redirect X window placed at root coordinates
    x, y = root.winfo_rootx() + 120, root.winfo_rooty() + 100
    menu.tk_popup(x, y)
    print("MENU_POSTED", flush=True)

root.after(600, lambda: print("X_READY", flush=True))
if "--menu" in sys.argv:
    root.after(1500, post_menu)
if "--resize" in sys.argv:
    # a media player fitting its window to the video, twice
    def grow(w, h):
        canvas.configure(width=w, height=h)
        root.geometry(f"{w}x{h}")
    root.after(1500, lambda: grow(520, 380))
    root.after(2600, lambda: grow(460, 330))
root.after(60000, root.destroy)
root.mainloop()
