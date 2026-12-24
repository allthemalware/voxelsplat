# voxelsplat in the browser

A static web page, live at <https://allthemalware.github.io/voxelsplat/>, that
turns an animated 3D model into splat-voxel sprite sheets.
Everything runs in the browser: the model is read, posed and rendered on the
visitor's machine and is never uploaded. The renderer is voxelsplat's CPU renderer
compiled to WebAssembly (`crates/voxelsplat-wasm`), so the page gives the same
pixels as the Blender extension and the command-line tool.

## Using it

1. Drop a model on the page: `.glb`, `.gltf` with its `.bin` and texture files
   (select them together), `.fbx` or `.obj`. Draco- and meshopt-compressed glTF work.
2. Pick an animation clip, the frame rate, and whether it loops (a loop leaves out
   its last frame, which repeats the first). **In place** removes the root's travel
   over the ground, so a walk stays in its cell.
3. Set the size in tiles and the voxels per tile, from 8 up to 128 for finer
   detail. **Model faces** says which way the model's front points; glTF models face
   +Z. A note gives the voxel grid the model spans and warns when it is more than one
   part may span in the browser (16.8 million cells).
4. The model's colours are grouped into a palette of up to 32 from its materials,
   textures and vertex colours. Edit a colour, make it glow (it is then drawn in the
   emission pass), or give it the style look: bone and ash speckle with a halo in that
   colour, also drawn in the emission pass. Open a colour's row to give it a flecks
   look (flecks, grain, strata, plates, mottle or hatch, with a seed and, for grain
   and strata, an axis), a surface (metallic and roughness, which shade the splat and
   fill the specular sheet) and its own outline (default, none or a colour and width).
   Scenes that set any of these are written as format 1.5.0; others stay at 1.4.0.
5. Tick the angles to render, each one a row of the sheet: the four isometric
   corners (front-right, back-right, back-left, front-left) and the flat front,
   right, back, left and top. **Isometric set**, **Cube sides** and **All** tick
   those sets at once. There is no view from below. The **Top-down** group adds eight
   directions (down, down-right, right and so on) seen from above at a **View** you
   choose, from low to oblique, with **8 directions** and **4 directions** to tick them
   at once; the isometric group also has the four in-between corners. Scenes that use
   these are written as format 1.6.0.
6. Choose the rest of the look (tile and splat size, outline and separation lines
   between parts or colours, lighting, speckle, ASCII) and the output (auxiliary
   passes, including specular, and scale). Tile px follows the voxels per
   tile while it matches them, one splat per voxel; a note shows how many pixels a
   voxel covers and offers to match them again. The preview shows the current frame
   as you change settings, with the sheet's expected size.
   **Sheet layout** sets the largest side, a fixed cell with an anchor, spacing, extrude
   and powers of two; empty fields stay automatic. **Files for** ticks the engines
   (Aseprite, TexturePacker, Godot, GameMaker, RPG Maker, Tiled) to write files for;
   they are under **Files for engines** beside the downloads and in the ZIP. A format
   that can't be written gives a message and the others are still written.
   [docs/export.md](../docs/export.md) says how to use them.
   **Sort by depth** draws what is nearer over what is behind it, so floors do not cover
   props. **Limit colours** loads a palette file (`.hex`, `.gpl`, `.pal` or a PNG) and
   draws every sprite in only those colours, optionally dithered; a file that cannot be
   read shows its error and keeps the palette already loaded.
   The **Game** group, which works before a model is open, takes a game's look:
   **Open profile** reads a profile `.json` with the palette files it names (choose them
   together, or the page says which are missing and waits for them), lets you pick the
   variant and model, and sets the form; settings the page can't show are listed
   in one message. **Save profile** downloads the settings as `<name>.json`, which
   `voxelsplat-cli build` renders to the same look. A profile you opened is saved with
   only what you changed since: what concerns the model, or what its entry already sets,
   goes to that entry, the rest to the whole game, and with a variant chosen all of it to
   that variant. Choosing another variant or entry sets the form from the file
   again, so save first. A profile has one camera, so angles that need another are named
   and left out. **Match a screenshot** reads a PNG of the game as
   [`voxelsplat-cli match`](../docs/match.md) does: it sets Tile px and Voxels per tile
   to the tile size you give (16 by default), Splat px to 1, the outline, and the colours
   to draw in, and shows the pixel size it found. The screenshot becomes the preview's
   **screenshot** backdrop, drawn behind the sprite at the same pixel size; drag in the
   preview to move it.
