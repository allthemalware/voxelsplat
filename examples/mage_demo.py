"""Render KayKit's Mage idling, walking and casting a spell, Blender beside voxelsplat.

The Mage, from Kay Lousberg's Adventurers character pack (CC0), is a stylised fantasy
character made of skinned body parts with a hat, a cape and props on its hands. Its
colours come from one texture with shading baked in, so the colours its faces use are
grouped into a dozen roles. It needs Blender 4.4 or newer with the extension installed
and ImageMagick 7 on the PATH. Get Mage.glb from
https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0
(addons/kaykit_character_pack_adventures/Characters/gltf/Mage.glb) and run:

    blender --background --python-exit-code 1 --python examples/mage_demo.py -- Mage.glb out/

It writes out/mage_compared.gif.
"""

import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Matrix

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fox_demo import MARGIN, ZOOM, blender_frames, magick, titled  # noqa: E402

HEIGHT = 6.0            # the Mage's height in tiles, hat included
VOXEL = 1 / 16
ROLES = 12              # colours the texture is reduced to
# Props the Mage carries in its file; it holds the wand and the closed book.
LEFT_OUT = ("2H_Staff", "Spellbook_open", "Icosphere")
ACTIONS = ["Idle", "Walking_A", "Spellcast_Shoot"]


def face_colours(objects, image):
    """Each face's texture colour at its UV centre, as {(object, face index): rgb}."""
    pixels, (width, height) = image.pixels[:], image.size
    colours = {}
    for obj in objects:
        uv = obj.data.uv_layers.active.data
        for face in obj.data.polygons:
            u, v = (sum(uv[i].uv[k] for i in face.loop_indices) / face.loop_total for k in (0, 1))
            at = (int(v * height) % height * width + int(u * width) % width) * 4
            colours[obj.name, face.index] = tuple(c * 255 for c in pixels[at:at + 3]), face.area
    return colours


def palette(colours, count):
    """`count` colours for a set of weighted colours: k-means weighted by face area,
    started from the colours farthest from each other, so the result is repeatable."""
    weights = {}
    for colour, area in colours.values():
        key = tuple(round(c) for c in colour)
        weights[key] = weights.get(key, 0.0) + area
    points = sorted(weights)
    centres = [max(points, key=lambda p: weights[p])]
    while len(centres) < count:
        centres.append(max(points, key=lambda p: min(math.dist(p, c) for c in centres)))
    for _ in range(30):
        groups = [[] for _ in centres]
        for p in points:
            groups[min(range(len(centres)), key=lambda i: math.dist(p, centres[i]))].append(p)
        centres = [tuple(sum(p[k] * weights[p] for p in group) / sum(weights[p] for p in group)
                         for k in range(3)) if group else centre
                   for group, centre in zip(groups, centres)]
    return [tuple(round(c) for c in centre) for centre in centres]


def load_mage(path, height=HEIGHT):
    """Import the Mage `height` tiles tall facing +X, its colours as material roles.
    Returns the rig, the collection holding the Mage and {role: colour}."""
    for obj in list(bpy.data.objects):  # hidden ones too, which select-and-delete skips
        bpy.data.objects.remove(obj)
    bpy.context.scene.render.fps = 24
    bpy.ops.import_scene.gltf(filepath=str(path))
    for name in LEFT_OUT:
        bpy.data.objects.remove(bpy.data.objects[name])
    rig = next(obj for obj in bpy.data.objects if obj.type == "ARMATURE")
    meshes = [obj for obj in bpy.data.objects if obj.type == "MESH"]
    bpy.context.view_layer.update()
    top = max((obj.matrix_world @ v.co).z for obj in meshes for v in obj.data.vertices)
    # Turn it from facing -Y to +X and size it. The glTF importer gives objects
    # quaternion rotation, so set the rig's matrix rather than its Euler angles.
    rig.matrix_world = Matrix.Rotation(math.pi / 2, 4, "Z") @ Matrix.Scale(height / top, 4) @ rig.matrix_world
    bpy.context.view_layer.update()

    colours = face_colours(meshes, bpy.data.images["mage_texture"])
    roles = {f"mage_{n:02d}": colour for n, colour in enumerate(palette(colours, ROLES))}
    # Copies of the textured material, so Blender still renders the texture while
    # voxelsplat reads each copy's role.
    textured = bpy.data.materials["mage_texture"]
    materials = []
    for role in roles:
        material = textured.copy()
        material.name, material["voxelsplat_role"] = role, role
        materials.append(material)
    for obj in meshes:
        first = len(obj.data.materials)
        for material in materials:
            obj.data.materials.append(material)
        for face in obj.data.polygons:
            colour, _ = colours[obj.name, face.index]
            face.material_index = first + min(
                range(len(roles)), key=lambda i: math.dist(colour, list(roles.values())[i]))
    collection = meshes[0].users_collection[0]
    return rig, collection, roles


