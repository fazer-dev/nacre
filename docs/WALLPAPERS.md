# Wallpapers

## What ships
Beside the generated ones (see WALLPAPERS_GENERATED.md), 52 pictures in `assets/wallpapers/<group>/` (installed to `share/glass-desktop/wallpapers`): **Colors** (16: every colour family + 3 grays), **Minimal** (gradients and glowing orbs), **Mesh glass** (mesh gradients and frosted glass shapes), **Scenes** (dunes, mountains, clouds, forest), **Abstract** (silk ribbons, marble, contours, nebula, crystals). The designs were generated with **ChatGPT** (through the signed-in Codex CLI, one generic prompt, no personal data) and made **4K (3840×2160)** with **Real-ESRGAN x4** (AI upscaling on the GPU, Lanczos down from 4× so edges stay crisp, with a whisper of dither against banding). To add more: drop JPEG/PNG/WebP files in a group folder under `assets/wallpapers/` (or in `~/.local/share/glass-desktop/wallpapers/<group>/`); they appear in Settings → Appearance → Wallpaper → Picture.

## Nacre (the default)
The **Nacre** group (first in the picker) is a nautilus of light supplied by the owner (1672×941), the default for new
installations and the login screen, in 15 versions: Nacre, Aurora, Ember, Gold, Rose, Ultraviolet, Emerald, Lagoon,
Crimson, Sunset, Glacier, Candy, Solar, Pearl, Graphite. Made **5120×2880** on this computer by
`tools/art/nacre_upscale.py` (Real-ESRGAN averaged over eight flips and turns, mixed with a sharpened Lanczos and
corrected against the original, which avoids the wavy streaks a single pass produced), then recoloured by
`tools/art/nacre_colors.py` (each colour family turned to a new hue; black, highlights and brightness kept).
Detail beyond the original's resolution is reconstructed, not recovered.

An installation from before this release is switched to it once; any wallpaper chosen afterwards stays.

## Fit and cropping
- **Automatic**: any screen shape works. A picture that does not match the screen is trimmed to the **most detailed part** (not just the middle), so a landscape picture on a portrait or ultrawide monitor keeps its subject. Pictures that already fit are shown whole.
- **Crop…** opens the cropper: drag the window, wheel or slider to zoom (up to 8×), preview other shapes (16:9, 16:10, 21:9, 4:3, 9:16), Save / Reset / Automatic. The crop is stored per picture as a centre and a zoom, independent of the screen's shape, so it follows you to any display.

## Your own pictures and videos
**Add…** shows the pictures and videos in Pictures, Downloads, Desktop and Videos (or type any path); the file is copied to `~/.local/share/glass-desktop/wallpapers/mine/` (big videos are linked) and opens in the cropper. **Remove** deletes only your copy.

## Animated wallpapers
MP4, WebM, MKV, MOV, GIF and APNG files work (decoded by `ffmpeg` in its own process, so a bad file cannot stall the desktop), looping, cropped exactly like pictures, at 10–60 fps (default 24). The decoder **stops** (no CPU) behind a maximized window, under a full-screen app, on the lock screen (a still, blurred first frame is shown) and, by default, on battery. Needs `ffmpeg`/`ffprobe`. Prefer 1080p loops: 4K video decoding is CPU-heavy.

## Not done
GIF/video *thumbnails with a playing preview*, per-monitor wallpapers, scheduled/slideshow wallpapers, a dynamic (time-of-day) wallpaper type.

## Lock and login pictures
Settings → Lock Screen → **Pictures**: the lock screen can have its own picture, and the login screen (SDDM theme and
Nacre's own greeter) can be changed for everyone with the administrator password, or restored.
