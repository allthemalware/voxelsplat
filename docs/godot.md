# voxelsplat in Godot

The `voxelsplat-godot` extension loads a glTF 2.0 model from bytes and renders its clips to
`Image`s, one per pass, with the sidecar. It uses `voxelsplat-model`, so the sheets match the
web page and the command line (`docs/model.md` describes the settings). Nothing is written to
disk: a game can render its models when a level loads.

To bake models into sprites in the editor instead, see [godot-sprites.md](godot-sprites.md).

## Installing the addon

1. Take `voxelsplat-godot-<version>.zip` from the workflow artifact or the release and unpack
   it into the project, so that `addons/voxelsplat/voxelsplat.gdextension` exists.
2. Open the project once in the editor (or run `godot --headless --path . --import`). The
   classes are available to scripts without enabling anything. Only the importer of
   [godot-sprites.md](godot-sprites.md) needs the plugin turned on.
3. Export presets need no extra settings: the libraries listed in the `.gdextension` file are
   copied into the export for the matching platform.

Requires Godot 4.2 or later; tested in 4.2.2, 4.3, 4.4.1, 4.5.1, 4.6 and 4.8. Libraries are provided for Linux x86_64, Windows x86_64, macOS
(universal), Android arm64 and Android x86_64.

To build the library yourself: `cargo build --release -p voxelsplat-godot`, then copy
`target/release/libvoxelsplat_godot.so` (`.dll`, `.dylib`) to the path the `.gdextension`
file names.

### First import

With a project that has no `.godot/` folder yet, the first `godot --headless --import` that
loads a godot-rust extension can crash while the editor shuts down (exit code 132 or 134 and a
stack dump, after the import has finished). A second run exits cleanly and the project is
fully imported. A library with no classes does not trigger it; any registered class does,
documented or not, and neither the `register-docs` feature, `internal`, `tool` nor
`reloadable = true` changes it, so it comes from the editor and not from this library. In a
build script or CI job, run the import twice and ignore the first exit code;
`crates/voxelsplat-godot/tests/run.sh` does so and requires the second run to exit 0.

## API

```gdscript
# VoxelSplatModel (RefCounted)
static func load_glb(bytes: PackedByteArray) -> VoxelSplatModel        # null on failure
static func load_gltf(json: PackedByteArray, files: Dictionary) -> VoxelSplatModel   # files: uri -> PackedByteArray
static func last_load_error() -> String
func info() -> Dictionary                                             # clips, parts, materials, palette, bounds, warnings
func render(settings_json: String, threads: int) -> Array[Dictionary] # blocking; [] on error
func start_render(settings_json: String, threads: int) -> VoxelSplatJob   # null on bad settings
func last_error() -> String
static func relight(color: Image, normal: Image, specular: Image, setup_json: String) -> Image   # null on failure
func warnings() -> PackedStringArray
static func version() -> String

# VoxelSplatJob (RefCounted)
func is_done() -> bool
func progress() -> float          # 0..1, clips rendered / clips requested
func take_result() -> Array[Dictionary]
func error() -> String
func cancel() -> void

# VoxelSplatBaker (RefCounted)
func bake(source: String, options: Dictionary) -> Dictionary   # {sheets, files, warnings, error}
static func version() -> String
```

`settings_json` is the model settings JSON of `docs/model.md`, as text; an empty string means
defaults. `threads` is the number of render threads inside one clip, 0 for the available
parallelism. The pixels do not depend on it.

Each result entry is

```gdscript
{"clip": "swing", "base": "_swing", "images": {"color": Image, "normal": Image, ...}, "sidecar": {...},
 "animations": [{"name": "swing", "frames": PackedInt32Array, "fps": 12.0, "loop": true}]}
```

`layers` maps each [layer](layers.md) of the model to a dictionary of its images, built like `images`
(`color`, and the same passes). It is empty if the model has no layers. The same goes for what
`VoxelSplatBaker.bake` returns.

