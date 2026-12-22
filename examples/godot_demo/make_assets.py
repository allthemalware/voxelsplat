"""Render the sprites for the Godot demo: a stone hall and the Fox walking, shrunk to fit.

Every sprite is exported with flat colour (no baked shading) and a screen-space normal
map, so Godot's 2D lights do all of the shading. Needs Blender 4.4 or newer with the
extension installed, and Fox.glb (see examples/fox_demo.py). From the repository:

    blender --background --python-exit-code 1 --python examples/godot_demo/make_assets.py -- Fox.glb

It writes hall.png, pillar_west.png, pillar_east.png, fox_walk_east.png and
fox_walk_west.png, with their _normal.png maps and .json sidecars, to
examples/godot_demo/assets/. The Fox is rendered facing each way rather than mirrored
in Godot, since mirroring a sprite would need its normal map's red channel flipped too.

Parts of one render are layered whole, by depth, which suits a character made of rigid
parts but would let a big floor cover whatever stands on it. So the floor, walls, dais
and stairs are one closed mesh, whose splats sort among themselves, and each pillar
standing free in the hall is a sprite of its own for Godot to sort, as a game would.
"""

import math
import sys
from pathlib import Path

import bpy
from mathutils import Matrix

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import fox_demo  # noqa: E402

FOX_LENGTH = 2.0        # nose to tail in tiles
# A hall laid out like a dungeon map, one character per tile, north at the top.
# '#' is wall (a pillar when it stands alone inside), '.' floor. ELEVATION gives each
# tile's floor level, STAIRS climb north, DECK is a bridge at level 2 and DOORS fill
# gaps in the walls.
ROWS = [
    "#.#####.#####.#",
    "#.............#",
    "#.............#",
    "#.............#",
    "#.............#",
    "#.............#",
    "#.............#",
    "#.............#",
    "#....#...#....#",
    "#.............#",
    "..............#",
    "#.............#",
    "#######.#######",
]
ELEVATION = [
    "020000000000020",
    "022222202222220",
    "022222202222220",
    "011000000000110",
    "000000000000000",
    "000000000000000",
    "000000000000000",
    "000000000000000",
    "000000000000000",
    "000000000000000",
    "000000000000000",
    "000000000000000",
    "000000000000000",
]
STAIRS = [(1, 3), (2, 3), (12, 3), (13, 3), (1, 4), (2, 4), (12, 4), (13, 4)]
DECK = [(7, 1), (7, 2)]
DOORS = {(7, 12): "closed", (0, 10): "blocked", (1, 0): "blocked", (13, 0): "blocked",
         (7, 2): "closed", (7, 0): "blocked"}
WIDTH, DEPTH = len(ROWS[0]), len(ROWS)

SUB = 2                 # blocks across a tile
UNIT = 1 / 8            # block height in tiles
LEVEL = 4               # blocks per floor level
BASE = -2               # the floor slab's underside, in blocks
WALL = 24               # back wall and pillar height, in blocks
LOW_WALL = 2            # the near walls are cut down so the hall stays in view
DOOR = 16
ROLES = {"floor": "ash", "wall": "pitch", "stairs": "bone", "deck": "rust",
         "closed": "copper", "blocked": "rust", "pillar": "bone"}


def world(col, row):
    """A map tile's south-west corner in Blender units. The iso camera looks from +X -Y,
    so north and west, the map's top and left, are the far sides of the hall."""
    return col, DEPTH - 1 - row


def hall_blocks():
    """{(i, j, k): role} for the hall, in blocks of 1/SUB tile by UNIT tiles."""
    blocks = {}

    def fill(col, row, halves, bottom, top, role):
        x, y = world(col, row)
        for hx, hy in halves:
            for k in range(bottom, top):
                blocks[(x * SUB + hx, y * SUB + hy, k)] = role

    whole = [(hx, hy) for hx in range(SUB) for hy in range(SUB)]
    for row, line in enumerate(ROWS):
        for col, tile in enumerate(line):
            floor = int(ELEVATION[row][col]) * LEVEL
            near = row == DEPTH - 1 or col == WIDTH - 1
            if tile == "#":
                if 0 < row < DEPTH - 1 and 0 < col < WIDTH - 1:
                    fill(col, row, whole, BASE, 0, ROLES["floor"])  # under a pillar
                else:
                    fill(col, row, whole, BASE, LOW_WALL if near else WALL, ROLES["wall"])
                continue
            fill(col, row, whole, BASE, floor, ROLES["floor"])
            if (col, row) in STAIRS:
                north = int(ELEVATION[row - 1][col]) * LEVEL
                for hy in range(SUB):  # one step per half tile, climbing north
                    top = floor + (north - floor) * (hy + 1) // SUB
                    fill(col, row, [(hx, hy) for hx in range(SUB)], floor, top, ROLES["stairs"])
            if (col, row) in DECK:
                fill(col, row, whole, 2 * LEVEL - 1, 2 * LEVEL, ROLES["deck"])
            state = DOORS.get((col, row))
            if state:
                # A slab on the outer half of the gap, below any bridge over it.
                if col == 0:
                    halves = [(0, hy) for hy in range(SUB)]
                elif col == WIDTH - 1:
                    halves = [(SUB - 1, hy) for hy in range(SUB)]
                elif row < DEPTH // 2:
                    halves = [(hx, SUB - 1) for hx in range(SUB)]
                else:
                    halves = [(hx, 0) for hx in range(SUB)]
                top = floor + (LOW_WALL + 1 if near else DOOR)
                if (col, row) in DECK:
                    top = min(top, 2 * LEVEL - 1)
                fill(col, row, halves, floor, top, ROLES[state])
    return blocks


