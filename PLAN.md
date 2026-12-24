# voxelsplat: Architecture and Delivery Plan

**Status:** revised 23 December 2026
**Supported host:** Blender 4.2+ extension; initial release targets Linux x86_64, then Windows x86_64 and macOS arm64.

## Product boundary

VoxelSplat turns an explicitly selected Blender collection of rigid, animated mesh parts into a deterministic voxel scene and pixel-art exports. It is independent of any game engine at authoring and preview time.

Blender provides artist workflow, scene validation, evaluated mesh extraction, and interactive controls. Rust owns all pre-render math and export rendering: grid quantization, conservative voxelization, surface classification, speckle, projection, palette mapping, readability analysis, rasterization, atlas packing, and PNG/JSON emission.

The exported CPU renderer is the visual authority. Geometry Nodes, the Blender GPU overlay, and any standalone GPU viewer are optional interactive previews and must be compared against golden images; they are not export implementations.

## Architecture

```mermaid
flowchart LR
    Blender["Blender Extension (Python)\nUI + validation + evaluated mesh extraction"]
    Contract["Versioned Scene Contract\nJSON schema + fixtures"]
    Core["voxelsplat-core (Rust)\nvoxelize + project + analyse + rasterize"]
    Ffi["C ABI\nctypes adapter"]
    Outputs["PNG atlas + metadata\nnormal/depth/emission + voxel rig"]
    Preview["Optional GPU previews\nBlender / standalone"]

    Blender --> Contract
    Blender --> Ffi --> Core
    Contract --> Core
    Core --> Outputs
    Core --> Preview
```

### Rust boundary

- The core is a pure Rust library with no Blender or Python dependency.
- A separate `cdylib` exposes a narrow C ABI, loaded with `ctypes.CDLL`. Every ABI type is `#[repr(C)]`; no Rust strings, `Vec`, panics, or allocator ownership cross the boundary.
- The ABI uses caller-provided buffers (`required_count` then `write`) and integer status codes with a copied error message. Rust code never calls `bpy`, and Blender data is copied before native work begins.
- Build one shared library per supported OS/architecture and package it in the extension. Use Blender's platform-split extension builds. A pure-Python diagnostic fallback may validate/export source data but must never claim visual parity or production performance.
- PyO3 is deferred. It may become a convenience API for the standalone CLI, but it would add CPython/embedded-Python packaging constraints without improving the stable Blender boundary.

### Deterministic rendering contract

- Scene coordinates use `f32` only at import. Computation uses IEEE binary64 basic operations only (no transcendental functions or FMA) with explicit evaluation order, so grid coordinates, projected pixel positions, depth tie-breaks, random seeds and raster coverage are bit-reproducible.
- A voxel cell is anchored by integer grid coordinates; the schema defines the origin and cell size. Speckle is a versioned hash of stable part ID, local grid coordinate, and seed.
- The CPU renderer uses an explicit draw ordering and depth tie-breaker. Parallel work is limited to independent parts/frames; final compositing and atlas placement are serialized in a documented order.
- Output is sRGB RGBA PNG with a declared alpha convention. Palette quantization operates on specified linear/sRGB conversions, not Blender viewport defaults.
- GPU previews are allowed to be fast but are measured against the CPU golden output with a stated tolerance. Exact export bytes come only from the CPU renderer.

### Voxelization policy

The exporter supports three explicit modes:

1. **Surface:** conservative triangle/box overlap; valid for open meshes and cards.
2. **Solid required:** surface voxelization plus interior fill; rejects non-manifold, open, self-intersecting, or ambiguous meshes.
3. **Solid fallback:** reports topology issues and exports surface cells only when the user explicitly accepts the result.

No mode promises watertight output without topology prerequisites. The validator reports these prerequisites before export.

## Versioned scene contract

`format_version` is required on every sidecar. The contract specifies:

- export collection, stable part IDs, hierarchy, local pivots, object-to-part transforms, roles, and strike flags;
- grid origin, voxel size, hash seed, camera/projection, image size, pixel scale, palette, and shading configuration;
- animation sampling rate, frame range, selected action/NLA track, and per-frame transform convention;
- image origin, crop/padding, atlas packing order, JSON schema, and normal/depth/emission encodings;
- compatibility rules: a reader rejects unknown major versions and ignores (does not keep) unknown fields from newer minor versions.

`fixtures/` contains input scene-contract JSON, expected occupancy, and golden PNG/metadata for a cube, a thin card, an open mesh rejection, a rigid hierarchy, and an animated strike part.

## Delivery milestones

### M0 — Contract and reproducibility gate

- [x] Publish `docs/format.md`, `docs/conventions.md`, and the JSON schema.
- [ ] Add fixtures and test every fixture in single-threaded and parallel configurations.
- [x] Establish golden PNG and metadata tests (PNG goldens done; metadata and source hashes pending).
- [x] Add a benchmark corpus (`tools/bench_corpus.py`, results in `docs/benchmarks.md`) and record hardware, build profile, mesh triangle count, cell count, latency, and peak memory.

**Exit:** a contract fixture produces byte-identical metadata and pixels on repeated runs and reports its topology validity.

### M1 — Rust reference core

