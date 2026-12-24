import json
import re
import unittest
import zlib
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from voxelsplat.contract import (
    ASCII_RAMPS, ascii_ramp_problem, BUILTIN_ROLES, build_contract, palette_from_entries, stable_id, triangle_role_fields, unknown_roles,
    validate_contract,
)
from voxelsplat.sprite import assemble_sprite_sheet, sheet_details


class ContractTests(unittest.TestCase):
    def test_builds_contract_and_sanitizes_ids(self):
        self.assertEqual(stable_id("Ram / blade"), "Ram_blade")
        part = {
            "id": "base", "parent_id": None, "role": "ash", "strike": False,
            "transform": [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1],
            "mesh": {"positions": [0, 0, 0], "triangles": []},
        }
        contract = build_contract({"origin": [0, 0, 0], "voxel_size": 0.25, "seed": 2}, "surface", [part])
        self.assertEqual(contract["format_version"], "1.4.0")
        self.assertEqual(validate_contract(contract), [])

    def test_maps_material_roles_with_first_appearance_table(self):
        roles = triangle_role_fields("ash", [1, 0, 2, 1], ["ash", "copper", "frost"])
        self.assertEqual(roles, {"role_table": ["copper", "frost"], "triangle_roles": [1, 0, 2, 1]})

    def test_matches_the_renderer_builtin_palette(self):
        palette = (Path(__file__).resolve().parents[2] / "crates" / "voxelsplat-core" / "src" / "palette.rs").read_text()
        builtin = palette[palette.index("fn builtin"):palette.index("_ => return None")]
        self.assertEqual(BUILTIN_ROLES, set(re.findall(r'"([a-z_]+)" =>', builtin)))

    def test_reports_roles_without_a_colour(self):
        self.assertEqual(unknown_roles(["ash", "custom", "emissive", "glow", "custom"]), ["custom", "glow"])
        self.assertEqual(unknown_roles(["custom"], {"custom": [1, 2, 3]}), [])

    def test_builds_a_palette_from_panel_entries(self):
        palette, errors = palette_from_entries([
            ("glow", (1.0, 0.5, 0.0)), ("  ", (0.0, 0.0, 0.0)), (" ash ", (0.002, 0.998, 2.0)),
        ])
        self.assertEqual((palette, errors), ({"glow": [255, 128, 0], "ash": [1, 254, 255]}, []))
        _, errors = palette_from_entries([("glow", (0, 0, 0)), ("glow", (1, 1, 1))])
        self.assertEqual(errors, ["Palette lists role 'glow' more than once"])

    def test_omits_roles_when_all_triangles_use_part_role(self):
        self.assertEqual(triangle_role_fields("ash", [0, 1, 2], ["ash", None]), {})

    def test_rejects_malformed_triangle_roles(self):
        part = {
            "id": "base", "role": "ash", "transform": [1] * 16,
            "mesh": {"positions": [0, 0, 0, 1, 0, 0, 0, 1, 0], "triangles": [0, 1, 2],
                     "role_table": ["copper"], "triangle_roles": [2]},
        }
        contract = {"format_version": "1.2.0", "grid": {"origin": [0, 0, 0], "voxel_size": 1, "seed": 0},
                    "topology_mode": "surface", "parts": [part]}
        errors = validate_contract(contract)
        self.assertTrue(any("missing role_table entry" in error for error in errors))
        part["mesh"]["triangle_roles"] = []
        errors = validate_contract(contract)
        self.assertTrue(any("one entry per triangle" in error for error in errors))

    def test_rejects_duplicate_ids_and_non_finite_coordinates(self):
        part = {
            "id": "same", "role": "ash", "transform": [1] * 16,
            "mesh": {"positions": [float("nan"), 0, 0], "triangles": []},
        }
        errors = validate_contract({
            "format_version": "1.2.0", "grid": {"origin": [0, 0, 0], "voxel_size": 1, "seed": 0},
            "topology_mode": "surface", "parts": [part, dict(part)],
        })
        self.assertTrue(any("Duplicate part ID" in error for error in errors))
        self.assertTrue(any("positions" in error for error in errors))


