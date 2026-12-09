"""Check a built BattlePlan AppImage against its inventory and the approved manifest.

usage: python tools/release_smoke_appimage.py IMAGE [--inventory JSON] [--manifest JSON] [--unsquashfs PATH] [--run] [--recording FILE]

Splits the image into its runtime and its SquashFS, checks the runtime is the pinned Type 2
runtime byte for byte, then extracts the SquashFS with `unsquashfs` (hidden files and symlinks
included) and names each difference in path, type, mode, size, SHA-256, link target or owner
from the inventory its pack wrote (`<image>.inventory.json`) and from the approved entries of
packaging/linux/appimage/shipped.json. Exits 1 when anything differs. Runs on Linux.

--run         also audits dynamic dependencies of the runtime, executable and DXC, starts the
              image through FUSE and again with APPIMAGE_EXTRACT_AND_RUN=1 (usage, data CLI,
              and when --recording is given, recording open, data reads and frame
              render), and verifies zero desktop or MIME registrations are created.
"""
import argparse
import hashlib
import json
import os
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_linux as rl

MANIFEST = rl.PACKAGING / "appimage" / "shipped.json"
SQUASHFS_MAGIC = b"hsqs"
UNSHIPPED_LIBRARIES = ("libdxil.so",)
DESKTOP_DIRS = ("applications", "mime", "icons")
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
MOUNT_GRACE_SECONDS = 10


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
                entries.append(rl.Entry(path=key, type="file", mode=mode, size=info.size if hasattr(info, "size") else info.st_size, sha256=rl.sha256_file(path)))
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


def dynamic_needed(readelf_output):
    """Shared libraries listed as `(NEEDED)` in `readelf -d` output."""
    return [line.split("[", 1)[1].split("]", 1)[0] for line in readelf_output.splitlines() if "(NEEDED)" in line and "[" in line and "]" in line]


def runtime_needed_problems(readelf_output, what="AppImage runtime"):
    """The pinned Type 2 runtime is statically linked; any NEEDED library is unexpected."""
    needed = dynamic_needed(readelf_output)
    return [f"{what} dynamically needs {', '.join(needed)}, expected a static Type 2 runtime"] if needed else []


def desktop_registration_problems(home, xdg_data):
    """Running an AppImage must not create desktop, MIME or icon entries in user directories."""
    problems = []
    roots = [Path(home) / ".local" / "share", Path(xdg_data)]
    seen = set()
    for base in roots:
        resolved = base.resolve()
        if resolved in seen:
            continue
        seen.add(resolved)
        for sub in DESKTOP_DIRS:
            folder = resolved / sub
            if folder.exists():
                found = sorted(path.relative_to(resolved).as_posix() for path in folder.rglob("*") if path.is_file() or path.is_symlink())
                if found:
                    problems.append(f"running the AppImage created desktop entries in {resolved}: {', '.join(found)}")
    return problems


def run_tool(command, problems, what):
    try:
        found = subprocess.run(command, capture_output=True, text=True)
    except OSError as error:
        problems.append(f"{what}: {command[0]} could not start: {error}")
        return None
    if found.returncode != 0:
        problems.append(f"{what}: {' '.join(map(str, command))} exited {found.returncode}: {found.stderr.strip() or found.stdout.strip()}")
        return None
    return found.stdout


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


def split_image(image, offset, folder):
    runtime_path = Path(folder) / "runtime"
    filesystem_path = Path(folder) / "battleplan.squashfs"
    with open(image, "rb") as file:
        runtime = file.read(offset)
        magic = file.read(4)
        runtime_path.write_bytes(runtime)
        with open(filesystem_path, "wb") as out:
            out.write(magic)
            for chunk in iter(lambda: file.read(rl.CHUNK), b""):
                out.write(chunk)
    return runtime, magic, runtime_path, filesystem_path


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
    with tempfile.TemporaryDirectory(prefix="battleplan-appimage-") as folder:
        runtime, magic, _, filesystem = split_image(image, offset, folder)
        if hashlib.sha256(runtime).hexdigest() != pin.get("sha256") or len(runtime) != offset:
            problems.append(f"{image.name} does not start with the pinned runtime {pin['name']} {pin.get('release')} ({pin.get('sha256')})")
        if len(runtime) < 20 or runtime[:4] != b"\x7fELF" or runtime[4] != 2 or runtime[5] != 1 or int.from_bytes(runtime[18:20], "little") != 0x3E:
            problems.append(f"{image.name} runtime is not a 64-bit little-endian x86-64 ELF")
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
        notices_file = root / "usr" / "share" / "doc" / "battleplan" / "THIRD-PARTY-NOTICES.txt"
        if pin.get("notices") and notices_file.is_file():
            notices_text = notices_file.read_text(encoding="utf-8", errors="replace")
            if pin["name"] not in notices_text:
                problems.append(f"{image.name} THIRD-PARTY-NOTICES.txt does not include {pin['name']}")
        entries, directories = tree_entries(root)
    problems += [f"{image.name} {entry.path} is neither a file, a symlink nor a directory" for entry in entries if entry.type == "other"]
    problems += rl.match_problems(expected, entries, image.name)
    problems += rl.approval_problems(approved, entries)
    problems += rl.directories_problems(directories, entries, image.name)
    return problems


