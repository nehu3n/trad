#!/usr/bin/env python3
"""Stage a single compiled runtime for testing; assemble a release manifest.

No downloads; only local files are hashed. Third-party license collection is
an inventory to be audited by the release maintainer before publishing.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = {
    "x86_64-unknown-linux-gnu": "libtrad_runtime.so",
    "aarch64-unknown-linux-gnu": "libtrad_runtime.so",
    "x86_64-apple-darwin": "libtrad_runtime.dylib",
    "aarch64-apple-darwin": "libtrad_runtime.dylib",
    "x86_64-pc-windows-msvc": "trad_runtime.dll",
}
MAX_BYTES = 512 * 1024 * 1024


def version():
    root = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    native = tomllib.loads((ROOT / "native/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    if root != native:
        raise SystemExit("native and trad versions must agree")
    return root


def entry(target, path):
    filename = f"{target}-{TARGETS[target]}"
    if path.name != filename or not path.is_file():
        raise SystemExit(f"missing or unexpected asset: {path}")
    size = path.stat().st_size
    if not 0 < size <= MAX_BYTES:
        raise SystemExit(f"invalid runtime size: {size}")
    with path.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    return f"{target} {filename} {size} {digest}", digest


def license_inventory(target, out):
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        "--manifest-path", str(ROOT / "native/Cargo.toml"), "--filter-platform", target,
    ], text=True))
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, strict_timestamps=False) as z:
        z.write(ROOT / "license", "trad/LICENSE")
        packages = []
        for package in metadata["packages"]:
            if not package.get("source"):
                continue
            base = Path(package["manifest_path"]).parent
            prefix = f'{package["name"]}-{package["version"]}'
            packages.append({k: package.get(k) for k in ("name", "version", "license", "license_file", "repository", "source")})
            declared = package.get("license_file")
            for file in base.rglob("*"):
                if not file.is_file():
                    continue
                name = file.name.lower()
                relative = file.relative_to(base)
                if (name.startswith(("license", "licence", "copying", "notice", "copyright", "third_party", "third-party", "thirdparty", "authors", "patents"))
                        or (declared and relative.as_posix() == declared)):
                    z.write(file, f"{prefix}/{relative.as_posix()}")
        z.writestr("packages.json", json.dumps(packages, indent=2))
        z.write(ROOT / "native/Cargo.lock", "Cargo.lock")
        z.writestr("REVIEW.txt", "Review all native and Rust dependency licenses and required notices before making this release public. This is an inventory, not a legal compliance certification.\n")


def stage(args):
    name = TARGETS[args.target]
    asset = args.out / f"{args.target}-{name}"
    args.out.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(args.binary, asset)
    line, digest = entry(args.target, asset)
    cache = args.cache.resolve() / "runtime" / f"runtime-v{version()}" / args.target / digest / name
    cache.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(asset, cache)
    (ROOT / "src/runtime-checksums.txt").write_text(line + "\n", encoding="utf-8")
    license_inventory(args.target, args.out / f"{args.target}-licenses.zip")
    print(f"Staged {cache}")


def assemble(args):
    lines = []
    for target, name in TARGETS.items():
        asset = args.out / f"{target}-{name}"
        line, _ = entry(target, asset)
        if not (args.out / f"{target}-licenses.zip").is_file():
            raise SystemExit(f"missing license inventory for {target}")
        lines.append(line)
    (args.out / "runtime-checksums.txt").write_text("\n".join(sorted(lines)) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(required=True)
    one = commands.add_parser("stage")
    one.add_argument("--target", choices=TARGETS, required=True)
    one.add_argument("--binary", type=Path, required=True)
    one.add_argument("--out", type=Path, required=True)
    one.add_argument("--cache", type=Path, required=True)
    one.set_defaults(run=stage)
    all_ = commands.add_parser("assemble")
    all_.add_argument("--out", type=Path, required=True)
    all_.set_defaults(run=assemble)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
