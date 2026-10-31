# Rust integration decision record

## Decision

Use a pure Rust core and a narrow C ABI loaded from Blender with
`ctypes.CDLL`. Do not use PyO3 in the Blender extension's first release.

## Why

All expensive, host-independent work belongs in Rust: triangle processing,
voxel occupancy, hashing, projection, palette evaluation, diagnostics,
software rasterization, atlas packing, and image encoding. Blender Python
remains responsible for `bpy` UI, user-visible diagnostics, selecting the
export collection, and copying evaluated mesh data into the contract.

The C ABI does not depend on a particular CPython ABI and has a straightforward
platform packaging model. It is therefore a better initial boundary for
Blender's embedded Python than a native Python module. PyO3 remains a
reasonable later choice for a standalone Python package or CLI, especially with
its stable-ABI support, but it is not required by the core.

## Required ABI shape

The initial `voxelsplat-ffi` crate exports a versioned C ABI with JSON-based
scene validation and rendering entry points. RGBA and PNG output use explicit
`#[repr(C)]` pointer/length structs; buffers are Rust-owned boxed slices and
must be released by matching ABI free functions. Integer statuses and a
thread-local error string report failures. No Rust `Vec` or `String` crosses
the boundary, and callers keep JSON storage alive until each synchronous call
returns.

Every exported function catches panics before they cross the FFI boundary.
Allocation and deallocation always occur in the same runtime. Rust worker
threads never call Blender or Python APIs.

## Packaging

The extension will contain one native library for each supported platform and
architecture. Blender's manifest declares those platforms and packaging uses
the extension build tooling's platform split. The extension fails with a clear
diagnostic if its library is unavailable; it does not pretend a partial
Python fallback produces equivalent art.

## Rendering

The Rust CPU renderer is authoritative for exports and golden tests. Its
coverage and depth tie-breaks are integer/fixed-point and its work ordering is
documented. GPU renderer output is useful for interactive preview but cannot be
the bit-exact reference across GPU vendors and drivers.

## Sources

- [Blender extension creation](https://docs.blender.org/manual/en/latest/advanced/extensions/creating_extensions.html)
- [Blender manifest schema](https://developer.blender.org/docs/features/extensions/schema/1.0.0/)
- [Blender evaluated dependency graph API](https://docs.blender.org/api/current/bpy.types.Depsgraph.html)
- [PyO3 building and distribution](https://pyo3.rs/main/building-and-distribution)
- [Rustonomicon: FFI](https://doc.rust-lang.org/nomicon/ffi.html)
- [Python ctypes](https://docs.python.org/3/library/ctypes.html)
- [Direct3D top-left rasterization rule](https://learn.microsoft.com/en-us/windows/win32/direct3d11/d3d10-graphics-programming-guide-rasterizer-stage-rules)

