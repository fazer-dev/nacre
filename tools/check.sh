#!/usr/bin/env bash
# Test only what changed, and print only what matters.
#   tools/check.sh [BASE]     tests for the crates changed since BASE (default: the last commit) and the working tree
#   tools/check.sh --full     everything (about 40 minutes)
# For the desktop crate only the tests of the changed modules run; its long scenarios run with --full.
set -uo pipefail
cd "$(dirname "$0")/.."
export GLASS_SOUNDS=off GLASS_SERVICES=fake
log="$(mktemp)"; trap 'rm -f "$log"' EXIT
fails=0
run() {
  if "$@" >"$log" 2>&1; then
    awk '/test result:/{for(i=1;i<=NF;i++)if($i=="passed;")p+=$(i-1)} END{printf "  ok, %d passed\n",p}' "$log"
  else
    fails=1
    grep -E '^error|panicked|FAILED|^\[FAIL|\[FAIL\]' -A4 "$log" | cut -c1-200 | head -40
  fi
}
if [ "${1:-}" = --full ]; then
  echo "everything"; run cargo test --release --workspace --no-fail-fast -- --test-threads=1
  exit "$fails"
fi
base="${1:-HEAD~1}"
changed="$( { git diff --name-only "$base"; git ls-files --others --exclude-standard; } | sort -u )"
crates="$(echo "$changed" | sed -n 's|^crates/\([^/]*\)/.*|\1|p' | sort -u)"
# a change in the shared library can break anything that draws: build it all, test the library itself
echo "$crates" | grep -qx glass-ui && { echo "build"; run cargo build --release; }
for c in $crates; do
  [ -f "crates/$c/Cargo.toml" ] || continue
  if [ "$c" = glass-shell ]; then
    filters="$(echo "$changed" | sed -n 's|^crates/glass-shell/src/\([a-z_]*\)\.rs$|\1|p' | grep -vxE 'scenario|lib|main|desktop' | sed 's/$/::/' | tr '\n' ' ')"
    [ -n "$filters" ] || { echo "glass-shell: no module tests for these files (use --full for the scenarios)"; run cargo build --release -p glass-shell; continue; }
    echo "glass-shell: $filters"
    # shellcheck disable=SC2086
    run cargo test --release -p glass-shell --lib -- --test-threads=1 $filters
  elif [ "$c" = glass-ui ]; then
    echo "$c"; run cargo test --release -p "$c" --lib -- --test-threads=1
    # (this one writes sounds out and needs them switched on)
    echo "$c sound"; run env GLASS_SOUNDS=on cargo test --release -p "$c" --test sound
  else
    echo "$c"; run cargo test --release -p "$c" -- --test-threads=1
  fi
done
echo "$changed" | grep -qE '^tools/(install\.sh|test_install\.sh)|^packaging/' && { echo "install script"; run bash tools/test_install.sh; }
echo "$changed" | grep -qE '^tools/iso/' && { echo "image script"; run bash tools/test_build_iso.sh; }
echo "$changed" | grep -qE '^tools/(nacre-source|githooks/)' && { echo "source sharing"; run bash tools/test_nacre_source.sh; }
exit "$fails"
