# VoxelSplat scene contract v1

This document defines the first machine-readable exchange format between Blender
and the Rust core. It describes an evaluated, triangulated scene; it is not a
replacement for `.blend` or glTF.

## Conventions

- The file is UTF-8 JSON.
- `format_version` is a semantic version string. Readers reject an unknown major
  version and accept any minor version of a known one. Writers emit `1.6.0`.
- Readers ignore fields they do not know, so a file from a newer minor version
  still loads; those fields are dropped, not kept, when a tool rewrites the file.
- Coordinates are right handed: +X faces forward, +Y faces left, +Z is up.
- Positions and matrices are expressed in Blender units. A grid cell has the
  exact `grid.voxel_size` in all axes.
- `grid.origin` identifies the corner of grid cell `[0, 0, 0]`. A position is
  quantized with `floor((position - origin) / voxel_size)`.
- Object IDs are stable ASCII-like identifiers supplied by the extension, not
  Blender display names. They are used for hashes and therefore must not change
  when an object is renamed for presentation.
- `part.transform` is an object-to-parent transform stored in row-major order.
  The mesh vertices are part-local coordinates. A root part transform is
  object-to-scene.
- A `role` is a semantic palette name. Its final RGBA value belongs to the
  selected palette/render settings, not the mesh. Built-in colours exist for
  `bone`, `ash`, `rust`, `pitch`, `copper`, `frost`, `spark`, `blood`,
  `candle_amber`, `moss_green`, `water_blue`, `emissive` and `style`. Any other
  name is allowed and renders grey `(128, 128, 128)` unless `render.palette`
  gives it a colour. `style` draws bone and ash speckle with a halo in the
  style colour; `style` and `emissive` are the roles drawn in the emission pass.

## Mesh and topology

`parts[*].mesh` is a fully evaluated, triangulated mesh. `positions` is a flat
`[x, y, z, ...]` array; `triangles` is a flat `[i0, i1, i2, ...]` array.
Indices address `positions / 3`.

The Blender exporter samples a frame, obtains an evaluated object through the
dependency graph, triangulates it, and serializes the result. It never uses
unedited source mesh data for export.

`topology_mode` defines the artist's expected result:

- `surface`: open geometry is allowed.
- `solid_required`: validation must reject ambiguous meshes.
- `solid_fallback`: ambiguity becomes a diagnostic; the core renders the
  surface result only.

## Animation

The initial fixture format is one sampled frame. The first animation extension
will add a sorted list of sampled frames to each action. It will preserve this
contract's part IDs, hierarchy, grid, and palette fields.

## Rendering conventions (1.1.0+)

The optional `render` object configures the CPU reference renderer. Missing
fields take defaults: `camera` `{kind: iso|side|front|top, rotation_steps}`,
`tile_px` 32 (1 to 4096), `splat_px` 2 (1 to 64), `padding_px` 2 (0 to 4096),
`outline` `[16,14,20]` (`null`
disables halos), `outline_px` (1.4; how far a halo reaches past each splat, 1 to 64;
missing means one splat, so fewer pixels than `splat_px` give a thin outline),
`palette` role-colour overrides, `quantize` (list of RGB
colours; ink snaps to the nearest by squared RGB distance, first entry wins
ties, empty disables), and `look` shade/fleck
constants. `look.speckle` selects the speckle hash: `fnv` (default; FNV-1a over
part ID, cell and seed) or `gorecraft`, which reproduces the speckle of
Gorecraft, the game this look comes from, over the cell x, y, z and the part's index in the
`parts` array (the seed and part ID are ignored, so reordering parts changes
flecks). Both are covered by test vectors.

`normal_space` (1.4; `world` default or `screen`) sets the axes of the normal
pass. `world` keeps world X, Y and Z (up) turned with the view by
`rotation_steps`. `screen` uses the camera's screen axes: X right, Y up and Z
towards the viewer, the OpenGL convention game engines expect of a sprite's
normal map (flip green for DirectX). For the iso camera right is
`(1, 1, 0)/√2`, up `(-1, 1, 2√1.5)/(2√2)` and towards the viewer
`(√0.375, -√0.375, 0.5)`, all in the turned space.

