"""Pure scene-contract construction and validation helpers."""

import math
import re

FORMAT_VERSION = "1.3.0"
TOPOLOGY_MODES = {"surface", "solid_required", "solid_fallback"}
# Roles with a built-in colour in the renderer (crates/voxelsplat-core/src/palette.rs).
# Any other role name renders grey unless the render palette gives it a colour.
BUILTIN_ROLES = frozenset({
    "bone", "ash", "rust", "pitch", "copper", "frost", "spark", "blood",
    "candle_amber", "moss_green", "water_blue", "emissive", "style",
})


def unknown_roles(roles, palette=None):
    """Roles that have neither a built-in colour nor a palette override, sorted."""
    palette = palette or {}
    return sorted({role for role in roles if role not in BUILTIN_ROLES and role not in palette})


def palette_from_entries(entries):
    """Build a render palette from ``(role, (r, g, b))`` pairs with components in 0..1.

    Returns ``(palette, errors)``. Blank roles are skipped; a role listed twice is an error.
    """
    palette, errors = {}, []
    for role, color in entries:
        role = str(role).strip()
        if not role:
            continue
        if role in palette:
            errors.append(f"Palette lists role '{role}' more than once")
            continue
        palette[role] = [
            min(255, max(0, math.floor(float(c) * 255.0 + 0.5))) if math.isfinite(float(c)) else 0
            for c in color
        ]
    return palette, errors

_ID_RE = re.compile(r"[^A-Za-z0-9_-]+")


def stable_id(name):
    """Convert a display name to a readable, stable contract identifier."""
    value = _ID_RE.sub("_", str(name).strip()).strip("_-")
    return value or "part"


def _finite_number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def triangle_role_fields(part_role, material_indices, material_roles):
    """Encode per-triangle material roles, omitting redundant uniform roles."""
    roles = []
    for material_index in material_indices:
        role = material_roles[material_index] if 0 <= material_index < len(material_roles) else None
        roles.append(role or part_role)
    role_table = []
    role_indexes = []
    for role in roles:
        if role == part_role:
            role_indexes.append(0)
            continue
        if role not in role_table:
            role_table.append(role)
        role_indexes.append(role_table.index(role) + 1)
    if not role_table:
        return {}
    return {"role_table": role_table, "triangle_roles": role_indexes}


def validate_contract(contract):
    """Return a list of contract errors without requiring Blender or native code."""
    errors = []
    if not isinstance(contract, dict):
        return ["Scene contract must be an object"]
    if not isinstance(contract.get("format_version"), str) or not re.fullmatch(r"1\.\d+\.\d+", contract["format_version"]):
        errors.append("format_version must be a 1.x.y version string")
    grid = contract.get("grid")
    if not isinstance(grid, dict):
        errors.append("grid must be an object")
    else:
        origin = grid.get("origin")
        if not isinstance(origin, list) or len(origin) != 3 or not all(_finite_number(v) for v in origin):
            errors.append("grid.origin must contain three finite numbers")
        if not _finite_number(grid.get("voxel_size")) or grid["voxel_size"] <= 0:
            errors.append("grid.voxel_size must be a positive finite number")
        if not isinstance(grid.get("seed"), int) or isinstance(grid.get("seed"), bool) or grid["seed"] < 0:
            errors.append("grid.seed must be a non-negative integer")
    if not isinstance(contract.get("topology_mode"), str) or contract["topology_mode"] not in TOPOLOGY_MODES:
        errors.append("topology_mode is not supported")
    parts = contract.get("parts")
    if not isinstance(parts, list):
        errors.append("parts must be an array")
        return errors
    seen = set()
    for index, part in enumerate(parts):
        label = f"parts[{index}]"
        if not isinstance(part, dict):
            errors.append(f"{label} must be an object")
            continue
        part_id = part.get("id")
        if not isinstance(part_id, str) or not part_id:
            errors.append(f"{label}.id must be a non-empty string")
        elif part_id in seen:
            errors.append(f"Duplicate part ID: {part_id}")
        else:
            seen.add(part_id)
        if not isinstance(part.get("role"), str) or not part["role"]:
            errors.append(f"{label}.role must be a non-empty string")
        transform = part.get("transform")
        if not isinstance(transform, list) or len(transform) != 16 or not all(_finite_number(v) for v in transform):
            errors.append(f"{label}.transform must contain 16 finite numbers")
        mesh = part.get("mesh")
        if not isinstance(mesh, dict):
            errors.append(f"{label}.mesh must be an object")
            continue
        positions = mesh.get("positions")
        triangles = mesh.get("triangles")
        if not isinstance(positions, list) or len(positions) % 3 or not all(_finite_number(v) for v in positions):
            errors.append(f"{label}.mesh.positions must be a finite xyz array")
        if not isinstance(triangles, list) or len(triangles) % 3 or any(not isinstance(v, int) or isinstance(v, bool) or v < 0 for v in triangles):
            errors.append(f"{label}.mesh.triangles must contain non-negative triangle indices")
        elif isinstance(positions, list) and any(v >= len(positions) // 3 for v in triangles):
            errors.append(f"{label}.mesh.triangles contains an out-of-range index")
        role_table = mesh.get("role_table")
        triangle_roles = mesh.get("triangle_roles")
        if role_table is not None or triangle_roles is not None:
            if not isinstance(role_table, list) or not all(isinstance(role, str) and role for role in role_table):
                errors.append(f"{label}.mesh.role_table must be an array of non-empty strings")
            if (not isinstance(triangle_roles, list) or
                    any(not isinstance(value, int) or isinstance(value, bool) or value < 0 for value in triangle_roles)):
                errors.append(f"{label}.mesh.triangle_roles must be an array of non-negative integers")
            elif isinstance(triangles, list) and len(triangle_roles) != len(triangles) // 3:
                errors.append(f"{label}.mesh.triangle_roles must have one entry per triangle")
            if isinstance(role_table, list) and isinstance(triangle_roles, list):
                if any(value > len(role_table) for value in triangle_roles):
                    errors.append(f"{label}.mesh.triangle_roles references a missing role_table entry")
                if bool(role_table) != bool(triangle_roles):
                    errors.append(f"{label}.mesh.role_table and triangle_roles must both be non-empty")
        if "strike" in part and not isinstance(part["strike"], bool):
            errors.append(f"{label}.strike must be boolean")
    for part in parts:
        if isinstance(part, dict):
            parent_id = part.get("parent_id")
            if parent_id is not None and (not isinstance(parent_id, str) or parent_id not in seen):
                errors.append(f"{part.get('id', 'part')} references an unexported parent")
    return errors


def build_contract(grid, topology_mode, parts, render=None):
    """Build and validate a JSON-compatible 1.3.0 contract from plain data."""
    contract = {
        "format_version": FORMAT_VERSION,
        "grid": {
            "origin": list(grid.get("origin", (0.0, 0.0, 0.0))),
            "voxel_size": grid.get("voxel_size", 1.0),
            "seed": grid.get("seed", 0),
        },
        "topology_mode": topology_mode,
        "parts": [dict(part) for part in parts],
    }
    if render is not None:
        contract["render"] = dict(render)
    errors = validate_contract(contract)
    if errors:
        raise ValueError("Invalid VoxelSplat contract: " + "; ".join(errors))
    return contract
