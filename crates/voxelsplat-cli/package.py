#!/usr/bin/env python3
"""Package a built voxelsplat-cli binary with the licence as a ZIP.

Writes DIR/voxelsplat-cli-<version>-<platform>.zip. The archive depends only on
its inputs, so the same binary gives the same bytes.
"""

import argparse
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# Fixed timestamp so the archive depends only on its contents.
ZIP_DATE = (1980, 1, 1, 0, 0, 0)
PLATFORMS = ("linux-x64", "windows-x64", "macos-arm64")


def add(bundle, name, data, mode):
    info = zipfile.ZipInfo(name, ZIP_DATE)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.create_system = 3
    info.external_attr = mode << 16
    bundle.writestr(info, data)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", type=Path, required=True, help="the built voxelsplat-cli binary")
    parser.add_argument("--platform", required=True, choices=PLATFORMS, help="platform name used in the file name")
    parser.add_argument("--out", type=Path, required=True, help="directory to write the ZIP to")
    args = parser.parse_args()

    if not args.binary.is_file():
        parser.error(f"{args.binary} not found")
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    args.out.mkdir(parents=True, exist_ok=True)
    archive = args.out / f"voxelsplat-cli-{version}-{args.platform}.zip"
    unix = not args.platform.startswith("windows")
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as bundle:
        add(bundle, args.binary.name, args.binary.read_bytes(), 0o755 if unix else 0o644)
        add(bundle, "LICENSE", (ROOT / "LICENSE").read_bytes(), 0o644)
    print(archive)


if __name__ == "__main__":
    main()
