"""Render the Khronos Fox twice, with Blender's own renderer and with VoxelSplat.

The Fox is a standard glTF test model, so its shape, colours and motion are known.
Both renders use the same mesh, pose, camera and scale; only the renderer differs.
This makes the pictures in the readme. It needs Blender 4.4 or newer with the extension
installed, and ImageMagick 7 on the PATH. Get Fox.glb from
https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/Fox and run:

    blender --background --python-exit-code 1 --python examples/fox_demo.py -- Fox.glb out/

Add walk, run, views or lit to the end to make only that picture. lit shows the walk
under a key, fill and rim light: Blender, then VoxelSplat with its fixed face shading,
then VoxelSplat shading from the same three lights.
"""

import json
import math
import subprocess
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

LENGTH = 8.0            # nose to tail in Blender units, so in tiles
VOXEL = 1 / 16
TILE_PX = 32            # VoxelSplat's default pixels per tile
ZOOM = 2                # screen pixels per output pixel in the pictures
MARGIN = 8              # output pixels around the fox
BACKGROUND = "#74868b"
FONT = "DejaVu-Sans-Bold"
# The model's texture holds exactly these flat colours, one per triangle.
# Key, fill and rim point lights: (name, position, colour, power in W). The iso camera
# looks from +X -Y, so the key is front left, the fill front right and the rim behind.
THREE_LIGHTS = [("Key", (1.5, -8.5, 8.0), (1.0, 0.75, 0.5), 5000.0),
                ("Fill", (8.5, -1.5, 2.0), (0.3, 0.5, 1.0), 4000.0),
                ("Rim", (-5.0, 5.0, 7.0), (1.0, 1.0, 1.0), 9000.0)]
AMBIENT = 0.1           # world light with the three lights, and VoxelSplat's ambient to match
COLOURS = {"fox_orange": (220, 135, 41), "fox_white": (255, 250, 243),
           "fox_brown": (80, 50, 18), "fox_black": (34, 35, 39)}


def load_fox(path):
    """Import the Fox at LENGTH, facing +X, with its colours as material roles."""
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete()
    bpy.context.scene.render.fps = 24
    bpy.ops.import_scene.gltf(filepath=str(path))
    rig = next(obj for obj in bpy.data.objects if obj.type == "ARMATURE")
    fox = next(obj for obj in bpy.data.objects if obj.type == "MESH" and obj.parent == rig)
    for obj in [obj for obj in bpy.data.objects if obj not in (rig, fox)]:
        bpy.data.objects.remove(obj)

    # Apply the size and heading to the data, as Object > Apply would, because
    # VoxelSplat measures voxels in the object's own units.
    scale = LENGTH / max(fox.dimensions)
    change = Matrix.Rotation(math.pi / 2, 4, "Z") @ Matrix.Scale(scale, 4)
    fox.data.transform(change)
    rig.data.transform(change)
    for action in bpy.data.actions:
        for curve in (c for layer in action.layers for strip in layer.strips
                      for bag in strip.channelbags for c in bag.fcurves):
            if curve.data_path.endswith("location"):
                for key in curve.keyframe_points:
                    for point in (key.co, key.handle_left, key.handle_right):
                        point[1] *= scale

    image = bpy.data.images[0]
    pixels, (width, height) = image.pixels[:], image.size
    uv = fox.data.uv_layers.active.data
    first = len(fox.data.materials)
    for role in COLOURS:
        material = fox.data.materials[0].copy()
        material.name = role
        material["voxelsplat_role"] = role
        fox.data.materials.append(material)
    for face in fox.data.polygons:
        u, v = (sum(uv[i].uv[k] for i in face.loop_indices) / face.loop_total for k in (0, 1))
        at = (int(v * height) % height * width + int(u * width) % width) * 4
        colour = [c * 255 for c in pixels[at:at + 3]]
        face.material_index = first + min(
            range(len(COLOURS)), key=lambda i: math.dist(colour, list(COLOURS.values())[i]))
    return rig, fox


