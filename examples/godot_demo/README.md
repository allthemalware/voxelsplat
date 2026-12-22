# Godot demo: an isometric hall lit by one lamp

A Godot 4 project that draws a dungeon hall and the Fox from voxelsplat sprites and
lights them with Godot's 2D lights. Every sprite is exported in flat colour with a
screen-space normal map (**Normal Space: Screen**), so the shading comes from the lights
in the engine, not from the render.

Open the folder in Godot 4 (it was made with 4.8) and run it, or record the comparison GIF:

```sh
python3 examples/godot_demo/record.py godot_hall.gif
```

`-- --flat` after the Godot command line leaves the normal maps out, for comparison.

## Rendering the sprites

The sprites in `assets/` are checked in. To render them again, install the extension in
Blender 4.4 or newer, download
[Fox.glb](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/Fox/glTF-Binary)
and run, from the repository:

```sh
blender --background --python-exit-code 1 --python examples/godot_demo/make_assets.py -- Fox.glb
```

`make_assets.py` builds the hall from a text map (walls, a raised dais with stairs, a
bridge, doors and two pillars: the entrance hall of Gorecraft, the game this look comes
from), shrinks the Fox to 2 tiles long and exports each sprite
sheet with its sidecar and normal map. The Fox is rendered walking east and walking
west rather than mirrored, since mirroring a sprite would need its normal map's red
channel flipped as well.

## How it fits together

- **Placing sprites.** Each sidecar's `origin` is where the scene origin falls in a
  frame, so every sprite is drawn with that point on the projected scene origin, and the
  Fox on its own projected position. `hall.gd` projects tiles to pixels as voxelsplat's
  iso camera does: `x = 16 (x + y)`, `y = 8 (x - y) - 19.6 z` at the default 32-pixel
  tile.
- **Draw order.** Splats sort by depth within a part, but parts are layered whole, which
  suits a character made of rigid parts and not a floor with things standing on it. So
  the floor, walls, dais and stairs are one closed mesh, each pillar standing alone is a
  sprite of its own, and Godot orders those sprites by how near the camera they stand.
- **The lamp.** A 2D light's position and height set the direction light arrives from at
  each pixel. The node sits at the lamp's projected position; its height is the lamp's
  distance towards the viewer, half of its height above the floor, in pixels (11.3 per
  tile). A light only reaches as far as its texture spans on screen, so the lamp is two
  lights: a pool on the floor, squashed 2:1 as a circle looks from the iso camera and
  shifted down beneath the lamp, and a wider, dimmer spill that reaches the upright faces
  of the pillars and the Fox.
- **Shadows.** Godot's 2D shadows are cast from the light's position on screen, which for
  a hanging lamp is above its pool, so they would fall the wrong way. Instead `hall.gd`
  casts each object's shape from the lamp onto the floor in 3D, clips it to the floor and
  draws it with `shadow.gdshader`, which takes away the lamp's light and leaves the
  ambient light. Pillars taller than the lamp cast shadows out of the light; the Fox's
  shadow, from an ellipsoid the size of its body, shortens as it walks under the lamp.
- **Walking.** The Fox moves at 1.41 tiles a second, about the speed its paws on the
  floor slide back at in the walk, so they stay planted. One crossing is exactly 7 loops
  of the walk, so the round trip repeats without a jump.

Godot's 2D lights treat each sprite pixel as lying in the plane of the screen, so the
light direction is close but not exact for surfaces far from the floor.

<sub>Fox model by PixelMannen ([CC0](https://creativecommons.org/publicdomain/zero/1.0/)); rigging and animation by tomkranis, and glTF conversion by AsoboStudio and scurest (both [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)). The Fox sprites here were resized, turned and rendered with voxelsplat and are also under CC BY 4.0.</sub>
