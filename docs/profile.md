# Game profiles

A profile is one JSON file that describes how sprites should look in your game, with the
models to render that way. `voxelsplat-cli build` renders all of them:

```sh
voxelsplat-cli build game.json -o sprites
```

```json
{
  "profile": 1,
  "name": "My game",
  "palette": "palettes/my-game.hex",
  "settings": {
    "voxels_per_tile": 16,
    "directions": 8,
    "views": [0, 1, 2, 3, 4, 5, 6, 7],
    "sheet": {"max_size": 2048, "spacing": 1, "power_of_two": true},
    "render": {
      "camera": {"kind": "tilt", "ground": 0.5},
      "tile_px": 16,
      "splat_px": 1,
      "outline": [20, 16, 24],
      "palette_lock": {"dither": "ordered"}
    }
  },
  "variants": {
    "day": {},
    "night": {"palette": ["#0d1b2a", "#1b263b", "#415a77", "#778da9", "#e0e1dd"]}
  },
  "models": [
    {"file": "models/fox.glb", "settings": {"size": 1.5, "clips": [{"name": "Walk"}]}},
    {"file": "models/wizard-v3.glb", "name": "wizard",
     "variants": {"night": {"settings": {"render": {"outline": null}}}}}
  ]
}
```

| Field | Meaning |
|---|---|
| `profile` | Format number, always 1. Required. |
| `name` | The game's name, for people. |
| `settings` | Model settings, see [model.md](model.md); `sheet` sets the layout, see [sheet.md](sheet.md). Any of them may be left out. |
| `palette` | The colours the finished image may use; see below. |
| `variants` | Named changes, each with its own `settings` and `palette`. |
| `exports` | Names of the engine formats to write beside every sheet, such as `["aseprite", "godot"]` (also `texturepacker`, `gamemaker`, `rpgmaker` and `tiled`); see [export.md](export.md). Top level only. |
| `models` | What to render. `file` is required. `name` starts the names of the written files; without it that is the file's name without its extension. Each model may have its own `settings`, `palette` and `variants`. |

Paths are relative to the profile. Unknown fields at these levels are errors, so typing
mistakes show up. Names (of models and variants) may use letters, digits, spaces, `-`, `_` and `.`, may not start with a
dot, and two models can't share a name.

## How the layers combine

Later layers win:

1. the profile's `settings`
2. the variant's
3. the model's
4. the model's entry for that variant

Objects are merged key by key. Everything else, lists and `null` included, replaces what
was there. A model's variant must also be one of the profile's variants.

## Palettes

`palette` is a file, a list of `"#rrggbb"` colours, or `null` for no limit. It fills in
`render.palette_lock.colors` (see [format.md](format.md)), so `dither` and `strength` can be set in
`settings.render.palette_lock`. The last layer that has a `palette` decides.

These files are read, recognised by their content:

- `.hex`: one `rrggbb` per line, with or without `#`; empty lines and lines that start with `;` are skipped
- `.gpl`: GIMP palettes
- `.pal`: JASC palettes, as Paint Shop Pro and Aseprite write them
- `.png`: every opaque colour of the image, in reading order

A colour that appears twice counts once. A palette holds 1 to 256 colours.

## The build command

```
voxelsplat-cli build <game.json> -o <dir> [--variant <name>]... [--model <name>]... [--threads N]
```

Without variants the sheets go straight into `<dir>`. With variants, each gets a folder named after it.
`--variant` and `--model` limit the build to those named. Every model and palette is read
and checked before the first file is written.

The [web page](../web/README.md) opens and saves profiles too, so a look made there builds the same here.
