"""Check a built BattlePlan AppImage against its inventory and the approved manifest.

usage: python tools/release_smoke_appimage.py IMAGE [--inventory JSON] [--manifest JSON] [--unsquashfs PATH] [--run]

Splits the image into its runtime and its SquashFS, checks the runtime is the pinned Type 2
runtime byte for byte, then extracts the SquashFS with `unsquashfs` (hidden files and symlinks
included) and names each difference in path, type, mode, size, SHA-256, link target or owner
from the inventory its pack wrote (`<image>.inventory.json`) and from the approved entries of
packaging/linux/appimage/shipped.json. Exits 1 when anything differs. Runs on Linux.

--run   also starts the image as a user would, `IMAGE --help` through FUSE and again with
        APPIMAGE_EXTRACT_AND_RUN=1, and requires the program's usage from both.
"""
import argparse
import hashlib
import os
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_linux as rl

MANIFEST = rl.PACKAGING / "appimage" / "shipped.json"
SQUASHFS_MAGIC = b"hsqs"


def tree_entries(root):
    """Every entry under an extracted AppDir as (entries, directories), read without following links."""
    entries, directories = [], []
    for folder, children, files in os.walk(root):
        relative = Path(folder).relative_to(root).as_posix()
        directories.append(relative)
        for name in sorted(children + files):
            path = Path(folder) / name
            info = path.lstat()
            key = f"{relative}/{name}" if relative != "." else name
            mode = f"{stat.S_IMODE(info.st_mode):04o}"
            if stat.S_ISLNK(info.st_mode):
                entries.append(rl.Entry(path=key, type="symlink", mode=mode, target=os.readlink(path)))
            elif stat.S_ISREG(info.st_mode):
                entries.append(rl.Entry(path=key, type="file", mode=mode, size=info.st_size, sha256=rl.sha256_file(path)))
            elif not stat.S_ISDIR(info.st_mode):
                entries.append(rl.Entry(path=key, type="other", mode=mode))
    return entries, directories


def listing_problems(listing):
    """Owners other than root and directory modes other than 0755 in `unsquashfs -lln` output."""
    problems = []
    for line in listing.splitlines():
        parts = line.split(None, 5)
        if len(parts) < 6 or len(parts[0]) != 10:
            continue
        name = parts[5].split(" -> ")[0]
        if parts[1] != "0/0":
            problems.append(f"{name} is owned by {parts[1]}, not root")
        if parts[0][0] == "d" and parts[0] != "drwxr-xr-x":
            problems.append(f"directory {name} has mode {parts[0]}, not drwxr-xr-x")
    return problems


def unsquash(command, problems):
    try:
        found = subprocess.run(command, capture_output=True, text=True)
    except OSError as error:
        problems.append(f"unsquashfs (package squashfs-tools) could not start: {error}")
        return None
    if found.returncode != 0:
        problems.append(f"{' '.join(command)} exited {found.returncode}: {found.stderr.strip()}")
        return None
    return found.stdout


def check(image, inventory=None, manifest=MANIFEST, unsquashfs="unsquashfs"):
    """Every way the image at `image` differs from its inventory and the approved manifest."""
    image = Path(image)
    inventory = Path(inventory) if inventory else image.with_name(image.name + ".inventory.json")
    document, expected = rl.read_inventory(inventory)
    approved = rl.load_manifest(manifest)
    pin, problems = approved["runtime"], []
    offset = pin.get("size") or 0
    recorded = document.get("appimage", {})
    if recorded.get("sha256") not in (None, rl.sha256_file(image)):
        problems.append(f"{image.name} is not the file its inventory recorded (SHA-256 {recorded['sha256']})")
    if not os.access(image, os.X_OK):
        problems.append(f"{image.name} is not executable")
    with open(image, "rb") as file:
        runtime = file.read(offset)
        magic = file.read(4)
        with tempfile.TemporaryDirectory(prefix="battleplan-appimage-") as folder:
            filesystem = Path(folder) / "battleplan.squashfs"
            with open(filesystem, "wb") as out:
                out.write(magic)
                for chunk in iter(lambda: file.read(rl.CHUNK), b""):
                    out.write(chunk)
            if hashlib.sha256(runtime).hexdigest() != pin.get("sha256") or len(runtime) != offset:
                problems.append(f"{image.name} does not start with the pinned runtime {pin['name']} {pin.get('release')} ({pin.get('sha256')})")
            if runtime[8:11] != b"AI\x02":
                problems.append(f"{image.name} does not carry the AppImage Type 2 magic")
            if magic != SQUASHFS_MAGIC:
                problems.append(f"{image.name} has no SquashFS right after its {offset}-byte runtime")
                return problems
            squashed = document.get("squashfs", {})
            if (squashed.get("offset"), squashed.get("sha256")) != (offset, rl.sha256_file(filesystem)):
                problems.append(f"{image.name} SquashFS is not the one its inventory recorded")
            listing = unsquash([unsquashfs, "-lln", str(filesystem)], problems)
            if listing is not None:
                problems += listing_problems(listing)
            root = Path(folder) / "AppDir"
            if unsquash([unsquashfs, "-no-xattrs", "-d", str(root), str(filesystem)], problems) is None:
                return problems
            entries, directories = tree_entries(root)
    problems += [f"{image.name} {entry.path} is neither a file, a symlink nor a directory" for entry in entries if entry.type == "other"]
    problems += rl.match_problems(expected, entries, image.name)
    problems += rl.approval_problems(approved, entries)
    problems += rl.directories_problems(directories, entries, image.name)
    return problems


def run_problems(image):
    """Starts the image through FUSE and through extract-and-run and requires the program's usage."""
    problems = []
    for label, extra in (("FUSE", {}), ("extract-and-run", {"APPIMAGE_EXTRACT_AND_RUN": "1"})):
        with tempfile.TemporaryDirectory(prefix="battleplan-appimage-run-") as home:
            environment = {**os.environ, **extra, "TMPDIR": home}
            try:
                ran = subprocess.run([str(Path(image).resolve()), "--help"], capture_output=True, text=True, timeout=120, env=environment)
            except (OSError, subprocess.TimeoutExpired) as error:
                problems.append(f"{label}: the image could not run: {error}")
                continue
        if "battleplan [" not in ran.stdout + ran.stderr:
            problems.append(f"{label}: the image printed no usage (exit {ran.returncode}): {(ran.stderr or ran.stdout).strip()[:400]}")
    return problems


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("image", type=Path)
    parser.add_argument("--inventory", type=Path)
    parser.add_argument("--manifest", type=Path, default=MANIFEST)
    parser.add_argument("--unsquashfs", default="unsquashfs")
    parser.add_argument("--run", action="store_true")
    args = parser.parse_args(argv)
    inventory = args.inventory or args.image.with_name(args.image.name + ".inventory.json")
    problems = check(args.image, inventory, args.manifest, args.unsquashfs)
    if args.run:
        problems += run_problems(args.image)
    for problem in problems:
        print(f"release_smoke_appimage: {problem}", file=sys.stderr)
    if not problems:
        print(f"{args.image.name}: {len(rl.read_inventory(inventory)[1])} entries match their inventory and the approved manifest")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
