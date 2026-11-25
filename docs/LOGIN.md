# Login, lock screen, accounts

## Add Glass to your login screen (SDDM, GDM, LightDM, ly, ...)
1. `cargo build --release && tools/install.sh` (installs into `~/.local`, no root).
2. `sudo tools/install-session.sh --system --prefix ~/.local` copies one file, `glass.desktop`, into `/usr/share/wayland-sessions/`. Nothing else on the system changes. Settings → Login & Security → *Add Glass to the login menu* runs the same command in a terminal for you (sudo asks for your password there).
3. Pick **Glass** from the session menu at login. Remove it with `sudo tools/install-session.sh --system --uninstall`.
The session log is `~/.local/state/glass-desktop/session.log`. If anything goes wrong, Ctrl+Alt+F3 gives a text console and your other session is untouched.

## Lock screen
- **Super+L**, the Lock button in Quick Settings, Settings → Login & Security → *Lock now*, or automatically after *Lock when idle* (default: Never; not while a client holds an idle inhibitor such as a video, nor while a window is fullscreen).
- While locked only the wallpaper, a clock and the password box exist: no window, panel or menu is drawn or reacts, **no client receives any key, click or scroll** (they lose keyboard and pointer focus at once), shortcuts are dead, and a fullscreen "direct" app cannot bypass it. Unsaved work in apps is untouched.
- The password is checked by **PAM** (service `login`, or `GLASS_PAM_SERVICE`) on a worker thread, as your own user. It is never stored or logged and the buffer is overwritten after use. A wrong password pauses input for 1.2 s (PAM adds its own delay); after 3 failures the count is shown.
- Switching to a text console (Ctrl+Alt+F-keys) is not blocked: that is the same as on other desktops; the console has its own login.
- Not done: reacting to `loginctl lock-session` from other programs, a lock-screen notification list, blank-screen-after-lock (DPMS), fingerprint/smart card (PAM conversation with more than a password).

## Users & Accounts, Login & Security (Settings)
Read-only facts (from `/etc/passwd`, `/etc/group`, `/etc/sddm.conf*`, greetd config): your name, type (administrator = wheel/sudo/admin), home, shell, groups, other accounts, the login manager in use, whether Glass is registered, automatic login, whether the Glass login screen is active. Everything that changes an account (`passwd`, `chsh`, `chfn`, adding a user with `tools/glass-useradd`) opens a **terminal** and runs the normal tool there: the password is typed into the terminal, Glass never handles it, and sudo asks for administrator rights the usual way. Removing accounts is deliberately left to the terminal (`sudo userdel -r NAME`).

## The Glass login screen (greetd)
`glass-greeter` is a greetd greeter: avatars/initials, password box, session chooser (Glass preferred), Restart / Shut down. greetd does the authentication and starts the session; the greeter only talks greetd's protocol (`crates/glass-auth/src/greetd.rs`) and never sees anything but what you type.
It runs inside a **kiosk session** (`glass-session --drm --kiosk --spawn glass-greeter`): no taskbar, menus or shortcuts, every key and click goes to the greeter, and the session ends when the greeter exits so greetd can start yours.
- Try it anywhere: `glass-greeter --demo` (fake users, no sign-in). Picture: `glass-greeter --screenshot out.png`.
- Install: `sudo tools/install-greeter.sh --install` (needs the `greetd` package) installs the programs to `/usr/local/bin` and writes `/etc/greetd/config.toml` (your old one is backed up). It does **not** switch your login manager; it prints the one command that would (`systemctl disable sddm && systemctl enable greetd`). `--uninstall` restores the backup. `--check` shows the state. Use a VM or a spare machine first.
- This is **not** a theme for SDDM; replacing SDDM's screen needs SDDM's own theme format.
- Untested on real hardware: the real greetd + libseat + KMS path (it is tested with a fake greetd, in a headless kiosk session, and by rendering).

## What is verified (and what is not)
Tests: PAM start/conversation/deny path against a policy that cannot lock accounts; greetd protocol round trips and a full login/retry against a fake greetd; the lock screen against a real Wayland client (no input leaks, focus taken and returned); kiosk mode against a real client; Settings pages in the scenario; installer scripts in a scratch root. **Not verified:** a successful PAM unlock with your real password (nothing in the tests may use real credentials, and a wrong guess could trigger pam_faillock), so before relying on the lock screen, set *Lock when idle* to Never and try Super+L once while you have another console (Ctrl+Alt+F3) open.

## The Glass theme for SDDM (and the installer)
`packaging/sddm/glass` is a Qt Quick theme for **SDDM** (the login manager of this machine, KDE and many others) that looks like the Glass lock screen: your wallpaper blurred and dimmed, the big clock, avatars with initials, a frosted password pill, the session chooser and Sleep / Restart / Shut Down. It is a real SDDM theme (API 2.0) rendered by the real `sddm-greeter-qt6`; change the picture and dimming in its `theme.conf`.
- Preview without installing anything: `sddm-greeter-qt6 --test-mode --theme packaging/sddm/glass`.
- Put it on an existing SDDM: `sudo tools/install-sddm-theme.sh --install` (adds it to the theme list) or `--install --set-default` (makes SDDM use it via its own drop-in file `/etc/sddm.conf.d/10-glass.conf`; `--uninstall` undoes everything and never touches your other SDDM config).
- **The Glass OS installer now sets up SDDM by default**: it installs `sddm`, `qt6-declarative`, `qt6-svg`, `xorg-server`, copies the theme, writes `/etc/sddm.conf.d/10-glass.conf` (theme, and automatic login straight into the Glass session if you ticked it) and enables `sddm.service`. A checkbox on the account page ("Graphical login screen") turns it off, which gives the old text-console login. The live ISO build stages the theme for the installer. **Not re-run:** a full ISO build and a VM install + reboot with SDDM (the install plan and config are unit-tested; the theme was rendered with the real greeter).
- Not done: SDDM's Wayland greeter mode (it needs a compositor command; the X11 greeter is used, hence `xorg-server`).
