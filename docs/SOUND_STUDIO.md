# Sound Studio

Opened from **Settings → Sound → Sound packs** (it is not listed in the launcher or in search).

* Every interface sound has a switch: switched-off sounds are never played.
* **New pack** copies the pack being looked at. In your own packs each sound can be replaced by a design (wave, pitch
  glide, length, fade, shimmer, loudness), by a sound file (WAV as it is; other formats converted with `ffmpeg`, first
  five seconds; or drop the file on the window), or set back to the built-in one. Sounds a pack does not replace stay as
  they are.
* **Use this pack** makes it the one every Nacre program plays (within a couple of seconds).
* **Export** writes one `.nacresounds` file; **Import** (or dropping the file on the window) brings it in. A damaged
  file, or one naming anything but Nacre's sounds, brings nothing in. An existing file or pack is never overwritten.

Choices are in `~/.config/glass-desktop/sounds.json`, packs in `~/.config/glass-desktop/sound-packs/`.
