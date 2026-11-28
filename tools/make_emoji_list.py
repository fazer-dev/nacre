#!/usr/bin/env python3
"""Make crates/glass-ui/assets/emoji.txt from Unicode's emoji-test.txt: tools/make_emoji_list.py PATH/emoji-test.txt
Lines are "#Group" headings and "emoji<TAB>name"; skin-tone variants are left out."""
import os
import sys

out, group, count = [], "", 0
for line in open(sys.argv[1], encoding="utf-8"):
    if line.startswith("# group:"):
        group = line.split(":", 1)[1].strip()
        if group != "Component":
            out.append("#" + group)
        continue
    if group == "Component" or "; fully-qualified" not in line:
        continue
    rest = line.split("#", 1)[1].strip()
    emoji, _version, name = rest.split(" ", 2)
    if "skin tone" in name:
        continue
    out.append(f"{emoji}\t{name}")
    count += 1
path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates", "glass-ui", "assets", "emoji.txt")
open(path, "w", encoding="utf-8").write("\n".join(out) + "\n")
print(count, "emoji written to", os.path.normpath(path))
