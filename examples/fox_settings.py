"""Render the Khronos Fox walking with one VoxelSplat setting after another, in one GIF.

Each setting gets two loops of the walk under a caption, from the defaults through
voxel size, splat size, outline, rotation, camera and palette to the depth pass.
It uses the same Fox as fox_demo.py and needs the same things: Blender 4.4 or newer
with the extension installed, ImageMagick 7 on the PATH and Fox.glb. Run:

    blender --background --python-exit-code 1 --python examples/fox_settings.py -- Fox.glb out/
"""

import json
import sys
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fox_demo import BACKGROUND, COLOURS, FONT, MARGIN, VOXEL, ZOOM, load_fox, magick, set_action  # noqa: E402

ARCTIC = {"fox_orange": (214, 222, 230), "fox_white": (255, 255, 255),
          "fox_brown": (120, 130, 145), "fox_black": (40, 44, 52)}
DEFAULTS = {"voxel_size": VOXEL, "splat_px": 2, "outline": True, "rotation_steps": 0,
            "camera_kind": "iso", "snap": "stable", "seed": 0, "export_passes": False}
# (caption, settings that differ from DEFAULTS, palette, sheet to show)
SETTINGS = [
    ("Default  (voxel 1/16, splat 2 px)", {}, COLOURS, "colour"),
    ("Voxel size 1/8", {"voxel_size": 1 / 8}, COLOURS, "colour"),
    ("Voxel size 1/32", {"voxel_size": 1 / 32}, COLOURS, "colour"),
    ("Splat pixels 1", {"splat_px": 1}, COLOURS, "colour"),
    ("Splat pixels 3", {"splat_px": 3}, COLOURS, "colour"),
    ("Outline off", {"outline": False}, COLOURS, "colour"),
    ("Rotation steps 1", {"rotation_steps": 1}, COLOURS, "colour"),
    ("Rotation steps 2", {"rotation_steps": 2}, COLOURS, "colour"),
    ("Camera: side", {"camera_kind": "side"}, COLOURS, "colour"),
    ("Camera: front", {"camera_kind": "front"}, COLOURS, "colour"),
    ("Palette: arctic fox", {}, ARCTIC, "colour"),
    ("Depth pass  (white = nearest)", {"export_passes": True}, COLOURS, "depth"),
]
LOOPS = 2
TITLE = 30          # pixels above each frame for its caption


def export(fox, changes, palette, output):
    """Export the walk with the given settings; return the sidecar data."""
    settings = bpy.context.scene.voxelsplat_settings
    settings.collection = fox.users_collection[0]
    for key, value in {**DEFAULTS, **changes}.items():
        setattr(settings, key, value)
    settings.palette.clear()
    for role, colour in palette.items():
        entry = settings.palette.add()
        entry.role, entry.color = role, [c / 255 for c in colour]
    bpy.ops.voxelsplat.export_sprite_sheet(filepath=str(output))
    return json.loads(output.with_suffix(".json").read_text())


def main():
    model, out = (Path(arg).resolve() for arg in sys.argv[sys.argv.index("--") + 1:][:2])
    folder = out / "settings"
    folder.mkdir(parents=True, exist_ok=True)
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.voxelsplat")
    rig, fox = load_fox(model)
    set_action(rig, "Walk")
    scene = bpy.context.scene
    count = scene.frame_end - scene.frame_start + 1

    sheets = []
    for n, (caption, changes, palette, shown) in enumerate(SETTINGS):
        path = folder / f"setting{n:02d}.png"
        data = export(fox, changes, palette, path)
        if shown != "colour":
            path = path.with_name(f"{path.stem}_{shown}.png")
        sheets.append((caption, path, data["frame_size"]))

    # Every setting is centred on one canvas big enough for the largest.
    width = max(size[0] for _, _, size in sheets) + 2 * MARGIN
    height = max(size[1] for _, _, size in sheets) + 2 * MARGIN
    timed = []
    for caption, path, (cell_w, cell_h) in sheets:
        for n in [n for _ in range(LOOPS) for n in range(count)]:
            frame = folder / f"frame{len(timed) // 3:04d}.png"
            magick(path, "-crop", f"{cell_w}x{cell_h}+{n * cell_w}+0", "+repage",
                   "-background", "none", "-gravity", "center", "-extent", f"{width}x{height}",
                   "-filter", "point", "-resize", f"{ZOOM * 100}%",
                   "-background", BACKGROUND, "-flatten", "-gravity", "north", "-splice", f"0x{TITLE}",
                   "-font", FONT, "-pointsize", 15, "-fill", "white", "-annotate", "+0+7", caption, frame)
            # GIF delays are whole hundredths of a second; 4, 4, 4, 4, 4, 5 averages 24 fps.
            timed += ["-delay", 5 if len(timed) // 3 % 6 == 5 else 4, frame]
    magick("-loop", 0, *timed, "+dither", "-colors", 128, "-layers", "optimize", out / "fox_settings.gif")


if __name__ == "__main__":
    main()
