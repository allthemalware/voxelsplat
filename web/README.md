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
3. Set the size in tiles and the voxels per tile. **Model faces** says which way the
   model's front points; glTF models face +Z.
4. The model's colours are grouped into a palette from its materials, textures and
   vertex colours. Edit a colour, make it glow (it is then drawn in the emission
   pass), or give it the style look: bone and ash speckle with a halo in that colour,
   also drawn in the emission pass.
5. Choose the look (camera, one view or all four turns, tile and splat size,
   outline, lighting, speckle, ASCII) and the output (auxiliary passes, scale). The
   preview shows the current frame as you change settings.
6. **Render sprite sheet** draws every frame on all CPU cores and offers the
   sheets, a JSON sidecar, a ZIP of everything, and the frame scenes for the CLI.

A sheet holds at most 240 frames per view. Each view is one row.

### What a part is

Each part gets its own outline and moves as one body. The page gathers meshes into
parts the way the Blender extension sees objects: the meshes of one node (three.js
splits a glTF mesh into one mesh per material), or every mesh skinned to one
skeleton. A rigid part is voxelized once and moved by its transform, so its speckle
stays fixed to it; a skinned or morphing part is posed and voxelized every frame.

### The sidecar

`<model>_<clip>.json` keeps the fields of the Blender extension's sheet JSON
(`frame_count`, `frame_size`, `origin`, `fps`, `grid`, `frame_offsets`), so a game
that reads those sheets reads these, and adds `columns`, `rows` (the camera of each
row), `times`, `image_size`, `scale`, `size_tiles` and `files` (one sheet per pass).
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
- `browser.test.mjs`: the built page in a headless Chromium-family browser loads
  a model, renders sheets with every pass, and the scene files it writes give the
  same sheets from the native CLI. It is skipped when no browser is found; set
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
| `src/engine.js` | The JavaScript side of the WebAssembly renderer. |
| `src/viewer.js` | The 3D view. |
| `src/zip.js` | Writes ZIP archives. |
| `build.mjs`, `serve.mjs` | Build `dist/` and serve it locally. |

three.js is MIT-licensed; its licence and the Draco decoder's are copied into
`dist/vendor/`.
