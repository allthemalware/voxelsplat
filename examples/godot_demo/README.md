# Godot demo: an isometric hall, a lamp and a fireball

A Godot 4 project that draws a dungeon hall from voxelsplat sprites and lights it with
Godot's 2D lights. Every sprite is exported in flat colour with a screen-space normal map
(**Normal Space: Screen**), so the shading comes from the lights in the engine, not from
the render. It has two scenes:

- `hall.tscn`, the main scene: the Fox walks east and back under a lamp.
- `fireball.tscn`: the Mage casts a fireball down the darkened hall at a training dummy.
  The fireball carries a light, so everything it passes takes its light as it flies, the
  shadows swing round, and it bursts on the dummy in a flash.

Open the folder in Godot 4 (it was made with 4.8) and run a scene, or record the
comparison GIFs:

```sh
python3 examples/godot_demo/record.py hall godot_hall.gif
python3 examples/godot_demo/record.py fireball godot_fireball.gif
```

`-- --flat` after the Godot command line leaves the normal maps out, for comparison.

## Rendering the sprites

The sprites in `assets/` are checked in. To render them again, install the extension in
Blender 4.4 or newer, download
[Fox.glb](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/Fox/glTF-Binary)
and [Mage.glb](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0)
(`addons/kaykit_character_pack_adventures/Characters/gltf/Mage.glb`) and run, from the
repository:

```sh
blender --background --python-exit-code 1 --python examples/godot_demo/make_assets.py -- Fox.glb Mage.glb
```

`make_assets.py` builds the hall from a text map (walls, a raised dais with stairs, a
bridge, doors and two pillars: the entrance hall of Gorecraft, the game this look comes
from), shrinks the Fox to 2 tiles long and exports each sprite
sheet with its sidecar and normal map. The Fox is rendered walking east and walking
west rather than mirrored, since mirroring a sprite would need its normal map's red
channel flipped as well.

For the fireball scene it builds a training dummy from blocks and renders the Mage 2.5
tiles tall, idling and casting, facing east; it follows the tip of the wand through the
cast and writes, to `mage_release.json`, the frame where the wand reaches furthest
forward and where the tip is then. The fireball and its explosion are made in Blender
from spheres keyed frame by frame: a hot core in the `emissive` role with flames swirling
round it and a trail streaming back from yellow through orange to red, and a burst of
fire that flies apart as smoke rises. Spheres too small to see are hidden for that frame.
They are rendered without outlines, since they give light rather than take it.

## How it fits together

- **Placing sprites.** Each sidecar's `origin` is where the scene origin falls in a
  frame, so every sprite is drawn with that point on the projected scene origin, and the
  Fox on its own projected position. `iso_scene.gd`, which both scenes build on,
  projects tiles to pixels as voxelsplat's iso camera does: `x = 16 (x + y)`, `y = 8 (x - y) - 19.6 z` at the default 32-pixel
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
- **The fireball's light.** The fireball is a lamp like the hall's, two lights and a
  shadow for each pillar, the dummy and the Mage, that `fireball.gd` moves with the
  fireball every frame and recasts. Its brightness flickers as it flies, it grows on the
  wand for a moment before the cast lets go, and flares and fades with the explosion.
  The fire itself is drawn with `glow.gdshader`, unshaded, so the dark and the lights
  leave its colours as they are.
- **Lights in front.** A 2D light's height always points out of the screen, so Godot
  treats every light as in front of what it lights: a fireball behind a pillar would
  light the faces of the pillar we see. So the fireball flies in front of the pillars,
  between them and the camera, where that is true.
- **Walking.** The Fox moves at 1.41 tiles a second, about the speed its paws on the
  floor slide back at in the walk, so they stay planted. One crossing is exactly 7 loops
  of the walk, so the round trip repeats without a jump.

Godot's 2D lights treat each sprite pixel as lying in the plane of the screen, so the
light direction is close but not exact for surfaces far from the floor.

<sub>Fox model by PixelMannen ([CC0](https://creativecommons.org/publicdomain/zero/1.0/)); rigging and animation by tomkranis, and glTF conversion by AsoboStudio and scurest (both [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)). The Fox sprites here were resized, turned and rendered with voxelsplat and are also under CC BY 4.0.</sub>

<sub>Mage model by [Kay Lousberg](https://www.kaylousberg.com) ([CC0](https://creativecommons.org/publicdomain/zero/1.0/)).</sub>
