import json
import unittest
import zlib
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from voxelsplat.contract import build_contract, stable_id, triangle_role_fields, validate_contract
from voxelsplat.sprite import assemble_sprite_sheet


class ContractTests(unittest.TestCase):
    def test_builds_contract_and_sanitizes_ids(self):
        self.assertEqual(stable_id("Ram / blade"), "Ram_blade")
        part = {
            "id": "base", "parent_id": None, "role": "ash", "strike": False,
            "transform": [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1],
            "mesh": {"positions": [0, 0, 0], "triangles": []},
        }
        contract = build_contract({"origin": [0, 0, 0], "voxel_size": 0.25, "seed": 2}, "surface", [part])
        self.assertEqual(contract["format_version"], "1.2.0")
        self.assertEqual(validate_contract(contract), [])

    def test_maps_material_roles_with_first_appearance_table(self):
        roles = triangle_role_fields("ash", [1, 0, 2, 1], ["ash", "copper", "frost"])
        self.assertEqual(roles, {"role_table": ["copper", "frost"], "triangle_roles": [1, 0, 2, 1]})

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


class SpriteTests(unittest.TestCase):
    def test_pads_frames_and_emits_png_and_sidecar(self):
        frames = [
            (1, 1, bytes((255, 0, 0, 255))),
            (2, 1, bytes((0, 255, 0, 255, 0, 0, 255, 255))),
        ]
        png, sidecar = assemble_sprite_sheet(frames, {"voxel_size": 0.5}, 24)
        self.assertTrue(png.startswith(b"\x89PNG\r\n\x1a\n"))
        self.assertEqual(sidecar["frame_count"], 2)
        self.assertEqual(sidecar["frame_size"], [2, 1])
        self.assertEqual(sidecar["frame_offsets"], [{"x": 0, "y": 0}, {"x": 0, "y": 0}])
        self.assertEqual(json.loads(json.dumps(sidecar))["fps"], 24)
        self.assertGreater(len(zlib.decompress(_png_chunk(png, b"IDAT"))), 0)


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
