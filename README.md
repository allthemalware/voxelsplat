# voxelsplat

Model small animated props in Blender and see them as **splat voxels**: solid masses of tiny voxels drawn as grid-snapped squares with a fixed speckle, the look used for the traps in Gorecraft.

The goal is a tool anyone can use to make art in this style, not only for one game:

1. A Blender add-on: model and animate with a few naming conventions, then export.
2. A deterministic Rust renderer that writes PNG sprite sheets, metadata, and auxiliary maps.
3. Blender and standalone GPU previews that are checked against the Rust renderer's golden images.

Status: early implementation. See [PLAN.md](PLAN.md) for the delivery plan and [HANDOVER.md](HANDOVER.md) for decisions and next steps.

## Building and running

This is the contract-first Rust implementation of VoxelSplat.

This workspace holds the scene contract, a deterministic CPU reference renderer,
a CLI, a C ABI crate (`voxelsplat-ffi`) and a Blender extension
(`blender_extension/`). The CPU renderer is the visual authority for exports.

```sh
cargo test --workspace
cargo run -p voxelsplat-cli -- validate fixtures/trap.scene.json
cargo run -p voxelsplat-cli -- render fixtures/trap.scene.json -o trap.png --scale 4 \
    --json trap.json --passes trap          # also writes trap_{normal,depth,id}.png
cargo run -p voxelsplat-cli -- sheet frame1.json frame2.json -o sheet.png --columns 8
cargo run --release -p voxelsplat-cli -- bench fixtures/trap.scene.json
```

Golden images live in `fixtures/golden/`; regenerate them after an intentional
look change with `VOXELSPLAT_UPDATE_GOLDEN=1 cargo test -p voxelsplat-core --test golden`.

Auxiliary passes (`render_passes`): `normal` encodes the camera-rotated normal as
`round((n*0.5+0.5)*255)`; `depth` is grey 1..=255 (255 nearest) normalized over
the drawn splats; `part_id` stores `part_index + 1` in red (low) and green (high).
They are opaque only where an ink splat is visible. `batch::render_frames`
renders frames in parallel with byte-identical output for any thread count.

See [PLAN.md](PLAN.md) for milestones and architecture.

Licence: GPL-3.0-or-later (see [LICENSE](LICENSE)). Blender add-ons must be GPL-compatible.
