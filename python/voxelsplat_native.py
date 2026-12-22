"""Pure-ctypes loader for the VoxelSplat native renderer."""

from __future__ import annotations

import ctypes
import os
import sys
from pathlib import Path


ABI_VERSION = 4

# Order of the images vs_render_scene_passes writes.
PASS_NAMES = ("color", "normal", "depth", "part_id", "emission", "specular")


class VoxelSplatError(RuntimeError):
    """Native operation failed; ``status`` is the C ABI status code."""

    status: int

    def __init__(self, status: int, message: str):
        self.status = status
        super().__init__(message or f"VoxelSplat native error (status {status})")


class _VsImage(ctypes.Structure):
    _fields_ = [
        ("width", ctypes.c_uint32),
        ("height", ctypes.c_uint32),
        ("rgba", ctypes.POINTER(ctypes.c_uint8)),
        ("len", ctypes.c_size_t),
        ("origin_x", ctypes.c_int32),
        ("origin_y", ctypes.c_int32),
    ]


class _VsBytes(ctypes.Structure):
    _fields_ = [("ptr", ctypes.POINTER(ctypes.c_uint8)), ("len", ctypes.c_size_t)]


def library_names() -> tuple[str, ...]:
    """File names of the native library on this platform."""
    if sys.platform == "win32":
        return ("voxelsplat_ffi.dll",)
    if sys.platform == "darwin":
        return ("libvoxelsplat_ffi.dylib",)
    return ("libvoxelsplat_ffi.so",)


def _load_library(path: str | os.PathLike[str] | None) -> ctypes.CDLL:
    if path is not None:
        return ctypes.CDLL(os.fspath(path))

    module_dir = Path(__file__).resolve().parent
    names = library_names()
    candidates = [module_dir / "lib" / name for name in names]
    configured = os.environ.get("VOXELSPLAT_LIB")
    if configured:
        candidates.append(Path(configured).expanduser())
    target_dir = module_dir.parent / "target"
    candidates.extend(target_dir / profile / name for profile in ("release", "debug") for name in names)

    failures = []
    for candidate in candidates:
        if candidate.is_file():
            try:
                return ctypes.CDLL(os.fspath(candidate))
            except OSError as error:
                failures.append(f"{candidate}: {error}")
    searched = ", ".join(os.fspath(candidate) for candidate in candidates)
    detail = "; ".join(failures)
    raise OSError(f"could not locate/load voxelsplat_ffi; searched {searched}" + (f" ({detail})" if detail else ""))