def audit_dependencies(image, manifest=MANIFEST, unsquashfs="unsquashfs"):
    """Audits the dynamic dependencies of the outer runtime, executable and DXC."""
    approved = rl.load_manifest(manifest)
    offset = approved["runtime"].get("size") or 0
    problems = []
    with tempfile.TemporaryDirectory(prefix="battleplan-appimage-audit-") as folder:
        _, magic, runtime_path, filesystem = split_image(image, offset, folder)
        runtime_dyn = run_tool(["readelf", "-d", str(runtime_path)], problems, "readelf runtime")
        if runtime_dyn is not None:
            problems += runtime_needed_problems(runtime_dyn, "AppImage runtime")
        if magic != SQUASHFS_MAGIC:
            return problems
        root = Path(folder) / "AppDir"
        if unsquash([unsquashfs, "-no-xattrs", "-d", str(root), str(filesystem)], problems) is None:
            return problems
        for elf in ("usr/lib/battleplan/battleplan", "usr/lib/battleplan/libdxcompiler.so"):
            dynamic = run_tool(["readelf", "-d", str(root / elf)], problems, f"readelf {elf}") or ""
            needed = dynamic_needed(dynamic)
            print(f"{elf} needs: {', '.join(needed)}")
            problems += [f"{elf} needs {name}, which the AppImage does not ship" for name in needed if name.startswith(UNSHIPPED_LIBRARIES)]
            resolved = run_tool(["ldd", str(root / elf)], problems, f"ldd {elf}") or ""
            problems += [f"{elf}: {line.strip()}" for line in resolved.splitlines() if "not found" in line]
    return problems


def mount_holders(mount):
    """Each running process the AppImage runtime started under `mount`, named by pid and command,
    found by the APPDIR the runtime gives the program and every child it starts."""
    wanted = f"APPDIR={mount}".encode()
    holders = []
    for proc in Path("/proc").glob("[0-9]*"):
        try:
            if wanted not in (proc / "environ").read_bytes().split(b"\0"):
                continue
            command = (proc / "cmdline").read_bytes().replace(b"\0", b" ").decode(errors="replace").strip()
        except OSError:
            continue
        holders.append(f"{proc.name} ({command})")
    return holders


def leftover_mounts(tmp, label, grace=MOUNT_GRACE_SECONDS):
    """Names and lazily unmounts each FUSE mount still in the image's temporary folder `grace`
    seconds after its program exited, with the processes keeping it, so the scratch folder can be
    removed and the run says which mode left one behind. The runtime unmounts only after the
    program it started has exited, so a mount is always still there for a moment."""
    deadline = time.monotonic() + grace
    while (mounts := sorted(tmp.glob(".mount_*"))) and time.monotonic() < deadline:
        time.sleep(0.05)
    problems = []
    for mount in mounts:
        holders = mount_holders(mount)
        kept = f", kept by {'; '.join(holders)}" if holders else ", with no process of its own left running"
        problems.append(f"{label}: the image left its FUSE mount {mount.name} behind {grace} s after its program exited{kept}")
        for tool in ("fusermount3", "fusermount"):
            try:
                if subprocess.run([tool, "-uz", str(mount)], capture_output=True).returncode == 0:
                    break
            except OSError:
                continue
    return problems


def run_mode(image, label, extra, recording=None):
    """Runs the AppImage in one launch mode (FUSE or extract-and-run) inside isolated directories."""
    problems = []
    with tempfile.TemporaryDirectory(prefix=f"battleplan-appimage-{label}-") as scratch:
        tmp = Path(scratch) / "tmp"
        try:
            problems += run_in(image, label, extra, Path(scratch), recording)
        finally:
            problems += leftover_mounts(tmp, label)
    return problems


