<!-- CONTRACT -->
# Files for game engines

voxelsplat writes the frame lists that engines and frameworks read, next to a sheet's PNG. They hold
the frames, the animations with their speed, and the point the character stands on.

```sh
voxelsplat-cli export sprites/fox_Walk.json --to aseprite,godot     # beside the sheet, or -o <dir>
```

In a [game profile](profile.md) `"exports": ["aseprite", "godot"]` makes `build` write them for every sheet.

| Name | Files | For |
|---|---|---|
| `aseprite` | `<sheet>.aseprite.json` | Phaser (`load.aseprite`), and importers for Aseprite's JSON in other engines |
| `texturepacker` | `<sheet>.atlas.json` | Phaser (`load.atlas`), PixiJS (`Assets.load`), and whatever else reads TexturePacker's "JSON (Hash)" |
| `godot` | `<sheet>.tres` | Godot 4, as the `SpriteFrames` of an `AnimatedSprite2D` |

Any [sheet file](sheet.md) works, also format 1 and those of the Blender extension.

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

### Phaser

```js
this.load.aseprite("fox", "fox_Walk.png", "fox_Walk.aseprite.json");
this.anims.createFromAseprite("fox");
this.add.sprite(x, y, "fox").play({ key: "Walk_down", repeat: -1 });
```

Phaser does not read the slice: call `setOrigin(originX / width, originY / height)` with the numbers of the sheet's own
JSON, or load `fox_Walk.atlas.json` with `load.atlas`, whose frames carry it.

### PixiJS

```js
const sheet = await Assets.load("fox_Walk.atlas.json");
const fox = new AnimatedSprite(sheet.animations.Walk_down);
fox.animationSpeed = 12 / 60;
```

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
