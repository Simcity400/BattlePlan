"""Lays the source of the C libraries that libs/*.toml pins into the workspace (Python 3.11+).

    [WGPU=bgpu] python tools/blood.py libs [--from DIR ...] [--offline]
    python tools/blood/libs.py --linux-runtime [--from DIR ...]    reference libraries for a packaging job without the compiler

Each archive is taken from a DIR or Cargo's own download folder when it lies there, and else from its address, once for all
worktrees: it is kept in the repository's Git folder under its hash. What does not have the pinned SHA-256 is refused. A
kit can supply native builds tied to their manifests and patches. Otherwise a library with a [cargo] table is built here
(cargo_lib.py), and one with a [build] table on that system alone by its
`script` in libs, called with the folder of its source and an empty one, where it leaves what it `makes`. Both are built
once for all worktrees. One that is already there is left alone. With WGPU=bgpu our own graphics library (bgpu.py) lies in the
place of wgpu-native, beside its headers and what programs are linked with, which hold for both.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import io
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import urllib.parse
import urllib.request
import zipfile

import cargo_lib
from check_support import git_common_dir, workspace

ROOT = Path(__file__).resolve().parents[2]
TREE = workspace(ROOT)
MARK = ".pinned"


class Refused(Exception):
    pass


def cargo_downloads():
    home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    return sorted((home / "registry" / "cache").glob("*"))


def shared():
    return git_common_dir(ROOT) / "blood"


def archive(pin, folders, offline=False):
    name = urllib.parse.unquote(PurePosixPath(urllib.parse.urlparse(pin["address"]).path).name)
    kept = shared() / "archives" / pin["sha256"]
    candidates = [folder / key for folder in folders for key in (name, pin["sha256"])]
    found = next((path for path in [*candidates, kept] if path.is_file()), None)
    if found:
        data = found.read_bytes()
    elif offline:
        raise Refused(f"offline: missing {name} ({pin['sha256']})")
    else:
        print(f"fetching {name}", flush=True)
        with urllib.request.urlopen(pin["address"], timeout=60) as answer:
            data = answer.read()
    if (held := hashlib.sha256(data).hexdigest()) != pin["sha256"]:
        if found == kept:
            kept.unlink()
        raise Refused(f"{found or pin['address']} has the SHA-256 {held}, not the pinned {pin['sha256']}")
    if not found:
        kept.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=kept.parent, delete=False) as part:
            part.write(data)
        os.replace(part.name, kept)
    return data


def fetch_missing(manifests, folders):
    """Overlap independent downloads on a cold checkout. Installation still runs in linker dependency order."""
    with ThreadPoolExecutor() as pool:
        waiting = []
        for manifest in manifests:
            pin = tomllib.loads(manifest.read_text(encoding="utf-8"))
            if "build" in pin or "cargo" in pin or (TREE / pin["into"] / MARK).exists():
                continue
            if not (shared() / "archives" / pin["sha256"]).exists():
                waiting.append(pool.submit(archive, pin, folders))
        for one in waiting:
            one.result()


def recipe(manifest, pin):
    """Change the native library when its pinned source, patches, build script or headers change."""
    if "cargo" in pin:
        inputs = cargo_lib.patches(manifest, pin)
    else:
        build = pin["build"]
        inputs = [manifest.parent / name for name in (build["script"], *build.get("reads", ()))]
    return hashlib.sha256(b"\0".join(cargo_lib.lines(path) for path in [manifest, *inputs])).hexdigest()


def built(manifest, pin, folders, offline):
    """The folder with what the script of a library makes out of its source, made first if this repository has none."""
    build = pin["build"]
    mark = recipe(manifest, pin)
    folder = shared() / "libs" / f"{manifest.stem}-{mark[:16]}"
    if not folder.is_dir():
        folder.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=folder.parent, prefix="new-", ignore_cleanup_errors=True) as staged:
            source, out, new = (Path(staged) / name for name in ("source", "out", "library"))
            lay(archive(pin, folders, offline), {build["source"]: "."}, source)
            out.mkdir()
            new.mkdir()
            subprocess.run([shutil.which("bash") or "bash", str(manifest.with_name(build["script"])), str(source), str(out)], check=True)
            for name in build["makes"]:
                shutil.copy(out / name, new / name)
            if not folder.is_dir():
                new.rename(folder)
    return folder, mark


def files_of(data):
    """The name of each file of a zip or tar archive and a call that reads it."""
    if data[:4] == b"PK\3\4":
        with zipfile.ZipFile(io.BytesIO(data)) as files:
            yield from ((member.filename, lambda: files.read(member)) for member in files.infolist() if not member.is_dir())
    else:
        with tarfile.open(fileobj=io.BytesIO(data)) as files:
            yield from ((member.name, lambda: files.extractfile(member).read()) for member in files if member.isfile())


def lay(data, take, folder):
    """Writes the wanted files of an archive, and nothing else of it, below `folder`."""
    if data.startswith(b"!<arch>\n"):
        if os.name == "nt":
            payload = subprocess.check_output(["tar", "-xOf", "-", "data.tar.zst"], input=data)
            for name, place in take.items():
                if ".." in Path(place).parts or Path(place).is_absolute():
                    raise Refused(f"{place} would be written outside its folder")
                target = folder / place
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(subprocess.check_output(["tar", "-xOf", "-", name], input=payload))
            return
        data = subprocess.check_output(["dpkg-deb", "--fsys-tarfile", "-"], input=data)
    wanted = {PurePosixPath(source): PurePosixPath(place) for source, place in take.items()}
    met = set()
    for name, read in files_of(data):
        path = PurePosixPath(name)
        source = next((held for held in wanted if path == held or held in path.parents), None)
        if source is None:
            continue
        target = folder / wanted[source] / path.relative_to(source)
        if ".." in target.parts:
            raise Refused(f"{name} would be written outside its folder")
        met.add(source)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(read())
    if missing := set(wanted) - met:
        raise Refused(f"the archive does not hold {', '.join(map(str, sorted(missing)))}")


def contents(folder):
    """Cover the installed files as well as the manifest, including whole directories of headers."""
    digest = hashlib.sha256()
    for file in sorted(folder.rglob("*")):
        if file.name != MARK and file.is_file():
            digest.update(file.relative_to(folder).as_posix().encode() + b"\0")
            with file.open("rb") as data:
                digest.update(hashlib.file_digest(data, "sha256").digest())
    return digest.hexdigest()


def install(manifest, folders, offline=False, kit=None):
    text = manifest.read_bytes()
    pin = tomllib.loads(text.decode())
    folder, mark = TREE / pin["into"], hashlib.sha256(text).hexdigest()
    if "build" in pin and pin["build"]["system"] != sys.platform:
        return f"is for {pin['build']['system']}"
    held = None
    if kit and manifest.stem in kit[0].get("native", {}):
        host, root = kit
        if recipe(manifest, pin) != host["native"][manifest.stem]:
            raise Refused(f"{manifest} or a build input changed: supply a new {host['archive']}")
        held, mark = root / "native" / manifest.stem, host["toolchain"]
    elif "cargo" in pin:
        if offline:
            raise Refused(f"offline: the kit needs to include {manifest.stem}")
        return cargo_lib.install(manifest, pin, folder, MARK)
    elif "build" in pin:
        held, mark = built(manifest, pin, folders, offline)
    if (folder / MARK).is_file() and (folder / MARK).read_text() == f"{mark} {contents(folder)}":
        return "is there"
    folder.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder.parent, prefix=".new-") as staged:
        new = Path(staged) / "library"
        if held:
            shutil.copytree(held, new)
            if "cargo" in pin:
                cargo_lib._check_glibc(new, pin)
        else:
            lay(archive(pin, folders, offline), pin.get("sysroot") or pin["take"], new)
        if manifest.stem == "glibc":
            (new / "libc.so").write_bytes(b"GROUP ( libc.so.6 libc_nonshared.a AS_NEEDED ( ld-linux-x86-64.so.2 ) )\n")
        (new / MARK).write_text(f"{mark} {contents(new)}")
        old = Path(staged) / "previous"
        if folder.exists():
            folder.rename(old)
        try:
            new.rename(folder)
        except OSError:
            if old.exists() and not folder.exists():
                old.rename(folder)
            raise
    return f"laid into {pin['into']}"


def in_its_place(manifest, kit=None):
    """Lays our own graphics library where wgpu-native lies."""
    import bgpu
    import glibc

    pin = tomllib.loads(manifest.read_text(encoding="utf-8"))
    made, folder, name = bgpu.built(), TREE / pin["into"], bgpu.SYSTEMS[bgpu.HERE][0]
    both = f"{cargo_lib.mark(manifest, pin)} {made.name}"
    if (folder / MARK).is_file() and (folder / MARK).read_text() == both:
        if glibc.check_file(folder / name, require_elf=bgpu.HERE == "linux"):
            raise Refused(f"{folder / name} asks for a newer glibc or runtime than supported")
        return "is there"
    install(manifest, [], kit=kit)
    (folder / MARK).unlink()
    shutil.copy2(made / name, folder / name)
    (folder / MARK).write_text(both)
    return f"{made.name} laid into {pin['into']} in the place of wgpu-native"


def stand_in():
    """The graphics library for Linux when this is Windows: every function ends the program. Tests that draw nothing link with
    it on Boat; it never leaves this computer in a program of ours."""
    out = TREE / "pkg" / "wgpu" / "lib" / "libwgpu_native.a"
    calls = "".join(path.read_text(encoding="utf-8") for path in sorted((TREE / "pkg" / "wgpu").glob("*.blood")))
    names = sorted(set(re.findall(r'"(wgpu[A-Z]\w+)"', calls)))
    text = "".join(f"void {name}(void) {{ __builtin_trap(); }}\n" for name in names)
    mark = out.with_suffix(".names")
    if out.is_file() and mark.is_file() and mark.read_text() == text:
        return "is there"
    llvm = Path(os.environ.get("ProgramFiles", "")) / "LLVM" / "bin"
    with tempfile.TemporaryDirectory() as held:
        source, made = Path(held, "stand_in.c"), Path(held, "stand_in.o")
        source.write_text(text)
        subprocess.run([shutil.which("clang") or str(llvm / "clang.exe"), "--target=x86_64-unknown-linux-gnu", "-fPIC", "-c", str(source), "-o", str(made)], check=True)
        out.unlink(missing_ok=True)
        subprocess.run([shutil.which("llvm-ar") or str(llvm / "llvm-ar.exe"), "rcs", str(out), str(made)], check=True)
    mark.write_text(text)
    return f"{len(names)} functions that end the program"


def main():
    parser = argparse.ArgumentParser(prog="python tools/blood/libs.py")
    parser.add_argument("--offline", action="store_true", help="use local archives only")
    parser.add_argument("--from", dest="folders", type=Path, action="append", default=[], help="a folder that may hold the archives")
    parser.add_argument("--linux-runtime", action="store_true", help="install only the reference libraries for the ELF check")
    args = parser.parse_args()
    folders = args.folders if args.offline else [*args.folders, *cargo_downloads()]
    ours = os.environ.get("WGPU") or "wgpu-native"
    try:
        if ours not in ("wgpu-native", "bgpu"):
            raise Refused(f"WGPU is bgpu, or nothing for wgpu-native, and not {ours}")
        kit = None
        if not args.linux_runtime and (TREE / "toolchain/pin.toml").is_file():
            import blood
            if sys.platform in tomllib.loads((TREE / "toolchain/pin.toml").read_text(encoding="utf-8")):
                kit = blood.pinned()
        manifests = sorted((TREE / "libs").glob("*.toml"))
        if args.linux_runtime:
            manifests = [m for m in manifests if "sysroot" in tomllib.loads(m.read_text(encoding="utf-8"))]
        if not args.offline:
            fetch_missing(manifests, folders)
        for manifest in manifests:
            if (manifest.stem, ours) == ("wgpu-native", "bgpu"):
                result = in_its_place(manifest, kit)
            else:
                result = install(manifest, folders, args.offline, kit)
            print(f"{manifest.stem}: {result}", flush=True)
        if kit and kit[0].get("native"):
            import ci
            folder = TREE / "build" / "shader-compiler"
            folder.mkdir(parents=True, exist_ok=True)
            log = folder / "setup.log"
            log.write_bytes(b"")
            if ci.stage_shader_compiler(folder, log, folders=args.folders, offline=args.offline):
                raise Refused(log.read_text(encoding="utf-8").strip())
            print(f"DXC: {folder}")
        elif os.name == "nt" and not args.linux_runtime:
            print(f"wgpu-native for Linux: {stand_in()}")
    except (Refused, RuntimeError, subprocess.CalledProcessError, OSError, tarfile.TarError, zipfile.BadZipFile, KeyError) as refusal:
        print(f"libs.py: {refusal}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
