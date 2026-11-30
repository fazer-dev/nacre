# Welcome

**Welcome** (`glass-welcome`) opens the first time someone uses an installed computer, and from the launcher later.

1. **Get online:** choose a Wi-Fi network (a cable also counts).
2. **Graphics and tools:** enables multilib, installs the driver for the detected card (change it with the buttons) with
   its 32-bit libraries, and optionally developer tools (base-devel, git, Rust, clang) and Steam with GameMode. It runs
   `pkexec nacre-welcome-system …` in a terminal inside the window; that script knows only these steps. Restart after a
   new graphics driver.
3. **Folders:** Documents, Downloads, Pictures, Music, Videos, Projects, Games, Screenshots.
4. **Optional:** fetch and build Nacre from your Git repository (`nacre-source setup`), and install Claude Code with
   Anthropic's installer.

Test: `cargo test -p glass-welcome` (stand-ins for nmcli and pacman). Not run on a real new installation.