def pillar_blocks(col, row):
    x, y = world(col, row)
    return {(x * SUB + hx, y * SUB + hy, k): ROLES["pillar"]
            for hx in range(SUB) for hy in range(SUB) for k in range(0, WALL)}


FACES = [  # (direction, corners of the face on the block's unit cube, outward winding)
    ((1, 0, 0), [(1, 0, 0), (1, 1, 0), (1, 1, 1), (1, 0, 1)]),
    ((-1, 0, 0), [(0, 0, 0), (0, 0, 1), (0, 1, 1), (0, 1, 0)]),
    ((0, 1, 0), [(0, 1, 0), (0, 1, 1), (1, 1, 1), (1, 1, 0)]),
    ((0, -1, 0), [(0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1)]),
    ((0, 0, 1), [(0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)]),
    ((0, 0, -1), [(0, 0, 0), (0, 1, 0), (1, 1, 0), (1, 0, 0)]),
]


def surface(name, blocks, collection):
    """One closed mesh around a set of blocks, a material slot per role."""
    vertices, index, faces, roles = [], {}, [], []
    for (i, j, k), role in sorted(blocks.items()):
        for (dx, dy, dz), corners in FACES:
            if (i + dx, j + dy, k + dz) in blocks:
                continue
            face = []
            for cx, cy, cz in corners:
                key = (i + cx, j + cy, k + cz)
                if key not in index:
                    index[key] = len(vertices)
                    vertices.append((key[0] / SUB, key[1] / SUB, key[2] * UNIT))
                face.append(index[key])
            faces.append(face)
            roles.append(role)
    edges = {}
    for face in faces:
        for a, b in zip(face, face[1:] + face[:1]):
            edges[min(a, b), max(a, b)] = edges.get((min(a, b), max(a, b)), 0) + 1
    assert all(count == 2 for count in edges.values()), f"{name} is not a closed surface"
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(vertices, [], faces)
    slots = sorted(set(roles))
    for role in slots:
        material = bpy.data.materials.new(f"{name}_{role}")
        material["voxelsplat_role"] = role
        mesh.materials.append(material)
    for polygon, role in zip(mesh.polygons, roles):
        polygon.material_index = slots.index(role)
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    collection.objects.link(obj)
    return obj


def export(collection, output, palette):
    """Export the scene frame range of one collection, flat-coloured with screen normals."""
    settings = bpy.context.scene.voxelsplat_settings
    settings.collection = collection
    settings.voxel_size = fox_demo.VOXEL
    settings.export_passes, settings.normal_space = True, "screen"
    # No lights and a white ambient light give every face its plain role colour.
    settings.use_lights, settings.light_ambient = True, 1.0
    settings.palette.clear()
    for role, colour in palette.items():
        entry = settings.palette.add()
        entry.role, entry.color = role, [c / 255 for c in colour]
    bpy.ops.voxelsplat.export_sprite_sheet(filepath=str(output))
    for unused in ("depth", "id", "emission"):  # the demo needs colour and normals only
        output.with_name(f"{output.stem}_{unused}.png").unlink()


def main():
    model = Path(sys.argv[sys.argv.index("--") + 1]).resolve()
    out = HERE / "assets"
    out.mkdir(exist_ok=True)
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.voxelsplat")
    fox_demo.LENGTH = FOX_LENGTH
    rig, fox = fox_demo.load_fox(model)
    scene = bpy.context.scene

    fox_collection = bpy.data.collections.new("Fox")
    scene.collection.children.link(fox_collection)
    for obj in (rig, fox):
        for owner in list(obj.users_collection):
            owner.objects.unlink(obj)
        fox_collection.objects.link(obj)
    fox_demo.set_action(rig, "Walk")
    for heading, turn in (("east", 0.0), ("west", math.pi)):
        # The glTF importer gives the rig quaternion rotation, so turn its matrix.
        rig.matrix_world = Matrix.Rotation(turn, 4, "Z")
        export(fox_collection, out / f"fox_walk_{heading}.png", fox_demo.COLOURS)

    scene.frame_start = scene.frame_end = 0
    pillars = [(col, row) for row, line in enumerate(ROWS) for col, tile in enumerate(line)
               if tile == "#" and 0 < row < DEPTH - 1 and 0 < col < WIDTH - 1]
    sprites = {"hall": hall_blocks()}
    for (col, row), side in zip(sorted(pillars), ("west", "east")):
        sprites[f"pillar_{side}"] = pillar_blocks(col, row)
    for name, blocks in sprites.items():
        collection = bpy.data.collections.new(name)
        scene.collection.children.link(collection)
        surface(name, blocks, collection)
        export(collection, out / f"{name}.png", {})


if __name__ == "__main__":
    main()
