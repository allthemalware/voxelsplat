"""Blender-dependent collection validation and evaluated mesh extraction."""

import math

import bpy
import mathutils

from .contract import (
    ASCII_RAMPS, ascii_ramp_problem, build_contract, palette_from_entries, stable_id, triangle_role_fields,
    unknown_roles,
)


def collection_objects(collection):
    """Return mesh objects in the selected collection and nested collections."""
    found = []
    visited = set()

    def visit(current):
        if current.as_pointer() in visited:
            return
        visited.add(current.as_pointer())
        found.extend(obj for obj in current.objects if obj.type == "MESH")
        for child in current.children:
            visit(child)

    visit(collection)
    return found


def _visible_in_view_layer(obj, view_layer):
    try:
        return obj.name in view_layer.objects and not obj.hide_get() and not obj.hide_viewport
    except (ReferenceError, RuntimeError):
        return False


def _material_role(material):
    role = material.get("voxelsplat_role") if material else None
    return role.strip() if isinstance(role, str) and role.strip() else None


def _object_role(obj):
    explicit = obj.get("voxelsplat_role")
    if isinstance(explicit, str) and explicit.strip():
        return explicit.strip(), None
    roles = {role for role in (_material_role(slot.material) for slot in obj.material_slots) if role}
    if len(roles) == 1:
        return next(iter(roles)), None
    if len(roles) > 1:
        return "ash", "Material slots map to multiple roles; each triangle uses its slot's role, unassigned slots use 'ash'"
    return "ash", None


def settings_palette(settings):
    """The render palette from the panel's palette entries: (palette, errors)."""
    entries = getattr(settings, "palette", ())
    return palette_from_entries((entry.role, tuple(entry.color)) for entry in entries)


def object_roles(obj):
    """Every role an object's triangles can use: its part role and its slots' roles."""
    role_result = _object_role(obj)
    role = role_result[0] if isinstance(role_result, tuple) else role_result
    return [role, *filter(None, (_material_role(slot.material) for slot in obj.material_slots))]


def collection_roles(collection, view_layer=None):
    """Sorted roles used by the exportable objects of a collection."""
    view_layer = view_layer or bpy.context.view_layer
    objects = [obj for obj in collection_objects(collection) if _visible_in_view_layer(obj, view_layer)]
    return sorted({role for obj in objects for role in object_roles(obj)})


def inspect_collection(collection, view_layer=None, palette=None):
    """Return exportable objects, errors, and diagnostic warnings. ``palette`` maps
    roles to colours; roles in neither it nor the built-in palette are reported."""
    view_layer = view_layer or bpy.context.view_layer
    objects = [obj for obj in collection_objects(collection) if _visible_in_view_layer(obj, view_layer)]
    errors, warnings = [], []
    ids = {}
    for obj in objects:
        part_id = obj.get("voxelsplat_id") or stable_id(obj.name)
        if part_id in ids:
            errors.append(f"Duplicate part ID '{part_id}' on {ids[part_id]} and {obj.name}")
        else:
            ids[part_id] = obj.name
        if any(not math.isfinite(float(component)) for component in obj.location):
            errors.append(f"{obj.name}: non-finite location coordinate")
        if any(not math.isfinite(float(component)) for row in obj.matrix_world for component in row):
            errors.append(f"{obj.name}: non-finite transform coordinate")
        if any(not math.isfinite(float(value)) for vertex in obj.data.vertices for value in vertex.co):
            errors.append(f"{obj.name}: non-finite mesh coordinate")
        if any(abs(float(scale) - 1.0) > 1e-6 for scale in obj.scale):
            warnings.append(f"{obj.name}: non-unit scale {tuple(round(float(v), 6) for v in obj.scale)}")
        role_result = _object_role(obj)
        role, warning = role_result if isinstance(role_result, tuple) else (role_result, None)
        if warning:
            warnings.append(f"{obj.name}: {warning}")
        for unknown in unknown_roles(object_roles(obj), palette):
            warnings.append(
                f"{obj.name}: role '{unknown}' has no built-in colour or palette entry and renders grey")
        if obj.parent and obj.parent.type == "MESH" and obj.parent not in objects:
            warnings.append(f"{obj.name}: parent {obj.parent.name} is not exported; exporting as a root")
    return objects, errors, warnings


MAX_LIGHTS = 16


