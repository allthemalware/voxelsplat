"""Headless integration smoke test; run with Blender's bundled Python."""

import json
import math
import struct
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
        "splat_px": 2, "outline": True, "outline_px": 0, "snap": "stable",
        "ascii": False, "ascii_cell_splats": 1, "ascii_ramp": "custom", "ascii_custom": " #",
        "ascii_background": True, "ascii_background_shade": 0.5, "ascii_dither": False,
        "use_lights": False, "light_ambient": 0.15, "light_steps": 0, "normal_space": "world",
    })()
    bpy.context.view_layer.update()
    objects, errors, warnings = inspect_collection(collection, bpy.context.view_layer)
    assert len(objects) == 2, (objects, errors)
    assert not errors, errors
    contract, errors, warnings = build_collection_contract(collection, settings)
    assert not errors, errors
    assert len(contract["parts"]) == 2
    assert "outline_px" not in contract["render"], "0 leaves the reach at one splat"
    settings.outline_px = 1
    thin, errors, _ = build_collection_contract(collection, settings)
    assert not errors and thin["render"]["outline_px"] == 1
    native = load_native()
    wide_w, wide_h, _ = native.render_rgba(json.dumps(contract))
    thin_w, thin_h, _ = native.render_rgba(json.dumps(thin))
    assert (thin_w + 2, thin_h + 2) == (wide_w, wide_h), "a 1 px outline reaches 1 px less each side"
    settings.outline_px = 0
    assert "ascii" not in contract["render"]
    settings.ascii = True
    text, errors, _ = build_collection_contract(collection, settings)
    assert not errors and text["render"]["ascii"]["chars"] == " #", errors
    text_w, text_h, text_rgba = native.render_rgba(json.dumps(text))
    _, _, plain_rgba = native.render_rgba(json.dumps(contract))
    assert (text_w, text_h) == (wide_w, wide_h) and text_rgba != plain_rgba, "ASCII redraws the ink in place"
    settings.ascii_custom = " \uff66"
    _, errors, _ = build_collection_contract(collection, settings)
    assert any("without a glyph" in error for error in errors), errors
    settings.ascii = False
    check_lights(collection, settings, contract, native)
    assert "normal_space" not in contract["render"]
    settings.normal_space = "screen"
    screen, errors, _ = build_collection_contract(collection, settings)
    assert not errors and screen["render"]["normal_space"] == "screen"
    normals = native.render_passes(json.dumps(screen))["normal"][2]
    assert all(normals[i + 2] > 128 for i in range(0, len(normals), 4) if normals[i + 3] == 255), \
        "screen normals of visible faces point towards the viewer"
    settings.normal_space = "world"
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
    _, _, role_warnings = inspect_collection(collection, bpy.context.view_layer, {"glow": [255, 0, 0]})
    assert not any("no built-in colour" in warning for warning in role_warnings), role_warnings
    entry = type("Entry", (), {"role": "glow", "color": (1.0, 0.0, 0.0)})()
    settings.palette = [entry]
    palette_contract, errors, _ = build_collection_contract(collection, settings)
    assert not errors, errors
    assert palette_contract["render"]["palette"] == {"glow": [255, 0, 0]}
    settings.palette = [entry, entry]
    _, errors, _ = build_collection_contract(collection, settings)
    assert errors == ["Palette lists role 'glow' more than once"], errors
    del settings.palette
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
            assert not Path(output_dir, "op_depth.png").exists(), "passes are off by default"
            check_pass_export(scene, Path(output_dir))
        assert scene.frame_current == 2, "frame must be restored"
        assert bpy.ops.voxelsplat.render_preview() == {"FINISHED"}
        image = bpy.data.images["VoxelSplat Preview"]
        assert image.colorspace_settings.name == "sRGB", "any other colour space changes the colours on screen"
        # A preview saved by an early build is Non-Color; rendering again corrects it.
        image.colorspace_settings.name = "Non-Color"
        assert bpy.ops.voxelsplat.render_preview() == {"FINISHED"}
        assert image.colorspace_settings.name == "sRGB"
        assert any(image.pixels[i + 3] == 1.0 for i in range(0, len(image.pixels), 4))
        # The preview holds the rendered colours, not a blank image.
        native, payload, _ = voxelsplat.ui._validated_json(bpy.context)
        width, height, rgba = native.render_rgba(payload)
        stride = width * 4
        top_down = b"".join(bytes(rgba[row * stride:(row + 1) * stride]) for row in reversed(range(height)))
        assert [round(value * 255) for value in image.pixels] == list(top_down), "preview differs from the render"
        check_palette_operators(scene, collection)
    finally:
        voxelsplat.unregister()
    print("PASS sprite sheet operator and preview image")


