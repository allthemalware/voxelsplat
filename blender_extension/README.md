# VoxelSplat Blender Extension

VoxelSplat exports evaluated Blender mesh collections to the VoxelSplat 1.2
scene contract and renders previews or PNG sprite sheets with the native CPU
renderer. The initial package targets Blender 4.2+ on Linux x64.

## Build and install

Build the Rust FFI library and provide `python/voxelsplat_native.py` at the
repository root, then run:

```sh
python3 blender_extension/build.py
# Or use target/release/libvoxelsplat_ffi.so when both builds exist:
python3 blender_extension/build.py --release
# Separate archives by platform:
python3 blender_extension/build.py --split-platforms
```

The script bundles the Python bridge and `.so` under the extension package and
creates an archive in `blender_extension/dist/`. In Blender, install that ZIP
from Preferences → Get Extensions → Install from Disk, then enable **VoxelSplat**.
The source package can be validated with:

```sh
blender --command extension validate blender_extension/voxelsplat
```

## Workflow

1. In the 3D Viewport's **VoxelSplat** sidebar tab, select an export collection.
   Meshes in nested collections are included; hidden or excluded meshes are not.
2. Set voxel size, origin, seed, topology policy, camera, rotation, splat size,
   and outline.
3. Run **Validate** to check stable IDs, finite geometry, scale diagnostics,
   contract data, and native validation.
4. Use **Render Preview** to render the current frame to the `VoxelSplat Preview`
   image datablock, **Export PNG** for a single-frame render, or **Export Sprite
   Sheet** to render the scene's inclusive start-to-end frame range and write a
   matching `.json` sidecar.

The sidecar stores frame count, padded cell dimensions, FPS, grid settings, and
per-frame offsets. Frames are centered in cells sized to the largest rendered
frame. The original Blender frame is restored after sprite export.

Sprite sheet export shows a progress bar and status-bar text, and Esc cancels
it. The preview image is stored as Non-Color so Blender's view transform (for
example AgX) does not wash out the palette; exported PNGs are unaffected.

## Conventions and limitations

- One Blender unit equals one tile; axes are right-handed, +X forward, +Y left,
  +Z up. No axis conversion is applied.
- Each mesh object is one rigid part. Set the custom object properties
  `voxelsplat_id` (stable unique identifier), `voxelsplat_role` (semantic role),
  and optionally `voxelsplat_strike` (boolean). Supported standard roles are
  `bone`, `ash`, `rust`, `pitch`, `copper`, `frost`, `spark`, `blood`,
  `candle_amber`, `moss_green`, `water_blue`, `style`, and `custom`.
- If no object role is set, one unambiguous `voxelsplat_role` material property
  is used as the part role; otherwise it defaults to `ash`. Each triangle uses
  its material slot's `voxelsplat_role`, falling back to the part role when the
  slot has no role. Contract 1.2 stores distinct non-default roles in
  `mesh.role_table` (first-appearance order) and one `mesh.triangle_roles`
  index per triangle (`0` means the part role). Both fields are omitted when all
  triangles use the part role.
- Parent relationships are retained only when the parent mesh is exported.
  Root transforms are world-space; child transforms are object-to-parent,
  row-major. Mesh coordinates are evaluated, triangulated, and object-local.
- Non-unit scale is reported but not automatically applied. Non-finite mesh or
  transform coordinates and duplicate IDs block export. Without explicit IDs,
  sanitized object names are used, so rename carefully if IDs must remain stable.
- Blender's general animation evaluation is sampled frame-by-frame; this is not
  an action/NLA baking or skeletal animation exporter. The bundled native
  library currently targets Linux x64.
