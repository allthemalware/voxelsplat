# VoxelSplat scene contract v1

This document defines the first machine-readable exchange format between Blender
and the Rust core. It describes an evaluated, triangulated scene; it is not a
replacement for `.blend` or glTF.

## Conventions

- The file is UTF-8 JSON.
- `format_version` is a semantic version string. Readers reject an unknown major
  version. Writers emit `1.2.0`.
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
  selected palette/render settings, not the mesh.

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
`tile_px` 32, `splat_px` 2, `padding_px` 2, `outline` `[16,14,20]` (`null`
disables halos), `palette` role-colour overrides, `quantize` (list of RGB
colours; ink snaps to the nearest by squared RGB distance, first entry wins
ties, empty disables), and `look` shade/fleck
constants. `look.speckle` selects the speckle hash: `fnv` (default; FNV-1a over
part ID, cell and seed) or `gorecraft`, which reproduces Gorecraft's
`trap_voxels.gd::_speckle` over the cell x, y, z and the part's index in the
`parts` array (the seed and part ID are ignored, so reordering parts changes
flecks). Both are covered by test vectors.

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
- Determinism: only IEEE binary64 basic operations (no transcendental
  functions or FMA), explicitly ordered iteration, and integer pixel results.
  Output is byte-identical across platforms.

## Compatibility

New optional fields may be introduced in minor versions. Readers must accept
any `1.x.y` version, reject other major versions, reject malformed array
lengths and indices, and return diagnostics rather than silently changing the
requested topology mode.

