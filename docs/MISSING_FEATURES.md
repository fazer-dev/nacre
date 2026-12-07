# What other desktops have that Nacre does not (yet)

From a search of the code, not a full audit. **(?)** = something exists but looks partial, or I could not tell.
Nacre has no web browser, mail or office suite of its own on purpose: it runs the ones you install (Firefox, etc.).

## Added since this list was first written (2026-12-06)
- **Keyring** (the Secret Service for libsecret, a Passwords and Keys window, an optional keyring password): docs/KEYRING.md
- **Screen recording** (Super+Alt+R, to ~/Videos, needs ffmpeg; the GPU session) and screenshots (Print, Super+Shift+S)
- **Power profiles** (Settings → Power & Battery, with power-profiles-daemon)
- **Hot corners** (Settings → Desktop & Taskbar) and **three/four-finger swipes** on the touchpad (desktops, overview)
- **Calculator** and **Clocks** (world time, stopwatch, timer) apps
- Still open from the top of the list: annotation after a screenshot, the Chinese/Japanese/Korean candidate window,
  backups and restore points, a video/music player, Notes, Weather, Maps, and everything under "Between devices".

## Felt every day
1. **Screen recording** (Windows Game Bar / macOS Cmd+Shift+5 / GNOME screencast). Nacre can share the screen with apps
   (portal) and take screenshots, but has no recorder, and no screenshot annotation (draw, crop, blur) after a capture.
2. **A keyring / secret store** (macOS Keychain, GNOME Keyring, KWallet): no Secret Service provider was found, so
   browsers, Wi-Fi passwords and chat apps keep secrets in their own ways or ask every time.
3. **Backups and restore points** (Time Machine, File History, System Restore, btrfs snapshots with a restore UI).
4. **Power profiles** (performance / balanced / saver) and per-app battery use.
5. **Video and music players** (Image Viewer plays pictures and GIFs only; use mpv / VLC for the rest), and
   a **calculator app** (the launcher calculates, there is no window).
6. **Notes, Clocks (timers, alarms, world time), Weather, Maps, Voice Recorder, Camera.**
7. **Touchpad gestures** (3/4-finger swipe between desktops, pinch, overview): the protocol is there, the settings are
   thin (?).
8. **Hot corners / active edges** and per-window rules (always on top, always on this desktop, remember position).

## Input and accessibility
9. **Input methods:** the candidate window for Chinese/Japanese/Korean typing is not drawn (typing text works, choosing
   among candidates does not).
10. **On-screen keyboard** for touch screens and tablets (?), and **touch screen gestures** in general.
11. **Screen reader** (Orca / VoiceOver / Narrator) support, voice control, dictation, live captions. A magnifier and
    contrast options exist.
12. **Sticky / slow / bounce keys** (?).

## Security and accounts
13. **Fingerprint and face login** (fprintd is mentioned, no full flow) (?), security keys for login.
14. **Per-app permissions** page (camera, microphone, location, screen) and **location services**.
15. **Parental controls / screen time**, guest account, fast user switching.
16. **Online accounts** (Google, Microsoft, Nextcloud: calendar, contacts, files in Files) and cloud folders in Files
    (OneDrive / iCloud / Drive style).
17. **Find my device**, remote lock and wipe; enterprise management (MDM, directory login, policies).

## Hardware and display
18. **Colour management:** ICC profiles, HDR, per-display colour (night light exists).
19. **Scanners** (SANE) next to printers; **firmware updates** (fwupd) in Software Updates (?).
20. **Thunderbolt / USB device authorisation** page, **per-app volume mixer** (?).
21. **Casting:** Miracast / AirPlay / Chromecast targets (screen sharing to apps exists).

## Between devices
22. **Phone integration** (KDE Connect, Phone Link, Continuity): notifications, files, clipboard, SMS, calls.
23. **Nearby sharing** (AirDrop, Quick Share) and **clipboard sync** across computers (clipboard history exists).
24. **Handoff** of a document or window to another device.

## Files and search
25. **Quick Look** previews in Files (press Space) (?), **tags / colour labels**, and **file versions**.
26. **Search inside documents** from the launcher (names, apps, settings, notes and emoji are found).
27. **Archive manager** window (create / open zips from Files) (?), **disk utility** (partitions, SMART, formatting) outside
    the installer.

## Software
28. **A store with reviews, screenshots, ratings and Flatpak / AppImage management** in one place (Software exists; how
    much of this it does needs checking) (?).
29. **Windows apps** (Wine / Proton wrapper UI) and **Android apps** (Waydroid): Welcome installs Steam and the 32-bit
    libraries, nothing more.
30. **A screenshot / recording / clip gallery** (Photos shows pictures; there is no capture history).

## Polish others have
31. **Widgets gallery on the desktop and lock screen** with third-party widgets, **Live Activities / media controls on the
    lock screen** (?), **scheduled Focus modes** (do-not-disturb exists), **app-specific notification rules**.
32. **Multi-monitor extras:** per-monitor wallpapers and taskbars, window memory per monitor layout (?).
33. **Installer extras:** dual-boot setup helper, TPM / Secure Boot guidance, automatic updates of the installed system
    while you sleep.
