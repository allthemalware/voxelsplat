"""Render the Khronos BrainStem robot under a key, a strong blue side light and a rim.

BrainStem is a standard animation test model: a walking machine of many rigid
parts with 59 flat-coloured materials. Each material becomes a VoxelSplat role
with its own colour. The GIF has three panels per frame: Blender (Cycles) under
the three lights, VoxelSplat with its fixed face shading, and VoxelSplat shading
from the same lights. It needs Blender 4.4 or newer with the extension
installed, and ImageMagick 7 on the PATH. Get BrainStem.glb from
https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/BrainStem and run:

    blender --background --python-exit-code 1 --python examples/brainstem_demo.py -- BrainStem.glb out/
"""

import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Matrix

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fox_demo import MARGIN, ZOOM, blender_frames, camera_and_sun, magick, titled  # noqa: E402

HEIGHT = 6.0            # robot height in tiles
VOXEL = 1 / 16          # voxel size in tiles
FRAMES = 48             # two seconds of the walk
# (name, position, colour, power in W). The iso camera looks from +X -Y: the key is
# front left and high, the blue light low on the camera's right, the rim behind.
LIGHTS = [("Key", (1.0, -9.0, 9.0), (1.0, 0.9, 0.8), 5000.0),
          ("Blue side", (7.0, 6.0, 3.0), (0.1, 0.3, 1.0), 14000.0),
          ("Rim", (-6.0, 4.0, 8.0), (1.0, 1.0, 1.0), 6000.0)]
AMBIENT = 0.08


def srgb(linear):
    """A linear colour channel as a display (sRGB) value, both 0 to 1."""
    linear = min(max(linear, 0.0), 1.0)
    return linear * 12.92 if linear <= 0.0031308 else 1.055 * linear ** (1 / 2.4) - 0.055


def load_brainstem(path):
    """Import BrainStem facing +X at HEIGHT tiles; each material becomes a coloured role."""
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete()
    bpy.context.scene.render.fps = 24
    bpy.ops.import_scene.gltf(filepath=str(path))
    rig = next(obj for obj in bpy.data.objects if obj.type == "ARMATURE")
    robot = next(obj for obj in bpy.data.objects if obj.type == "MESH" and obj.parent == rig)
    chain = [robot]
    while chain[-1].parent:
        chain.append(chain[-1].parent)
    for obj in [obj for obj in bpy.data.objects if obj not in chain]:
        bpy.data.objects.remove(obj)
    root = chain[-1]
    bpy.context.view_layer.update()
    scale = HEIGHT / robot.dimensions.z
    # Turn it from facing -Y to +X about the world origin, and scale it up.
    root.matrix_world = Matrix.Rotation(math.pi / 2, 4, "Z") @ Matrix.Scale(scale, 4) @ root.matrix_world
    bpy.context.view_layer.update()

    settings = bpy.context.scene.voxelsplat_settings
    settings.collection = robot.users_collection[0]
    # Voxels are measured in the mesh's own units; keep them VOXEL tiles in the world.
    settings.voxel_size = VOXEL / robot.matrix_world.to_scale().z
    settings.palette.clear()
    for slot in robot.material_slots:
        material = slot.material
        bsdf = next(node for node in material.node_tree.nodes if node.type == "BSDF_PRINCIPLED")
        role = material.name.removesuffix("-effect")
        material["voxelsplat_role"] = role
        entry = settings.palette.add()
        entry.role = role
        entry.color = [srgb(c) for c in bsdf.inputs["Base Color"].default_value[:3]]

    action = rig.animation_data.action
    scene = bpy.context.scene
    scene.frame_start, scene.frame_end = round(action.frame_range[0]), round(action.frame_range[0]) + FRAMES - 1
    return robot


def export(output):
    bpy.ops.voxelsplat.export_sprite_sheet(filepath=str(output))
    return json.loads(output.with_suffix(".json").read_text())


def main():
    model, out = (Path(arg).resolve() for arg in sys.argv[sys.argv.index("--") + 1:][:2])
    folder = out / "brainstem"
    folder.mkdir(parents=True, exist_ok=True)
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.voxelsplat")
    load_brainstem(model)
    scene = bpy.context.scene
    settings = scene.voxelsplat_settings

    _, sun = camera_and_sun()
    sun.hide_render = True
    sun.hide_set(True)
    for name, position, colour, power in LIGHTS:
        lamp = bpy.data.objects.new(name, bpy.data.lights.new(name, "POINT"))
        lamp.data.color, lamp.data.energy, lamp.data.shadow_soft_size = colour, power, 0.5
        lamp.location = position
        scene.collection.objects.link(lamp)

    settings.use_lights = False
    faces = export(folder / "faces.png")
    settings.use_lights, settings.light_ambient = True, AMBIENT
    lit = export(folder / "lights.png")
    # Both sheets share one cell layout only if the lights leave the crop alone, which
    # they do: lighting changes colours, not coverage.
    assert faces["frame_size"] == lit["frame_size"] and faces["origin"] == lit["origin"]

    width, height = (size + 2 * MARGIN for size in faces["frame_size"])
    origin = [at + MARGIN for at in faces["origin"]]
    references = blender_frames((width, height), origin, 0, folder, world=AMBIENT)
    cell_w, cell_h = faces["frame_size"]
    timed = []
    for n, reference in enumerate(references):
        panels = []
        for sheet in ("faces", "lights"):
            panel = folder / f"{sheet}-{n:04d}.png"
            magick(folder / f"{sheet}.png", "-crop", f"{cell_w}x{cell_h}+{n * cell_w}+0", "+repage",
                   "-background", "none", "-gravity", "center", "-extent", f"{width}x{height}",
                   "-filter", "point", "-resize", f"{ZOOM * 100}%", panel)
            panels.append(panel)
        frame = folder / f"three-{n:04d}.png"
        magick(*titled(reference, "Blender, 3 lights"), *titled(panels[0], "voxelsplat, face shading"),
               *titled(panels[1], "voxelsplat, scene lights"), "+append", "+repage", frame)
        timed += ["-delay", 5 if n % 6 == 5 else 4, frame]
    magick("-loop", 0, *timed, "+dither", "-colors", 128, "-layers", "optimize", out / "brainstem_three_lights.gif")


if __name__ == "__main__":
    main()
