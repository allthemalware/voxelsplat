"""Render the sprites for the Godot demo: a stone hall, the Fox walking, the Mage casting
a fireball at a training dummy, the fireball and its explosion.

Every sprite is exported with flat colour (no baked shading) and a screen-space normal
map, so Godot's 2D lights do all of the shading. Needs Blender 4.4 or newer with the
extension installed, Fox.glb (see examples/fox_demo.py) and Mage.glb (see
examples/mage_demo.py). From the repository:

    blender --background --python-exit-code 1 --python examples/godot_demo/make_assets.py -- Fox.glb Mage.glb

It writes each sprite sheet with its _normal.png map and .json sidecar to
examples/godot_demo/assets/, and mage_release.json, which says when and where the wand
lets the fireball go. The Fox is rendered facing each way rather than mirrored in Godot,
since mirroring a sprite would need its normal map's red channel flipped too.

Parts of one render are layered whole, by depth, which suits a character made of rigid
parts but would let a big floor cover whatever stands on it. So the floor, walls, dais
and stairs are one closed mesh, whose splats sort among themselves, and each pillar
standing free in the hall is a sprite of its own for Godot to sort, as a game would.
"""

import json
import math
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Matrix

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import fox_demo  # noqa: E402
import mage_demo  # noqa: E402

FOX_LENGTH = 2.0        # nose to tail in tiles
MAGE_HEIGHT = 2.5       # hat included, in tiles
DUMMY = (12.5, 2.5)     # where the training dummy stands, in tiles
FIRE = {"fire": (235, 110, 35), "ember": (170, 40, 20)}
FIREBALL_FRAMES = 12    # one loop of the flames
FIREBALL_SIZE = 1.5     # how much bigger than the sizes in fireball() it is drawn
EXPLOSION_FRAMES = 16
EXPLOSION_SIZE = 1.6
SMALLEST = 0.03         # flame blobs smaller than this, in tiles, are hidden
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


def dummy_blocks():
    """A training dummy in blocks of 1/16 tile: a foot, a post, a crossbar for arms and
    a straw body and head, facing the Mage to the west."""
    x0, y0 = (round(c * 16) for c in DUMMY)
    parts = [("rust", (-5, -5, 0), (5, 5, 2)), ("rust", (-2, -2, 2), (2, 2, 24)),
             ("rust", (-2, -8, 16), (2, 8, 18)), ("bone", (-4, -3, 10), (4, 3, 20)),
             ("bone", (-3, -3, 21), (3, 3, 27))]
    blocks = {}
    for role, low, high in parts:  # later parts cover earlier ones where they meet
        for i in range(low[0], high[0]):
            for j in range(low[1], high[1]):
                for k in range(low[2], high[2]):
                    blocks[(x0 + i, y0 + j, k)] = role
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


def surface(name, blocks, collection, size=(1 / SUB, 1 / SUB, UNIT)):
    """One closed mesh around a set of blocks, each `size` tiles, a material slot per role."""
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
                    vertices.append(tuple(key[k] * size[k] for k in range(3)))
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


def blob(name, role, collection):
    """An icosphere whose radius, in tiles, is the value of its shape key. Growing it with
    a shape key rather than the object's scale keeps its voxels the scene's size, as
    voxelsplat measures voxels in each object's own units."""
    mesh = bpy.data.meshes.new(name)
    sphere = bmesh.new()
    bmesh.ops.create_icosphere(sphere, subdivisions=2, radius=0.01)
    sphere.to_mesh(mesh)
    sphere.free()
    obj = bpy.data.objects.new(name, mesh)
    obj["voxelsplat_role"] = role
    collection.objects.link(obj)
    obj.shape_key_add(name="Basis")
    radius = obj.shape_key_add(name="Radius", from_mix=False)
    for point in radius.data:
        point.co = point.co.normalized()
    return obj, radius


def key(blob, frame, location, radius, size):
    """Key a blob's place and radius at a frame, both scaled by `size`; a blob too small
    to see is hidden."""
    obj, shape = blob
    radius *= size
    obj.location, shape.value = [c * size for c in location], max(radius, 0.0)
    obj.hide_viewport = radius < SMALLEST
    obj.keyframe_insert("location", frame=frame)
    shape.keyframe_insert("value", frame=frame)
    obj.keyframe_insert("hide_viewport", frame=frame)


def fireball(collection, size=FIREBALL_SIZE):
    """A looping fireball flying towards +X: a hot core, flames swirling round it and a
    trail of blobs streaming back, yellow near the core, then orange, then red."""
    core = blob("core", "emissive", collection)
    swirl = [blob(f"swirl{i}", "candle_amber", collection) for i in range(5)]
    # (role, where its stretch of the trail starts and ends, 0 at the core, blobs)
    bands = [("candle_amber", 0.0, 0.35, 5), ("fire", 0.25, 0.65, 6), ("ember", 0.55, 1.0, 6)]
    trail = [(blob(f"{role}{i}", role, collection), start, end, i / count)
             for role, start, end, count in bands for i in range(count)]
    for frame in range(FIREBALL_FRAMES):
        t = frame / FIREBALL_FRAMES
        key(core, frame, (0.0, 0.0, 0.0), 0.17 * (1 + 0.08 * math.sin(4 * math.pi * t)), size)
        for i, part in enumerate(swirl):
            angle = 2 * math.pi * (i / len(swirl) + t)
            key(part, frame, (-0.04, 0.11 * math.cos(angle), 0.11 * math.sin(angle)), 0.12, size)
        for part, start, end, phase in trail:
            back = start + (end - start) * ((t + phase) % 1.0)
            wobble = 2 * math.pi * (3.7 * phase + 1.5 * back)
            key(part, frame, (-0.1 - 0.8 * back, 0.09 * math.sin(wobble), 0.09 * math.cos(wobble) + 0.06 * back),
                0.16 * (1 - back) + 0.03, size)