- [x] Implement coordinate quantization, part-ID hashing, deterministic speckle, camera transforms, palette conversion, and the CPU sprite rasterizer.
- [x] Implement conservative SAT surface voxelization and topology diagnostics.
- [x] Implement solid fill only after surface behavior is validated against fixtures.
- [x] Implement frame-level parallelism with bounded workers; verify byte-identical output at 1 and N threads.
- [x] Add a Rust CLI that renders a contract fixture to PNG (JSON metadata output pending).

**Exit:** CLI renders the M0 fixture set deterministically and benchmark results meet an agreed baseline before optimization claims are made.

### M2 — Native boundary and Blender MVP

- [x] Design, document, and test the C ABI from Rust and Python without Blender.
- [x] Build and package platform-specific libraries (linux-x64 verified); test a clean extension ZIP installation.
- [x] Implement a Blender panel for collection selection, validation, preview parameters, and export.
- [x] Extract triangulated evaluated meshes through Blender's dependency graph at each sampled frame.
- [x] Export a single isometric sprite sheet plus sidecar using the Rust reference core.

**Exit:** a clean Blender installation exports the reference asset headlessly and interactively with the same golden files.

### M3 — Artist workflow

- [ ] Live preview window: a native window that watches the exported scene contract, re-renders it with the CPU renderer, switches camera, palette and scale, and scrubs frames; a Blender toggle re-exports on edit.
- [x] Add a palette sub-panel for role colours, with a button that lists the roles still rendering grey.
- [ ] Add action/NLA selection, diagnostic reports, crop/padding controls, outline colour, and 2D views.
- [x] Add normal, depth, part_id, emission (unshaded colour for `emissive`/`style` roles, black elsewhere) passes whose encoding is documented and fixture-tested.
- [x] Add material looks (more speckle patterns and seeds per role), surfaces (metallic and roughness for lighting and a `specular` pass) and per-section outlines with separation lines (format 1.5); the Blender settings for them come later.
- [ ] Add an approximate Geometry Nodes/GPU preview, clearly labeled as preview-only until parity tests pass.
- [ ] Add a second reference asset and user documentation/tutorial.

### M4 — Optional products and integrations

- [x] Add multi-angle/turntable export after fixed camera views are stable: done on the web page and in `voxelsplat-model`; the Blender extension does not have it yet.
- [x] Gorecraft speckle parity as an opt-in `look.speckle: "gorecraft"` mode, tested against vectors from the game's own implementation (full rig adapter still pending; the left-handed world conversion stays on the consumer side).
- [x] Load glTF models and render their clips to sheets in Rust (`voxelsplat-model`, CLI `model-info` and `model`; `docs/model.md`), including skinned and morphing meshes, posed every frame.
- [ ] Consider skinned meshes only after defining how animated deformation maps to stable part-space voxel identities.

## Godot extension

`crates/voxelsplat-godot` wraps `voxelsplat-model` as a GDExtension (godot-rust, `api-4-7`,
loads in Godot 4.2 and later). A model is loaded from bytes and rendered on a worker thread
that holds only Rust data; the `Image`s are built on the calling thread when the result is
taken, so rendering needs no engine threading support. Progress and cancellation work per
clip because the model renderer reports no finer steps. `.github/workflows/godot.yml` builds
Linux, Windows, macOS (universal) and Android (arm64, x86_64) libraries and packages the addon.

## Known limits

- Voxelization memory: each part fills a dense grid over its bounding box plus a
  one-cell margin, at 5 bytes per cell (state and role). The cell limit
  (`DEFAULT_MAX_CELLS`, 2^25) caps one part at about 160 MiB, but parts voxelize
  in parallel, so peak memory can reach that times the worker count. Props stay
  far below it; a large part at a small voxel size hits the cell limit instead.
  If this matters: a sparse or bricked grid (for example 16^3 blocks allocated on
  touch), roles kept only for shell cells, or a shared budget that limits how
  many large parts voxelize at once.
- Sprite sheets voxelize every part again for every frame, although part-local
  geometry of a rigid part does not change. Caching voxelizations by mesh, grid
  and topology mode would remove that work.

## Non-goals for the first release

- No promise of 500,000 cells at a fixed frame rate before benchmark evidence.
- No custom viewport renderer as the exported-image source.
- No automatic repair of invalid topology.
- No skinned-mesh support or sockets/IPC before the rigid-part export contract is stable. The live preview reloads from files.

## Research decisions and sources

- Blender extensions require a manifest and support platform-targeted packages and bundled dependencies: [extension manual](https://docs.blender.org/manual/en/latest/advanced/extensions/creating_extensions.html), [manifest schema](https://developer.blender.org/docs/features/extensions/schema/1.0.0/).
- Evaluated meshes must be read through Blender's dependency graph so modifiers, constraints, and animation are represented: [Depsgraph API](https://docs.blender.org/api/current/bpy.types.Depsgraph.html).
- C ABI ownership must remain on the allocating side and no panic may unwind through FFI: [Rustonomicon FFI](https://doc.rust-lang.org/nomicon/ffi.html).
- GPU rasterization does not guarantee bit-exact results across hardware and drivers, motivating a CPU export authority: [OpenGL registry](https://registry.khronos.org/OpenGL/).
- Fixed-point coverage and an explicit edge rule avoid boundary ambiguity in the CPU renderer: [top-left rasterization rule](https://learn.microsoft.com/en-us/windows/win32/direct3d11/d3d10-graphics-programming-guide-rasterizer-stage-rules).