def scene_lights(view_layer):
    """Visible lights as contract lights, sorted by name; returns (lights, errors, warnings).

    Suns keep their strength (W/m²); other lights become points of power / 4π (W/sr).
    Spot cones and area shapes are not modelled.
    """
    lights, errors, warnings = [], [], []
    visible = sorted((obj for obj in view_layer.objects
                      if obj.type == "LIGHT" and obj.visible_get(view_layer=view_layer)),
                     key=lambda obj: obj.name)
    for obj in visible:
        data = obj.data
        colour = [float(c) for c in data.color]
        if data.type == "SUN":
            axis = obj.matrix_world.to_3x3() @ mathutils.Vector((0.0, 0.0, -1.0))
            lights.append({"kind": "sun", "direction": [float(v) for v in axis],
                           "color": colour, "strength": float(data.energy)})
        else:
            if data.type in {"SPOT", "AREA"}:
                warnings.append(f"{obj.name}: {data.type.lower()} lights are treated as point lights")
            lights.append({"kind": "point", "position": [float(v) for v in obj.matrix_world.translation],
                           "color": colour, "strength": float(data.energy) / (4.0 * math.pi)})
    if len(lights) > MAX_LIGHTS:
        errors.append(f"{len(lights)} visible lights; Scene Lights takes at most {MAX_LIGHTS}")
    if not lights:
        warnings.append("Scene Lights is on but no light is visible; only the ambient light shades")
    return lights, errors, warnings


def _matrix_row_major(matrix):
    return [float(matrix[row][column]) for row in range(4) for column in range(4)]


def build_collection_contract(collection, settings, scene=None, view_layer=None):
    """Sample the evaluated scene and return (contract, errors, warnings)."""
    scene = scene or bpy.context.scene
    view_layer = view_layer or bpy.context.view_layer
    palette, errors = settings_palette(settings)
    if errors:
        return None, errors, []
    objects, errors, warnings = inspect_collection(collection, view_layer, palette)
    if errors:
        return None, errors, warnings
    exported = set(objects)
    depsgraph = bpy.context.evaluated_depsgraph_get()
    parts = []
    for obj in objects:
        evaluated = obj.evaluated_get(depsgraph)
        mesh = evaluated.to_mesh(preserve_all_data_layers=True, depsgraph=depsgraph)
        try:
            mesh.calc_loop_triangles()
            positions = [float(component) for vertex in mesh.vertices for component in vertex.co]
            triangles = [int(index) for triangle in mesh.loop_triangles for index in triangle.vertices]
            triangle_material_indices = [int(triangle.material_index) for triangle in mesh.loop_triangles]
        finally:
            evaluated.to_mesh_clear()
        parent = obj.parent if obj.parent in exported else None
        if parent is None:
            transform = obj.matrix_world
        else:
            # Relative to the parent's final world matrix, so constraints, drivers and
            # non-object parent types on either object are all captured.
            try:
                transform = parent.matrix_world.inverted() @ obj.matrix_world
            except ValueError:
                errors.append(f"{obj.name}: parent {parent.name} has a non-invertible transform (zero scale?)")
                continue
        role_result = _object_role(obj)
        role = role_result[0] if isinstance(role_result, tuple) else role_result
        slot_roles = [_material_role(slot.material) or role for slot in obj.material_slots]
        mesh_data = {"positions": positions, "triangles": triangles}
        mesh_data.update(triangle_role_fields(role, triangle_material_indices, slot_roles))
        parts.append({
            "id": obj.get("voxelsplat_id") or stable_id(obj.name),
            "parent_id": (parent.get("voxelsplat_id") or stable_id(parent.name)) if parent else None,
            "role": role,
            "strike": bool(obj.get("voxelsplat_strike", False)),
            "transform": _matrix_row_major(transform),
            "mesh": mesh_data,
        })
    grid = {"origin": list(settings.grid_origin), "voxel_size": settings.voxel_size, "seed": settings.seed}
    render = {
        "camera": {"kind": settings.camera_kind, "rotation_steps": settings.rotation_steps},
        "splat_px": settings.splat_px,
        "outline": [16, 14, 20] if settings.outline else None,
        "snap": settings.snap,
    }
    if settings.outline_px:
        render["outline_px"] = settings.outline_px
    if settings.normal_space != "world":
        render["normal_space"] = settings.normal_space
    if settings.use_lights:
        lights, light_errors, light_warnings = scene_lights(view_layer)
        errors.extend(light_errors)
        warnings.extend(light_warnings)
        render["lighting"] = {"lights": lights, "ambient": [float(settings.light_ambient)] * 3,
                              "steps": settings.light_steps}
    if settings.ascii:
        if settings.ascii_ramp == "custom":
            chars = settings.ascii_custom
            problem = ascii_ramp_problem(chars)
            if problem:
                errors.append(problem)
        else:
            chars = next(ramp for key, _, ramp in ASCII_RAMPS if key == settings.ascii_ramp)
        render["ascii"] = {
            "cell_splats": settings.ascii_cell_splats,
            "chars": chars,
            "background": settings.ascii_background,
            "background_shade": settings.ascii_background_shade,
            "dither": settings.ascii_dither,
        }
    if palette:
        render["palette"] = palette
    if errors:
        return None, errors, warnings
    try:
        contract = build_contract(grid, settings.topology_mode, parts, render)
    except ValueError as exc:
        return None, [str(exc)], warnings
    return contract, errors, warnings
