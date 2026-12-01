# GPU rendering

## How it works
CPU code draws the interface (text, widgets) into transparent **layers** (`glass-ui` Canvas in recording mode). The GPU
(`glass-gpu`, wgpu: Vulkan on Linux) composites them: for every glass surface it snapshots what is underneath, builds a
half-res and quarter-res blur chain, then runs the **liquid-glass shader** (frost, refraction with per-channel dispersion,
a smooth bezel, per-pixel adaptive legibility tint that keeps text at WCAG AA, top-lit edge + specular with a configurable
light direction, analytic soft shadows, dither against banding). Wallpaper and layers are uploaded as textures; windows
fade with a layer opacity instead of CPU snapshots. Idle frames are skipped entirely.

## Choosing the renderer
`glass-session` (and `glass-shell`, which starts it) prints which renderer it picked:
- `renderer: GPU <name>` - a real GPU (discrete preferred, then integrated) opened and can present to the window.
- `renderer: CPU fallback (...)` - no usable hardware GPU; the reason is printed. Software Vulkan (llvmpipe) is skipped
  on purpose: it is slower than the CPU renderer. `--gpu` (or `GLASS_GPU=force`) forces any GPU incl. software, for tests; `--cpu` forces the CPU renderer.
Presentation is uncapped (`AutoNoVsync`); the desktop only renders when something changed, so an idle desktop costs nothing.

## The pointer (display session)
The pointer has a thread of its own (`glass-compositor/src/pointer.rs`). It reads the input devices and moves the
display's cursor, so the pointer does not wait while the desktop is drawn. The main thread stays in charge of the
position and of what apps are told, and opens the devices (the seat session cannot leave it). The log says
`kms: pointer on its own thread`. If the display refuses that cursor, the desktop draws the pointer itself and logs why;
`GLASS_CURSOR=compat` asks for that older behaviour.

The desktop's own drawing (text, widgets, window contents of Nacre's pages) is processor work on one core; the graphics
chip composes the layers and draws the glass. A task manager therefore shows one busy core as a small percentage of the
whole processor, even while frames are late. The session log's `ms each to compose` is the number to watch (16.7 ms is
the budget at 60 Hz).

## Scaling and full-screen apps (installer, flash writer, first start)
Both renderers offer viewports and fractional scale, so apps draw at the screen's own pixels at 125%, 150% and so on.
Nacre's own apps are copied as pixels while windowed (their alpha shows the glass); a fullscreen one is drawn by the
GPU from its buffer and can go straight to the display. In a display session without a usable GPU the live installer
keeps the whole screen (`GLASS_RENDERER=cpu`, set by the session, and noted in `/tmp/glass-installer.log`): composing
glass behind a window on the processor takes hundreds of milliseconds a frame. The session's choice is in
`~/.local/state/glass-desktop/session.log` (`renderer: ...`).

## If you see "CPU fallback" on a machine with an NVIDIA GPU
`nvidia-smi` failing with "Driver/library version mismatch" means the running kernel module is older than the installed
driver libraries (typical after a system update without a reboot). Reboot. Then `./target/release/glass-session` should say
`renderer: GPU NVIDIA ...`. If it still falls back, run `vulkaninfo --summary` and send the printed adapter list.

## Measuring
`cargo run --release -p glass-gpu --example gallery -- out.png` renders 15 glass tiles (every option at three values) and prints
the render time; add `--software` to run on llvmpipe. `cargo test --release -p glass-gpu -- --nocapture` prints per-frame GPU times of the
full desktop scene. The numbers measured so far are from llvmpipe (a CPU pretending to be a GPU) and say nothing about real GPU speed.

## Verified so far (software GPU only)
GPU frame vs CPU frame of the same desktop: mean difference 2.8/255; GPU text contrast over white 5.33:1 (target >= 4.5);
the nested window presents through a real wgpu/Wayland surface. NOT verified: any hardware GPU (none was usable).
