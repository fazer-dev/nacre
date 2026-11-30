#!/usr/bin/env bash
# nacre-source against a local repository standing in for GitHub and two copies standing in for two computers. Building
# and installing are stand-ins; nothing of this computer's source, settings or programs is touched.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
FAILS=0
check() { local name="$1"; shift; if "$@" >"$T/last" 2>&1; then echo "[PASS] $name"; else echo "[FAIL] $name"; sed 's/^/    /' "$T/last"; FAILS=$((FAILS + 1)); fi; }

export HOME="$T/home" GIT_CONFIG_GLOBAL="$T/gitconfig" GIT_CONFIG_NOSYSTEM=1
mkdir -p "$HOME"
git config --global user.name tester
git config --global user.email tester@example.org
git config --global init.defaultBranch master
export NACRE_BUILD="test ! -e BROKEN"
# the stand-in installer records the commit, as the real one does
cat > "$T/install-stub" <<'STUB'
#!/bin/sh
mkdir -p "$NACRE_PREFIX/share/glass-desktop" && git rev-parse HEAD > "$NACRE_PREFIX/share/glass-desktop/version"
STUB
chmod +x "$T/install-stub"
export NACRE_INSTALL="$T/install-stub"

mkdir -p "$T/a/crates/glass-shell" "$T/a/tools/githooks"
cp "$ROOT/tools/nacre-source" "$T/a/tools/"
cp "$ROOT/tools/githooks/"* "$T/a/tools/githooks/"
echo '[workspace]' > "$T/a/Cargo.toml"
echo '' > "$T/a/tools/install.sh"
echo one > "$T/a/crates/glass-shell/code.rs"
git -C "$T/a" init -q && git -C "$T/a" add -A && git -C "$T/a" commit -qm start
git init -q --bare "$T/hub.git"

A() { NACRE_SOURCE="$T/a" NACRE_PREFIX="$T/prefix-a" bash "$T/a/tools/nacre-source" "$@"; }
B() { NACRE_SOURCE="$T/b" NACRE_PREFIX="$T/prefix-b" bash "$T/b/tools/nacre-source" "$@"; }
hub() { git -C "$T/hub.git" "$@"; }
sent() { for _ in $(seq 1 100); do [ "$(hub rev-parse master 2>/dev/null)" = "$(git -C "$1" rev-parse HEAD)" ] && return 0; sleep 0.05; done; return 1; }
refused() { local want="$1"; shift; "$@"; local got=$?; [ "$got" = "$want" ] || { echo "exit $got, wanted $want"; return 1; }; }

check "an address with a password in it is refused" refused 1 A connect "https://someone:token@example.org/x.git"
check "an address that looks like an option is refused" refused 1 A connect "--upload-pack=x"
check "connect sends the whole history" A connect "$T/hub.git"
check "the repository has it" sent "$T/a"
echo two > "$T/a/crates/glass-shell/code.rs"
git -C "$T/a" commit -qam "second"
check "a commit is sent by itself" sent "$T/a"

# a key never gets into history
FAKE="ghp_$(printf 'a%.0s' $(seq 1 36))"
echo "token = $FAKE" > "$T/a/crates/glass-shell/key.rs"
git -C "$T/a" add crates/glass-shell/key.rs
check "committing a key is stopped" bash -c "! git -C '$T/a' commit -qm leak"
check "sending a key is stopped" refused 5 A send
check "it was not committed" bash -c "[ \$(git -C '$T/a' log --oneline | wc -l) = 2 ] && ! git -C '$T/hub.git' log -p | grep -q '$FAKE'"
rm "$T/a/crates/glass-shell/key.rs"

