# VoxelSplat authoring conventions

These are the initial rigid-part conventions enforced by the Blender extension.
They are deliberately narrower than Blender's full animation model.

## Export root

- The artist chooses one export collection. Only mesh objects in that collection
  and its descendants are exported.
- Hidden objects and objects excluded from the view layer are not exported.
- Each mesh object is one rigid part. A part may parent another part only within
  the export collection.
- Every part must have a unique stable export ID. The initial UI proposes a
  sanitized name, but the ID is stored independently from Blender's display
  name.

## Axes, units, and pivots

- One Blender unit equals one game tile.
- +X is forward, +Y is left, and +Z is up.
- Root parts are positioned in scene space. Child parts use a transform relative
  to their exported parent.
- An object's Blender origin is its rigid pivot. The extension reports non-unit
  object scale and requires the user to apply it or accept a recorded export
  transform.
- The grid origin and voxel size belong to the export profile, not to an
  individual object.

## Materials and roles

Material slots are assigned semantic roles. These have built-in colours:
`bone`, `ash`, `rust`, `pitch`, `copper`, `frost`, `spark`, `blood`,
`candle_amber`, `moss_green`, `water_blue`, `emissive`, and `style`. Other
names, such as `custom`, are allowed but render grey unless the render palette
gives them a colour; the extension warns about them on Validate.

The extension exports one role per material slot as per-triangle roles (contract
1.2), falling back to the part's role for slots without one.

## Topology

- `surface` exports conservative shell occupancy and accepts open cards.
- `solid_required` rejects meshes with open or non-manifold edges (vertices are
  welded by exact position first). Fill is a flood fill from outside, so
  self-intersections and inverted normals still fill correctly.
- `solid_fallback` fills clean meshes and otherwise produces surface occupancy
  with a `fell_back` diagnostic.

Warnings (never errors): degenerate triangles, loose vertices, inconsistent
orientation and negative signed volume. Non-finite coordinates are rejected by
contract validation.

## Animation

The initial release samples one selected action or NLA track into explicit
frames at the export FPS. It evaluates Blender's dependency graph for every
sample and exports rigid-part transforms plus evaluated mesh geometry.

A `strike` flag identifies impact parts for later readability checks. It is
descriptive metadata; it never changes transform or voxelization behavior.

