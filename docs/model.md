# Rendering glTF models

`voxelsplat-model` turns a glTF 2.0 model into sprite sheets. It follows the web
page's choices (parts, posing, roles, fitting, frame times, file names, sidecar) and
uses the core's frame, sheet and pass functions, so a sheet from a model file matches
what the page and the Blender extension make.

## CLI

```
voxelsplat-cli model-info <model.glb|.gltf>
voxelsplat-cli model <model.glb|.gltf> --settings <s.json> -o <dir> [--threads N] [--scenes <dir>]
```

`model-info` prints JSON: the named nodes, the points the model names, the clips (name,
duration, the events the model names), the parts (id, node name, skinned,
morphing, materials, triangle count, strike, hit box), the materials (name, base colour in sRGB,
textured, the built-in role the name stands for), the default 8-entry colour palette
(sRGB colour and area share) of the colours no role names, and the bounds in tiles after
facing and fit at default settings. The nodes, points, events and boxes are described in
[game-data.md](game-data.md).

`model` writes, per clip, `<base>.png`, `<base>_<pass>.png` for each requested pass
(`_normal`, `_depth`, `_id`, `_emission`, `_shadow`, `_roles`) and `<base>.json`. `<base>` is
`<model>_<clip>` (names reduced to letters, digits, `_` and `-`), or `<model>_still`
for a model without animation. `--scenes` also writes each frame's scene file to
`<dir>/<base>/view<row>/frame<NNN>.json`; `voxelsplat-cli sheet` renders them again.
For every [layer](layers.md) there is also `<base>_<layer>.png` and `<base>_<layer><pass suffix>.png`,
for example `mage_Walk_weapon_normal.png`.

Output is byte-identical on every platform and at any thread count.

## Settings

All fields are optional; unknown fields are ignored. Defaults match the web page.

```json
{
  "format": 1,
  "facing": "+z",
  "size": 3, "fit_by": "longest",
  "voxels_per_tile": 16,
  "seed": 0, "topology": "solid_fallback",
  "roles": {
    "materials": {"Iron": "rust"},
    "colour_count": 8,
    "colours": ["bone", "rust"]
  },
  "parts": {"Blade": {"strike": true}, "Shield": {"box": "shield", "layer": "shield"}},
  "points": {"muzzle": {"node": "Staff", "offset": [0, 1.2, 0]}, "hand": "Hand"},
  "boxes": true,
  "clips": [{"name": "fire", "fps": 12, "loop": false, "in_place": false, "max_frames": 240,
             "events": {"release": 0.42}}],
  "views": [0, 1, 2, 3],
  "directions": 0,
  "scale": 1,
  "passes": ["normal", "depth", "part_id", "emission", "shadow", "roles"],
  "shadow": {"to": [0.5, 0]},
  "render": {}
}
```

- `facing`: the glTF axis the model's front points along (`+z` is glTF's default,
  `-z`, `+x`, `-x`). The model is turned so its front faces +X in the scene.
- `size`, `fit_by`: the model's rest pose is scaled so its longest side (or its
  height) is `size` tiles, then stood on the floor and centred on the origin.
  `fit_by: "origin"` instead keeps the model where it was modelled: its origin stays at
  the scene origin and `units_per_tile` model units (default 1) make one tile, so a prop
  modelled around a cell centre, such as a trap hung from the ceiling, keeps its place.
  `size` is then ignored.