def set_action(rig, name, frames=None):
    """Make an action current and set the frame range to one loop of it, or fewer frames."""
    action = bpy.data.actions[name]
    rig.animation_data_create()
    for track in rig.animation_data.nla_tracks:
        track.mute = True
    rig.animation_data.action = action
    rig.animation_data.action_slot = action.slots[0]
    scene = bpy.context.scene
    # The last key repeats the first, so a loop leaves it out.
    scene.frame_start, scene.frame_end = 0, (frames or round(action.frame_range[1])) - 1


def voxelsplat_sheet(fox, turns, output):
    """Export the frame range with the extension; return its sidecar data."""
    settings = bpy.context.scene.voxelsplat_settings
    settings.collection = fox.users_collection[0]
    settings.voxel_size = VOXEL
    settings.rotation_steps = turns
    if not settings.palette:
        for role, colour in COLOURS.items():
            entry = settings.palette.add()
            entry.role, entry.color = role, [c / 255 for c in colour]
    bpy.ops.voxelsplat.export_sprite_sheet(filepath=str(output))
    return json.loads(output.with_suffix(".json").read_text())


def camera_and_sun():
    """The demo camera and the sun riding on it, made on first use."""
    scene = bpy.context.scene
    camera = scene.camera or bpy.data.objects.new("Camera", bpy.data.cameras.new("Camera"))
    if camera.name not in scene.collection.objects:
        scene.collection.objects.link(camera)
        sun = bpy.data.objects.new("Sun", bpy.data.lights.new("Sun", "SUN"))
        sun.data.energy, sun.data.angle = 2.2, 0.1
        sun.parent = camera
        sun.rotation_euler = (math.radians(-38), math.radians(-28), 0)
        scene.collection.objects.link(sun)
    scene.camera = camera
    return camera, bpy.data.objects["Sun"]


def blender_frames(cell, origin, turns, folder, world=0.55):
    """Render the frame range with Cycles through VoxelSplat's isometric camera."""
    scene = bpy.context.scene
    width, height = cell
    scale = TILE_PX / math.sqrt(2)      # pixels per Blender unit across the view
    back = Matrix.Rotation(-turns * math.pi / 2, 3, "Z")
    toward = back @ Vector((math.sqrt(0.375), -math.sqrt(0.375), 0.5))
    right = back @ Vector((1, 1, 0)).normalized()
    up = toward.cross(right)
    centre = right * ((width / 2 - origin[0]) / scale) + up * ((origin[1] - height / 2) / scale)
    camera, _ = camera_and_sun()
    camera.matrix_world = Matrix.Translation(centre + toward * 40) @ Matrix((right, up, toward)).transposed().to_4x4()
    camera.data.type, camera.data.ortho_scale = "ORTHO", max(width, height) / scale
    scene.world = scene.world or bpy.data.worlds.new("World")
    scene.world.use_nodes = True
    light = scene.world.node_tree.nodes["Background"].inputs
    light["Color"].default_value, light["Strength"].default_value = (1, 1, 1, 1), world
    render = scene.render
    render.engine, scene.cycles.device, scene.cycles.samples = "CYCLES", "CPU", 32
    render.threads_mode, render.threads = "FIXED", 4
    render.film_transparent = True
    render.resolution_x, render.resolution_y, render.resolution_percentage = width * ZOOM, height * ZOOM, 100
    render.image_settings.file_format, render.image_settings.color_mode = "PNG", "RGBA"
    scene.view_settings.view_transform = "Standard"
    render.filepath = str(folder / "blender-")
    bpy.ops.render.render(animation=True)
    return [folder / f"blender-{n:04d}.png" for n in range(scene.frame_start, scene.frame_end + 1)]


def pairs(rig, fox, action, turns, folder, frames=None, world=0.55):
    """Matching (Blender, VoxelSplat) pictures for each frame of an action."""
    folder.mkdir(parents=True, exist_ok=True)
    set_action(rig, action, frames)
    sheet = folder / "sheet.png"
    data = voxelsplat_sheet(fox, turns, sheet)
    width, height = (size + 2 * MARGIN for size in data["frame_size"])
    origin = [at + MARGIN for at in data["origin"]]
    result = []
    for n, reference in enumerate(blender_frames((width, height), origin, turns, folder, world)):
        splat = folder / f"voxelsplat-{n:04d}.png"
        cell_w, cell_h = data["frame_size"]
        magick(sheet, "-crop", f"{cell_w}x{cell_h}+{n * cell_w}+0", "+repage", "-background", "none",
               "-gravity", "center", "-extent", f"{width}x{height}", "-filter", "point",
               "-resize", f"{ZOOM * 100}%", splat)
        result.append((reference, splat))
    return result