def explosion(collection, size=EXPLOSION_SIZE):
    """A burst: a white-hot flash, fire flung outwards and smoke rising as it fades."""
    flash = blob("flash", "emissive", collection)
    count = 12
    # Directions spread evenly over a sphere, along a golden spiral.
    directions = []
    for i in range(count):
        z = 1 - 2 * (i + 0.5) / count
        angle = i * math.pi * (3 - math.sqrt(5))
        ring = math.sqrt(1 - z * z)
        directions.append((ring * math.cos(angle), ring * math.sin(angle), z))
    burst = [(blob(f"burst{i}", "candle_amber" if i % 2 else "fire", collection), d)
             for i, d in enumerate(directions)]
    smoke = [(blob(f"smoke{i}", "ash" if i % 2 else "pitch", collection),
              (math.cos(i * 2.1), math.sin(i * 2.1))) for i in range(6)]
    for frame in range(EXPLOSION_FRAMES):
        t = frame / (EXPLOSION_FRAMES - 1)
        glow = min(t / 0.55, 1.0)
        key(flash, frame, (0.0, 0.0, 0.0), 0.45 * math.sin(math.pi * glow) + 0.15 * (1 - glow), size)
        reach = 0.9 * (1 - (1 - t) ** 2)
        for part, (dx, dy, dz) in burst:
            key(part, frame, (reach * dx, reach * dy, reach * dz), 0.2 * (1 - t) ** 1.5, size)
        rise = max(0.0, (t - 0.2) / 0.8)
        for part, (dx, dy) in smoke:
            spread = 0.3 + 0.4 * rise
            key(part, frame, (spread * dx, spread * dy, 0.2 + 0.9 * rise), 0.22 * math.sin(math.pi * rise), size)


def export(collection, output, palette, voxel_size=fox_demo.VOXEL, outline=True):
    """Export the scene frame range of one collection, flat-coloured with screen normals."""
    settings = bpy.context.scene.voxelsplat_settings
    settings.collection = collection
    settings.voxel_size = voxel_size
    settings.outline = outline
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


def mage(model, out):
    """The Mage idling and casting, facing east, and when and where its wand lets go."""
    rig, collection, roles = mage_demo.load_mage(model, MAGE_HEIGHT)
    voxel = fox_demo.VOXEL / rig.matrix_world.to_scale().z
    for action, name in (("Idle", "mage_idle"), ("Spellcast_Shoot", "mage_cast")):
        mage_demo.set_action(rig, action)
        export(collection, out / f"{name}.png", roles, voxel)
    # The wand's tip is the far end of its long axis; the spell leaves it where the cast
    # thrusts it furthest forward.
    wand = bpy.data.objects["1H_Wand"]
    tip = max(wand.data.vertices, key=lambda v: v.co.z).co.copy()
    scene = bpy.context.scene
    tips = []
    for frame in range(scene.frame_start, scene.frame_end + 1):
        scene.frame_set(frame)
        tips.append(wand.matrix_world @ tip)
    release = max(range(len(tips)), key=lambda n: tips[n].x)
    (out / "mage_release.json").write_text(json.dumps(
        {"release_frame": release, "tip": [round(c, 4) for c in tips[release]]}, indent=2) + "\n")


def spells(out):
    scene = bpy.context.scene
    for name, build, frames in (("fireball", fireball, FIREBALL_FRAMES), ("explosion", explosion, EXPLOSION_FRAMES)):
        collection = bpy.data.collections.new(name)
        scene.collection.children.link(collection)
        build(collection)
        scene.frame_start, scene.frame_end = 0, frames - 1
        # Fire has no dark outline; it is drawn as a light.
        export(collection, out / f"{name}.png", FIRE, outline=False)


def main():
    fox_model, mage_model = (Path(arg).resolve() for arg in sys.argv[sys.argv.index("--") + 1:][:2])
    out = HERE / "assets"
    out.mkdir(exist_ok=True)
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.voxelsplat")
    fox_demo.LENGTH = FOX_LENGTH
    rig, fox = fox_demo.load_fox(fox_model)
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
    collection = bpy.data.collections.new("dummy")
    scene.collection.children.link(collection)
    surface("dummy", dummy_blocks(), collection, (1 / 16, 1 / 16, 1 / 16))
    export(collection, out / "dummy.png", {})

    spells(out)
    mage(mage_model, out)  # last: loading the Mage clears the scene


if __name__ == "__main__":
    main()
