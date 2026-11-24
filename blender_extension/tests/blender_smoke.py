"""Headless integration smoke test; run with Blender's bundled Python."""

import json
import os
import sys
import tempfile
from pathlib import Path

import bpy

EXTENSION_ROOT = Path(__file__).resolve().parents[1]
if str(EXTENSION_ROOT) not in sys.path:
    sys.path.insert(0, str(EXTENSION_ROOT))

from voxelsplat.blender_scene import build_collection_contract, inspect_collection
from voxelsplat.native import load_native
from voxelsplat.sprite import assemble_sprite_sheet, sidecar_json


def main():
    collection = bpy.data.collections.new("VoxelSplat Smoke")
    bpy.context.scene.collection.children.link(collection)
    bpy.ops.mesh.primitive_cube_add(size=1, location=(0, 0, 0))
    root = bpy.context.object
    root.name = "Smoke Base"
    root["voxelsplat_id"] = "smoke_base"
    for owner in list(root.users_collection):
        owner.objects.unlink(root)
    collection.objects.link(root)
    bpy.ops.mesh.primitive_cube_add(size=0.5, location=(0.5, 0, 0.5))
    child = bpy.context.object
    child.name = "Smoke Child"
    child.parent = root
    child["voxelsplat_id"] = "smoke_child"
    material = bpy.data.materials.new("Smoke Copper")
    material["voxelsplat_role"] = "copper"
    child.data.materials.append(material)
    second_material = bpy.data.materials.new("Smoke Frost")
    second_material["voxelsplat_role"] = "frost"
    child.data.materials.append(second_material)
    for polygon in child.data.polygons:
        polygon.material_index = polygon.index % 2
    for owner in list(child.users_collection):
        owner.objects.unlink(child)
    collection.objects.link(child)
    settings = type("Settings", (), {
        "grid_origin": (0.0, 0.0, 0.0), "voxel_size": 0.25, "seed": 1,
        "topology_mode": "surface", "camera_kind": "iso", "rotation_steps": 0,
        "splat_px": 2, "outline": True, "snap": "stable",
    })()
    bpy.context.view_layer.update()
    objects, errors, warnings = inspect_collection(collection, bpy.context.view_layer)
    assert len(objects) == 2, (objects, errors)
    assert not errors, errors
    contract, errors, warnings = build_collection_contract(collection, settings)
    assert not errors, errors
    assert len(contract["parts"]) == 2
    assert contract["parts"][0]["role"] == "ash"
    assert contract["parts"][1]["role"] == "ash"
    assert contract["parts"][1]["parent_id"] == "smoke_base"
    assert contract["render"]["snap"] == "stable"
    child_mesh = contract["parts"][1]["mesh"]
    assert child_mesh["role_table"] == ["copper", "frost"]
    assert len(child_mesh["triangle_roles"]) == len(child_mesh["triangles"]) // 3
    assert set(child_mesh["triangle_roles"]) == {1, 2}
    _, _, role_warnings = inspect_collection(collection, bpy.context.view_layer)
    assert not any("no built-in colour" in warning for warning in role_warnings), role_warnings
    child["voxelsplat_role"] = "glow"
    _, _, role_warnings = inspect_collection(collection, bpy.context.view_layer)
    assert any("role 'glow' has no built-in colour" in warning for warning in role_warnings), role_warnings
    del child["voxelsplat_role"]
    child["voxelsplat_id"] = "smoke_base"
    _, duplicate_errors, _ = inspect_collection(collection, bpy.context.view_layer)
    assert any("Duplicate part ID" in error for error in duplicate_errors)
    child["voxelsplat_id"] = "smoke_child"
    root.scale.x = 1.25
    _, scale_errors, scale_warnings = inspect_collection(collection, bpy.context.view_layer)
    assert not scale_errors and any("non-unit scale" in warning for warning in scale_warnings)
    root.scale.x = 1.0
    bpy.context.view_layer.update()
    contract, errors, _ = build_collection_contract(collection, settings)
    assert not errors, errors
    json.loads(json.dumps(contract, allow_nan=False))
    check_child_world_matrix(collection, settings, root, child)

    try:
        native = load_native()
    except (RuntimeError, ImportError, OSError) as exc:
        if os.environ.get("VOXELSPLAT_REQUIRE_NATIVE"):
            raise
        print(f"SKIP native render/export: {exc}")
        return
    payload = json.dumps(contract, allow_nan=False, separators=(",", ":"))
    native.validate(payload)
    width, height, rgba, origin = native.render_frame(payload)
    assert width > 0 and height > 0 and len(rgba) == width * height * 4
    frames = []
    for frame in range(1, 4):
        bpy.context.scene.frame_set(frame)
        bpy.context.view_layer.update()
        sample, errors, _ = build_collection_contract(collection, settings)
        assert not errors, errors
        sample_payload = json.dumps(sample, allow_nan=False, separators=(",", ":"))
        frames.append(native.render_frame(sample_payload))
    png, sidecar = assemble_sprite_sheet(frames, {"voxel_size": 0.25, "seed": 1}, 24)
    with tempfile.TemporaryDirectory(dir=Path(__file__).parent) as output_dir:
        output = Path(output_dir) / "smoke.png"
        output.write_bytes(png)
        output.with_suffix(".json").write_text(sidecar_json(sidecar), encoding="utf-8")
        assert output.is_file() and output.with_suffix(".json").is_file()
        assert json.loads(output.with_suffix(".json").read_text())["frame_count"] == 3
    print("PASS Blender contract, native rendering, and 3-frame sprite sheet")
    check_operator(collection)