def magick(*arguments):
    subprocess.run(["magick", *map(str, arguments)], check=True)


def titled(picture, text):
    """ImageMagick arguments for a picture on the background colour under a title."""
    title = ["-font", FONT, "-pointsize", 15, "-fill", "white", "-gravity", "north", "-annotate", "+0+7", text]
    return ["(", picture, "-background", BACKGROUND, "-flatten", "-splice", "0x30", *title, ")"]


def loop(rig, fox, action, turns, out):
    folder = out / action.lower()
    timed = []
    for n, (reference, splat) in enumerate(pairs(rig, fox, action, turns, folder)):
        frame = folder / f"pair-{n:04d}.png"
        magick(*titled(reference, "Blender"), *titled(splat, "voxelsplat"), "+append", "+repage", frame)
        # GIF delays are whole hundredths of a second; 4, 4, 4, 4, 4, 5 averages 24 fps.
        timed += ["-delay", 5 if n % 6 == 5 else 4, frame]
    magick("-loop", 0, *timed, "+dither", "-colors", 128, "-layers", "optimize", out / f"fox_{action.lower()}_compared.gif")


def lit(rig, fox, out):
    """The walk under three lights: Blender, VoxelSplat face shading, VoxelSplat lit."""
    scene = bpy.context.scene
    settings = scene.voxelsplat_settings
    _, sun = camera_and_sun()
    sun.hide_render = True
    sun.hide_set(True)          # hidden lights are left out of Scene Lights too
    lamps = []
    for name, position, colour, power in THREE_LIGHTS:
        lamp = bpy.data.objects.new(name, bpy.data.lights.new(name, "POINT"))
        lamp.data.color, lamp.data.energy, lamp.data.shadow_soft_size = colour, power, 0.5
        lamp.location = position
        scene.collection.objects.link(lamp)
        lamps.append(lamp)
    try:
        folder = out / "lit"
        faces = pairs(rig, fox, "Walk", 0, folder / "faces", world=AMBIENT)
        settings.use_lights, settings.light_ambient = True, AMBIENT
        # Cycles renders the same frames again; only the VoxelSplat side changes.
        shaded = pairs(rig, fox, "Walk", 0, folder / "lights", world=AMBIENT)
    finally:
        settings.use_lights = False
        for lamp in lamps:
            bpy.data.objects.remove(lamp)
        sun.hide_render = False
        sun.hide_set(False)
    timed = []
    for n, ((reference, flat), (_, light)) in enumerate(zip(faces, shaded)):
        frame = folder / f"three-{n:04d}.png"
        magick(*titled(reference, "Blender, 3 lights"), *titled(flat, "voxelsplat, face shading"),
               *titled(light, "voxelsplat, scene lights"), "+append", "+repage", frame)
        timed += ["-delay", 5 if n % 6 == 5 else 4, frame]
    magick("-loop", 0, *timed, "+dither", "-colors", 128, "-layers", "optimize", out / "fox_three_lights.gif")


def views(rig, fox, out):
    """One pose from all four sides, Blender above VoxelSplat."""
    columns = []
    for turns in range(4):
        (reference, splat), = pairs(rig, fox, "Walk", turns, out / f"view{turns}", frames=1)
        columns += ["(", reference, splat, "-append", ")"]
    magick("-background", BACKGROUND, "-gravity", "center", *columns, "+append", "+repage", "-flatten",
           "-filter", "box", "-resize", "50%", out / "fox_views.png")


def main():
    model, out, *wanted = sys.argv[sys.argv.index("--") + 1:]
    model, out = Path(model).resolve(), Path(out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.voxelsplat")
    rig, fox = load_fox(model)
    pictures = {"walk": lambda: loop(rig, fox, "Walk", 0, out),
                "run": lambda: loop(rig, fox, "Run", 3, out),
                "views": lambda: views(rig, fox, out),
                "lit": lambda: lit(rig, fox, out)}
    for name in wanted or pictures:
        pictures[name]()


if __name__ == "__main__":
    main()
