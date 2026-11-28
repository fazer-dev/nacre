# Sound Studio

Opened from **Settings → Sound → Sound packs** (it is not listed in the launcher or in search).

* Every interface sound has a switch: switched-off sounds are never played. **Play every sound** goes through them.
* **New pack** copies the pack being looked at; your packs can be **renamed** and deleted.
* **Design a new one**: six kinds of wave, five starting points and **Surprise me**; pitch glide, length, swell, fade,
  shimmer, wobble, breath, echo and loudness, with a picture of the result. A pack remembers each design, so choosing
  the sound again brings its sliders back.
* **Reshape this one**: cut the start or end of the sound as it is, change its volume or speed, fade it out or play it
  backwards.
* **From a file…** uses a sound file (WAV as it is; other formats converted with `ffmpeg`, first five seconds), or drop
  the file on the window. **Hear built in** compares, **Undo** (Ctrl+Z) takes back changes made since the window was
  opened, **Back to built in** removes your version.
* **Use this pack** makes it the one every Nacre program plays (within a couple of seconds).
* **Export** writes one `.nacresounds` file; **Import** (or dropping the file on the window) brings it in. A damaged
  file, or one naming anything but Nacre's sounds, brings nothing in. An existing file or pack is never overwritten.
* Files are chosen in the Files picker; if it cannot be opened, the location can be typed.

Choices are in `~/.config/glass-desktop/sounds.json`, packs in `~/.config/glass-desktop/sound-packs/` (one WAV per
replaced sound, and `designs.json`). The ISO Creator's "my desktop settings" option takes them into the image.