class AsciiRampTests(unittest.TestCase):
    def test_presets_are_drawable_and_start_dark(self):
        keys = [key for key, _, _ in ASCII_RAMPS]
        self.assertEqual(len(keys), len(set(keys)))
        for key, _, chars in ASCII_RAMPS:
            self.assertIsNone(ascii_ramp_problem(chars), key)
            self.assertEqual(chars[0], " ", f"{key} should start with its darkest, empty character")

    def test_custom_ramps_are_checked(self):
        self.assertIsNone(ascii_ramp_problem("01"))
        self.assertIn("2 to 256", ascii_ramp_problem("#"))
        self.assertIn("'ｦ'", ascii_ramp_problem(" ｦ#"))


class SpriteTests(unittest.TestCase):
    def test_aligns_frames_on_their_origin_and_emits_png_and_sidecar(self):
        red, green, blue = (255, 0, 0, 255), (0, 255, 0, 255), (0, 0, 255, 255)
        frames = [
            # 1x1 frame whose origin is its bottom-left corner.
            (1, 1, bytes(red), (0, 1)),
            # 2x2 frame whose origin is one pixel in from the left, at its bottom.
            (2, 2, bytes(green + blue + blue + green), (1, 2)),
        ]
        png, sidecar = assemble_sprite_sheet(frames, {"voxel_size": 0.5}, 24)
        self.assertTrue(png.startswith(b"\x89PNG\r\n\x1a\n"))
        self.assertEqual(sidecar["frame_count"], 2)
        self.assertEqual(sidecar["frame_size"], [2, 2])
        self.assertEqual(sidecar["origin"], [1, 2])
        self.assertEqual(sidecar["frame_offsets"], [{"x": 1, "y": 1}, {"x": 0, "y": 0}])
        self.assertEqual(json.loads(json.dumps(sidecar))["fps"], 24)
        self.assertEqual(sidecar["format"], 2)
        self.assertEqual(sidecar["frames"], [{"x": 0, "y": 0}, {"x": 2, "y": 0}])
        self.assertEqual(sidecar["image_size"], [4, 2])
        rows = zlib.decompress(_png_chunk(png, b"IDAT"))
        stride = 1 + 4 * 4
        pixel = lambda x, y: tuple(rows[y * stride + 1 + x * 4:y * stride + 5 + x * 4])
        # The red pixel sits just right of and above the shared origin, as it does in frame 0.
        self.assertEqual(pixel(1, 1), red)
        self.assertEqual(pixel(0, 1)[3], 0)
        self.assertEqual([pixel(2, 0), pixel(3, 0), pixel(2, 1), pixel(3, 1)], [green, blue, blue, green])


class SheetDetailsTests(unittest.TestCase):
    def test_names_the_clip_the_view_and_the_images(self):
        details = sheet_details("door", 3, 12.0, {"kind": "iso", "rotation_steps": 5},
                                (("normal", "normal"), ("part_id", "id")), "screen")
        self.assertEqual(details["clips"], [{"name": "door", "first": 0, "frame_count": 3, "fps": 12.0,
                                             "loop": True, "times": [0.0, 0.083333, 0.166667]}])
        self.assertEqual(details["rows"], [{"row": 0, "name": "iso_back_right", "camera": "iso", "rotation_steps": 1}])
        self.assertEqual(details["files"], {"color": "door.png", "normal": "door_normal.png", "part_id": "door_id.png"})
        self.assertEqual(details["normal_space"], "screen")

    def test_one_frame_is_a_still(self):
        details = sheet_details("door", 1, 24, {"kind": "side", "rotation_steps": 0})
        self.assertIsNone(details["animation"])
        self.assertEqual((details["clips"][0]["name"], details["clips"][0]["loop"]), ("still", False))
        self.assertEqual(details["rows"][0]["name"], "right")
        self.assertNotIn("normal_space", details)


def _png_chunk(png, kind):
    offset = 8
    while offset < len(png):
        size = int.from_bytes(png[offset:offset + 4], "big")
        chunk_type = png[offset + 4:offset + 8]
        if chunk_type == kind:
            return png[offset + 8:offset + 8 + size]
        offset += size + 12
    raise AssertionError(f"PNG chunk {kind!r} missing")


if __name__ == "__main__":
    unittest.main()