class Native:
    """Loaded VoxelSplat shared library with a stable synchronous API."""

    def __init__(self, library: ctypes.CDLL):
        self._lib = library
        library.vs_abi_version.argtypes = []
        library.vs_abi_version.restype = ctypes.c_uint32
        library.vs_version.argtypes = []
        library.vs_version.restype = ctypes.c_void_p
        library.vs_validate_scene_json.argtypes = [ctypes.POINTER(ctypes.c_uint8), ctypes.c_size_t]
        library.vs_validate_scene_json.restype = ctypes.c_int32
        library.vs_render_scene_json.argtypes = [
            ctypes.POINTER(ctypes.c_uint8), ctypes.c_size_t, ctypes.POINTER(_VsImage)
        ]
        library.vs_render_scene_json.restype = ctypes.c_int32
        library.vs_render_scene_png.argtypes = [
            ctypes.POINTER(ctypes.c_uint8), ctypes.c_size_t, ctypes.c_uint32, ctypes.POINTER(_VsBytes)
        ]
        library.vs_render_scene_png.restype = ctypes.c_int32
        library.vs_scene_depth_range.argtypes = [
            ctypes.POINTER(ctypes.c_uint8), ctypes.c_size_t, ctypes.POINTER(ctypes.c_double),
            ctypes.POINTER(ctypes.c_double), ctypes.POINTER(ctypes.c_int32)
        ]
        library.vs_scene_depth_range.restype = ctypes.c_int32
        library.vs_render_scene_passes.argtypes = [
            ctypes.POINTER(ctypes.c_uint8), ctypes.c_size_t, ctypes.POINTER(ctypes.c_double),
            ctypes.POINTER(_VsImage)
        ]
        library.vs_render_scene_passes.restype = ctypes.c_int32
        library.vs_image_free.argtypes = [ctypes.POINTER(_VsImage)]
        library.vs_image_free.restype = None
        library.vs_bytes_free.argtypes = [ctypes.POINTER(_VsBytes)]
        library.vs_bytes_free.restype = None
        library.vs_last_error_message.argtypes = [ctypes.POINTER(ctypes.c_uint8), ctypes.c_size_t]
        library.vs_last_error_message.restype = ctypes.c_size_t

        self.abi_version = int(library.vs_abi_version())
        if self.abi_version != ABI_VERSION:
            raise RuntimeError(
                f"unsupported voxelsplat ABI version {self.abi_version}; expected {ABI_VERSION}"
            )
        version_ptr = library.vs_version()
        if not version_ptr:
            raise RuntimeError("voxelsplat_ffi returned a null version string")
        self.version = ctypes.string_at(version_ptr).decode("utf-8")

    @staticmethod
    def _json_buffer(scene_json: str | bytes):
        data = scene_json.encode("utf-8") if isinstance(scene_json, str) else bytes(scene_json)
        buffer = (ctypes.c_uint8 * max(1, len(data)))()
        if data:
            ctypes.memmove(buffer, data, len(data))
        return buffer, len(data)

    def _error_message(self) -> str:
        needed = int(self._lib.vs_last_error_message(None, 0))
        buffer = (ctypes.c_uint8 * (needed + 1))()
        self._lib.vs_last_error_message(buffer, len(buffer))
        return bytes(buffer).split(b"\0", 1)[0].decode("utf-8")

    def _check(self, status: int) -> None:
        if status != 0:
            raise VoxelSplatError(int(status), self._error_message())

    def validate(self, scene_json: str | bytes) -> None:
        buffer, length = self._json_buffer(scene_json)
        self._check(self._lib.vs_validate_scene_json(buffer, length))

    def render_frame(self, scene_json: str | bytes) -> tuple[int, int, bytes, tuple[int, int]]:
        """Render RGBA pixels plus the scene origin's pixel position ``(x, y)``.

        The origin is measured from the image's top-left corner and may lie outside
        the image. Aligning animation frames on it keeps static parts still.
        """
        buffer, length = self._json_buffer(scene_json)
        image = _VsImage()
        status = self._lib.vs_render_scene_json(buffer, length, ctypes.byref(image))
        try:
            self._check(status)
            pixels = ctypes.string_at(image.rgba, image.len)
            origin = (int(image.origin_x), int(image.origin_y))
            return int(image.width), int(image.height), pixels, origin
        finally:
            self._lib.vs_image_free(ctypes.byref(image))

    def render_rgba(self, scene_json: str | bytes) -> tuple[int, int, bytes]:
        width, height, pixels, _ = self.render_frame(scene_json)
        return width, height, pixels

    def depth_range(self, scene_json: str | bytes) -> tuple[float, float] | None:
        """Camera depth range ``(far, near)`` of the splats a render draws, or None.

        Pass the union of every frame's range to :meth:`render_passes` so an animation
        shares one depth scale.
        """
        buffer, length = self._json_buffer(scene_json)
        far, near, found = ctypes.c_double(), ctypes.c_double(), ctypes.c_int32()
        self._check(self._lib.vs_scene_depth_range(
            buffer, length, ctypes.byref(far), ctypes.byref(near), ctypes.byref(found)))
        return (far.value, near.value) if found.value else None

    def render_passes(
        self, scene_json: str | bytes, depth_range: tuple[float, float] | None = None
    ) -> dict[str, tuple[int, int, bytes, tuple[int, int]]]:
        """Render every pass; return ``{name: (width, height, rgba, origin)}`` keyed by
        :data:`PASS_NAMES`.

        Depth is normalized over ``depth_range`` ``(far, near)`` when given, otherwise
        over this render's own splats.
        """
        buffer, length = self._json_buffer(scene_json)
        images = (_VsImage * len(PASS_NAMES))()
        range_arg = None if depth_range is None else (ctypes.c_double * 2)(*depth_range)
        status = self._lib.vs_render_scene_passes(buffer, length, range_arg, images)
        try:
            self._check(status)
            return {
                name: (int(image.width), int(image.height), ctypes.string_at(image.rgba, image.len),
                       (int(image.origin_x), int(image.origin_y)))
                for name, image in zip(PASS_NAMES, images)
            }
        finally:
            for image in images:
                self._lib.vs_image_free(ctypes.byref(image))

    def render_png(self, scene_json: str | bytes, scale: int = 1) -> bytes:
        buffer, length = self._json_buffer(scene_json)
        output = _VsBytes()
        status = self._lib.vs_render_scene_png(buffer, length, scale, ctypes.byref(output))
        try:
            self._check(status)
            return ctypes.string_at(output.ptr, output.len)
        finally:
            self._lib.vs_bytes_free(ctypes.byref(output))


def load(path: str | None = None) -> Native:
    """Load a native library, checking that it implements ``ABI_VERSION``."""
    return Native(_load_library(path))
