#!/usr/bin/env python3
"""Bundle the Python bridge and native library, then build a Blender extension."""

import argparse
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
PACKAGE = HERE / "voxelsplat"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--split-platforms", action="store_true", help="Build separate extension archives per platform")
    parser.add_argument("--release", action="store_true", help="Prefer the release native library")
    args = parser.parse_args()

    wrapper = ROOT / "python" / "voxelsplat_native.py"
    if not wrapper.is_file():
        parser.error(f"Native Python bridge not found: {wrapper}")
    candidates = ([ROOT / "target" / "release" / "libvoxelsplat_ffi.so"] if args.release else [])
    candidates += [ROOT / "target" / "debug" / "libvoxelsplat_ffi.so", ROOT / "target" / "release" / "libvoxelsplat_ffi.so"]
    library = next((candidate for candidate in candidates if candidate.is_file()), None)
    if library is None:
        parser.error("libvoxelsplat_ffi.so not found; build the voxelsplat-ffi crate first")

    PACKAGE.mkdir(parents=True, exist_ok=True)
    (PACKAGE / "lib").mkdir(exist_ok=True)
    shutil.copy2(wrapper, PACKAGE / "voxelsplat_native.py")
    shutil.copy2(library, PACKAGE / "lib" / library.name)
    (HERE / "dist").mkdir(parents=True, exist_ok=True)
    command = ["blender", "--command", "extension", "build", "--source-dir", str(PACKAGE), "--output-dir", str(HERE / "dist")]
    if args.split_platforms:
        command.append("--split-platforms")
    subprocess.run(command, cwd=HERE, check=True)


if __name__ == "__main__":
    main()
