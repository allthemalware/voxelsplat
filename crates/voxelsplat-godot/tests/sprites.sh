#!/usr/bin/env bash
# CONTRACT
# Imports models as sprites in a throwaway Godot project, changes their palette, then exports a game
# without the addon and runs it. Uses `godot` from PATH, or $GODOT.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
godot="${GODOT:-godot}"
command -v "$godot" >/dev/null || { echo "godot not found (set GODOT)" >&2; exit 2; }

work="$(mktemp -d "${TMPDIR:-/tmp}/voxelsplat-sprites.XXXXXX")"
trap 'rm -rf "$work"' EXIT
export XDG_DATA_HOME="$work/xdg-data" XDG_CONFIG_HOME="$work/xdg-config" XDG_CACHE_HOME="$work/xdg-cache"
# A crash report would otherwise download more than 1 GB of debug symbols.
export DEBUGINFOD_URLS=

cargo build --manifest-path "$root/Cargo.toml" -p voxelsplat-godot
target="${CARGO_TARGET_DIR:-$root/target}"

project="$work/project"
addon="$project/addons/voxelsplat"
mkdir -p "$addon" "$project/art" "$project/colours"
cp -r "$here/../addon/." "$addon/"
mkdir -p "$addon/bin/linux-x86_64"
cp "$target/debug/libvoxelsplat_godot.so" "$addon/bin/linux-x86_64/libvoxelsplat_godot.debug.so"
cp "$here/sprites_game.gd" "$project/"

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

# Import options as Godot writes them: sprites <model> [<option line>...]
sprites() {
    local model="$1"
    shift
    { printf '[remap]\n\nimporter="voxelsplat.sprites"\n\n[params]\n\n'; printf '%s\n' "$@"; } >"$project/$model.import"
}

model="$root/fixtures/models/rigid_trap.glb"
for name in trap night plain layers scene; do cp "$model" "$project/art/$name.glb"; done
# loose.gltf keeps its buffer in another file; two.glb has a second clip, which turns the base and so needs
# larger frames.
python3 -I - "$model" "$project/art" <<'PY'
import copy, json, os, struct, sys

data = open(sys.argv[1], "rb").read()
size = struct.unpack_from("<I", data, 12)[0]
tree = json.loads(data[20 : 20 + size])
rest = 20 + size
length = struct.unpack_from("<I", data, rest)[0]

two = copy.deepcopy(tree)
turn = copy.deepcopy(tree["animations"][0])
turn["name"] = "turn"
base = next(i for i, node in enumerate(tree["nodes"]) if node["name"] == "Base")
for channel in turn["channels"]:
    channel["target"]["node"] = base
two["animations"].append(turn)
text = json.dumps(two).encode()
text += b" " * (-len(text) % 4)
with open(sys.argv[2] + "/two.glb", "wb") as f:
    f.write(data[:8] + struct.pack("<II", 20 + len(text) + len(data) - rest, len(text)) + b"JSON" + text + data[rest:])

tree["buffers"][0]["uri"] = "parts/loose.bin"
os.makedirs(sys.argv[2] + "/parts", exist_ok=True)
with open(sys.argv[2] + "/parts/loose.bin", "wb") as f:
    f.write(data[rest + 8 : rest + 8 + length])
with open(sys.argv[2] + "/loose.gltf", "w") as f:
    json.dump(tree, f)
PY

cat >"$project/game.json" <<'JSON'
{
  "profile": 1,
  "palette": "colours/main.hex",
  "settings": {"voxels_per_tile": 8, "views": [0, 1], "render": {"tile_px": 16, "outline": [20, 16, 24]}},
  "variants": {"night": {"palette": ["#101020", "#8080a0", "#ffffff"]}},
  "models": [{"file": "art/trap.glb", "settings": {"clips": [{"name": "swing", "fps": 6, "loop": false, "events": {"hit": 0.5}}]}}]
}
JSON
printf '101018\nc04030\nf0e0c0\n' >"$project/colours/main.hex"
sprites art/trap.glb 'profile="res://game.json"' \
    'settings="{\"sheet\": {\"spacing\": 2}, \"boxes\": true, \"points\": {\"hub\": \"Blade\"}}"'
sprites art/night.glb 'profile="res://game.json"' 'variant="night"' 'lighting=false' 'centered=false'
sprites art/plain.glb
sprites art/layers.glb \
    'settings="{\"voxels_per_tile\": 8, \"passes\": [\"shadow\", \"roles\"], \"shadow\": {\"to\": [0.5, 0.25]}, \"parts\": {\"Blade\": {\"layer\": \"blade\"}}}"'
