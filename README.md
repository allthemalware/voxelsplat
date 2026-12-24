# voxelsplat

Model small animated props in Blender and see them as **splat voxels**: solid masses of tiny voxels drawn as grid-snapped squares with a fixed speckle. The look comes from the traps in Gorecraft, a game by the same author.

<p>
  <img src="docs/images/trap_iso0.png" alt="A spike trap rendered in isometric view" width="152">
  <img src="docs/images/trap_iso1.png" alt="The same trap rotated a quarter turn" width="160">
  <img src="docs/images/trap_side.png" alt="The same trap from the side" width="160">
</p>

## See it in action

This is the Khronos [Fox](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/Fox), a standard 3D test model, drawn by Blender's own renderer and by voxelsplat. Both sides use the same mesh, pose, camera and scale, so the renderer is the only difference.

![The Fox walking, rendered by Blender on the left and by voxelsplat on the right](docs/images/fox_walk_compared.gif)

![The Fox running, rendered by Blender on the left and by voxelsplat on the right](docs/images/fox_run_compared.gif)

The same pose from all four sides, Blender above and voxelsplat below:

![Four isometric views of the Fox in each renderer](docs/images/fox_views.png)

The voxelsplat frames are sprite sheets straight from the Blender extension, shown at twice their size. The Fox is 8 tiles long with a voxel size of 1/16, and its four texture colours are set as roles in the **Palette** panel; everything else is at its default. It is one skinned mesh, so its speckle shifts a little as the body bends; on rigid parts it stays put.