7. **Render sprite sheet** draws every frame on all CPU cores and offers the
   sheets, a JSON sidecar, a ZIP of everything, and the frame scenes for the CLI.

A sheet holds at most 240 frames per angle. Each angle is one row.

The flat sides all use the front camera turned by quarter turns, so the lights,
which stay with the camera, fall on every side alike; its right side is the side
camera's view. Face shading (the classic lighting) shades only the isometric angles,
so pick a light to shade the flat ones.

### What a part is

Each part gets its own outline and moves as one body. The page gathers meshes into
parts the way the Blender extension sees objects: the meshes of one node (three.js
splits a glTF mesh into one mesh per material), or every mesh skinned to one
skeleton. A rigid part is voxelized once and moved by its transform, so its speckle
stays fixed to it; a skinned or morphing part is posed and voxelized every frame.

### The sidecar

`<model>_<clip>.json` keeps the fields of the Blender extension's sheet JSON
(`frame_count`, `frame_size`, `origin`, `fps`, `grid`, `frame_offsets`), so a game
that reads those sheets reads these, and adds `columns`, `rows` (each row's angle
`name`, such as `iso_front_right` or `left`, with its camera and quarter turns),
`times`, `image_size`, `scale`, `size_tiles` and `files` (one sheet per pass).
`origin` is the pixel of the scene origin in every cell.

### Scene files for the CLI

The scene-file archive holds every frame in voxelsplat's scene format (see
`docs/format.md`), one folder per view, with a `README.txt` giving the command.
For one view,

```sh
voxelsplat-cli sheet scenes/view0/*.json -o sheet.png --columns <frames> --scale <scale> --passes sheet
```

writes the same sheets byte for byte. With several views each folder renders as a
sheet of its own.

## Building and serving

Needs Rust with the `wasm32-unknown-unknown` target and Node.js 20 or newer.

```sh
rustup target add wasm32-unknown-unknown
cd web
npm ci
npm run build    # writes dist/: the page, the renderer and the three.js modules it uses
npm run serve    # http://127.0.0.1:8080
```

`dist/` is the whole site: copy it to any static host. CI publishes it to GitHub
Pages from every push to `main` that passes the tests. Serve `.wasm` files as
`application/wasm`. The page needs no special headers. It uses WebAssembly and
module workers, which current browsers support; it is tested in Chromium-family
browsers. `node build.mjs --no-wasm` rebuilds the page
without recompiling the renderer.

## Tests

```sh
npm test
```

builds `dist/` and runs:

- `engine.test.mjs`: the WebAssembly renderer reproduces the golden images of
  `fixtures/golden/` byte for byte, and its mesh upload, view and packing calls
  match the native renderer;
- `pipeline.test.mjs`: models built in code (`test/models.mjs`) go through loading,
  fitting, posing, colour grouping and rendering, without a browser;
- `zip.test.mjs`: the archive writer;
- `profile.test.mjs`: the settings save as a profile and a profile loads back as
  settings, and a screenshot is read;
- `browser.test.mjs`: the built page in a headless Chromium-family browser loads
  a model, renders sheets with every pass, and the scene files it writes give the
  same sheets from the native CLI; a profile opened with its palette file sets the
  form, gives a sheet in the palette's colours and saves back as it was. It is skipped when no browser is found; set
  `VOXELSPLAT_BROWSER` to a browser's path to choose one.

## Layout

| Path | What it does |
| --- | --- |
| `index.html`, `src/style.css` | The page. |
| `src/app.js` | Page logic: settings, preview, rendering, downloads. |
| `src/model.js` | Loads glTF, FBX and OBJ files with three.js; reads texture pixels. |
| `src/sampler.js` | Gathers meshes into parts, poses the model and converts it to voxelsplat's axes. |
| `src/colours.js` | Per-triangle colours and the palette grouping. |
| `src/project.js` | A loaded model: prepares meshes, samples frames, renders and packs sheets. |
| `src/scene.js` | Builds scene JSON in voxelsplat's format. |
| `src/sheet.js` | File names, the sidecar and the CLI note. |
| `src/pool.js`, `src/worker.js`, `src/jobs.js` | Web Workers, each with its own renderer. |
| `src/engine.js` | The JavaScript side of the WebAssembly renderer, including reading profiles and screenshots. |
| `src/profile.js` | The page's settings as a game profile and back. |
| `src/viewer.js` | The 3D view. |
| `src/zip.js` | Writes ZIP archives. |
| `build.mjs`, `serve.mjs` | Build `dist/` and serve it locally. |

three.js is MIT-licensed; its licence and the Draco decoder's are copied into
`dist/vendor/`.
