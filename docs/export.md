<!-- CONTRACT -->
# Files for game engines

voxelsplat writes the frame lists that engines and frameworks read, next to a sheet's PNG. They hold
the frames, the animations with their speed, and the point the character stands on.

```sh
voxelsplat-cli export sprites/fox_Walk.json --to aseprite,godot     # beside the sheet, or -o <dir>
```

In a [game profile](profile.md) `"exports": ["aseprite", "godot"]` makes `build` write them for every sheet.
The [web page](https://allthemalware.github.io/voxelsplat/) writes the same files: tick the engines under **Files for**.

| Name | Files | For |
|---|---|---|
| `aseprite` | `<sheet>.aseprite.json` | Phaser (`load.aseprite`), and importers for Aseprite's JSON in other engines |
| `texturepacker` | `<sheet>.atlas.json` | Phaser (`load.atlas`), PixiJS (`Assets.load`), and whatever else reads TexturePacker's "JSON (Hash)" |
| `godot` | `<sheet>.tres` | Godot 4, as the `SpriteFrames` of an `AnimatedSprite2D` |
| `gamemaker` | `<sheet>_<view>_strip<frames>.png` for each animation, and `<sheet>.gamemaker.txt` | GameMaker |
| `rpgmaker` | `$<sheet>.png` | RPG Maker MZ and MV, in `img/characters` |
| `tiled` | `<sheet>.tsx` | Tiled, and engines that read its tilesets |

The first three are tested in Phaser, PixiJS and Godot. The other three follow those programs' documentation and source
code, but have not been opened in them yet. Please report what doesn't work.

Any [sheet file](sheet.md) works, also format 1 and those of the Blender extension.

[Layers](layers.md) and [shadows](shadow-roles.md#shadow) get files of their own, named after their image: `mage_Walk_weapon.tres` for the layer
`weapon`, `mage_Walk_shadow.tres` for the shadow and `mage_Walk_weapon_shadow.tres` for the layer's. Animations, frames and origin are the
same as in the sheet's own files, so sprites that play the same animation at the same frame lie exactly over each other.

## Animation names

One animation is one view of one clip. With one view it is named after the clip, `Walk`. With several the view's
[name](sheet.md) follows, `Walk_down`, without `tilt_` or `iso_` if all views start with the same one of them.

## What the formats can say

| | Aseprite | TexturePacker | Godot |
|---|---|---|---|
| Speed | Per frame, in whole milliseconds that add up to the clip's length | No: set it in the game | Per animation |
| Plays once or loops | Tag `repeat` is `"1"` for once | No | `loop` |
| Where the character stands | Slice `origin` with a pivot | `pivot` and `anchor` of each frame, from 0 to 1 | `metadata/origin`; see below |
| Lit by 2D lights | No | No | Yes, if the sheet has a `normal` pass in screen space |
| [Points](game-data.md) | A slice per point, one pixel in size | `points` of each frame | `metadata/points` |
| [Events](game-data.md#events) | Data of the cels in a layer `events` | `events` of each frame | `metadata/events` |
| [Hit boxes](game-data.md#hit-boxes) | A slice per box; without size where there is none | `boxes` of each frame | `metadata/boxes` |

### Phaser

```js
this.load.aseprite("fox", "fox_Walk.png", "fox_Walk.aseprite.json");
this.anims.createFromAseprite("fox");
this.add.sprite(x, y, "fox").play({ key: "Walk_down", repeat: -1 });
```

Phaser does not read the slice: call `setOrigin(originX / width, originY / height)` with the numbers of the sheet's own
JSON, or load `fox_Walk.atlas.json` with `load.atlas`, whose frames carry it. They also carry points, events and boxes:

```js
const data = sprite.frame.customData;       // {points: {hand: {x, y, z}}, events: ["release"], boxes: {body: {x, y, w, h}}}
```

### PixiJS

```js
const sheet = await Assets.load("fox_Walk.atlas.json");
const fox = new AnimatedSprite(sheet.animations.Walk_down);
fox.animationSpeed = 12 / 60;
```

Points, events and boxes are in `sheet.data.frames["Walk_down_0"]`.

### Godot

Put the PNG and the `.tres` in the same folder, set the `.tres` as `Sprite Frames` of an `AnimatedSprite2D`, turn off
`Centered` and set `Offset` to minus the origin, so that the node's position is where the character stands:

```gdscript
var origin: Vector2 = $Fox.sprite_frames.get_meta("origin")
$Fox.centered = false
$Fox.offset = -origin
```

The file names its images relative to itself, so the folder can be anywhere in the project. It needs nothing from
voxelsplat in the game.

A sheet with [points, events or hit boxes](game-data.md) has them as metadata, by animation:

```gdscript
var frames: SpriteFrames = $Mage.sprite_frames
var origin: Vector2 = frames.get_meta("origin")

func _on_mage_frame_changed() -> void:
    var hand: Vector3 = frames.get_meta("points")[$Mage.animation]["hand"][$Mage.frame]
    $Mage/Glow.position = Vector2(hand.x, hand.y) - origin
    $Mage/Glow.show_behind_parent = hand.z < 0
    if frames.get_meta("events")[$Mage.animation].get("release") == $Mage.frame:
        shoot()
    var strike: Rect2 = frames.get_meta("boxes")[$Mage.animation]["strike"][$Mage.frame]
    if strike.has_area():
        hit(Rect2(strike.position - origin, strike.size))
```

### GameMaker

Drag the strips into the Asset Browser: the end of the name tells GameMaker how many frames to cut. If a strip arrives as one
picture, use Image > Import Strip Image in the sprite editor with the number of frames in the name. GameMaker does not read
the origin or the speed from a picture, so `<sheet>.gamemaker.txt` lists them for every sprite.

A sheet of one clip names its strips `<sheet>_<view>_strip8.png`, one of several clips `<sheet>_<clip>_<view>_strip8.png`.
Without several views the view is left out. Characters other than letters, digits and `_` become `_`.

[Events](game-data.md#events) are in the same list with their `image_index`. For points and hit boxes add the sheet's own JSON to the Included
Files and read it with `json_parse`.

### RPG Maker

A character has four directions and three pictures of each, played as 1, 2, 3, 2; the second is also shown while
standing. So the sheet needs the views `tilt_down`, `tilt_left`, `tilt_right` and `tilt_up` (or `front`, `left`, `right` and `back`
of the front camera), and each clip becomes a file of its own: `$<sheet>.png`, or `$<sheet>_<clip>.png` if there are several.
The pictures are the frames at the start, a quarter and half of the clip, which in most walks are one step, the legs passing each
other and the other step. If the sheet has a clip with `idle` in its name, its first frame is the second picture of the others.

RPG Maker centres a picture on its tile, so the cells are widened until the origin is in the middle.

### Tiled

Open the `.tsx` in Tiled or add it to a map as an external tileset. The first tile of each animation plays it and has its name as the
property `animation`. Placed as an object, the character stands on the object's position.
[Points and hit boxes](game-data.md) are objects in each tile's collision editor, and a tile with events has their names as the property `events`.
