# Integrated graphics

Glass is the costly part of drawing on a weak graphics chip: for every glass pane the graphics copy what is under it,
blur it at half and quarter size, and draw the pane. What was done for chips that share memory with the processor:

- **A cheaper blur.** The frost blur read 33 points with an `exp` at each; it now reads 17 (neighbouring pairs through
  the linear filter) with weights taken from one another. The picture is the same to within 0.01 % (`GLASS_BLUR=reference`
  gives the old shader, for comparing).
- **A cheaper legibility check** in the glass shader (a polynomial instead of `pow`, and the writing's luminance worked
  out once): the picture differs by about 0.3 %.
- **Glass quality** (Settings → Appearance → Surfaces, shown on Displays → Graphics): *Automatic* (default), *Full*,
  *Reduced* (no extra blur for the lens) and *Flat* (tinted panes, nothing copied or blurred).
  - Automatic watches what a picture costs the graphics (composing plus the wait for them). When that stays over 60 % of
    a frame it steps lighter; after twenty calm seconds it tries a fuller one, and gives up for five minutes if that is
    too slow again. A software renderer (llvmpipe) starts on *Reduced*.
  - On a software renderer at 1080p with Settings open: full 7.6 ms, reduced 6.3 ms, flat 0.2 ms of composing.
- Measure on your own chip with Settings → About → Speed (*Show frame times*): *Composing* + *Showing* is the graphics' share.
- By hand, on a software renderer standing in for a weak chip:
  `GLASS_GPU=force LIBGL_ALWAYS_SOFTWARE=1 __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json GBM_BACKEND=dri GLASS_BENCH_SIZE=1920x1080 GLASS_BENCH_GLASS=1 cargo test --release -p glass-compositor --test e2e -- --ignored --nocapture bench_desktop`
  (`GLASS_BENCH_GLASS`: 0 automatic, 1 full, 2 reduced, 3 flat).

Not measured here: any real integrated chip (the numbers above are for a software renderer on a fast processor).