def check_lights(collection, settings, plain, native):
    """Scene Lights sends visible lights in world space and changes the shading."""
    assert "lighting" not in plain["render"]
    sun = bpy.data.objects.new("Smoke Sun", bpy.data.lights.new("Smoke Sun", "SUN"))
    lamp = bpy.data.objects.new("Smoke Lamp", bpy.data.lights.new("Smoke Lamp", "POINT"))
    bpy.context.scene.collection.objects.link(sun)
    bpy.context.scene.collection.objects.link(lamp)
    others = [obj for obj in bpy.context.view_layer.objects if obj.type == "LIGHT" and obj not in (sun, lamp)]
    for obj in others:
        obj.hide_set(True)  # hidden lights are left out
    try:
        sun.data.energy, sun.data.color = 3.0, (1.0, 0.5, 0.25)
        sun.rotation_euler = (math.radians(90), 0.0, 0.0)  # pointing along +Y
        lamp.data.energy, lamp.location = 400.0, (1.0, 2.0, 3.0)
        bpy.context.view_layer.update()
        settings.use_lights = True
        lit, errors, _ = build_collection_contract(collection, settings)
        assert not errors, errors
        lights = lit["render"]["lighting"]["lights"]
        assert [light["kind"] for light in lights] == ["point", "sun"], "sorted by object name"
        point, sun_light = lights
        assert all(abs(a - b) < 1e-6 for a, b in zip(sun_light["direction"], (0.0, 1.0, 0.0))), sun_light
        assert sun_light["strength"] == 3.0 and abs(sun_light["color"][1] - 0.5) < 1e-6
        assert point["position"] == [1.0, 2.0, 3.0] and abs(point["strength"] - 400.0 / (4 * math.pi)) < 1e-9
        _, _, lit_rgba = native.render_rgba(json.dumps(lit))
        _, _, plain_rgba = native.render_rgba(json.dumps(plain))
        assert lit_rgba != plain_rgba, "lights change the shading"
    finally:
        settings.use_lights = False
        for obj in others:
            obj.hide_set(False)
        bpy.data.objects.remove(sun)
        bpy.data.objects.remove(lamp)
    print("PASS scene lights")


def png_size(path):
    return struct.unpack(">II", path.read_bytes()[16:24])


def check_pass_export(scene, folder):
    """Export Passes writes a sheet per pass beside the colour sheet, all on one depth scale."""
    import voxelsplat

    settings = scene.voxelsplat_settings
    settings.export_passes = True
    current = scene.frame_current
    try:
        sheet = folder / "passes.png"
        assert bpy.ops.voxelsplat.export_sprite_sheet_run("EXEC_DEFAULT", filepath=str(sheet)) == {"FINISHED"}
        assert scene.frame_current == current, "frame must be restored"
        for suffix in ("normal", "depth", "id", "emission"):
            assert png_size(folder / f"passes_{suffix}.png") == png_size(sheet), suffix
        assert not (folder / "passes_depth.json").exists(), "the colour sheet's sidecar serves every pass"
        described = json.loads((folder / "passes.json").read_text(encoding="utf-8"))
        assert described["format"] == 2 and described["clips"][0]["name"] == "passes", described
        for file in described["files"].values():
            assert (folder / file).exists(), file

        # The depth sheet is the frames rendered over the union of their depth ranges.
        native = voxelsplat.ui.load_native()
        payloads = [voxelsplat.ui._frame_payload(bpy.context, n)[0] for n in (1, 2, 3)]
        union = voxelsplat.ui._depth_union([native.depth_range(p) for p in payloads])
        frames = [native.render_passes(p, union)["depth"] for p in payloads]
        png, _ = assemble_sprite_sheet(frames, {}, 24)
        assert (folder / "passes_depth.png").read_bytes() == png, "depth must share one scale"

        scene.frame_set(current)
        single = folder / "single.png"
        assert bpy.ops.voxelsplat.export_png(filepath=str(single)) == {"FINISHED"}
        for suffix in ("normal", "depth", "id", "emission"):
            assert png_size(folder / f"single_{suffix}.png") == png_size(single), suffix
    finally:
        settings.export_passes = False
        scene.frame_set(current)
    print("PASS pass export beside PNGs and sprite sheets")


def check_palette_operators(scene, collection):
    """Add Grey Roles lists uncoloured roles once, and a palette entry recolours the render."""
    settings = scene.voxelsplat_settings
    base = bpy.data.objects["Smoke Base"]
    base["voxelsplat_role"] = "glow"
    try:
        bpy.ops.voxelsplat.render_preview()
        grey = list(bpy.data.images["VoxelSplat Preview"].pixels)
        assert bpy.ops.voxelsplat.palette_add_missing() == {"FINISHED"}
        assert [entry.role for entry in settings.palette] == ["glow"]
        assert bpy.ops.voxelsplat.palette_add_missing() == {"FINISHED"}
        assert len(settings.palette) == 1
        settings.palette[0].color = (1.0, 0.0, 0.0)
        bpy.ops.voxelsplat.render_preview()
        assert list(bpy.data.images["VoxelSplat Preview"].pixels) != grey
        assert bpy.ops.voxelsplat.palette_remove() == {"FINISHED"}
        assert len(settings.palette) == 0
    finally:
        del base["voxelsplat_role"]
    print("PASS palette entries and Add Grey Roles")


if __name__ == "__main__":
    main()