`animations` lists what to play from the sheet, named as in [export.md](export.md#animation-names).
`frames` are indexes into the sidecar's `frames`.

Each animation also has the [points, events and hit boxes](game-data.md) of its frames, empty if the
model has none:

```gdscript
{"points": {"hand": PackedVector3Array},   # one Vector3(x, y, z) per frame
 "events": {"release": 5},                 # the frame within the animation
 "boxes": {"body": [Rect2, ...]}}          # one Rect2 per frame; size 0, 0 where nothing is drawn
```

Positions count from the top left corner of the sheet's cell, as the sidecar's `origin` does.

`images` holds `color` and each requested pass (`normal`, `depth`, `part_id`, `emission`,
`specular`, `shadow`, `roles`; see [shadow-roles.md](shadow-roles.md)) as `Image.FORMAT_RGBA8` without mipmaps. A sheet has `columns` frames per row and
one row per entry of `views`; with the sidecar's `frame_size`, the sheet is
`columns * frame_size.x` by `rows.size() * frame_size.y` pixels. `base` is the file name stem
(`<model>_<clip>`); a model loaded from bytes has no name, so the stem starts with `_`, and a
game should key its sheets by its own model names.

`info()` returns the model description: `clips` (name, duration), `parts` (id, node, skinned,
morphing, materials, triangles, strike), `materials`, `palette`, `bounds` and `warnings`.
`warnings()` lists the parts of the file that were skipped, such as an unreadable texture.

`VoxelSplatBaker.bake` is what the sprite importer calls. `source` is a `.glb` or `.gltf` path.
`options` holds `profile` (a path), `variant`, `settings` (JSON text) and `lighting`, as in
[godot-sprites.md](godot-sprites.md#import-options); keys that are left out count as empty
(`lighting` as off). The result has `sheets` (entries as above), `files` (every file it read or
tried to read besides the model, also after a failure), `warnings` and `error` (empty when it
worked). Paths may start with `res://`.

## Loading models at level start

```gdscript
extends Control

@onready var bar: ProgressBar = $ProgressBar
var jobs: Array = []        # [{"name": String, "job": VoxelSplatJob}]
var sheets := {}            # model name -> Array[Dictionary]

const SETTINGS := '{"voxels_per_tile": 16, "views": [0, 1, 2, 3], "passes": ["normal", "emission"]}'

func start_loading(paths: Array[String]) -> void:
    for path in paths:
        var model := VoxelSplatModel.load_glb(FileAccess.get_file_as_bytes(path))
        if model == null:
            push_error("%s: %s" % [path, VoxelSplatModel.last_load_error()])
            continue
        jobs.append({"name": path.get_file().get_basename(), "job": model.start_render(SETTINGS, 0)})

func _process(_delta: float) -> void:
    if jobs.is_empty():
        return
    var total := 0.0
    for entry in jobs:
        total += entry["job"].progress()
    bar.value = 100.0 * total / jobs.size()
    for entry in jobs.duplicate():
        if entry["job"].is_done():
            sheets[entry["name"]] = entry["job"].take_result()
            if entry["job"].error() != "":
                push_error(entry["job"].error())
            jobs.erase(entry)
    if jobs.is_empty():
        level_ready()
```

The job holds what it needs, so the `VoxelSplatModel` can be dropped once the job has
started. To build a texture from an entry use
`ImageTexture.create_from_image(entry["images"]["color"])`; a `CanvasTexture` takes the
`normal` and `specular` sheets as its normal and specular textures.

## Relighting

A level can add lights the renderer never saw to a sheet that is already rendered.
`VoxelSplatModel.relight` takes the colour sheet, its `normal` pass (rendered with
`normal_space: "screen"`) and its `specular` pass, and returns a new RGBA8 colour sheet
(inputs in other formats are converted). On failure it returns null and the reason is in
`last_load_error()`. It is static, deterministic and cheap enough to call per frame for a
small sheet.

```json
{
  "frame": [106, 66],
  "origin": [51, 37],
  "shininess": 16,
  "lights": [
    {"offset": [40, -20, 30], "color": [1.0, 0.7, 0.4], "strength": 1.0, "radius": 120}
  ]
}
```

- `frame` is the size of one cell of the sheet (the sidecar's `frame_size`); the sheet may
  hold any number of rows and columns of them. `origin` is the model's ground point in
  cell pixels (the sidecar's `origin`).
- A light's `offset` is in screen pixels from that point: x right, y down, z towards the
  viewer. `color` defaults to white and `strength` to 1. A pixel `d` pixels from the light
  gets `strength * (1 - d / radius)^2`, and nothing at `d >= radius`.
- Each lit pixel adds `attenuation * color * (max(N.L, 0) * colour + specular *
  max(N.H, 0)^shininess)`, with `N` the screen normal, `L` the direction to the light and
  `H` the half vector between `L` and the viewer. `shininess` (default 16) is rounded to a
  whole number. The specular pass RGB is used as the highlight colour, so matte pixels
  (transparent black) get no highlight.
- Pixels without ink in the colour or normal pass (halos, outlines, separation lines)
  keep their colour, and a setup with no lights returns the input unchanged.

```gdscript
var setup := JSON.stringify({
    "frame": sidecar["frame_size"],
    "origin": sidecar["origin"],
    "lights": [{"offset": [40, -20, 30], "color": [1.0, 0.7, 0.4], "radius": 120}],
})
var lit := VoxelSplatModel.relight(images["color"], images["normal"], images["specular"], setup)
if lit == null:
    push_error(VoxelSplatModel.last_load_error())
else:
    sprite.texture = ImageTexture.create_from_image(lit)
```

## Threading

- `start_render` copies the model and the settings to a `std::thread` worker. The worker uses
  Rust data only; it never touches an engine object, so the extension does not need Godot's
  experimental thread support.
- Every other call (`take_result`, `render`, `info`, loading) runs on the calling thread.
  `Image`s are built in `take_result` and `render`, so call them from the main thread, or
  from a thread of your own that owns the result. `render` blocks for the whole render; use
  `start_render` when the game keeps drawing.
- Progress and cancellation are checked between clips. A single long clip does not move the
  bar until it finishes, and `cancel()` takes effect when that clip is done (`error()` is
  then "cancelled").
- A job stops its worker when it is freed.
- Rendering is deterministic: the same model and settings give the same pixels at any thread
  count, on every platform.

## Tests

`crates/voxelsplat-godot/tests/run.sh` builds the debug library, installs it with the addon
into a throwaway project, imports it twice and runs `tests/check.gd` headless against
`fixtures/models/rigid_trap.glb`. It uses `godot` from the path, or `$GODOT`. The Rust unit
tests (`cargo test -p voxelsplat-godot`) cover settings parsing, the per-clip plan, the worker
and cancellation without the engine.

`crates/voxelsplat-godot/tests/sprites.sh` imports models as sprites in a throwaway project,
changes a palette, then exports a game without the addon and runs it, checking the sprites
against a direct render (`tests/sprites_check.gd`). It also uses `godot` or `$GODOT`.
