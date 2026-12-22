"""Render the Khronos Fox walking beside its depth map and normal maps, in one GIF.

Four panels: the sprite, the depth pass, the normal pass in world space and the normal
pass in screen space. The view turns a quarter each loop of the walk: world-space
normals change colour with the view, while screen-space normals keep red for right,
green for up and blue for towards the viewer. It uses the same Fox as fox_demo.py and
needs the same things: Blender 4.4 or newer with the extension installed, ImageMagick 7
on the PATH and Fox.glb. Run:

    blender --background --python-exit-code 1 --python examples/fox_passes.py -- Fox.glb out/

It writes out/fox_passes.gif.
"""

import json
import sys
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fox_demo import BACKGROUND, COLOURS, FONT, MARGIN, VOXEL, ZOOM, load_fox, magick, set_action  # noqa: E402

TURNS = 4
TITLE = 30          # pixels above each panel for its caption
# (caption, normal space of the export, sheet shown), left to right, top to bottom.
PANELS = [
    ("Sprite", "world", ""),
    ("Depth  (white = nearest)", "world", "_depth"),
    ("Normals, world space", "world", "_normal"),
    ("Normals, screen space", "screen", "_normal"),
]


def export(fox, turns, space, output):
    """Export the walk and its passes at one view turn; return the sidecar data."""
    settings = bpy.context.scene.voxelsplat_settings
    settings.collection = fox.users_collection[0]
    settings.voxel_size = VOXEL
    settings.rotation_steps = turns
    settings.export_passes, settings.normal_space = True, space
    settings.palette.clear()
    for role, colour in COLOURS.items():
        entry = settings.palette.add()
        entry.role, entry.color = role, [c / 255 for c in colour]
    bpy.ops.voxelsplat.export_sprite_sheet(filepath=str(output))
    return json.loads(output.with_suffix(".json").read_text())


def main():
    model, out = (Path(arg).resolve() for arg in sys.argv[sys.argv.index("--") + 1:][:2])
    folder = out / "passes"
    folder.mkdir(parents=True, exist_ok=True)
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.voxelsplat")
    rig, fox = load_fox(model)
    set_action(rig, "Walk")
    scene = bpy.context.scene
    count = scene.frame_end - scene.frame_start + 1

    cells = {}
    for turns in range(TURNS):
        for space in {space for _, space, _ in PANELS}:
            data = export(fox, turns, space, folder / f"{space}{turns}.png")
            cells[turns, space] = data["frame_size"]
    # Every panel is the same size, big enough for the Fox at any turn.
    width = max(w for w, _ in cells.values()) + 2 * MARGIN
    height = max(h for _, h in cells.values()) + 2 * MARGIN

    frames, timed = [], []
    for turns in range(TURNS):
        for n in range(count):
            panels = []
            for caption, space, sheet in PANELS:
                cell_w, cell_h = cells[turns, space]
                panels += ["(", folder / f"{space}{turns}{sheet}.png", "+gravity",
                           "-crop", f"{cell_w}x{cell_h}+{n * cell_w}+0", "+repage",
                           "-background", "none", "-gravity", "center", "-extent", f"{width}x{height}",
                           "-filter", "point", "-resize", f"{ZOOM * 100}%",
                           "-background", BACKGROUND, "-flatten", "-gravity", "north", "-splice", f"0x{TITLE}",
                           "-font", FONT, "-pointsize", 15, "-fill", "white", "-annotate", "+0+7", caption, ")"]
            frame = folder / f"frame{len(frames):04d}.png"
            top, bottom = panels[:len(panels) // 2], panels[len(panels) // 2:]
            magick("(", *top, "+append", ")", "(", *bottom, "+append", ")", "-append", "+repage", frame)
            # GIF delays are whole hundredths of a second; 4, 4, 4, 4, 4, 5 averages 24 fps.
            timed += ["-delay", 5 if len(frames) % 6 == 5 else 4, frame]
            frames.append(frame)
    # One palette for every frame, so pixels that do not change keep their colour.
    magick(*frames[::count // 2], "-append", "+dither", "-colors", 255, "-unique-colors", folder / "palette.png")
    magick("-loop", 0, *timed, "+dither", "-remap", folder / "palette.png", "-layers", "optimize",
           out / "fox_passes.gif")


if __name__ == "__main__":
    main()
