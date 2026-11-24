"""Check an installed VoxelSplat extension: it is enabled, registers its panel and loads the
bundled native library. Install the archive first, for example:

    blender --command extension install-file --repo user_default --enable dist/voxelsplat-*.zip
    blender --background --python-exit-code 1 --python blender_extension/tests/blender_install_check.py
"""

import importlib

import bpy

MODULE = "bl_ext.user_default.voxelsplat"


def main():
    assert MODULE in bpy.context.preferences.addons, f"{MODULE} is not enabled"
    native = importlib.import_module(MODULE + ".native").load_native()
    abi = importlib.import_module(MODULE + ".voxelsplat_native").ABI_VERSION
    assert native.abi_version == abi, (native.abi_version, abi)
    assert hasattr(bpy.types.Scene, "voxelsplat_settings"), "scene settings are not registered"
    print(f"PASS installed extension (ABI {abi}, {native.version})")


if __name__ == "__main__":
    main()
