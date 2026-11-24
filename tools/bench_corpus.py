#!/usr/bin/env python3
"""Generate a procedural benchmark corpus and run `voxelsplat-cli bench` on it.

Usage (from the repository root): python3 tools/bench_corpus.py [--iterations N]
Prints a markdown table with hardware, build profile, triangles, cells, latency
and peak memory. Scenes are written under target/bench-corpus/ (not committed).
"""

import argparse
import json
import math
import os
import platform
import re
import resource
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
IDENTITY = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]

# (name, uv segments, sphere radius, voxel size, part count)
CASES = [
    ("sphere-small", 16, 1.0, 0.1, 1),
    ("sphere-medium", 48, 2.0, 0.1, 1),
    ("sphere-large", 96, 4.0, 0.1, 1),
    ("sphere-xl", 160, 8.0, 0.1, 1),
    ("crowd-32", 24, 1.0, 0.1, 32),
]


def uv_sphere(segments, radius):
    rings = segments // 2
    positions = [0.0, 0.0, radius]
    for ring in range(1, rings):
        phi = math.pi * ring / rings
        for seg in range(segments):
            theta = 2.0 * math.pi * seg / segments
            positions += [
                radius * math.sin(phi) * math.cos(theta),
                radius * math.sin(phi) * math.sin(theta),
                radius * math.cos(phi),
            ]
    positions += [0.0, 0.0, -radius]
    bottom = (rings - 1) * segments + 1

    def ring_vertex(ring, seg):
        return 1 + (ring - 1) * segments + seg % segments

    triangles = []
    for seg in range(segments):
        triangles += [0, ring_vertex(1, seg + 1), ring_vertex(1, seg)]
    for ring in range(1, rings - 1):
        for seg in range(segments):
            a, b = ring_vertex(ring, seg), ring_vertex(ring, seg + 1)
            c, d = ring_vertex(ring + 1, seg), ring_vertex(ring + 1, seg + 1)
            triangles += [a, b, d, a, d, c]
    for seg in range(segments):
        triangles += [bottom, ring_vertex(rings - 1, seg), ring_vertex(rings - 1, seg + 1)]
    return positions, triangles


def make_scene(segments, radius, voxel_size, parts):
    positions, triangles = uv_sphere(segments, radius)
    scene_parts = []
    for index in range(parts):
        transform = list(IDENTITY)
        transform[3] = (index % 8) * radius * 2.5
        transform[7] = (index // 8) * radius * 2.5
        scene_parts.append({
            "id": f"part{index}",
            "parent_id": None,
            "role": "bone",
            "strike": False,
            "transform": transform,
            "mesh": {"positions": positions, "triangles": triangles},
        })
    return {
        "format_version": "1.3.0",
        "grid": {"origin": [0.0, 0.0, 0.0], "voxel_size": voxel_size, "seed": 1},
        "topology_mode": "solid_required",
        "parts": scene_parts,
    }


def hardware():
    cpu = platform.processor() or platform.machine()
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                cpu = line.split(":", 1)[1].strip()
                break
    except OSError:
        pass
    return f"{cpu}, {os.cpu_count()} logical CPUs, {platform.system()} {platform.release()}"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--iterations", type=int, default=5)
    args = parser.parse_args()

    subprocess.run(["cargo", "build", "--release", "-q", "-p", "voxelsplat-cli"], cwd=ROOT, check=True)
    binary = ROOT / "target" / "release" / "voxelsplat-cli"
    if not binary.exists():
        binary = ROOT.parent / "target" / "release" / "voxelsplat-cli"
    corpus = binary.parent.parent / "bench-corpus"
    corpus.mkdir(exist_ok=True)

    print(f"Hardware: {hardware()}")
    print("Build profile: release")
    print()
    print("| scene | triangles | cells | voxelize ms | render ms | peak RSS MB |")
    print("|---|---|---|---|---|---|")
    for name, segments, radius, voxel_size, parts in CASES:
        path = corpus / f"{name}.scene.json"
        path.write_text(json.dumps(make_scene(segments, radius, voxel_size, parts)))
        before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
        result = subprocess.run(
            [str(binary), "bench", str(path), "--iterations", str(args.iterations)],
            capture_output=True, text=True,
        )
        if result.returncode != 0:
            print(f"| {name} | failed: {result.stderr.strip()} | | | | |")
            continue
        out = result.stdout
        tri = re.search(r"triangles=(\d+) exposed_cells=(\d+)", out)
        vox = re.search(r"voxelize median: ([\d.]+)", out)
        ren = re.search(r"render   median: ([\d.]+)", out)
        # ru_maxrss is a high-water mark over all children so far, so it only grows across rows.
        peak = max(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss, before) / 1024.0
        print(f"| {name} | {tri[1]} | {tri[2]} | {vox[1]} | {ren[1]} | {peak:.0f} |")


if __name__ == "__main__":
    sys.exit(main())
