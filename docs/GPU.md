# GPU rendering

## How it works
CPU code draws the interface (text, widgets) into transparent **layers** (`glass-ui` Canvas in recording mode). The GPU
(`glass-gpu`, wgpu: Vulkan on Linux) composites them: for every glass surface it snapshots what is underneath, builds a
half-res and quarter-res blur chain, then runs the **liquid-glass shader** (frost, refraction with per-channel dispersion,
a smooth bezel, per-pixel adaptive legibility tint that keeps text at WCAG AA, top-lit edge + specular with a configurable
light direction, analytic soft shadows, dither against banding). Wallpaper and layers are uploaded as textures; windows
fade with a layer opacity instead of CPU snapshots. Idle frames are skipped entirely.

## Glass that is not blurred twice
Each glass pane's blur depends only on what lies under its region. While composing, the scene notes every step it
draws (wallpaper version, each layer's pixels and place, shadows, client surfaces by commit, earlier panes) with the
screen rectangle it touched. A pane whose region saw exactly the same steps as in the frame before takes its blurred
backdrop from then (two small copies instead of a copy, two downsamples and four blur passes). The blur is kept only once
the same key has come twice in a row, so a pane over a playing video pays nothing extra. `GLASS_BLUR_CACHE=off` blurs
every pane every frame (for comparison). Test: `gpu_glass_blur_is_reused_only_while_nothing_under_it_changes` (the
reused picture is byte-for-byte the recomputed one). On Mesa's software renderer at 1080p with glass on Full, composing
went from 17.2 to 11.2 ms typical; a real graphics chip has not been measured.

## Composing only what changed
Before drawing, the scene makes a plan of the frame (the same steps as above, with where each lands) and compares it
with the last frame's plan, step by step. Only the bounding box of the steps that differ is drawn again, grown until
every glass pane drawn again has its whole backdrop region inside it; everything else on the scene texture is the frame
before's. The display session hands only that box to the screens (an unchanged frame is not even queued). The whole
scene is drawn when the background picture is saved, after a resize, and with `GLASS_DAMAGE=off`;
`GLASS_DAMAGE_DEBUG=1` prints the steps that differ. Test: `gpu_composes_only_what_changed_and_the_picture_is_the_same`
(open, move, an app's window, a resize: every picture equals composing everything; moving Settings 3 px on a 1920×1080
screen composes 1007×754). Limit: one box, so two changes far apart compose everything between them.

## The desktop's own drawing on the graphics chip
In the display session the shell's layers are no longer painted on the processor and uploaded: the canvas records each
layer's painting calls (`Cmd`) and hands the list to the compositor, which paints it straight into the layer's texture
(`gl/paint.rs`). Rounded boxes, outlines, circles, gradients and lines are distance-field shaders; text comes from a
2048² glyph atlas filled from the canvas's own glyph bitmaps (the same shapes, the same pixel positions); pictures are
textures kept while they are used. Polygons, polylines and scaled pictures are painted on the processor into a small
patch and drawn as a picture. A layer whose calls are unchanged keeps its texture (the same key the
canvas uses to reuse painted layers). Layers with a backdrop blur (rare) are still painted on the processor. `GLASS_RASTER=cpu` paints everything on
the processor as before; the nested window always does. Test: `gpu_paints_the_desktop_like_the_processor` (bare desktop,
all 38 Settings pages, launcher, quick settings: at most 25 pixels of a frame differ by more than 48 levels, from
anti-aliased edges worked out differently).

## Testing GPU code without a graphics device
`GLASS_GPU=software` lets the GPU tests fall back to Mesa's software renderer on the surfaceless EGL platform when no
render node works (no /dev/dri needed; `GpuState::software`). It composes like a real GPU but cannot show or import
dmabufs.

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
