"""Load the bundled native renderer."""

import importlib
from pathlib import Path


def load_native():
    try:
        bridge = importlib.import_module(".voxelsplat_native", __package__)
    except ModuleNotFoundError as error:
        raise RuntimeError("VoxelSplat native bridge not bundled; run blender_extension/build.py first.") from error
    lib_dir = Path(__file__).parent / "lib"
    for name in bridge.library_names():
        library = lib_dir / name
        if library.is_file():
            return bridge.load(str(library))
    expected = ", ".join(bridge.library_names())
    raise RuntimeError(
        f"Native VoxelSplat library ({expected}) not found in {lib_dir}. "
        "This build of the extension does not support this platform; run blender_extension/build.py on it."
    )
