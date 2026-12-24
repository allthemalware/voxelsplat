<!-- CONTRACT -->
# Sprite sheets and their sidecar

Every sheet comes with a JSON file of the same name that says where its frames are. The web
page, `voxelsplat-cli model` and `build`, and the Blender extension write the same fields. This
is format 2; format 1 had no `format` field and none of the fields marked (2).

All numbers are pixels of the written image, after `scale`.

| Field | Meaning |
|---|---|
| `format` (2) | 2 |
| `generator` | The program that wrote it |
| `model`, `animation` | The model's name and the clip's, `null` for a still or a sheet with several clips |
| `files` | The images by kind: `color`, and `normal`, `depth`, `part_id`, `emission`, `specular`, `shadow`, `roles` if rendered. All share one layout |
| `normal_space` | `world` or `screen`: the axes of the `normal` image. Only there if there is a `normal` file. Engines can light a sprite with it only in `screen` space |
| `image_size` | `[width, height]` of every image |
| `frame_size` | `[width, height]` of one cell. All cells of a sheet are the same size |
| `origin` | Where the model's origin lies in every cell, from the cell's top left corner. Draw the sprite with this point at the character's position on the ground |
| `columns` | The most cells beside each other |
| `margin` (2) | Pixels between the image's edge and the first cell |
| `spacing` (2) | Pixels between two cells |
| `clips` (2) | One entry per clip, see below |
| `frames` (2) | `{"x", "y"}` of every cell's top left corner, see below for the order |
| `rows` | One entry per view: `row`, `name` (2), `camera`, `rotation_steps`, and `turn` for 4, 8 or 16 directions |
| `frame_count`, `fps`, `loop`, `times` | Those of the first clip |
| `frame_offsets` | Per frame, how far into its cell the drawn image starts, its shadow included if there is a `shadow` file |
| `points`, `boxes` | Where named points and hit boxes are in every frame, if asked for; see [game-data.md](game-data.md) |
| `roles` | What the numbers in the `roles` image mean; see [shadow-roles.md](shadow-roles.md) |
| `layers` | The images of parts that have their own, by layer and kind; see [layers.md](layers.md) |
| `scale`, `size_tiles`, `grid` | How it was rendered |

## Clips and the order of frames

```json
"clips": [
  {"name": "Idle", "first": 0, "frame_count": 4, "fps": 6, "loop": true, "times": [0, 0.166667, 0.333333, 0.5]},
  {"name": "Walk", "first": 32, "frame_count": 8, "fps": 12, "loop": true, "times": [...]}
]
```

`frames` lists the first clip's frames, then the second's, and so on. Within a clip come all frames of
the first view, then all of the second. Frame `f` of view `r` of a clip is `frames[first + r * frame_count + f]`.
A still is one clip named `still` with one frame. A clip with [events](game-data.md#events) also has `events`.

In the image, each view of each clip starts on a new line of cells, and a view with more frames
than `columns` goes on in the next line.

## Names of views

`rows[].name` names what a view shows. Views in 4 or 8 directions are named after the way the model faces:
`tilt_down`, `tilt_down_right`, `tilt_right`, `tilt_up_right`, `tilt_up`, `tilt_up_left`, `tilt_left`, `tilt_down_left`
with the `tilt` camera and `iso_front_right`, `iso_right`, `iso_back_right`, `iso_back`, `iso_back_left`, `iso_left`,
`iso_front_left`, `iso_front` with the `iso` camera, in the order of the eight steps. Quarter turns of `iso` have
the same names (steps 0, 2, 4, 6). Quarter turns of the `front` camera are `front`, `right`, `back`, `left`, those of
`side` start at `right`, and `top` is `top`, with `top_1` to `top_3` for its turns. Quarter turns of `tilt` are its steps 0, 2, 4, 6.
Anything else is `<camera>_<step>_of_<count>`.

## Layout settings

`sheet` in the [model settings](model.md) or a [profile](profile.md) changes the layout. All of it is optional:

| Setting | Meaning |
|---|---|
| `max_size` | Largest width and height of the image. Views that are too wide for it go on in the next line |
| `cell` | `[width, height]` of every cell, instead of the smallest that fits. For engines that expect one size for all characters |
| `anchor` | Where the model's origin lies in a cell of that size. Without it, half the width, and a quarter of the width above the bottom, but never above the middle |
| `spacing` | Empty pixels between cells |
| `extrude` | How often the outermost pixels of a cell are repeated around it, so that no neighbour bleeds in when the engine scales or filters the sheet |
| `power_of_two` | Rounds the image's width and height up to 256, 512, 1024 and so on |
| `together` | Puts all clips of a model in one sheet, named after the model |

`max_size` and the rounding count the pixels of the written image. `cell`, `anchor`, `spacing` and `extrude` count
pixels before `scale`. Sprites are never cut off or shrunk: a cell that is too small, or a sheet that does not fit, is an
error that says what is needed.

With `extrude`, `margin` is that many pixels and `spacing` in the sidecar is twice as many more, so `frames` always
points at the cells themselves.