- `voxels_per_tile`: 1 to 256. `seed`, `topology` as in the scene contract.
- `roles`: how triangles get roles, first match wins:
  1. `materials[<material name>]`;
  2. the material name itself, when it is a built-in role (`bone ash rust pitch copper
     frost spark blood candle_amber moss_green water_blue emissive style`);
  3. weighted k-means over the colours of the remaining triangles (base colour times the
     texture at the triangle's UV centre times vertex colour, weighted by area), into
     `colour_count` entries (1 to 32), heaviest first. Entry `i` takes the role
     `colours[i]`, or `colour_NN` when missing. A group whose role has no built-in
     colour gets its palette colour in `render.palette`, unless the settings already set
     it.
- `parts`: by node name (or part ID). `strike` marks an impact part. Node extras
  `{"voxelsplat": {"strike": true}}` do the same from the model file. `box` names the hit
  box the part belongs to (see `boxes`); an empty name leaves it in none. `shadow: false`
  keeps the part out of the shadow pass (`true`, the default, lets it cast one); node extras
  `{"voxelsplat": {"shadow": false}}` do the same, and the settings win. See
  [shadow-roles.md](shadow-roles.md).
- `points`: named places that follow a node, written to the sheet's JSON file for every
  frame. A name maps to a node name, or to `{"node": ..., "offset": [x, y, z]}` with the
  offset in the node's own axes and units; `null` takes away a point the model names. A node
  the model does not have is an error that lists its nodes.
- `boxes`: `true` adds the hit boxes of every frame to the JSON file. Off by default.
  [game-data.md](game-data.md) describes points, events and boxes.
- `clips`: options per clip. Omitted or empty renders every clip at defaults
  (12 fps, looping, in place, at most 240 frames). A model without animation renders one
  frame as clip `still`. An unknown clip name is an error that lists the clips. A looping
  clip leaves out the last frame, which repeats the first; `in_place` removes the
  sideways travel of the shallowest moving node, keeping its height. `events` maps a name
  to a time in seconds from the clip's start, or to `null` to take away an event the model
  names; a time outside the clip is an error.
- `views`: camera `rotation_steps`, one sheet row per entry. The sheet has one column per
  frame.
- `directions`: 0 (the default), 4, 8 or 16. With 0, `views` are quarter turns as above. With
  4, 8 or 16, each view is a step below that number: the scene turns counter-clockwise by
  `step / directions` of a full turn (camera `turn`, `rotation_steps` stays 0), and each sidecar
  row also gets `"turn": {"step": s, "of": n}`. Any other value, or a view that is not below
  `directions`, is an error. It works with every camera; with `render.camera.kind` `tilt`, the
  eight steps of `directions: 8` show a model facing down, down-right, right, up-right, up,
  up-left, left and down-left. A model faces +X in the scene, so step 0 looks at the viewer.
- `scale`: whole-number enlargement of the written sheets.
- `sheet`: how the frames are laid out in the image: `max_size`, `cell`, `anchor`, `spacing`,
  `extrude`, `power_of_two` and `together`. Left out, it is one row per view with a column
  per frame, as before. With `together`, all clips share one sheet named after the model.
  [sheet.md](sheet.md) describes these settings and the JSON file.
- `passes`: extra sheets, among `normal`, `depth`, `part_id`, `emission`, `specular`,
  `shadow`, `roles`. Depth is normalized over every frame and view together. `shadow` is
  the shadow on the ground and `roles` says which role every pixel has and how bright it
  is; both are described in [shadow-roles.md](shadow-roles.md). Their files end in
  `_shadow` and `_roles`, and the cells of every image grow to hold the sprite and its shadow.
- `shadow`: `{"to": [x, y]}`, where the shadow of a point one tile above the ground falls,
  in tiles to the right and towards the viewer (down the picture, for the `top` camera).
  Each number is finite and at most 16 either way; the default is `[0, 0]`, straight down.
  Left out when unset. The `shadow` pass needs a camera that looks down at the ground, so
  it is an error with the `front` or `side` camera, or with `tilt` and `ground` 0.
- `render`: the contract's `RenderSettings` (tile size, outline, palette, lighting,
  ASCII, speckle and so on), copied into every frame scene. `camera.rotation_steps` is set
  per view.

## Parts

A part is a body that moves as one and gets one outline: the mesh of one node; sibling
nodes with the same local transform that no clip moves on their own; or every mesh
skinned to one skeleton (grouped by its top joint). Rigid parts are voxelized once and
moved by their transform, so their speckle stays put. Skinned and morphing parts are
posed on the CPU each frame and voxelized in scene space.

Nodes in different [layers](layers.md) stay separate parts, also where they would be grouped otherwise. `"layer": "weapon"` in a
part's settings gives it images of its own, drawn over the sheet; the name has letters, digits
and `-`, is none of the pass names, and does not work with `render.ascii`.

## glTF support

GLB; `.gltf` with external or data-URI buffers; PNG and JPEG base colour textures
(embedded or external, repeat, clamp and mirror wrapping); `COLOR_0`; sparse and
normalized accessors; node hierarchy and the default scene; skins; morph targets
(position); animation of translation, rotation, scale and weights with STEP, LINEAR
(shortest-path slerp) and CUBICSPLINE. Triangle lists, strips and fans. An unreadable
texture is a warning and the material's colour is used. Draco and meshopt files fail with
a message naming the extension; export without compression. FBX and OBJ are not read.

## Models made in Blender

Export glTF (binary) with animation enabled.

- Name materials after roles (`bone`, `rust`, ...) to give triangles those roles with no
  settings. Other materials are grouped by colour.
- Put `{"voxelsplat": {"strike": true}}` in an object's custom properties; the exporter
  writes custom properties to node extras (enable "Custom Properties").
- Put `{"voxelsplat": {"shadow": false}}` on an object that should cast no shadow, such as
  a glow or a flag. A value that is not true or false is skipped with a warning. See
  [shadow-roles.md](shadow-roles.md).
- Name a point with `{"voxelsplat": {"point": "hand"}}` on the object it follows (`true`
  names it like the object), a hit box for a part with `{"voxelsplat": {"box": "shield"}}`,
  and moments of a clip with `{"voxelsplat": {"events": {"release": 0.42}}}` on the
  action's animation. The settings win over the model. See [game-data.md](game-data.md).
- Put `{"voxelsplat": {"layer": "weapon"}}` on an object that should get images of its own;
  a name that is not allowed is skipped with a warning. See [layers.md](layers.md).
- Blender is Z-up with the front along -Y; the glTF exporter's "+Y Up" option converts it
  so a model facing -Y in Blender faces +Z in glTF, the default `facing`. If a model
  turns out sideways in the sheet, set `facing`.
- One Blender unit is not one tile: the model is rescaled by `size`.

## Library

```rust
let model = Model::from_glb(&bytes)?.with_name("spike_trap");   // or Model::from_gltf(json, &resolve)
let info = model.info();                                          // serde::Serialize
let settings = ModelSettings::from_json(text)?;
let sheets: Vec<ClipSheets> = render_model(&model, &settings, 0)?; // images, sidecar, file names
let scenes = frame_scenes(&model, &settings, "fire", 0)?;          // contract scenes of one view
```

`ClipSheets { clip, base, images, layers, sidecar }` holds the images by `"color"` and pass name
as the core's `Image` (RGBA), and those of each [layer](layers.md) by layer and pass name;
`files()` encodes them as PNG with the sidecar. The crate
does no file access: external buffers and images come from the `resolve` callback.
