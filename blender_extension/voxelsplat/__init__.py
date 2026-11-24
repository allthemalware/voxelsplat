"""VoxelSplat Blender extension. Metadata lives in blender_manifest.toml."""


def register():
    from . import ui
    ui.register()


def unregister():
    from . import ui
    ui.unregister()
