"""Check a built BattlePlan Debian package against its inventory and the approved manifest.

usage: python tools/release_smoke_deb.py DEB [--inventory JSON] [--manifest JSON] [--dpkg] [--run] [--recording FILE]

Reads the package back without any Debian tool: its ar members, `control` and `md5sums`, and
every data entry's path, type, mode, size, SHA-256 or link target and owner, and names each
difference from the inventory its pack wrote (`<deb>.inventory.json`) and from the approved
entries of packaging/linux/deb/shipped.json. Exits 1 when anything differs.

--dpkg  also has dpkg-deb read the control fields and file list, and apt resolve the declared
        dependencies on this host without installing anything (`apt-get --simulate install`).
--run   extracts the package to a scratch folder, audits the dynamic dependencies of the
        packaged ELF files (`readelf -d`, `ldd`), has the desktop's own tools open a recording by
        the packaged entry and file type, and checks startup and recorder dispatch through the
        packaged symlinks. With --recording it reads the main branch's first hour.
"""
import argparse
import hashlib
import json
import os
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_linux as rl

MANIFEST = rl.PACKAGING / "deb" / "shipped.json"
MEMBERS = ["debian-binary", "control.tar.xz", "data.tar.xz"]
UNSHIPPED_LIBRARIES = ("libdxcompiler.so", "libdxil.so")


class Slice:
    """The `size` bytes of `file` from its current position, read as a stream."""

    def __init__(self, file, size):
        self.file, self.left = file, size

    def read(self, size=-1):
        size = self.left if size is None or size < 0 else min(size, self.left)
        data = self.file.read(size)
        self.left -= len(data)
        return data


def ar_members(file):
    if file.read(8) != b"!<arch>\n":
        raise rl.PackError("it is not an ar archive")
    while True:
        header = file.read(60)
        if not header:
            return
        if len(header) != 60 or header[58:60] != b"`\n":
            raise rl.PackError("an ar member header is damaged")
        name = header[:16].decode("ascii").rstrip().rstrip("/")
        owner = (header[28:34].decode().strip(), header[34:40].decode().strip())
        size = int(header[48:58].decode().strip())
        start = file.tell()
        yield name, owner, size
        file.seek(start + size + size % 2)


def tar_entries(stream, what):
    """Every member of a tar stream as (entries, directories, md5 of each file, problems)."""
    entries, directories, md5, problems = [], [], {}, []
    with tarfile.open(fileobj=stream, mode="r|*") as tar:
        for info in tar:
            path = info.name.removeprefix("./").rstrip("/") or "."
            mode = f"{info.mode & 0o7777:04o}"
            if (info.uid, info.gid) != (0, 0):
                problems.append(f"{what} {path} is owned by {info.uid}:{info.gid}, not root")
            if info.isdir():
                directories.append(path)
                if mode != "0755":
                    problems.append(f"{what} directory {path}/ has mode {mode}, not 0755")
            elif info.issym():
                entries.append(rl.Entry(path=path, type="symlink", mode=mode, target=info.linkname))
            elif info.isreg():
                sha, md = hashlib.sha256(), hashlib.md5()
                source = tar.extractfile(info)
                for chunk in iter(lambda: source.read(rl.CHUNK), b""):
                    sha.update(chunk)
                    md.update(chunk)
                entries.append(rl.Entry(path=path, type="file", mode=mode, size=info.size, sha256=sha.hexdigest()))
                md5[path] = md.hexdigest()
            else:
                problems.append(f"{what} {path} is neither a file, a symlink nor a directory")
    return entries, directories, md5, problems


def read_deb(path):
    """The package's ar member names, `debian-binary`, control files, data entries, data
    directories, the MD5 of each data file, and the problems found while reading it."""
    names, problems, control, read = [], [], {}, None
    with open(path, "rb") as file:
        for name, owner, size in ar_members(file):
            names.append(name)
            if owner != ("0", "0"):
                problems.append(f"ar member {name} is owned by {':'.join(owner)}, not root")
            if name == "debian-binary":
                control["debian-binary"] = file.read(size)
            elif name.startswith("control.tar"):
                files, folders, _, found = tar_entries(Slice(file, size), "control")
                problems += found
                problems += [f"control has directory {folder}/" for folder in folders if folder != "."]
                control["files"] = files
            elif name.startswith("data.tar"):
                read = tar_entries(Slice(file, size), "data")
    if read is None:
        raise rl.PackError("it has no data archive")
    entries, directories, md5, found = read
    return names, control, entries, directories, md5, problems + found


def control_bytes(path, name):
    with open(path, "rb") as file:
        for member, _, size in ar_members(file):
            if member.startswith("control.tar"):
                with tarfile.open(fileobj=Slice(file, size), mode="r|*") as tar:
                    for info in tar:
                        if info.name.removeprefix("./") == name:
                            return tar.extractfile(info).read()
    return None


def fields(text):
    parsed = {}
    for line in text.splitlines():
        if line and not line[0].isspace() and ":" in line:
            key, value = line.split(":", 1)
            parsed[key] = value.strip()
    return parsed


