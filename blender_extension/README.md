# VoxelSplat Blender Extension

VoxelSplat exports evaluated Blender mesh collections to the VoxelSplat 1.4
scene contract and renders previews or PNG sprite sheets with the native CPU
renderer. It needs Blender 4.2 or newer.

## Install

Download the archive for your platform from the project's releases page
(`voxelsplat-<version>-linux_x64.zip`, `-macos_arm64.zip` or `-windows_x64.zip`).
In Blender, open Preferences → Get Extensions → Install from Disk, choose the
ZIP, then enable **VoxelSplat**. Each archive holds the native renderer for one
platform.

Linux builds are tested in Blender 4.2 and the newest Blender release on every
change. The macOS and Windows builds pass the renderer and Python bridge tests
but are not yet tested inside Blender.

## Build from source

Build the native library, then package it with the add-on for the current
platform:

```sh
cargo build --release -p voxelsplat-ffi
python3 blender_extension/build.py            # writes blender_extension/dist/voxelsplat-<version>-<platform>.zip
python3 blender_extension/build.py --debug    # bundles target/debug instead
```

The script copies the library and the Python bridge (`python/voxelsplat_native.py`)
into the add-on package, so the source tree can also be used directly for the
smoke test. The archive is byte-identical for the same inputs and does not
need Blender to build. Check it with:

```sh
blender --command extension validate blender_extension/dist/voxelsplat-*.zip
blender --background --factory-startup --python-exit-code 1 --python blender_extension/tests/blender_smoke.py
```

## Workflow

1. In the 3D Viewport's **VoxelSplat** sidebar tab, select an export collection.
   Meshes in nested collections are included; hidden or excluded meshes are not.
2. Set voxel size, origin, seed, topology policy, camera, rotation, splat size,
   outline, and snap. **Snap: Stable**, the default, suits animation: halves always
   round the same way, so parts moved by whole splats shift exactly, rotation noise
   cannot flip splats, and there is no seam through the scene origin. **Nearest**
   is the original rounding rule. **Outline Pixels** sets how far the outline
   reaches past each splat; 0 matches the splat size, and fewer pixels than a splat
   give a thin outline.
   **Scene Lights** shades the splats from the scene's visible lights (suns as
   suns; point, spot and area lights as points) instead of the fixed top, left and
   right shades, with **Ambient** light on every face and **Light Steps** to band
   the light for a stylised look. Lighting works in linear light, as Blender does.
   **ASCII** redraws the ink as characters, one per square cell of **Character
   Size** splats (1 is one character per splat), picked by brightness from a ramp
   of **Characters** (or a **Custom** ramp, darkest first) and drawn in the cell's
   colour. **Background** fills each cell behind its character with a darker shade
   of that colour; without it the gaps between strokes are transparent. **Dither**
   smooths bands of one character. Outlines and the silhouette stay as they are.
   The **Palette** sub-panel sets role colours: each entry maps a role name to a
   colour and overrides the built-in colour of that role. **Add Grey Roles** adds
   an entry for every role in the collection that has no colour yet.
3. Run **Validate** to check stable IDs, finite geometry, scale diagnostics,
   contract data, and native validation.
4. Use **Render Preview** to render the current frame to the `VoxelSplat Preview`
   image datablock, **Export PNG** for a single-frame render, or **Export Sprite
   Sheet** to render the scene's inclusive start-to-end frame range and write a
   matching `.json` sidecar.

The sidecar has the fields of [docs/sheet.md](https://github.com/allthemalware/voxelsplat/blob/main/docs/sheet.md),
with the file's name as the name of the clip. It stores the frame count, the cell size (`frame_size`), the scene
origin's pixel position inside every cell (`origin`), FPS, grid settings, and
where each frame's image sits in its cell (`frame_offsets`). Frames are aligned
on the scene origin, so parts that do not move stay still from frame to frame,
and cells are just large enough to hold every frame. The original Blender frame
is restored after sprite export.

Tick **Export Passes** to also write the normal, depth, part ID and emission
images beside an exported PNG or sprite sheet, named like `sheet_normal.png`,
`sheet_depth.png`, `sheet_id.png` and `sheet_emission.png` (the same names as the
command-line tool). Pass sheets line up with the colour sheet and use its
sidecar. A sheet's depth uses one scale for all its frames, so a part keeps its
grey while others move. **Normal Space: Screen** writes the normal images in
screen axes (X right, Y up, Z towards the viewer), the normal map a game engine's
2D lighting expects; flip green for engines using the DirectX convention.

Sprite sheet export shows a progress bar and status-bar text, and Esc cancels
it. The Image Editor shows the preview in the same colours as the exported PNGs,
whatever the scene's view transform (for example AgX).

## Conventions and limitations

- One Blender unit equals one tile; axes are right-handed, +X forward, +Y left,
  +Z up. No axis conversion is applied.
- Each mesh object is one rigid part. Set the custom object properties
  `voxelsplat_id` (stable unique identifier), `voxelsplat_role` (semantic role),
  and optionally `voxelsplat_strike` (boolean). Roles with built-in colours are
  `bone`, `ash`, `rust`, `pitch`, `copper`, `frost`, `spark`, `blood`,
  `candle_amber`, `moss_green`, `water_blue`, `emissive`, and `style`. Any
  other role renders grey unless the **Palette** sub-panel gives it a colour, and
  **Validate** warns about it.
- If no object role is set, one unambiguous `voxelsplat_role` material property
  is used as the part role; otherwise it defaults to `ash`. Each triangle uses
  its material slot's `voxelsplat_role`, falling back to the part role when the
  slot has no role. Contract 1.2 stores distinct non-default roles in
  `mesh.role_table` (first-appearance order) and one `mesh.triangle_roles`
  index per triangle (`0` means the part role). Both fields are omitted when all
  triangles use the part role.
- Parent relationships are retained only when the parent mesh is exported.
  Root transforms are world-space; child transforms are the child's world
  matrix relative to its parent's (including constraints), row-major. Mesh coordinates are evaluated, triangulated, and object-local.
- Non-unit scale is reported but not automatically applied. Non-finite mesh or
  transform coordinates and duplicate IDs block export. Without explicit IDs,
  sanitized object names are used, so rename carefully if IDs must remain stable.
- Blender's general animation evaluation is sampled frame-by-frame; this is not
  an action/NLA baking or skeletal animation exporter.
