"""Build the Linux x86-64 AppImage of BattlePlan and check it against its manifest.

usage: python tools/release_pack_appimage.py --version SEMVER --app ELF --prebuilt-dir DIR (--dxc-archive TAR | --dxc-library SO)
           --runtime RUNTIME --out NEW_DIR [--mksquashfs PATH] [--commit SHA --source-date EPOCH] [--manifest JSON]

Stages exactly the approved AppDir entries of packaging/linux/appimage/shipped.json,
packs them with `mksquashfs` (owned by root, dated at the source commit, no extended
attributes), and appends the SquashFS to the pinned Type 2 runtime, writing
`battleplan-<version>-x86_64.AppImage` and its inventory, `<image>.inventory.json`, into a new
folder. The runtime is never fetched: `--runtime` names a local copy, refused by name unless
its size and SHA-256 are the manifest's pin. The finished image is then read back by
tools/release_smoke_appimage.py and refused by name if anything differs. Runs on Linux.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_linux as rl
import release_smoke_appimage

MANIFEST = rl.PACKAGING / "appimage" / "shipped.json"
APPIMAGE_TYPE_2 = b"AI\x02"


def runtime_problems(runtime, pin):
    """Why `runtime` is not the pinned Type 2 runtime, or nothing."""
    if not pin.get("sha256") or not pin.get("size") or not pin.get("release"):
        return [f"the AppImage runtime is not pinned yet: packaging/linux/appimage/shipped.json needs the release, size and SHA-256 of {pin['name']} from {pin['source']}"]
    if not pin.get("notices"):
        return [f"the AppImage runtime has no redistribution notices pinned in packaging/linux/appimage/shipped.json"]
    if not Path(runtime).is_file():
        return [f"AppImage runtime {runtime} does not exist; it is {pin['name']} {pin['release']} from {pin['source']}"]
    problems = []
    size, digest = Path(runtime).stat().st_size, rl.sha256_file(runtime)
    if (size, digest) != (pin["size"], pin["sha256"]):
        problems.append(f"AppImage runtime {runtime} is {size} bytes with SHA-256 {digest}, not the pinned {pin['size']} bytes with {pin['sha256']}")
    try:
        rl.elf_x86_64(runtime, "AppImage runtime")
    except rl.PackError as error:
        problems.append(str(error))
    with open(runtime, "rb") as file:
        header = file.read(11)
    if header[8:11] != APPIMAGE_TYPE_2:
        problems.append(f"AppImage runtime {runtime} does not carry the Type 2 magic")
    return problems


def stage(appdir, manifest, inputs):
    """Places every approved entry under `appdir` with its mode, and returns the inventory entries."""
    entries = []
    appdir.mkdir(mode=0o755)
    for spec in manifest["entries"]:
        path = appdir / spec["path"]
        path.parent.mkdir(parents=True, exist_ok=True)
        if spec["type"] == "symlink":
            os.symlink(spec["target"], path)
            entries.append(rl.link_entry(spec["path"], spec["target"]))
            continue
        source = inputs.get(spec["from"])
        if source is None:
            raise rl.PackError(f"{spec['path']} ({spec['id']}) needs input {spec['from']!r}, which this pack has no rule for")
        shutil.copyfile(source, path)
        os.chmod(path, int(spec["mode"], 8))
        origin = rl.input_origin(spec["from"])
        entries.append(rl.file_entry(spec["path"], path, spec["mode"], origin))
    for folder, _, _ in os.walk(appdir):
        os.chmod(folder, 0o755)
    return entries


def squashfs(appdir, out, settings, epoch, mksquashfs):
    command = [mksquashfs, str(appdir), str(out), "-noappend", "-all-root", "-no-xattrs", "-quiet", "-no-progress",
               "-comp", settings["compression"], "-b", str(settings["block_size"]),
               "-mkfs-time", str(epoch), "-all-time", str(epoch)]
    if settings["compression"] == "zstd":
        command.extend(["-Xcompression-level", "3"])
    try:
        made = subprocess.run(command, capture_output=True, text=True)
    except OSError as error:
        raise rl.PackError(f"mksquashfs (package squashfs-tools) could not start: {error}") from None
    if made.returncode != 0:
        raise rl.PackError(f"mksquashfs failed: {made.stderr.strip() or made.stdout.strip()}")


def pack(args):
    manifest = rl.load_manifest(args.manifest)
    rl.semver(args.version)
    rl.elf_x86_64(args.app, "--app")
    problems = runtime_problems(args.runtime, manifest["runtime"])
    if problems:
        raise rl.PackError("\n".join(problems))
    if (args.commit is None) != (args.source_date is None):
        raise rl.PackError("--commit and --source-date go together: the commit and its time in seconds since 1970")
    commit, epoch = (args.commit, args.source_date) if args.commit else rl.source_commit()
    out = rl.fresh_out(args.out)
    image = out / f"{manifest['package']}-{args.version}-{manifest['architecture']}.AppImage"
    with rl.scratch(out) as work:
        work = Path(work)
        extra = [{"name": manifest["runtime"]["name"], "use": "Starts the AppImage and mounts or extracts its contents. Prepended unmodified.",
                  "files": notice["files"]} for notice in manifest["runtime"]["notices"]]
        inputs = {
            **rl.proton_files(args.prebuilt_dir),
            "app": Path(args.app),
            "dxc": rl.dxc_library(work / "libdxcompiler.so", args.dxc_archive, args.dxc_library),
            "icon": rl.PACKAGING / "battleplan.png",
            "desktop": rl.stage_generated(work, "battleplan.desktop", rl.desktop_entry("AppRun")),
            "licence": rl.stage_generated(work, "LICENSE", rl.text_input(rl.ROOT / "LICENSE")),
            "notices": rl.stage_generated(work, "THIRD-PARTY-NOTICES.txt", rl.notices(rl.notice_sections(extra))),
        }
        entries = stage(work / "AppDir", manifest, inputs)
        problems = rl.approval_problems(manifest, entries)
        if problems:
            raise rl.PackError("the staged entries are not the approved ones:\n" + "\n".join(problems))
        filesystem = work / "battleplan.squashfs"
        squashfs(work / "AppDir", filesystem, manifest["squashfs"], epoch, args.mksquashfs)
        with open(image, "wb") as file:
            for part in (args.runtime, filesystem):
                with open(part, "rb") as source:
                    shutil.copyfileobj(source, file, rl.CHUNK)
        os.chmod(image, 0o755)
        squashed = {"offset": Path(args.runtime).stat().st_size, "size": filesystem.stat().st_size, "sha256": rl.sha256_file(filesystem)}
    inventory = image.with_name(image.name + ".inventory.json")
    rl.write_inventory(inventory, manifest["package"], args.version, entries, {
        "format": "appimage", "commit": commit, "source_date": epoch,
        "runtime": {key: manifest["runtime"][key] for key in ("name", "release", "size", "sha256")},
        "squashfs": squashed, "appimage": {"size": image.stat().st_size, "sha256": rl.sha256_file(image)},
    })
    problems = release_smoke_appimage.check(image, inventory, args.manifest)
    if problems:
        raise rl.PackError(f"{image.name} does not match its inventory:\n" + "\n".join(problems))
    return image, inventory


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--version", required=True)
    parser.add_argument("--app", required=True, type=Path, help="the release battleplan executable for x86_64-unknown-linux-gnu")
    parser.add_argument("--prebuilt-dir", required=True, type=Path, help="Windows binaries from this build for Proton")
    parser.add_argument("--dxc-archive", type=Path, help="the pinned Linux DXC release archive")
    parser.add_argument("--dxc-library", type=Path, help="libdxcompiler.so already extracted from that archive")
    parser.add_argument("--runtime", required=True, type=Path, help="a local copy of the pinned Type 2 runtime-x86_64")
    parser.add_argument("--mksquashfs", default="mksquashfs")
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--commit")
    parser.add_argument("--source-date", type=int)
    parser.add_argument("--manifest", type=Path, default=MANIFEST)
    args = parser.parse_args(argv)
    try:
        image, inventory = pack(args)
    except rl.PackError as error:
        print(f"release_pack_appimage: {error}", file=sys.stderr)
        return 1
    print(f"{image}\n{inventory}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