def check(deb, inventory=None, manifest=MANIFEST):
    """Every way the package at `deb` differs from its inventory and the approved manifest."""
    deb = Path(deb)
    inventory = Path(inventory) if inventory else deb.with_name(deb.name + ".inventory.json")
    document, expected = rl.read_inventory(inventory)
    approved = rl.load_manifest(manifest)
    try:
        names, control, entries, directories, md5, problems = read_deb(deb)
    except (rl.PackError, tarfile.TarError, ValueError, EOFError) as error:
        return [f"{deb.name} could not be read: {error}"]
    if names != MEMBERS:
        problems.append(f"{deb.name} has members {names}, not {MEMBERS}")
    if control.get("debian-binary") != b"2.0\n":
        problems.append(f"{deb.name} debian-binary is {control.get('debian-binary')!r}, not '2.0'")
    control_names = sorted(entry.path for entry in control.get("files", []))
    if control_names != sorted(approved["control"]):
        problems.append(f"{deb.name} control holds {control_names}, not {sorted(approved['control'])}")
    text = (control_bytes(deb, "control") or b"").decode("utf-8", "replace")
    if text != document.get("control"):
        problems.append(f"{deb.name} control is not the one its inventory recorded")
    want = {"Package": document["package"], "Version": document.get("debian_version"), "Architecture": approved["architecture"]}
    have = fields(text)
    problems += [f"{deb.name} control {key} is {have.get(key)!r}, not {value!r}" for key, value in want.items() if have.get(key) != value]
    sums = (control_bytes(deb, "md5sums") or b"").decode("utf-8", "replace")
    listed = {line[34:]: line[:32] for line in sums.splitlines() if len(line) > 34}
    if listed != md5:
        problems.append(f"{deb.name} md5sums lists {sorted(listed)} with digests that are not those of its files {sorted(md5)}")
    problems += rl.match_problems(expected, entries, deb.name)
    problems += rl.approval_problems(approved, entries)
    problems += rl.directories_problems(directories, entries, deb.name)
    recorded = document.get("deb", {})
    if recorded.get("sha256") not in (None, rl.sha256_file(deb)):
        problems.append(f"{deb.name} is not the file its inventory recorded (SHA-256 {recorded['sha256']})")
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


def dpkg_problems(deb, inventory):
    """dpkg-deb's own reading of the package and apt's resolution of its dependencies."""
    document, expected = rl.read_inventory(inventory)
    problems = []
    info = run_tool(["dpkg-deb", "--field", str(deb), "Package", "Version", "Architecture"], problems, "dpkg-deb --field")
    if info is not None:
        have = fields(info)
        if (have.get("Package"), have.get("Version")) != (document["package"], document["debian_version"]):
            problems.append(f"dpkg-deb reads {have}, not {document['package']} {document['debian_version']}")
    listing = run_tool(["dpkg-deb", "--contents", str(deb)], problems, "dpkg-deb --contents")
    if listing is not None:
        listed = {line.split(None, 5)[5].split(" -> ")[0].removeprefix("./").rstrip("/") for line in listing.splitlines() if line.strip()}
        files = {entry.path for entry in expected}
        missing = sorted(files - listed)
        if missing:
            problems.append(f"dpkg-deb does not list {missing}")
    simulated = run_tool(["apt-get", "--simulate", "install", str(Path(deb).resolve())], problems, "apt-get --simulate install")
    if simulated is not None:
        print("apt would install:\n" + "\n".join(line for line in simulated.splitlines() if line.startswith("Inst ")))
    return problems


def run_problems(deb, recording=None):
    """Extracts the package, audits its ELF dependencies and runs the packaged command."""
    problems = []
    with tempfile.TemporaryDirectory(prefix="battleplan-deb-") as folder:
        if run_tool(["dpkg-deb", "-x", str(deb), folder], problems, "dpkg-deb -x") is None:
            return problems
        root = Path(folder)
        for elf in rl.PACKAGED_ELFS:
            dynamic = run_tool(["readelf", "-d", str(root / elf)], problems, f"readelf {elf}") or ""
            needed = [line.split("[", 1)[1].split("]", 1)[0] for line in dynamic.splitlines() if "(NEEDED)" in line]
            print(f"{elf} needs: {', '.join(needed)}")
            problems += [f"{elf} needs {name}, which the package does not ship" for name in needed if name.startswith(UNSHIPPED_LIBRARIES)]
            resolved = run_tool(["ldd", str(root / elf)], problems, f"ldd {elf}") or ""
            problems += [f"{elf}: {line.strip()}" for line in resolved.splitlines() if "not found" in line]
        try:
            ran = subprocess.run([str(root / "usr/bin/battleplan"), "--help"], capture_output=True, text=True, timeout=60)
        except (OSError, subprocess.TimeoutExpired) as error:
            problems.append(f"usr/bin/battleplan --help could not run: {error}")
        else:
            if "battleplan [" not in ran.stdout + ran.stderr:
                problems.append(f"usr/bin/battleplan --help printed no usage (exit {ran.returncode}): {(ran.stderr or ran.stdout).strip()[:400]}")
        with tempfile.TemporaryDirectory(prefix="battleplan-desktop-") as scratch:
            problems += rl.desktop_problems(root / "usr" / "share", Path(scratch))
        problems += rl.recorder_problems(root / "usr/bin/battleplan-cli", root, os.environ, recording)
    return problems


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("deb", type=Path)
    parser.add_argument("--inventory", type=Path)
    parser.add_argument("--manifest", type=Path, default=MANIFEST)
    parser.add_argument("--dpkg", action="store_true")
    parser.add_argument("--run", action="store_true")
    parser.add_argument("--recording", type=Path, help="optional .battleplan recording to read with the packaged CLI")
    args = parser.parse_args(argv)
    inventory = args.inventory or args.deb.with_name(args.deb.name + ".inventory.json")
    problems = check(args.deb, inventory, args.manifest)
    if args.dpkg:
        problems += dpkg_problems(args.deb, inventory)
    if args.run:
        problems += run_problems(args.deb, args.recording)
    for problem in problems:
        print(f"release_smoke_deb: {problem}", file=sys.stderr)
    if not problems:
        print(f"{args.deb.name}: {len(rl.read_inventory(inventory)[1])} entries match their inventory and the approved manifest")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
