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


def assemble_sprite_sheet(frames, grid_settings, fps):
    """Center RGBA frames in equal cells, return PNG bytes and JSON sidecar data."""
    if not frames:
        raise ValueError("At least one sprite frame is required")
    max_width = max(frame[0] for frame in frames)
    max_height = max(frame[1] for frame in frames)
    for width, height, pixels in frames:
        if width < 1 or height < 1 or len(pixels) != width * height * 4:
            raise ValueError("Invalid RGBA frame")
    sheet_width = max_width * len(frames)
    sheet = bytearray(sheet_width * max_height * 4)
    offsets = []
    for frame_index, (width, height, pixels) in enumerate(frames):
        offset_x = (max_width - width) // 2
        offset_y = (max_height - height) // 2
        offsets.append({"x": offset_x, "y": offset_y})
        for row in range(height):
            src = row * width * 4
            dst = (row + offset_y) * sheet_width * 4 + (frame_index * max_width + offset_x) * 4
            sheet[dst:dst + width * 4] = pixels[src:src + width * 4]
    sidecar = {
        "frame_count": len(frames),
        "frame_size": [max_width, max_height],
        "fps": fps,
        "grid": dict(grid_settings),
        "frame_offsets": offsets,
    }
    return encode_png(sheet_width, max_height, sheet), sidecar


def sidecar_json(sidecar):
    return json.dumps(sidecar, indent=2, sort_keys=True) + "\n"
