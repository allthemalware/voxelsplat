import json
import struct
import unittest
import zlib
from pathlib import Path

from voxelsplat_native import ABI_VERSION, PASS_NAMES, VoxelSplatError, load


ROOT = Path(__file__).resolve().parent.parent
FIXTURE = ROOT / "fixtures" / "trap.scene.json"
GOLDEN = ROOT / "fixtures" / "golden" / "trap_iso0_stable.png"


def decode_png(data: bytes) -> tuple[int, int, bytes]:
    """Small stdlib decoder for the 8-bit RGB/RGBA golden test images."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise AssertionError("not a PNG")
    offset = 8
    compressed = bytearray()
    width = height = color_type = bit_depth = interlace = None
    while offset < len(data):
        length = struct.unpack_from(">I", data, offset)[0]
        kind = data[offset + 4 : offset + 8]
        payload = data[offset + 8 : offset + 8 + length]
        offset += length + 12
        if kind == b"IHDR":
            width, height, bit_depth, color_type, _, _, interlace = struct.unpack(">IIBBBBB", payload)
        elif kind == b"IDAT":
            compressed.extend(payload)
        elif kind == b"IEND":
            break
    if bit_depth != 8 or color_type not in (2, 6) or interlace != 0:
        raise AssertionError("golden PNG uses an unsupported format")

    channels = 4 if color_type == 6 else 3
    stride = width * channels
    raw = zlib.decompress(compressed)
    rows = []
    previous = bytearray(stride)
    pos = 0
    for _ in range(height):
        filter_type = raw[pos]
        scan = bytearray(raw[pos + 1 : pos + 1 + stride])
        pos += stride + 1
        for index in range(stride):
            left = scan[index - channels] if index >= channels else 0
            above = previous[index]
            upper_left = previous[index - channels] if index >= channels else 0
            if filter_type == 1:
                scan[index] = (scan[index] + left) & 255
            elif filter_type == 2:
                scan[index] = (scan[index] + above) & 255
            elif filter_type == 3:
                scan[index] = (scan[index] + ((left + above) // 2)) & 255
            elif filter_type == 4:
                estimate = left + above - upper_left
                distances = (abs(estimate - left), abs(estimate - above), abs(estimate - upper_left))
                predictor = left if distances[0] <= distances[1] and distances[0] <= distances[2] else (
                    above if distances[1] <= distances[2] else upper_left
                )
                scan[index] = (scan[index] + predictor) & 255
            elif filter_type != 0:
                raise AssertionError(f"unsupported PNG filter {filter_type}")
        rows.append(bytes(scan))
        previous = scan
    pixels = b"".join(rows)
    if channels == 3:
        pixels = b"".join(pixels[i : i + 3] + b"\xff" for i in range(0, len(pixels), 3))
    return width, height, pixels


class NativeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.native = load()
        cls.scene_bytes = FIXTURE.read_bytes()
        cls.scene = json.loads(cls.scene_bytes)

    def test_abi_and_golden_png_pixels(self):
        self.assertEqual(self.native.abi_version, ABI_VERSION)
        self.assertTrue(self.native.version)
        rendered = self.native.render_png(self.scene_bytes)
        golden = GOLDEN.read_bytes()
        if rendered != golden:
            self.assertEqual(decode_png(rendered), decode_png(golden))

    def test_error_status_codes(self):
        with self.assertRaises(VoxelSplatError) as error:
            self.native.validate(b"{")
        self.assertEqual(error.exception.status, 2)
        self.assertTrue(str(error.exception))

        invalid = dict(self.scene)
        invalid["grid"] = dict(invalid["grid"], voxel_size=0)
        with self.assertRaises(VoxelSplatError) as error:
            self.native.validate(json.dumps(invalid))
        self.assertEqual(error.exception.status, 3)

        open_mesh = json.loads(self.scene_bytes)
        open_mesh["topology_mode"] = "solid_required"
        open_mesh["parts"][0]["mesh"]["triangles"] = [0, 1, 2]
        with self.assertRaises(VoxelSplatError) as error:
            self.native.render_rgba(json.dumps(open_mesh))
        self.assertEqual(error.exception.status, 4)

        with self.assertRaises(VoxelSplatError) as error:
            self.native.render_png(self.scene_bytes, 0)
        self.assertEqual(error.exception.status, 1)

        status = self.native._lib.vs_render_scene_json(None, 0, None)
        self.assertEqual(status, 1)
        self.assertIn("null", self.native._error_message())

    def test_render_frame_origin_keeps_existing_pixels_in_place(self):
        width, height, pixels, origin = self.native.render_frame(self.scene_bytes)
        self.assertEqual(len(pixels), width * height * 4)
        # A far copy of the base up and to the left grows the image on that side; the
        # original drawing must keep its position relative to the origin.
        grown = json.loads(self.scene_bytes)
        extra = json.loads(json.dumps(grown["parts"][0]))
        extra["id"] = "extra"
        extra["transform"][3] -= 3.0
        grown["parts"].append(extra)
        big_w, big_h, big_pixels, big_origin = self.native.render_frame(json.dumps(grown))
        dx, dy = big_origin[0] - origin[0], big_origin[1] - origin[1]
        self.assertGreater(dx, 0)
        self.assertGreater(dy, 0)
        for y in range(height):
            row = pixels[y * width * 4:(y + 1) * width * 4]
            start = ((y + dy) * big_w + dx) * 4
            self.assertEqual(big_pixels[start:start + width * 4], row)

        # Parts 100,000 tiles apart would need a gigantic image: refused, not allocated.
        too_big = json.loads(json.dumps(grown))
        too_big["parts"][-1]["transform"][3] = 1.0e5
        with self.assertRaises(VoxelSplatError) as error:
            self.native.render_frame(json.dumps(too_big))
        self.assertEqual(error.exception.status, 5)

    def test_repeated_render_and_free(self):
        for _ in range(200):
            width, height, pixels = self.native.render_rgba(self.scene_bytes)
            self.assertEqual(len(pixels), width * height * 4)

    def test_passes_share_the_colour_frame_and_a_given_depth_range(self):
        width, height, pixels, origin = self.native.render_frame(self.scene_bytes)
        passes = self.native.render_passes(self.scene_bytes)
        self.assertEqual(tuple(passes), PASS_NAMES)
        self.assertEqual(passes["color"], (width, height, pixels, origin))
        for name in PASS_NAMES:
            self.assertEqual(passes[name][0:2], (width, height))
            self.assertEqual(passes[name][3], origin)

        def greys(depth_pixels):
            return [depth_pixels[i] for i in range(0, len(depth_pixels), 4) if depth_pixels[i + 3] == 255]

        own = greys(passes["depth"][2])
        self.assertEqual(max(own), 255)  # the farthest splats are hidden, so no 1 here
        far, near = self.native.depth_range(self.scene_bytes)
        self.assertLess(far, near)
        # Its own range gives the same depth; a range twice as deep keeps it mid-grey.
        self.assertEqual(self.native.render_passes(self.scene_bytes, (far, near))["depth"], passes["depth"])
        span = near - far
        wide = greys(self.native.render_passes(self.scene_bytes, (far - span / 2, near + span / 2))["depth"][2])
        self.assertTrue(all(64 <= grey <= 192 for grey in wide))

        with self.assertRaises(VoxelSplatError) as error:
            self.native.render_passes(self.scene_bytes, (float("nan"), 1.0))
        self.assertEqual(error.exception.status, 1)


if __name__ == "__main__":
    unittest.main()
