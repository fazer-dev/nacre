# Power

*Settings → Power & Battery* (used when Glass runs the screen itself, not as a window):

- **Turn off the screen** and **sleep** after an idle time, separately for mains power and battery (0 = never).
  Defaults: screen off after 10 min (5 on battery), sleep never (15 on battery).
- **Dim before turning off** (20 s notice) and **Lock when the screen turns off**.
- **Closing the lid:** Sleep (the system's own behaviour), Screen off, or Nothing; ignored with a second screen
  attached. For the last two Glass asks logind not to act on the lid.
- Videos and fullscreen games keep the screen on. A key, click or movement wakes it; that key or click does nothing
  else. The screen is powered down with DPMS.

Tested with stand-in services only; real DPMS, sleep and lid hardware are untested.