sprites art/two.glb 'settings="{\"voxels_per_tile\": 8}"' 'centered=false'
sprites art/loose.gltf 'settings="{\"voxels_per_tile\": 8}"'

cat >"$project/project.godot" <<'PROJ'
config_version=5

[application]
config/name="voxelsplat-sprites-check"
run/main_scene="res://game.tscn"

[editor_plugins]
enabled=PackedStringArray("res://addons/voxelsplat/plugin.cfg")
PROJ
cat >"$project/game.tscn" <<'SCENE'
[gd_scene load_steps=4 format=3]

[ext_resource type="SpriteFrames" path="res://art/trap.glb" id="1"]
[ext_resource type="Script" path="res://sprites_game.gd" id="2"]
[ext_resource type="SpriteFrames" path="res://art/layers.glb" id="3"]

[node name="Game" type="Node2D"]
script = ExtResource("2")

[node name="Trap" type="AnimatedSprite2D" parent="."]
sprite_frames = ExtResource("1")
animation = &"swing_front_right"

[node name="Layers" type="AnimatedSprite2D" parent="."]
sprite_frames = ExtResource("3")
animation = &"swing"
SCENE

import() {
    "$godot" --headless --path "$project" --import >"$work/import.log" 2>&1
}
baked() { (cd "$project/.godot/imported" && stat -c '%n %y' "$1".glb-*.res); }
check() {
    "$godot" --headless --path "$project" --script res://sprites_check.gd -- "$1" 2>&1 | tee "$work/check.log"
    grep -q "^PASS $1$" "$work/check.log" || fail "check $1"
    # An error ends a function early, and the checks after it with it.
    if grep -q "ERROR" "$work/check.log"; then fail "errors in check $1"; fi
}

# The first import of a fresh project is expected to need two runs, see docs/godot.md ("First import").
import || echo "first import exit: $?"
if grep -E "SCRIPT ERROR|Parse Error|GDScript bug" "$work/import.log"; then fail "the addon's scripts have errors"; fi
# The check names a class of the extension, which 4.2 doesn't know during the first import.
cp "$here/sprites_check.gd" "$project/"
import || { cat "$work/import.log" >&2; fail "second import"; }
if grep -E "SCRIPT ERROR|Parse Error|GDScript bug" "$work/import.log"; then fail "the addon's scripts have errors"; fi
check sprites

# An unchanged project imports nothing again.
before="$(baked trap; baked night; baked plain)"
sleep 1.1
import || fail "import without changes"
[ "$before" = "$(baked trap; baked night; baked plain)" ] || fail "sprites were baked again without a change"

# A new palette bakes the sprites that use it, and no others.
others="$(baked night; baked plain)"
printf '081820\n88c070\ne0f8d0\n' >"$project/colours/main.hex"
import || fail "import after a palette change"
check palette
[ "$others" = "$(baked night; baked plain)" ] || fail "sprites that don't use the palette were baked again"

# A mistake is explained, leaves the other sprites alone and is over once the file is there.
cp "$model" "$project/art/lost.glb"
sprites art/lost.glb 'profile="res://later.json"'
import || true
grep -q "later.json" "$work/import.log" || { cat "$work/import.log" >&2; fail "the missing profile isn't named"; }
check palette
echo '{"profile": 1, "settings": {"voxels_per_tile": 8}}' >"$project/later.json"
import || fail "import after adding the profile"
check later

# A game exported without the addon shows the sprites.
platform="Linux"
case "$("$godot" --version)" in 4.2.*) platform="Linux/X11" ;; esac
cat >"$project/export_presets.cfg" <<PRESET
[preset.0]

name="Linux"
platform="$platform"
runnable=true
export_filter="all_resources"
include_filter=""
exclude_filter="addons/voxelsplat/*, sprites_check.gd"
export_path="game.x86_64"

[preset.0.options]

custom_template/debug=""
PRESET
mkdir "$work/game"
"$godot" --headless --path "$project" --export-pack Linux "$work/game/game.pck" >"$work/export.log" 2>&1 || true
[ -s "$work/game/game.pck" ] || { cat "$work/export.log" >&2; fail "no game was exported"; }
if grep -a -q "libvoxelsplat_godot\|glTF" "$work/game/game.pck"; then fail "the game holds the addon or a model"; fi
(cd "$work/game" && "$godot" --headless --main-pack game.pck 2>&1) | tee "$work/game.log" | grep "^GAME" || true
grep -q "^GAME ok$" "$work/game.log" || { cat "$work/game.log" >&2; fail "the exported game doesn't show the sprites"; }

echo "PASS voxelsplat sprites"
