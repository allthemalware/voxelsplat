"""Render the Khronos Fox walking with one VoxelSplat setting after another, in one GIF.

Each setting gets two loops of the walk under a caption. fox_settings.gif goes from
the defaults through voxel size, splat size, outline, rotation, camera and palette
to the depth pass; fox_outline_ascii.gif shows thin outlines and ASCII texturing.
It uses the same Fox as fox_demo.py and needs the same things: Blender 4.4 or newer
with the extension installed, ImageMagick 7 on the PATH and Fox.glb. Run:

    blender --background --python-exit-code 1 --python examples/fox_settings.py -- Fox.glb out/

Add settings or outline_ascii to the end to make only that picture.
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
            "camera_kind": "iso", "snap": "stable", "seed": 0, "export_passes": False,
            "outline_px": 0, "ascii": False, "ascii_cell_splats": 4, "ascii_ramp": "ascii",
            "ascii_background": False, "ascii_dither": False}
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
# Thin outlines and ASCII texturing, for the second picture.
TEXT = {"ascii": True, "ascii_background": True}
OUTLINE_AND_ASCII = [
    ("Default outline  (one splat)", {}, COLOURS, "colour"),
    ("Outline 1 px", {"outline_px": 1}, COLOURS, "colour"),
    ("Splat pixels 3, outline 1 px", {"splat_px": 3, "outline_px": 1}, COLOURS, "colour"),
    ("ASCII, 4 splats a character", {"ascii": True}, COLOURS, "colour"),
    ("ASCII, 4 splats, background", TEXT, COLOURS, "colour"),
    ("ASCII, 2 splats, background", {**TEXT, "ascii_cell_splats": 2}, COLOURS, "colour"),
    ("ASCII, 1 splat, background", {**TEXT, "ascii_cell_splats": 1}, COLOURS, "colour"),
    ("ASCII, long ramp, 3 px splats", {**TEXT, "ascii_ramp": "ascii_long", "splat_px": 3}, COLOURS, "colour"),
    ("ASCII, dithered", {**TEXT, "ascii_dither": True}, COLOURS, "colour"),
    ("ASCII, shade blocks", {**TEXT, "ascii_ramp": "blocks_shade"}, COLOURS, "colour"),
    ("ASCII, braille, 2 splats", {**TEXT, "ascii_ramp": "braille", "ascii_cell_splats": 2}, COLOURS, "colour"),
    ("ASCII, binary, outline 1 px", {**TEXT, "ascii_ramp": "binary", "outline_px": 1}, COLOURS, "colour"),
]
PICTURES = {"settings": ("fox_settings.gif", SETTINGS),
            "outline_ascii": ("fox_outline_ascii.gif", OUTLINE_AND_ASCII)}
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


def gif(fox, count, settings, folder, output):
    """One captioned loop per setting, joined into a GIF."""
    folder.mkdir(parents=True, exist_ok=True)
    sheets = []
    for n, (caption, changes, palette, shown) in enumerate(settings):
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
    magick("-loop", 0, *timed, "+dither", "-colors", 128, "-layers", "optimize", output)


def main():
    model, out, *wanted = sys.argv[sys.argv.index("--") + 1:]
    model, out = Path(model).resolve(), Path(out).resolve()
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.voxelsplat")
    rig, fox = load_fox(model)
    set_action(rig, "Walk")
    scene = bpy.context.scene
    count = scene.frame_end - scene.frame_start + 1
    for name in wanted or PICTURES:
        output, settings = PICTURES[name]
        gif(fox, count, settings, out / name, out / output)


if __name__ == "__main__":
    main()
