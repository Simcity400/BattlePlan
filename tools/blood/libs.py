"""Lays the source of the C libraries that blood/libs/*.toml pins into blood/ (Python 3.11+).

    [WGPU=bgpu] python tools/blood.py libs [--from DIR ...]

Each archive is taken from a DIR or Cargo's own download folder when it lies there, and else from its address. What does
not have the pinned SHA-256 is refused. A library with a [cargo] table is built here instead (cargo_lib.py). One that is
already there is left alone. With WGPU=bgpu our own graphics library (bgpu.py) lies in the place of wgpu-native, beside its
headers and what programs are linked with, which hold for both.
"""
import argparse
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

TREE = Path(__file__).resolve().parents[2] / "blood"
MARK = ".pinned"


class Refused(Exception):
    pass


def cargo_downloads():
    home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    return sorted((home / "registry" / "cache").glob("*"))


def archive(pin, folders):
    name = urllib.parse.unquote(PurePosixPath(urllib.parse.urlparse(pin["address"]).path).name)
    found = next((folder / name for folder in folders if (folder / name).is_file()), None)
    if found:
        data = found.read_bytes()
    else:
        with urllib.request.urlopen(pin["address"], timeout=60) as answer:
            data = answer.read()
    if (held := hashlib.sha256(data).hexdigest()) != pin["sha256"]:
        raise Refused(f"{found or pin['address']} has the SHA-256 {held}, not the pinned {pin['sha256']}")
    return data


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


def install(manifest, folders):
    text = manifest.read_bytes()
    pin = tomllib.loads(text.decode())
    if "cargo" in pin:
        return cargo_lib.install(manifest, pin, TREE / pin["into"], MARK)
    folder, mark = TREE / pin["into"], hashlib.sha256(text).hexdigest()
    if (folder / MARK).is_file() and (folder / MARK).read_text() == mark:
        return "is there"
    data = archive(pin, folders)
    with tempfile.TemporaryDirectory(dir=folder.parent, prefix=".new-", ignore_cleanup_errors=True) as staged:
        new = Path(staged) / "library"
        lay(data, pin["take"], new)
        (new / MARK).write_text(mark)
        shutil.rmtree(folder, ignore_errors=True)
        new.rename(folder)
    return f"laid into blood/{pin['into']}"


def in_its_place(manifest):
    """Lays our own graphics library where wgpu-native lies."""
    import bgpu

    pin = tomllib.loads(manifest.read_text(encoding="utf-8"))
    made, folder, name = bgpu.built(), TREE / pin["into"], bgpu.SYSTEMS[bgpu.HERE][0]
    both = f"{cargo_lib.mark(manifest, pin)} {made.name}"
    if (folder / MARK).is_file() and (folder / MARK).read_text() == both:
        return "is there"
    install(manifest, [])
    # Whatever ends this in between, the next call begins again.
    (folder / MARK).unlink()
    shutil.copy2(made / name, folder / name)
    (folder / MARK).write_text(both)
    return f"{made.name} laid into blood/{pin['into']} in the place of wgpu-native"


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
    parser.add_argument("--from", dest="folders", type=Path, action="append", default=[], help="a folder that may hold the archives")
    folders = [*parser.parse_args().folders, *cargo_downloads()]
    ours = os.environ.get("WGPU") or "wgpu-native"
    try:
        if ours not in ("wgpu-native", "bgpu"):
            raise Refused(f"WGPU is bgpu, or nothing for wgpu-native, and not {ours}")
        for manifest in sorted((TREE / "libs").glob("*.toml")):
            print(f"{manifest.stem}: {in_its_place(manifest) if (manifest.stem, ours) == ('wgpu-native', 'bgpu') else install(manifest, folders)}")
        if os.name == "nt":
            print(f"wgpu-native for Linux: {stand_in()}")
    except (Refused, RuntimeError, subprocess.CalledProcessError, OSError, tarfile.TarError, zipfile.BadZipFile, KeyError) as refusal:
        print(f"libs.py: {refusal}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
