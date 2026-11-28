# Round 32 — the Feedback list (#1–#15) and Cloud Sync

## Done (each is marked in the Feedback app with the same notes)
1. Windows stop at a visible taskbar (drag, resize, keys, restore).
2. Resolution and frame rate in the nested window too (window size and drawing rate).
3. New Accessibility icon; 24 more icons; "Change icon" for the desktop's own apps.
4. Level sliders send only the newest value, shown at once; one volume sound on release.
5. Output and microphone choice in Quick Settings and Settings.
6. ISO Creator "my desktop settings" carries sound packs.
7. Sound Studio uses the system slider.
8. Sound Studio: more design controls and presets, reshaping, waveform, rename, undo, play all, remembered designs.
9. Files is the file picker (`--pick`) and the portal's FileChooser (`--portal`); Sound Studio uses it.
10. Clipboard keeps all formats, outlives apps, bridges X11; Clipboard app (Super+V) with ten entries.
11. Cursor keys and selection in Sound Studio text boxes.
12. Notifications open their app or link; close button; slide-out.
13. Seven window dragging effects.
14. VLC's resize loop fixed (X11 applications settle at the size they ask for); a late X11 surface now gets the keyboard.
15. Flathub icons, screenshots, descriptions in Software.

Also asked for during the round: **Cloud Sync** (docs/CLOUD_SYNC.md).

## Verification
- Full run: 408 passed, 11 ignored, 2 failed: the launcher test's expected list lacked the new Clipboard app, and the
  sound test fails with sounds muted for the run. Both pass after the correction / with sounds on.
- Cloud Sync was written during that run and tested separately (4 passed); install and image script tests pass.
- Portal: the real `xdg-desktop-portal` on a private message bus, a GTK 3 file dialog (the interface Firefox uses) and
  the Files picker in a headless Nacre session.
- VLC: reproduced and rechecked with a generated MP4 in a headless session on the GPU renderer.
- The owner's sound pack files were byte-for-byte unchanged afterwards.

## Not tested
- Nothing was tried by hand in the owner's window or on physical hardware.
- Real audio devices, real microphone switching, how sliders and sounds feel.
- Firefox itself: its file dialog, notifications, clipboard and Google Slides.
- Cloud Sync with a real Google account or real rclone; a real systemd timer firing (the unit files pass
  `systemd-analyze verify`, the schedules parse).
- Screenshot videos from Flathub (the current catalogue lists none).

## Limits
- In the nested window, other programs use the host desktop's file dialog and notifications, and the clipboard is not
  shared with the host.
