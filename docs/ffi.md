# Native C ABI

`voxelsplat-ffi` builds a `cdylib`/`rlib` with a narrow C interface. The
hand-maintained header is `crates/voxelsplat-ffi/include/voxelsplat.h`.
`vs_abi_version()` currently returns `4`; `vs_version()` returns a static,
NUL-terminated crate version string.

## Status codes

| Code | Meaning |
| --- | --- |
| 0 | success |
| 1 | invalid argument or null pointer |
| 2 | JSON parse error |
| 3 | scene validation error |
| 4 | voxelization/build error |
| 5 | render error (output too large) or PNG encoding error |
| 99 | caught internal panic |

Each non-zero status stores a descriptive message in thread-local storage.
`vs_last_error_message(buf, cap)` returns the full UTF-8 byte length excluding
NUL. For a non-null buffer and nonzero capacity it copies as much complete UTF-8
as fits, appends NUL, and leaves room for that terminator. A successful status
clears the current thread's message.

## Buffer ownership

`vs_render_scene_json`, `vs_render_scene_passes` and `vs_render_scene_png` write
into caller-provided output structs. On success the library allocates their
buffers as Rust boxed slices; callers must release them only with `vs_image_free`
(both image functions) and `vs_bytes_free`, respectively. These functions zero their struct after freeing, accept a null
struct pointer, and can safely be called repeatedly on an already-zeroed struct.
Do not change the returned pointer or length before freeing, use C `free`, or
retain the buffer after its matching free. Initialize output structs before use
and free an existing buffer before reusing its struct. Input JSON must remain
readable throughout the synchronous call. No Rust panic crosses the ABI.

## Rendering

`vs_validate_scene_json` parses and validates a scene. The render functions also
validate; the PNG variant renders at integer scale 1 through 64 inclusive. An
RGBA image is tightly packed, straight-alpha, row-major with a top-left origin.
PNG bytes use the core renderer's deterministic encoder. Output over the size
limits in `docs/format.md` (after scaling) returns status 5; nothing is allocated.

`VsImage.origin_x` and `origin_y` give the pixel position, from the top-left
corner, where the scene origin projects; it may lie outside the image. Each
image is cropped to its content, so align animation frames on this point rather
than centring them.

## Auxiliary passes

`vs_render_scene_passes(json, len, depth_range, out)` fills `VS_PASS_COUNT` (6)
images in the order colour, normal, depth, part ID, emission, specular
(`VS_PASS_COLOR` through `VS_PASS_SPECULAR`). They share one size and origin, and
encode the passes as described in the readme. On failure all six are zeroed.

The specular image (scene format 1.5) is the map a 2D engine's specular slot takes,
for example Godot's `CanvasTexture.specular_texture`: RGB is the specular colour
and alpha the gloss, both from the `surfaces` of the scene's `render` settings (see
`docs/format.md`). Pixels without ink, and matte ink (roughness 1), have alpha 0.

Depth is grey 1..=255, nearest brightest. With a null `depth_range` it is
normalized over the render's own splats. To give an animation one depth scale,
call `vs_scene_depth_range(json, len, &far, &near, &found)` for every frame,
take the smallest `far` and largest `near` of the frames where `found` is 1, and
pass `{far, near}` to each frame's `vs_render_scene_passes`; depths outside it
clamp. The range must be finite, or the call returns status 1.

### ABI history

- 4: `vs_render_scene_passes` writes a sixth image, specular (`VS_PASS_COUNT` is 6).

- 3: added `vs_scene_depth_range` and `vs_render_scene_passes`; earlier functions
  are unchanged.
- 2: `VsImage` gained `origin_x` and `origin_y` after `len`.
- 1: first version.