# the second computer
git clone -q "$T/hub.git" "$T/b"
check "the second computer builds and installs what is there" B update
check "it records what it installed" grep -qx "$(git -C "$T/b" rev-parse HEAD)" "$T/prefix-b/share/glass-desktop/version"
check "a second update finds nothing to do" bash -c "NACRE_SOURCE='$T/b' NACRE_PREFIX='$T/prefix-b' bash '$T/b/tools/nacre-source' update | grep -q 'up to date'"
check "connecting the second computer works" B connect "$T/hub.git"

# a change made on the second computer's hardware reaches the first
echo from-b > "$T/b/crates/glass-shell/new.rs"
echo scratch > "$T/b/notes.txt"
check "send commits, builds and sends changes" B send "A fix from the other computer"
check "the repository has them" sent "$T/b"
check "files outside the project stay out" bash -c "! git -C '$T/hub.git' ls-tree -r master --name-only | grep -q notes.txt"
check "the first computer gets and installs them" A update
check "they are there" grep -qx from-b "$T/a/crates/glass-shell/new.rs"

# work that does not build stays where it is
touch "$T/b/crates/glass-shell/half.rs" "$T/b/BROKEN"
before="$(hub rev-parse master)"
check "changes that do not build are not sent" refused 2 B send
check "nothing reached the repository" test "$(hub rev-parse master)" = "$before"
check "and nothing was committed" test "$(git -C "$T/b" rev-parse HEAD)" = "$before"
rm "$T/b/BROKEN" "$T/b/crates/glass-shell/half.rs"

# a build that fails during an update installs nothing
echo three > "$T/a/crates/glass-shell/code.rs"
git -C "$T/a" commit -qam third && sent "$T/a"
installed="$(cat "$T/prefix-b/share/glass-desktop/version")"
touch "$T/b/BROKEN"
check "a failing build stops the update" refused 2 B update
check "the installed copy is as it was" grep -qx "$installed" "$T/prefix-b/share/glass-desktop/version"
rm "$T/b/BROKEN"
check "the next update installs it" B update

echo mine > "$T/b/crates/glass-shell/code.rs"
check "uncommitted changes stop an update" refused 6 B update
git -C "$T/b" checkout -q -- crates

# both computers commit: different files are combined, the same lines are not forced
git -C "$T/b" config nacre.autosync false
echo b-side > "$T/b/crates/glass-shell/b.rs"; git -C "$T/b" add -A; git -C "$T/b" commit -qm "b side"
echo a-side > "$T/a/crates/glass-shell/a.rs"; git -C "$T/a" add -A; git -C "$T/a" commit -qm "a side"; sent "$T/a"
check "sending behind the others is refused, with what to do" refused 3 B push
check "update puts this computer's commits on top and sends them" B update
check "both sides are in the repository" bash -c "git -C '$T/hub.git' ls-tree -r master --name-only | grep -c -e 'a.rs' -e 'b.rs' | grep -qx 2"
A update >/dev/null 2>&1
echo from-a > "$T/a/crates/glass-shell/code.rs"; git -C "$T/a" commit -qam "a changes it"; sent "$T/a"
echo from-b-too > "$T/b/crates/glass-shell/code.rs"; git -C "$T/b" commit -qam "b changes it"
head_b="$(git -C "$T/b" rev-parse HEAD)"
check "clashing changes stop, and say so" refused 4 B update
check "nothing was changed by the clash" bash -c "[ \$(git -C '$T/b' rev-parse HEAD) = $head_b ] && [ ! -d '$T/b/.git/rebase-merge' ]"
check "status tells how it stands" bash -c "NACRE_SOURCE='$T/b' NACRE_PREFIX='$T/prefix-b' bash '$T/b/tools/nacre-source' status | grep -q 'to send:    1'"

git init -q "$T/other" && (cd "$T/other" && echo x > x && git add x && git commit -qm other) && git clone -q --bare "$T/other" "$T/other.git"
check "a repository holding something else is not overwritten" refused 1 A connect "$T/other.git"

echo
if [ "$FAILS" = 0 ]; then echo "all checks passed"; else echo "$FAILS check(s) failed"; exit 1; fi