def set_action(rig, name):
    """Make an action current and set the frame range to one loop of it."""
    action = bpy.data.actions[name]
    rig.animation_data_create()
    for track in rig.animation_data.nla_tracks:
        track.mute = True
    rig.animation_data.action = action
    rig.animation_data.action_slot = action.slots[0]
    scene = bpy.context.scene
    scene.frame_start, scene.frame_end = 0, round(action.frame_range[1]) - 1


def export(collection, roles, output, voxel_size=VOXEL):
    settings = bpy.context.scene.voxelsplat_settings
    settings.collection = collection
    settings.voxel_size = voxel_size / bpy.data.objects["Rig"].matrix_world.to_scale().z
    settings.palette.clear()
    for role, colour in roles.items():
        entry = settings.palette.add()
        entry.role, entry.color = role, [c / 255 for c in colour]
    bpy.ops.voxelsplat.export_sprite_sheet(filepath=str(output))
    return json.loads(output.with_suffix(".json").read_text())


def main():
    model, out = (Path(arg).resolve() for arg in sys.argv[sys.argv.index("--") + 1:][:2])
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.voxelsplat")
    rig, collection, roles = load_mage(model)
    sheets = {}
    for action in ACTIONS:
        folder = out / "mage" / action.lower()
        folder.mkdir(parents=True, exist_ok=True)
        set_action(rig, action)
        sheets[action] = folder, export(collection, roles, folder / "sheet.png")
    # One canvas for every action, aligned on the scene origin so the Mage stays put.
    left = max(data["origin"][0] for _, data in sheets.values())
    top = max(data["origin"][1] for _, data in sheets.values())
    right = max(data["frame_size"][0] - data["origin"][0] for _, data in sheets.values())
    bottom = max(data["frame_size"][1] - data["origin"][1] for _, data in sheets.values())
    width, height = left + right + 2 * MARGIN, top + bottom + 2 * MARGIN
    origin = [left + MARGIN, top + MARGIN]
    timed = []
    for action, (folder, data) in sheets.items():
        set_action(rig, action)
        cell_w, cell_h = data["frame_size"]
        shift = [origin[k] - data["origin"][k] for k in (0, 1)]
        for n, reference in enumerate(blender_frames((width, height), origin, 0, folder)):
            splat = folder / f"voxelsplat-{n:04d}.png"
            magick(folder / "sheet.png", "-crop", f"{cell_w}x{cell_h}+{n * cell_w}+0", "+repage",
                   "-background", "none", "-gravity", "northwest",
                   "-extent", f"{width}x{height}-{shift[0]}-{shift[1]}",
                   "-filter", "point", "-resize", f"{ZOOM * 100}%", splat)
            frame = folder / f"pair-{n:04d}.png"
            magick(*titled(reference, f"Blender: {action}"), *titled(splat, "voxelsplat"),
                   "+append", "+repage", frame)
            timed += ["-delay", 5 if len(timed) // 3 % 6 == 5 else 4, frame]
    magick("-loop", 0, *timed, "+dither", "-colors", 128, "-layers", "optimize", out / "mage_compared.gif")


if __name__ == "__main__":
    main()
