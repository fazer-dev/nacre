# Sourced by build-iso.sh and its test. add_safe_graphics FILE...: after the first boot entry of a GRUB or syslinux
# menu, add a copy that starts with "nomodeset" (basic graphics), for computers whose screen stays black.
add_safe_graphics() {
  local f tmp
  for f in "$@"; do
    [ -f "$f" ] || continue
    grep -q 'safe graphics' "$f" && continue
    tmp="$(mktemp)"
    case "$f" in
      *grub*/*.cfg|*grub.cfg|*loopback.cfg)
        # a menuentry runs from its first line to the closing brace; only the first one that starts Linux is copied
        awk '
          /^menuentry / && !done { block = $0 "\n"; inside = 1; print; next }
          inside {
            block = block $0 "\n"; print
            if ($0 ~ /^}/) {
              inside = 0
              if (block ~ /vmlinuz-linux/) {
                n = split(block, line, "\n"); print ""
                for (i = 1; i < n; i++) {
                  l = line[i]
                  if (i == 1) {
                    sub(/\047 --class/, " (safe graphics)\047 --class", l); sub(/" --class/, " (safe graphics)\" --class", l)
                    sub(/--id \047[^\047]*\047/, "--id \047glass-safe\047", l)
                    gsub(/--hotkey[ =][^ ]+ /, "", l)
                  }
                  if (l ~ /^[ \t]*linux[ \t]/) l = l " nomodeset"
                  print l
                }
                done = 1
              }
            }
            next
          }
          { print }
        ' "$f" > "$tmp" ;;
      *)
        awk '
          function flush(  n, line, i, l) {
            if (block ~ /vmlinuz-linux/ && !done) {
              n = split(block, line, "\n")
              for (i = 1; i < n; i++) {
                l = line[i]
                if (l ~ /^LABEL /) l = "LABEL glass-safe"
                if (l ~ /^MENU LABEL /) l = l " (safe graphics)"
                if (l ~ /^APPEND /) l = l " nomodeset"
                print l
              }
              done = 1
            }
            block = ""
          }
          /^LABEL / { flush(); inside = 1 }
          { print }
          inside { block = block $0 "\n" }
          END { if (block != "") { print ""; flush() } }
        ' "$f" > "$tmp" ;;
    esac
    cat "$tmp" > "$f"; rm -f "$tmp"
  done
}
