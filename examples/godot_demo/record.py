"""Record one of the Godot scenes as a GIF: flat sprites beside screen-space
normal-mapped ones.

Needs Godot 4 and ImageMagick on the PATH, and the sprites from make_assets.py. Godot
needs a display to render; without one this runs it under xvfb-run. From the
repository:

    python3 examples/godot_demo/record.py hall docs/images/godot_hall.gif
    python3 examples/godot_demo/record.py fireball docs/images/godot_fireball.gif
"""

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
# Each scene: its frames at 24 fps, one whole loop of it, and the part of the 480 x 320
# view to show.
SCENES = {
    # A walk east and back: 2 crossings of 7 loops of 17 frames. The lamp's pool, the
    # pillars and the Fox's path.
    "hall": (238, "270x180+50+110"),
    # A cast of 22 frames and 2 loops of the 26 frame idle. The Mage, the pillars and
    # the dummy.
    "fireball": (74, "270x180+34+100"),
}
ZOOM = 2
BACKGROUND = "#74868b"
FONT = "DejaVu-Sans-Bold"
PANELS = [("flat", ["--flat"], "Flat sprites"),
          ("normals", [], "Screen-space normal maps")]


def godot(*arguments):
    command = ["godot", "--path", str(HERE), *arguments]
    if not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        command = ["xvfb-run", "-a", "-s", "-screen 0 1280x1024x24", *command]
    subprocess.run(command, check=True, stdout=subprocess.DEVNULL)


def magick(*arguments):
    subprocess.run(["magick", *map(str, arguments)], check=True)


def main():
    scene, output = sys.argv[1], Path(sys.argv[2]).resolve()
    frames, crop = SCENES[scene]
    # Running a project does not re-import changed sprites, so import first.
    godot("--headless", "--import")
    with tempfile.TemporaryDirectory() as temp:
        temp = Path(temp)
        for name, user_arguments, _ in PANELS:
            (temp / name).mkdir()
            godot("--rendering-driver", "opengl3", "--resolution", "480x320",
                  "--write-movie", temp / name / "f.png", "--fixed-fps", "24",
                  "--quit-after", str(frames), f"res://{scene}.tscn", "--", *user_arguments)
        timed = []
        for n in range(frames):
            frame = temp / f"pair-{n:04d}.png"
            panels = []
            for name, _, title in PANELS:
                panels += ["(", temp / name / f"f{n:08d}.png", "+gravity", "-crop", crop, "+repage",
                           "-filter", "point", "-resize", f"{ZOOM * 100}%",
                           "-background", BACKGROUND, "-gravity", "north", "-splice", "0x30",
                           "-font", FONT, "-pointsize", 15, "-fill", "white",
                           "-annotate", "+0+7", title, ")"]
            magick(*panels, "+append", "+repage", frame)
            # GIF delays are whole hundredths of a second; 4, 4, 4, 4, 4, 5 averages 24 fps.
            timed += ["-delay", 5 if n % 6 == 5 else 4, frame]
        # One palette for every frame, so pixels that do not change keep their colour
        # and the GIF stores only what moves.
        samples = [temp / f"pair-{n:04d}.png" for n in range(0, frames, frames // 4)]
        magick(*samples, "-append", "+dither", "-colors", 128, "-unique-colors", temp / "palette.png")
        magick("-loop", 0, *timed, "+dither", "-remap", temp / "palette.png",
               "-layers", "optimize", output)
    shutil.rmtree(HERE / ".godot" / "movie", ignore_errors=True)


if __name__ == "__main__":
    main()
