"""Dependency-free RGBA PNG and sprite sheet utilities."""

import json
import struct
import zlib


def encode_png(width, height, rgba):
    """Encode top-down, tightly packed RGBA8 pixels as a PNG."""
    if width < 1 or height < 1 or len(rgba) != width * height * 4:
        raise ValueError("RGBA buffer size does not match image dimensions")
    rows = bytearray()
    stride = width * 4
    for y in range(height):
        rows.append(0)
        rows.extend(rgba[y * stride:(y + 1) * stride])

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" +
            chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)) +
            chunk(b"IDAT", zlib.compress(bytes(rows))) + chunk(b"IEND", b""))


# What each quarter turn of a camera shows (docs/sheet.md).
VIEW_NAMES = {
    "iso": ("iso_front_right", "iso_back_right", "iso_back_left", "iso_front_left"),
    "front": ("front", "right", "back", "left"),
    "side": ("right", "back", "left", "front"),
    "top": ("top", "top_1", "top_2", "top_3"),
}


def sheet_details(base, frame_count, fps, camera, pass_suffixes=(), normal_space="world"):
    """The sidecar fields that name a sheet's images, clip and view (docs/sheet.md).

    ``base`` is the sheet's file name without ``.png``, ``camera`` the render settings'
    camera and ``pass_suffixes`` pairs of a pass and its file name suffix.
    """
    still = frame_count == 1
    files = {"color": f"{base}.png"}
    files.update({name: f"{base}_{suffix}.png" for name, suffix in pass_suffixes})
    clip = {
        "name": "still" if still else base,
        "first": 0,
        "frame_count": frame_count,
        "fps": fps,
        "loop": not still,
        "times": [round(i / fps, 6) for i in range(frame_count)],
    }
    turn = camera["rotation_steps"] % 4
    details = {
        "model": base,
        "animation": None if still else base,
        "loop": clip["loop"],
        "times": clip["times"],
        "clips": [clip],
        "files": files,
        "rows": [{"row": 0, "name": VIEW_NAMES[camera["kind"]][turn],
                  "camera": camera["kind"], "rotation_steps": turn}],
    }
    if "normal" in files:
        details["normal_space"] = normal_space
    return details


def assemble_sprite_sheet(frames, grid_settings, fps):
    """Lay RGBA frames out left to right in equal cells; return PNG bytes and sidecar data.

    Each frame is ``(width, height, rgba, (origin_x, origin_y))``, where the origin is
    the scene origin's pixel position as reported by the native renderer. Frames are
    placed so their origins coincide within each cell, which keeps parts that do not
    move perfectly still. The sidecar's ``origin`` is that shared position in a cell.
    """
    if not frames:
        raise ValueError("At least one sprite frame is required")
    for width, height, pixels, origin in frames:
        if width < 1 or height < 1 or len(pixels) != width * height * 4 or len(origin) != 2:
            raise ValueError("Invalid RGBA frame")
    origin_x = max(frame[3][0] for frame in frames)
    origin_y = max(frame[3][1] for frame in frames)
    cell_width = origin_x + max(frame[0] - frame[3][0] for frame in frames)
    cell_height = origin_y + max(frame[1] - frame[3][1] for frame in frames)
    sheet_width = cell_width * len(frames)
    sheet = bytearray(sheet_width * cell_height * 4)
    offsets = []
    for frame_index, (width, height, pixels, origin) in enumerate(frames):
        offset_x = origin_x - origin[0]
        offset_y = origin_y - origin[1]
        offsets.append({"x": offset_x, "y": offset_y})
        for row in range(height):
            src = row * width * 4
            dst = (row + offset_y) * sheet_width * 4 + (frame_index * cell_width + offset_x) * 4
            sheet[dst:dst + width * 4] = pixels[src:src + width * 4]
    sidecar = {
        "format": 2,
        "generator": "voxelsplat-blender",
        "frame_count": len(frames),
        "image_size": [sheet_width, cell_height],
        "frame_size": [cell_width, cell_height],
        "origin": [origin_x, origin_y],
        "columns": len(frames),
        "margin": 0,
        "spacing": 0,
        "frames": [{"x": index * cell_width, "y": 0} for index in range(len(frames))],
        "fps": fps,
        "scale": 1,
        "grid": dict(grid_settings),
        "frame_offsets": offsets,
    }
    return encode_png(sheet_width, cell_height, sheet), sidecar


def sidecar_json(sidecar):
    return json.dumps(sidecar, indent=2, sort_keys=True) + "\n"
