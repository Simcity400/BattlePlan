"""Fetch a pinned Blood release asset for the Actions runner."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tomllib


def fetch(pin, tag, folder):
    archive = folder / pin["archive"]
    if not archive.exists():
        folder.mkdir(parents=True, exist_ok=True)
        subprocess.run(["gh", "release", "download", tag, "--repo", os.environ["GITHUB_REPOSITORY"],
                        "--pattern", archive.name, "--dir", str(folder)], check=True)
    with archive.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if actual != pin["sha256"]:
        raise SystemExit(f"{archive.name} has SHA-256 {actual}, expected {pin['sha256']}")
    print(f"Verified {archive.name} ({actual})", flush=True)
    return archive


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cross", action="store_true")
    args = parser.parse_args()
    pins = tomllib.loads(Path("toolchain/pin.toml").read_text(encoding="utf-8"))
    folder = Path(os.environ["RUNNER_TEMP"]) / "compilers"
    if args.cross:
        pin = pins["release"]
        archive = fetch(pin, pin["tag"], folder)
        with tarfile.open(archive) as files:
            files.extractall(folder, filter="data")
        subprocess.run(["sha256sum", "--quiet", "--check", "SHA256SUMS"], cwd=folder / "kit", check=True)
    else:
        fetch(pins[sys.platform], "blood-" + pins["patched"][:7], folder)


if __name__ == "__main__":
    main()