![The Fox in Blender's 3D Viewport beside the VoxelSplat panel](docs/images/blender_panel.png)

The settings change the look a great deal. Here the Fox walks under one after another: voxel size, splat size, outline, rotation, camera and palette, and last the depth pass that **Export Passes** writes beside each sheet.

![The Fox walking in voxelsplat as the settings change, one caption at a time](docs/images/fox_settings.gif)

Outlines can be thinner than a splat, and **ASCII** redraws the ink as characters: square cells from one splat upwards, a choice of character ramps, and an optional background colour behind each character.

![The Fox with a 1 pixel outline, then as ASCII characters of several sizes and ramps](docs/images/fox_outline_ascii.gif)

**Scene Lights** shades the splats from Blender's own lights in place of the fixed face shading. Here a warm key, a blue fill and a white rim light the walk; the middle panel is the default shading for comparison.

![The Fox under three lights: Blender, voxelsplat with face shading, and voxelsplat with scene lights](docs/images/fox_three_lights.gif)

To make these pictures yourself, install the extension in Blender 4.4 or newer and ImageMagick 7, download [Fox.glb](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/Fox/glTF-Binary) and run:

```sh
blender --background --python-exit-code 1 --python examples/fox_demo.py -- Fox.glb out/
blender --background --python-exit-code 1 --python examples/fox_settings.py -- Fox.glb out/
blender --background --python-exit-code 1 --python examples/fox_passes.py -- Fox.glb out/
```

The Khronos [BrainStem](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/BrainStem) robot, a standard animation test model made of many parts, each with its own flat colour, under a key, a strong blue side light and a rim:

![The BrainStem robot under three lights: Blender, voxelsplat with face shading, and voxelsplat with scene lights](docs/images/brainstem_three_lights.gif)

```sh
blender --background --python-exit-code 1 --python examples/brainstem_demo.py -- BrainStem.glb out/
```

A fantasy character: the Mage from Kay Lousberg's [KayKit Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0) pack, skinned body parts with a hat, a cape, a wand and a book. Its colours come from one texture with shading baked in, so the script groups the colours its faces use into a dozen roles.

![The KayKit Mage idling, walking and casting a spell: Blender beside voxelsplat](docs/images/mage_compared.gif)

```sh
blender --background --python-exit-code 1 --python examples/mage_demo.py -- Mage.glb out/
```

**Export Passes** writes a depth map and a normal map beside every sheet. Here the view turns a quarter each loop: normals in world space change colour with the view, while **Normal Space: Screen** keeps red for right, green for up and blue for towards the viewer, whichever way the Fox is turned.

![The Fox walking and turning beside its depth map and its normal maps in world and screen space](docs/images/fox_passes.gif)

In a game engine the sprites can be lit live. With **Normal Space: Screen** the normal pass becomes a normal map for 2D lights; here Godot lights a dungeon hall of voxelsplat sprites with one lamp, and the Fox walks under it. Left, the same sprites without their normal maps light up evenly; right, every face takes the light by which way it turns, and the shadows are cast from the lamp across the floor.

![A Godot hall lit by one lamp, with flat sprites on the left and screen-space normal-mapped sprites on the right, as the Fox walks under the lamp](docs/images/godot_hall.gif)

In a second scene the Mage casts a fireball down the darkened hall at a training dummy. The fireball carries a light with it: the floor, the pillars and the Mage take its light by which way they face as it flies past, their shadows swing round behind them, and it bursts on the dummy in a flash.

![The Mage casting a fireball at a training dummy in the Godot hall, with flat sprites on the left and screen-space normal-mapped sprites on the right](docs/images/godot_fireball.gif)

The Godot project is in [examples/godot_demo](examples/godot_demo/README.md), with the script that renders its sprites.

<sub>Fox model by PixelMannen ([CC0](https://creativecommons.org/publicdomain/zero/1.0/)); rigging and animation by tomkranis, and glTF conversion by AsoboStudio and scurest (both [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)). It was resized, turned and re-rendered for these pictures, which are also under CC BY 4.0.</sub>

<sub>Mage model by [Kay Lousberg](https://www.kaylousberg.com) ([CC0](https://creativecommons.org/publicdomain/zero/1.0/)).</sub>

<sub>BrainStem model © 2017 Smith Micro Software, Inc., by Keith Hunter, under the [Poser EULA](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/LICENSES/LicenseRef-Poser-EULA.txt); it was resized, turned and re-rendered for this picture.</sub>

## What it is

The goal is a tool anyone can use to make art in this style, not only for one game. What exists today:

- A **Blender extension** (4.2 or newer): model and animate rigid parts with a few naming conventions, then preview the current frame or export a PNG or sprite sheet.
- A **deterministic Rust renderer** that writes PNG sprite sheets, metadata and auxiliary maps (normal, depth, part ID, emission, specular). The same input gives the same bytes on every machine and thread count.
- A **command-line tool** and a **C interface** around that renderer.
- Optional **shadow and roles sheets** beside a model's sprite sheet: the shadow on the ground, and which role each pixel has and how bright it is, for team colours ([docs/shadow-roles.md](docs/shadow-roles.md)).
- A **[web page](https://allthemalware.github.io/voxelsplat/)** that turns an animated glTF, FBX or OBJ model into sprite sheets without Blender. It runs the same renderer, compiled to WebAssembly, entirely in the browser (see [web/README.md](web/README.md)). It offers eight top-down directions, depth sorting and a palette file to limit the colours to. It also opens and saves game profiles and reads a screenshot of the game, showing the sprite in front of it.

A live preview window and a faster GPU preview inside Blender are planned; see [PLAN.md](PLAN.md).

Status: early, version 0.2. The scene format is versioned (`docs/format.md`) and may still gain fields.

## Install

Everything is on the [releases page](https://github.com/allthemalware/voxelsplat/releases). When GitHub had no macOS machine to build on, that release has no macOS files.

**Blender extension.** Download the ZIP for your platform, then in Blender use Preferences → Get Extensions → Install from Disk. Linux builds are tested in Blender on every change; macOS and Windows builds pass the renderer tests but have not yet been tried inside Blender. See [blender_extension/README.md](blender_extension/README.md) for the workflow, conventions and building from source.

**Godot addon.** Download `voxelsplat-godot-<version>.zip` and unpack it into your Godot project, so that `addons/voxelsplat/voxelsplat.gdextension` exists. See [docs/godot.md](docs/godot.md).

**Command line.** Download `voxelsplat-cli-<version>-<platform>.zip` (`linux-x64`, `windows-x64` or `macos-arm64`) and unpack it anywhere. Run `voxelsplat-cli --help` for the commands.

## In the browser

**Try it at <https://allthemalware.github.io/voxelsplat/>.** Your model stays on
your machine: it is read and rendered in the browser and never uploaded.

To build and serve it yourself:

```sh
rustup target add wasm32-unknown-unknown
cd web && npm ci && npm run build && npm run serve   # http://127.0.0.1:8080
```

Drop a model on the page, pick a clip and render. The page offers the sprite
sheets with every pass, a sidecar JSON in the Blender extension's sheet format,
and the frame scenes, which the CLI turns into the same sheets byte for byte.
Open a game's profile or a screenshot of it first and the sprite is previewed in the
game's look; **Save profile** writes a profile that `voxelsplat-cli build` renders the same way.
`web/dist/` is a static site that can be copied to any web host.

## From a model file, without Blender

`voxelsplat-model` loads a glTF 2.0 model (`.glb`, or `.gltf` with its buffers and
textures) and renders its clips to the same sheets, passes and sidecar as the web
page, with no Blender and no browser. It reads and returns bytes only, so a game
can link it.

```sh
cargo run -p voxelsplat-cli -- model-info trap.glb          # clips, parts, roles, palette (JSON)
cargo run -p voxelsplat-cli -- model trap.glb --settings trap.settings.json -o sheets/
```

Settings (facing, size, roles, strike parts, clips, views, passes and the render
look) and the conventions for models made in Blender are in `docs/model.md`. The sidecar can
also give the game named points (a hand or a muzzle) for every frame, events of a clip and
hit boxes, all worked out from the model; see `docs/game-data.md`. Chosen parts, such as a
weapon, can get images of their own to draw over the sheet; see `docs/layers.md`.

## In Godot

`crates/voxelsplat-godot` is a Godot 4.2+ extension (an addon, `addons/voxelsplat/`) that
loads a glTF model from bytes and renders its clips to `Image`s per pass, plus the
sidecar, on worker threads, so a game can make its sprite sheets when a level loads.
Models can also be baked in the editor: a `.glb` imports as a `SpriteFrames`, and the game
needs neither the model nor the addon (`docs/godot-sprites.md`). See `docs/godot.md`.

## Command line

```sh
cargo run -p voxelsplat-cli -- validate fixtures/trap.scene.json
cargo run -p voxelsplat-cli -- render fixtures/trap.scene.json -o trap.png --scale 4 \
    --json trap.json --passes trap          # also writes trap_{normal,depth,id,emission,specular}.png
cargo run -p voxelsplat-cli -- sheet frame1.json frame2.json -o sheet.png --columns 8 \
    --passes sheet                          # also writes sheet.json and sheet_{normal,depth,id,emission,specular}.png
cargo run --release -p voxelsplat-cli -- bench fixtures/trap.scene.json
```

Splats snap to the pixel grid with the `stable` rule by default, so parts moved
by whole splats shift exactly and rounding noise does not make them flicker.
`"render": {"snap": "nearest"}` (or **Snap: Nearest** in Blender) selects the
original rounding rule. See `docs/format.md`.

Each render is cropped to its content, and its metadata (`--json`, the sheet
sidecar, and `VsImage` in the C interface) gives the pixel position of the scene
origin. Sprite sheets align frames on that point, so parts that do not move
stay still between frames.

Auxiliary passes (`render_passes`): `normal` encodes the camera-rotated normal as
`round((n*0.5+0.5)*255)`; `depth` is grey 1..=255 (255 nearest) normalized over
the drawn splats of the render, or of all frames together for `sheet --passes`, so
a part keeps its grey while others move; `part_id` stores `part_index + 1` in red (low)
and green (high); `emission` holds the unshaded palette colour of `emissive` and
`style` splats and is black elsewhere; `specular` (scene format 1.5) holds the
specular colour in RGB and the gloss in alpha, from the `surfaces` of the render
settings, for a 2D engine's specular slot (Godot's `CanvasTexture`). They are written
only where an ink splat is visible. `"render": {"normal_space": "screen"}` (or **Normal Space: Screen** in
Blender) writes the normal pass in screen axes (X right, Y up, Z towards the
viewer), ready as a normal map for 2D lighting in a game engine; flip green for
engines that use the DirectX convention. In Blender, **Export Passes** writes the same images beside an exported PNG or
sprite sheet.

## Looks, surfaces and outlines

Scene format 1.5 adds three opt-in groups of render settings that help a model sit
with the rest of a game's art; scenes that use none render as before.
`looks` and `role_looks` give each role a speckle pattern (`flecks`, `none`, `grain`,
`strata`, `plates`, `mottle`, `hatch` or a `tile` of your own) with its own seed,
scale and fleck colours. `surfaces` give each role a metalness and roughness for
the `specular` pass and for highlights under `lighting`. `part_outlines` and
`role_outlines` choose the halo of each section, and `separation` draws lines where
one section overlaps another. `fixtures/trap_looks.scene.json` uses all of them;
`docs/format.md` has the details.

## Using it in your game

- [docs/sheet.md](docs/sheet.md) describes the layout of a sheet and its JSON file.
- `voxelsplat-cli export` and a profile's `exports` write the files that Phaser (Aseprite
  or TexturePacker JSON), PixiJS (TexturePacker JSON), Godot 4 (`SpriteFrames`), GameMaker (strips),
  RPG Maker (character files) and Tiled (tilesets) read, so a sheet works without a loader of your own. See [docs/export.md](docs/export.md).
- The sprite sheets, passes and JSON you export are yours. The licence covers
  voxelsplat's code, not what it draws. The licence of your own model still applies.
- Shipping the Godot addon, the C library or the WebAssembly renderer inside a game
  means the game ships GPL-3.0-or-later code, so the whole game has to be distributed
  under compatible terms. A game that can't do that should render its sheets
  beforehand and ship the images.

This is a summary, not legal advice; the licence text is in [LICENSE](LICENSE).

## Development

The workspace holds the scene contract (`crates/voxelsplat-contract`), the CPU
renderer (`-core`), the CLI (`-cli`), the C interface (`-ffi`, see
`docs/ffi.md`) and its Python bridge (`python/`), the WebAssembly interface
(`-wasm`), the Godot extension (`-godot`, see `docs/godot.md`), the Blender extension (`blender_extension/`) and the web page
(`web/`). The CPU renderer is the visual authority for exports.

```sh
cargo test --workspace
cargo build --release -p voxelsplat-ffi
(cd python && python3 -m unittest)
(cd blender_extension && python3 -m unittest tests.test_pure)
python3 blender_extension/build.py
(cd web && npm ci && npm test)
blender --background --factory-startup --python-exit-code 1 --python blender_extension/tests/blender_smoke.py
```

Golden images live in `fixtures/golden/`; regenerate them after an intentional
look change with `VOXELSPLAT_UPDATE_GOLDEN=1 cargo test -p voxelsplat-core --test golden`.
`batch::render_frames` renders frames in parallel with byte-identical output for
any thread count.

A tag `vX.Y.Z` that matches the Cargo and extension versions builds the
extension for each platform and creates a draft GitHub release.

## Licence

GPL-3.0-or-later (see [LICENSE](LICENSE)). Blender add-ons must be GPL-compatible.
The optional `gorecraft` speckle mode reproduces Gorecraft's speckle algorithm; its
author contributes it to this project under the same licence.
