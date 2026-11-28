# Live session: start the Nacre desktop on the first console, with the installer open.
if [ -z "$WAYLAND_DISPLAY" ] && [ "$(tty)" = /dev/tty1 ]; then
  export GLASS_SESSION_ARGS="--drm --spawn glass-installer"
  # a keyboard layout chosen in the installer applies to this session at once
  export GLASS_FOLLOW_SETTINGS=1
  # a medium that only writes Nacre to disk has no desktop to wander into
  grep -qw nacre.mode=flash /proc/cmdline && export GLASS_SESSION_ARGS="--drm --kiosk --spawn glass-installer"
  echo "Starting the Nacre desktop... (log: ~/.local/state/glass-desktop/session.log)"
  glass-start
  echo "--- last lines of the session log ---"; tail -n 12 ~/.local/state/glass-desktop/session.log 2>/dev/null
  echo "The Nacre desktop ended. Type 'glass-start' to start it again, or 'sudo glass-installer --help' for the installer."
fi
