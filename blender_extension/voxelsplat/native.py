"""Load the bundled native renderer."""

import importlib
from pathlib import Path


def load_native():
    library = Path(__file__).parent / "lib" / "libvoxelsplat_ffi.so"
    if not library.is_file():
        raise RuntimeError(f"Native VoxelSplat library not found: {library}. Run blender_extension/build.py first.")
    bridge = importlib.import_module(".voxelsplat_native", __package__)
    return bridge.load(str(library))
