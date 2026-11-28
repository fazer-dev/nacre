# Interface sounds

An original pack of 33 short sounds (bubbly sweeps, glass chimes, soft air), synthesised by `tools/make_sounds.py`
into `crates/glass-ui/assets/sounds/` and built into the programs.

**Settings → Sound → Interface sounds:** on/off (on by default), volume, hover sounds (off), typing sounds (off), and
a sample button. Do not disturb silences notification sounds. Output goes through `pw-play`, else `paplay`, else
`aplay`.

| Heard | When |
|---|---|
| window open / close / minimize / restore / maximize / snap / drop | windows |
| start menu, menus and pop-ups opening and closing | the desktop |
| tap, switch on / off, slider ticks, settings page | Glass's own controls |
| desktop switch, lock, unlock, startup | the session |
| notification, error, success, screenshot | messages |
| copy, trash, file operations, emoji | Files and the emoji picker |
| volume step, power plugged / unplugged | hardware |
| hover, key | only when switched on |

**Your own sounds:** put `<name>.wav` into `~/.config/glass-desktop/sounds/` (names as the files in the assets
folder, for example `notify.wav`).

**Limits:** other applications' buttons are silent (Glass cannot see them; opening and closing their windows is
heard). Each sound starts a small player process, so there is a few tens of milliseconds of delay. The pack was checked
for level and clicks by measurement and playback was tested with a stand-in player: **how it sounds is for your ears
to judge**. `GLASS_SOUNDS=off` silences a program.
