<!-- CONTRACT -->
# Points, events and hit boxes

A sheet can tell the game where the hand or the muzzle is in every frame, in which frame the arrow leaves the bow, and
which part of the picture can be hit. It is all worked out from the model, so it stays right when the look, the size or the camera changes.

`voxelsplat-cli model` and `build` and the Godot addon write this into the [sheet's JSON file](sheet.md). The web page and the Blender extension
don't yet. Nothing here changes the images.

## Points

A point follows a node of the model: a bone, an empty, or an object. Give it a name in the [model settings](model.md):

```json
"points": {
  "hand": "Hand.R",
  "muzzle": {"node": "Staff", "offset": [0, 1.2, 0]}
}
```

`offset` is measured in the node's own axes and units, so it turns and moves with the node. `voxelsplat-cli model-info` lists the model's nodes.

Or name it in the model itself: give the node the custom property `{"voxelsplat": {"point": "hand"}}`. With `true` instead of a name the
point is called like the node. The settings win over the model, and `null` in the settings takes a point away.

The sheet's JSON file then has a list for every point, with one entry for each entry of `frames`:

```json
"points": {"hand": [[21.5, 14.25, 3], [22, 14, 3.5], ...]}
```

An entry is `[x, y, z]` in pixels. `x` and `y` are measured from the cell's top left corner, as for `origin`. `z` says how far the point
is in front of the model's middle, measured over the ground towards the viewer; it is negative behind it. So draw a glow over the sprite if `z`
is positive, and below it otherwise. With the `top` camera `z` is the height above the ground. `[x - origin.x, y - origin.y, z]` is also the
`offset` of a light for the addon's [relight](godot.md#relighting). Positions are rounded to hundredths.

## Events

An event is a moment of a clip, in seconds from its start:

```json
"clips": [{"name": "Cast", "events": {"release": 0.42}}]
```

Or in the model: the custom property `{"voxelsplat": {"events": {"release": 0.42}}}` of the animation. The settings win here too, and `null` takes an
event away. A time below 0 or after the clip's end is an error.

In the sheet's JSON file the clip has them in the order of their times:

```json
"clips": [{"name": "Cast", ..., "events": [{"name": "release", "time": 0.42, "frame": 5}]}]
```

`frame` counts from the clip's first frame. It is the frame that shows at that time.

## Hit boxes

With `"boxes": true` in the settings, the JSON file has the smallest rectangle around the drawn parts of every frame, without
outlines, also where another part hides them:

```json
"boxes": {
  "body": [[8, 4, 20, 40], [8, 5, 21, 39], ...],
  "strike": [null, [25, 10, 12, 6], ...]
}
```

An entry is `[x, y, width, height]` from the cell's top left corner, or `null` if nothing of it is drawn in that frame. `strike` holds the
[parts that strike](model.md), `body` all others. To have more boxes, name one for a part:

```json
"boxes": true,
"parts": {"Shield": {"box": "shield"}, "Cape": {"box": ""}}
```

A part belongs to one box only. With an empty name it belongs to none. In the model it is the custom property `{"voxelsplat": {"box": "shield"}}`.
A skinned character is usually one part, so it has one box. The boxes count all parts, also those in [layers](layers.md).
