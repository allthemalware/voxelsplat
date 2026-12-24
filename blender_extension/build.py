#!/usr/bin/env python3
"""Bundle the Python bridge and native library, then package the Blender extension.

The archive holds one native library, so it is built for one platform: by default
the platform this script runs on. Build the library first with
``cargo build --release -p voxelsplat-ffi``.
"""

import argparse
import platform
import re
import shutil
import sys
import tomllib
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
PACKAGE = HERE / "voxelsplat"

LIBRARY_NAMES = {
    "linux": "libvoxelsplat_ffi.so",
    "macos": "libvoxelsplat_ffi.dylib",
    "windows": "voxelsplat_ffi.dll",
}
EXCLUDED_DIRS = {"__pycache__", ".git"}
EXCLUDED_SUFFIXES = {".pyc", ".zip"}
# Fixed timestamp so the archive depends only on its contents.
ZIP_DATE = (1980, 1, 1, 0, 0, 0)


def host_platform():
    system = {"linux": "linux", "darwin": "macos", "win32": "windows"}.get(sys.platform)
    machine = platform.machine().lower()
    arch = {"x86_64": "x64", "amd64": "x64", "arm64": "arm64", "aarch64": "arm64"}.get(machine)
    if system is None or arch is None:
        raise SystemExit(f"unsupported platform: {sys.platform} {machine}")
    return f"{system}-{arch}"


def set_platforms(manifest, tag):
    updated, count = re.subn(r"(?m)^platforms\s*=.*$", f'platforms = ["{tag}"]', manifest)
    if count != 1:
        raise SystemExit("blender_manifest.toml must contain exactly one platforms line")
    return updated


def package_files():
    yield ROOT / "LICENSE", "LICENSE"
    for path in sorted(PACKAGE.rglob("*")):
        relative = path.relative_to(PACKAGE)
        if path.is_file() and not EXCLUDED_DIRS.intersection(relative.parts) and path.suffix not in EXCLUDED_SUFFIXES:
            yield path, relative.as_posix()


def write_archive(archive, manifest):
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as bundle:
        for path, name in package_files():
            info = zipfile.ZipInfo(name, ZIP_DATE)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o644 << 16
            data = manifest.encode() if name == "blender_manifest.toml" else path.read_bytes()
            bundle.writestr(info, data)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--debug", action="store_true", help="bundle target/debug instead of target/release")
    parser.add_argument("--library", type=Path, help="bundle this native library instead of the one in target/")
    parser.add_argument("--platform", help="Blender platform tag for the archive, such as linux-x64 (default: this machine)")
    parser.add_argument("--output-dir", type=Path, default=HERE / "dist", help="where to write the archive")
    args = parser.parse_args()

    tag = args.platform or host_platform()
    system = tag.split("-")[0]
    if system not in LIBRARY_NAMES:
        parser.error(f"unknown platform tag {tag!r}")
    library_name = LIBRARY_NAMES[system]
    if args.library is not None:
        library = args.library
    else:
        if args.platform and args.platform != host_platform():
            parser.error("--platform for another machine needs --library")
        library = ROOT / "target" / ("debug" if args.debug else "release") / library_name
    if not library.is_file():
        profile = "" if args.debug else " --release"
        parser.error(f"{library} not found; run `cargo build{profile} -p voxelsplat-ffi` first")

    lib_dir = PACKAGE / "lib"
    shutil.rmtree(lib_dir, ignore_errors=True)
    lib_dir.mkdir()
    shutil.copy2(library, lib_dir / library_name)
    shutil.copy2(ROOT / "python" / "voxelsplat_native.py", PACKAGE / "voxelsplat_native.py")

    manifest_text = (PACKAGE / "blender_manifest.toml").read_text()
    manifest = tomllib.loads(manifest_text)
    if tag not in manifest.get("platforms", []):
        parser.error(f"{tag} is not listed in blender_manifest.toml platforms")
    args.output_dir.mkdir(parents=True, exist_ok=True)
    archive = args.output_dir / f"{manifest['id']}-{manifest['version']}-{tag.replace('-', '_')}.zip"
    write_archive(archive, set_platforms(manifest_text, tag))
    print(f"{archive} ({library.name} from {library.parent})")


if __name__ == "__main__":
    main()