`lighting` (1.4; missing or `null` keeps the fixed face shades of `look`) shades
splats from up to 16 lights in world space: `lights` (each `{"kind": "sun",
"direction"}` with the way the light travels, or `{"kind": "point", "position"}`,
plus `color` (default white) and `strength`: W/m² for a sun as Blender's sun
strength, W/sr for a point, Blender's power over 4π, falling off as
`strength / distance²`), `ambient` (`[0.15, 0.15, 0.15]`, 0 to 16 per channel)
and `steps` (0; 1 to 64 rounds each channel's light to multiples of `1/steps`).
Each splat's role colour is multiplied per channel by `ambient + Σ color ·
irradiance · max(0, n·l) / π`, where `n` is the cell's world normal and `l` the
direction towards the light, so a white sun of strength π lights a face it meets
head-on at full colour. Lights stay fixed in the world as `rotation_steps` turns
the view.

`ascii` (1.4; missing or `null` is off) redraws each part's ink as characters:
`cell_splats` (4; side of a square character cell in splats, 1 to 64), `chars`
(`" .:-=+*#%@"`; a ramp of 2 to 256 characters, darkest first, from printable
ASCII, U+00A0 to U+00FF, box drawing and block elements U+2500 to U+259F, and
braille U+2800 to U+28FF), `background` (false), `background_shade` (0.35, 0 to 1)
and `dither` (false). Cells start on the splat grid through the scene origin, so
they stay put across frames. Each cell's ink pixels are averaged; the Rec.601
luminance `(r*77 + g*150 + b*29) >> 8` picks ramp index `(luma*n + 127) / 255`
(n is the ramp length minus one), or with `dither` the luminance scaled to the
ramp plus a 4x4 Bayer offset, rounded half to even. The character's 8x8 bitmap,
scaled so a pixel is set when at least half of it is covered, is drawn in the
cell's average colour; the cell's other ink pixels become the colour times
`background_shade` with `background`, or transparent without. Halo pixels and the
auxiliary passes do not change.

- Matrices are row-major and act on column vectors; translation is in elements
  3, 7 and 11. Mesh vertices are part-local; the part's world matrix is the
  product of its parent chain. Voxelization happens in part-local space, so
  speckle stays stable while a part moves.
- Cell membership is half-open: a point is in cell `floor((p - origin) / size)`.
- Roles are per part by default. Since 1.2 a mesh may add `role_table` and
  `triangle_roles` (one entry per triangle; 0 = the part's `role`, `k > 0` =
  `role_table[k - 1]`). Each exposed cell takes the role of the lowest-index
  triangle that touches it. Both fields must be present together, the lengths
  must match, and entries may not exceed the table size.
- Rotation steps are counter-clockwise quarter turns about +Z.
- Snapping (1.3): each splat's projected position, measured in splats, snaps to a
  whole splat by `render.snap`:
  - `nearest`: round to nearest, halves away from zero. Halves are
    common (with the default grid, projected positions are multiples of a quarter
    splat), and this rule treats them differently either side of zero: shifting
    the scene by whole splats can move some splats by one more, and a one-splat
    seam can open through the scene origin.
  - `stable` (default): `floor(v + 0.5 + 2^-16)`. Halves always round up, so moving the
    scene by whole splats moves every splat by exactly that much, and positions
    within 2^-16 of a splat below a half (rounding noise, such as Blender's
    near-zero entries in 90-degree rotation matrices) round up as well.
  Snapping decides only where splats land; colours can still differ when
  rounding noise breaks an exact tie between normal components or splat depths.
- Output size: a rendered image or sprite sheet may be at most 32768 pixels on
  a side and 67,108,864 pixels in total. Larger output, or a part projecting more
  than 10^9 pixels from the scene origin, is a render error rather than an
  allocation.
- Scene origin: every render reports the pixel position, measured in pixel edges
  from the image's top-left corner, where the scene origin projects. It may lie
  outside the image. Images are cropped to their content, so their size changes
  as parts move; aligning frames on this origin keeps static parts still.
- Determinism: only IEEE binary64 basic operations (no transcendental
  functions or FMA), explicitly ordered iteration, and integer pixel results.
  Output is byte-identical across platforms.

## Looks, surfaces and outlines (1.5.0+)

Three optional groups of `render` fields help models sit with the rest of a game's
art. They need `format_version` 1.5.0 or later (a scene that sets any of them under
an older version is rejected), and a scene that sets none renders exactly as under
1.4.

### Material looks

```json
"looks": { "iron_plate": {"pattern": "plates", "scale": [4, 4, 4], "seed": 3, "light": 0.08, "dark": 0.2} },
"role_looks": { "rust": "iron_plate", "bone": "grain" }
```

`role_looks` names the look each role's flecks follow. A role without an entry
keeps the `flecks` look driven by `look` (including `look.speckle: gorecraft`).
A name resolves to an entry of `looks` first, then to a built-in:

| name | flecks |
| --- | --- |
| `flecks` | the speckle hash, as before; seed 0 is exactly the plain speckle |
| `none` | no flecks |
| `grain` | wood: streaks along `axis`, each `4 * scale[axis]` cells long and broken at hashed offsets |
| `strata` | stone: layers across `axis`, `scale[axis]` cells thick, each layer light, dark or plain by hash (built-in scale `[1, 1, 2]`) |
| `plates` | metal: dark seams every `scale` cells on the face's two axes, light rivets where seams cross (built-in scale `[4, 4, 4]`); `light` and `dark` do not apply |
| `mottle` | cloth or skin: blotches, one hash per block of `scale` cells (built-in scale `[3, 3, 3]`) |
| `hatch` | diagonal dark lines across each face, `scale[0]` cells apart (built-in scale `[3, 3, 3]`); meant for one-colour styles |

A look has these fields, all optional: `pattern` (a name above or `tile`; `flecks`
by default), `seed` (u32 mixed into the hash; 0 by default), `scale` (`[u32; 3]`,
1 to 65536, `[1, 1, 1]`), `axis` (`x`, `y` or `z`; `z`), `light` and `dark` (0 to 1:
the share of cells that take the light or dark fleck; default `look.fleck_light` and
`look.fleck_dark`), `light_role` and `dark_role` (draw those flecks in another
role's palette colour, lit like the rest, instead of a lighter or darker shade of
the role's own: rust flecks on iron) and, for `pattern: "tile"`, `tile`
`{"size": [w, h], "values": [...]}` with w x h entries (each side 1 to 64;
0 base, 1 light, 2 dark) laid on each face along its two part-space axes, `scale`
cells to a tile entry. A seed moves a pattern's phase (plates, hatch, tile) or
reseeds its hashes (the rest).

Every pattern is a pure integer function of the part-local cell, a hash of the part
ID, the look's seed and its fields, so it stays fixed to the part as it moves. The
face a cell lies on is the axis of its largest normal component (ties go to the
lowest axis). Validation rejects a `role_looks` entry naming an unknown look, a zero
or oversized scale, a share outside 0 to 1, and a missing or malformed tile; an
unknown pattern or axis does not parse. The `style` role keeps its bone and ash
flecks: its light cells are ash.

### Surfaces

```json
"surfaces": { "rust": {"metallic": 0.8, "roughness": 0.35}, "bone": {"roughness": 0.9} }
```

`metallic` (default 0) and `roughness` (default 1, matte), both 0 to 1, by role. They
write the `specular` pass and, with `lighting` on, shade the splat. Without
`lighting` only the pass changes.

- `specular` pass: RGB is the specular colour `mix(4% grey, role colour, metallic) *
  (1 - roughness)` (with 4% grey as byte 10.2) and alpha the gloss
  `round((1 - roughness) * 255)`. It is the map a 2D engine's specular slot takes, for
  example Godot's `CanvasTexture.specular_texture`. It is written only where an ink
  splat is visible, as the other passes; elsewhere, and for matte ink, it is
  transparent black. Roles without an entry are matte. The CLI writes it as
  `<prefix>_specular.png`. A game can light a rendered sheet from the `normal` (screen
  space) and `specular` passes; see "Relighting" in `docs/godot.md`.
- Lighting: diffuse light is scaled by `1 - metallic`, and each light adds a
  Blinn-Phong highlight in the specular colour (linear, `mix(0.04, role colour,
  metallic) * (1 - roughness)`) towards the camera: `color * irradiance * max(0, n . h)^e / pi`
  with `h` the unit half vector of the light and camera directions (in the view's
  turned space), and exponent `e = 2 + round((1 - roughness)^2 * 126)`, from 2 to 128,
  computed by repeated squaring. The highlight is added in linear light, after the
  flecks, and is not banded by `lighting.steps`. A matte, non-metal surface adds
  nothing, so it renders as without an entry.

### Section outlines

```json
"part_outlines": { "blade": {"color": [255, 255, 255], "px": 1}, "base": null },
"role_outlines": { "style": {"color": [200, 40, 40]} },
"separation": { "by": "part", "color": [10, 8, 12], "px": 1 }
```

Every part has a halo from `outline` and `outline_px`. A `part_outlines` entry
overrides that part's halo: `color` and `px` (1 to 64) are each optional and
default to the global ones, and `null` removes the halo. A `role_outlines` entry
does the same for the ink of one role, which splits a part into sections by role.
A part's entry beats role entries, which beat the global outline. When `outline` is
`null` an entry still needs a `color` to draw anything. Halos are drawn behind
their part's ink as before, so a halo between two sections of one part is hidden
by the ink beside it; that is what `separation` is for.

`separation` (missing or `null` is off) draws lines between overlapping sections:
`by` (`part` default, or `role`), `color` (default the default outline colour) and
`px` (1 to 16, default 1). An ink pixel within `px` pixels (a square reach) of a
visible pixel of a different section that lies behind it (farther from the camera)
takes `color`, inside the nearer section's ink. Sections that do not overlap on
screen get no line. Lines are drawn after ASCII texturing. Halo and separation
pixels stay out of the auxiliary passes, and separation changes only the colour
image.

## Tilted cameras and directions (1.6.0+)

These fields need `format_version` 1.6.0 or later. A scene that sets none of them
renders exactly as before.

`camera.kind: "tilt"` looks down at the scene from any height. The camera stands on +X,
raised above the floor, with +Y to the right, so a model that faces +X looks at the
viewer. `ground` (0.5; 0 to 1) is how tall a floor tile looks as a share of its width, and
`height` (0 to 1) the same for an upright tile. Without `height` it is
`sqrt(1 - ground²)`, a true orthographic view. Setting both to 1 gives the oblique view of
classic role-playing games, where floors and walls both keep their full size; `ground` 0
is the `front` camera. A point lands at `x = tile_px · y`, `y = tile_px · (ground · x - height · z)`
in the turned space, screen y pointing down.

Without `lighting`, a tilted camera shades by face like the iso one: tops at full colour,
walls that face the viewer or the left times `look.left_shade`, walls that face the right (normal
`y > x / 2`) times `look.right_shade`.

`camera.turn` `{"step": s, "of": n}` turns the scene counter-clockwise about +Z by `s/n` of a
full turn, with `n` 4, 8 or 16. It works on every camera and replaces `rotation_steps`. On a tilted
camera the eight steps show a model facing down, down-right, right, up-right, up, up-left, left and
down-left.

On a tilted camera, or with a turn that is not a whole quarter, a cell covers every splat whose
centre lies inside its projected cube, in place of the one splat its own centre snaps to, which would
leave pinholes. Centres are sampled `2^-16` of a splat towards the left and `5 · 2^-19` upwards, so a centre on
the edge between two cells always has an owner. `snap` plays no part in these views.

## Drawing order (1.6.0+)

`sort` sets what is drawn over what. `part` (the default) draws whole parts back to front by their
mean depth. `splat` orders every splat of the scene by its own depth, so a large floor no longer
covers what stands on it. A halo then never covers its own part, and covers another only where
that is clearly farther away (by more than `1 + outline_px / splat_px` cells, or splats where those are larger), so there is no line where
two parts touch.

## Palette lock (1.6.0+)

`palette_lock` `{"colors": [...], "dither": "none"|"ordered", "strength": 1}` limits the finished colour
image to 1 to 256 colours. It runs last, so halos, separation lines and characters are included;
`quantize` changes ink only. The other passes do not change. Each pixel takes the nearest
colour by squared RGB distance, the first one on ties. With `ordered`, two colours alternate in a 4x4
pattern where their mix is nearer. For the nearest colour `a` and another colour `b`, `t` is the position
of the pixel's colour `c` along `a` to `b`, limited to 0 to 0.5, and the error is
`|c - (a + t(b - a))|² + t(1 - t)(3l²/8 + h²/2)`: `l` is the difference in brightness between `a` and `b`,
`(77r + 150g + 29b) / 256`, and `h²` the squared length of `b - a` less `l` in each channel, so contrasting hues
rarely mix. The `b` with the lowest error is mixed in where the pattern's threshold is below `t · strength`.
The pixel stays `a` if no error is below `|c - a|²`. A `b` is left out if another colour `p` lies between the two,
`(a - p)·(b - p) < 0`. The pattern lies on the splat grid through the scene origin, so it keeps
its place from frame to frame.

## Compatibility

New optional fields may be introduced in minor versions. Readers must accept
any `1.x.y` version, reject other major versions, reject malformed array
lengths and indices, and return diagnostics rather than silently changing the
requested topology mode.

