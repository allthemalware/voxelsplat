"""VoxelSplat Blender extension."""

bl_info = {
    "name": "VoxelSplat",
    "author": "VoxelSplat contributors",
    "version": (0, 1, 0),
    "blender": (4, 2, 0),
    "category": "3D View",
}

def register():
    from . import ui
    ui.register()


def unregister():
    from . import ui
    ui.unregister()
