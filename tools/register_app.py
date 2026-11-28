#!/usr/bin/env python3
"""Add a new Glass application to the places that list them all: tools/register_app.py glass-name"""
import re
import sys
import os

name = sys.argv[1]
os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))


def edit(path, old, new):
    text = open(path).read()
    assert old in text, (path, old)
    open(path, "w").write(text.replace(old, new, 1))


edit("Cargo.toml", '"crates/glass-calendar"', f'"crates/glass-calendar", "crates/{name}"')
p = "tools/install.sh"
edit(p, 'BINS="glass-shell ', f'BINS="{name} glass-shell ')
edit(p, 'declare -a FILES=("bin/glass-shell" ', f'declare -a FILES=("bin/{name}" "share/applications/{name}.desktop" "bin/glass-shell" ')
edit(p, 'install -m 0755 "$SRC/glass-calendar" "$PREFIX/bin/glass-calendar"\n', f'install -m 0755 "$SRC/glass-calendar" "$PREFIX/bin/glass-calendar"\ninstall -m 0755 "$SRC/{name}" "$PREFIX/bin/{name}"\n')
edit(p, "for a in glass-files ", f"for a in {name} glass-files ")
p = "tools/iso/build-iso.sh"
edit(p, "for b in glass-session ", f"for b in {name} glass-session ")
edit(p, '  ["/usr/local/bin/glass-calendar"]="0:0:755"', f'  ["/usr/local/bin/glass-calendar"]="0:0:755"\n  ["/usr/local/bin/{name}"]="0:0:755"')
edit(p, 'install -Dm755 "$SRC/glass-calendar"  "$AIR/usr/local/bin/glass-calendar"', f'install -Dm755 "$SRC/glass-calendar"  "$AIR/usr/local/bin/glass-calendar"\ninstall -Dm755 "$SRC/{name}" "$AIR/usr/local/bin/{name}"')
edit(p, "for a in glass-files ", f"for a in {name} glass-files ")
edit(p, "usr/local/bin/glass-calendar\n", f"usr/local/bin/glass-calendar\nusr/local/bin/{name}\n")
edit(p, "usr/share/applications/glass-calendar.desktop\n", f"usr/share/applications/glass-calendar.desktop\nusr/share/applications/{name}.desktop\n")
p = "tools/test_install.sh"
m = re.search(r"N=\$\(\((\d+) \+", open(p).read())
edit(p, m.group(0), f"N=$(({int(m.group(1)) + 2} +")
edit(p, '"$P/bin/glass-calendar" --help >"$T/chelp"', f'check "{name} is installed with its entry" test -x "$P/bin/{name}" -a -f "$P/share/applications/{name}.desktop"\n"$P/bin/glass-calendar" --help >"$T/chelp"')
edit(p, 'check "our binaries and entries are gone" test ! -e "$P/bin/glass-shell"', f'check "our binaries and entries are gone" test ! -e "$P/bin/{name}" -a ! -e "$P/share/applications/{name}.desktop" -a ! -e "$P/bin/glass-shell"')
p = "crates/glass-compositor/src/surfaces.rs"
text = open(p).read()
m = re.search(r"pub const ALPHA_IN_X_APPS: \[&str; (\d+)\] = \[", text)
text = text.replace(m.group(0), f'pub const ALPHA_IN_X_APPS: [&str; {int(m.group(1)) + 1}] = ["{name}", ', 1)
open(p, "w").write(text)