def run_in(image, label, extra, scratch, recording):
    problems = []
    resolved_image = str(Path(image).resolve())
    home = scratch / "home"
    xdg_data = scratch / "xdg-data"
    xdg_config = scratch / "xdg-config"
    xdg_cache = scratch / "xdg-cache"
    tmp = scratch / "tmp"
    for folder in (home, xdg_data, xdg_config, xdg_cache, tmp):
        folder.mkdir(parents=True)
    environment = {
        **os.environ,
        **extra,
        "HOME": str(home),
        "XDG_DATA_HOME": str(xdg_data),
        "XDG_CONFIG_HOME": str(xdg_config),
        "XDG_CACHE_HOME": str(xdg_cache),
        "TMPDIR": str(tmp),
    }

    def invoke(args, timeout=120):
        started = time.monotonic()
        try:
            done = subprocess.run([resolved_image, *args], capture_output=True, text=True, timeout=timeout, env=environment)
        except subprocess.TimeoutExpired:
            print(f"{label}: {' '.join(args[:3])} timed out after {timeout} s", flush=True)
            raise
        print(f"{label}: {' '.join(args[:3])} exited {done.returncode} in {time.monotonic() - started:.1f} s", flush=True)
        return done

    try:
        ran = invoke(["--help"])
    except (OSError, subprocess.TimeoutExpired) as error:
        return [f"{label}: the image could not run: {error}"]
    if "battleplan [" not in ran.stdout + ran.stderr:
        problems.append(f"{label}: --help printed no usage (exit {ran.returncode}): {(ran.stderr or ran.stdout).strip()[:400]}")

    try:
        datasets = invoke(["data", "datasets", "--json"])
    except (OSError, subprocess.TimeoutExpired) as error:
        problems.append(f"{label}: data datasets failed to run: {error}")
    else:
        if datasets.returncode != 0:
            problems.append(f"{label}: data datasets --json exited {datasets.returncode}: {datasets.stderr.strip()[:400]}")
        else:
            try:
                parsed = json.loads(datasets.stdout)
            except json.JSONDecodeError as error:
                problems.append(f"{label}: data datasets --json emitted invalid JSON: {error}")
            else:
                if not parsed:
                    problems.append(f"{label}: data datasets --json returned empty data")

    if recording is not None:
        rec_path = str(Path(recording).resolve())
        try:
            read_out = invoke(["data", "read", rec_path, "world.factories", "--hour", "0", "--format", "json"], timeout=180)
        except (OSError, subprocess.TimeoutExpired) as error:
            problems.append(f"{label}: data read failed: {error}")
        else:
            if read_out.returncode != 0:
                problems.append(f"{label}: data read exited {read_out.returncode}: {read_out.stderr.strip()[:400]}")
            else:
                try:
                    json.loads(read_out.stdout)
                except json.JSONDecodeError as error:
                    problems.append(f"{label}: data read emitted invalid JSON: {error}")

        headless_data = scratch / "headless-data"
        headless_data.mkdir()
        script = scratch / "smoke.json"
        snapshot = headless_data / "snapshot.json"
        shot = headless_data / "shot.png"
        script.write_text(json.dumps([
            "settle",
            {"frames": {"count": 1, "dt": 1.0 / 60.0}},
            {"app": {"Go": "Analytics"}},
            {"frames": {"count": 1, "dt": 1.0 / 60.0}},
            "settle",
            {"frames": {"count": 1, "dt": 1.0 / 60.0}},
            "settle",
            {"frames": {"count": 1, "dt": 1.0 / 60.0}},
        ]), encoding="utf-8")
        try:
            headless = invoke([
                "--headless",
                "--data", str(headless_data),
                "--recording", rec_path,
                "--script", str(script),
                "--snapshot", str(snapshot),
                "--shot", str(shot),
            ], timeout=240)
        except (OSError, subprocess.TimeoutExpired) as error:
            problems.append(f"{label}: --headless failed: {error}")
        else:
            if headless.returncode != 0:
                problems.append(f"{label}: --headless exited {headless.returncode}: {headless.stderr.strip()[:400]}")
            else:
                if not snapshot.is_file():
                    problems.append(f"{label}: --headless wrote no snapshot")
                else:
                    try:
                        snap = json.loads(snapshot.read_text(encoding="utf-8"))
                    except json.JSONDecodeError as error:
                        problems.append(f"{label}: --headless snapshot is invalid JSON: {error}")
                    else:
                        if not snap.get("app"):
                            problems.append(f"{label}: --headless snapshot has no app state")
                if not shot.is_file() or not shot.read_bytes().startswith(PNG_MAGIC):
                    problems.append(f"{label}: --headless wrote no valid PNG shot")

    problems += [f"{label}: {problem}" for problem in desktop_registration_problems(home, xdg_data)]
    return problems


def run_problems(image, recording=None, manifest=MANIFEST, unsquashfs="unsquashfs"):
    """Audits dependencies and starts the image through FUSE and extract-and-run."""
    problems = audit_dependencies(image, manifest=manifest, unsquashfs=unsquashfs)
    for label, extra in (("FUSE", {}), ("extract-and-run", {"APPIMAGE_EXTRACT_AND_RUN": "1"})):
        problems += run_mode(image, label, extra, recording=recording)
    return problems


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("image", type=Path)
    parser.add_argument("--inventory", type=Path)
    parser.add_argument("--manifest", type=Path, default=MANIFEST)
    parser.add_argument("--unsquashfs", default="unsquashfs")
    parser.add_argument("--run", action="store_true")
    parser.add_argument("--recording", type=Path, help="optional synthetic .battleplan recording to exercise CLI, worker and headless open")
    args = parser.parse_args(argv)
    inventory = args.inventory or args.image.with_name(args.image.name + ".inventory.json")
    problems = check(args.image, inventory, args.manifest, args.unsquashfs)
    if args.run:
        problems += run_problems(args.image, recording=args.recording, manifest=args.manifest, unsquashfs=args.unsquashfs)
    for problem in problems:
        print(f"release_smoke_appimage: {problem}", file=sys.stderr)
    if not problems:
        print(f"{args.image.name}: {len(rl.read_inventory(inventory)[1])} entries match their inventory and the approved manifest")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