def check_child_world_matrix(collection, settings, root, child):
    """A child's exported matrix composed with its parent's must equal its real world matrix,
    including constraints, a parent inverse and an animated parent."""
    from mathutils import Matrix

    child.matrix_parent_inverse = Matrix.Translation((0.1, 0.0, 0.0))
    constraint = child.constraints.new("LIMIT_LOCATION")
    constraint.use_max_x = True
    constraint.max_x = 0.2
    root.rotation_euler.z = 0.5
    bpy.context.view_layer.update()
    try:
        contract, errors, _ = build_collection_contract(collection, settings)
        assert not errors, errors
        parts = {part["id"]: part for part in contract["parts"]}
        to_matrix = lambda values: Matrix([values[row * 4:row * 4 + 4] for row in range(4)])
        composed = to_matrix(parts["smoke_base"]["transform"]) @ to_matrix(parts["smoke_child"]["transform"])
        for row in range(4):
            for column in range(4):
                assert abs(composed[row][column] - child.matrix_world[row][column]) < 1e-5, (
                    composed, child.matrix_world)
    finally:
        child.constraints.remove(constraint)
        child.matrix_parent_inverse = Matrix.Identity(4)
        root.rotation_euler.z = 0.0
        bpy.context.view_layer.update()
    print("PASS child transforms include constraints and the parent inverse")


def check_operator(collection):
    """Runs the registered sprite sheet operator (blocking path) and the preview colours."""
    import voxelsplat

    voxelsplat.register()
    try:
        scene = bpy.context.scene
        scene.voxelsplat_settings.collection = collection
        scene.frame_start, scene.frame_end = 1, 3
        scene.frame_set(2)
        with tempfile.TemporaryDirectory(dir=Path(__file__).parent) as output_dir:
            output = Path(output_dir) / "op.png"
            assert bpy.ops.voxelsplat.export_sprite_sheet_run("EXEC_DEFAULT", filepath=str(output)) == {"FINISHED"}
            assert json.loads(output.with_suffix(".json").read_text())["frame_count"] == 3
        assert scene.frame_current == 2, "frame must be restored"
        assert bpy.ops.voxelsplat.render_preview() == {"FINISHED"}
        image = bpy.data.images["VoxelSplat Preview"]
        assert image.colorspace_settings.name == "Non-Color"
        assert any(image.pixels[i + 3] == 1.0 for i in range(0, len(image.pixels), 4))
    finally:
        voxelsplat.unregister()
    print("PASS sprite sheet operator and preview image")


if __name__ == "__main__":
    main()
