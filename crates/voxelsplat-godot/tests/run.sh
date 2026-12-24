#!/usr/bin/env bash
# Builds the debug library, installs it with the addon into a throwaway Godot project and
# runs the headless check. Uses `godot` from PATH, or $GODOT.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
godot="${GODOT:-godot}"
command -v "$godot" >/dev/null || { echo "godot not found (set GODOT)" >&2; exit 2; }

work="$(mktemp -d "${TMPDIR:-/tmp}/voxelsplat-godot.XXXXXX")"
trap 'rm -rf "$work"' EXIT
export XDG_DATA_HOME="$work/xdg-data" XDG_CONFIG_HOME="$work/xdg-config" XDG_CACHE_HOME="$work/xdg-cache"
# A crash report would otherwise download more than 1 GB of debug symbols.
export DEBUGINFOD_URLS=

cargo build --manifest-path "$root/Cargo.toml" -p voxelsplat-godot
target="${CARGO_TARGET_DIR:-$root/target}"

project="$work/project"
addon="$project/addons/voxelsplat"
mkdir -p "$addon/bin/linux-x86_64"
cp "$here/../addon/voxelsplat.gdextension" "$addon/"
cp "$target/debug/libvoxelsplat_godot.so" "$addon/bin/linux-x86_64/libvoxelsplat_godot.debug.so"
cp "$here/check.gd" "$project/check.gd"
cp "$root/fixtures/models/rigid_trap.glb" "$project/rigid_trap.glb.bin"
cat > "$project/project.godot" <<'PROJ'
config_version=5

[application]
config/name="voxelsplat-godot-check"
PROJ

# The first import of a project with no .godot folder is expected to need two runs, see
# docs/godot.md ("First import").
first=0
"$godot" --headless --path "$project" --import >"$work/import1.log" 2>&1 || first=$?
echo "first import exit: $first"
second=0
"$godot" --headless --path "$project" --import >"$work/import2.log" 2>&1 || second=$?
echo "second import exit: $second"
if [ "$second" -ne 0 ]; then
    cat "$work/import2.log" >&2
    echo "second import failed" >&2
    exit 1
fi

VS_FIXTURE="res://rigid_trap.glb.bin" \
    "$godot" --headless --path "$project" --script res://check.gd 2>&1 | tee "$work/check.log"
# An error ends a function early, and the checks after it with it.
if grep -q "SCRIPT ERROR" "$work/check.log"; then
    echo "FAIL: script errors" >&2
    exit 1
fi
