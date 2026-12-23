"""Lays the source of the C libraries that blood/libs/*.toml pins into blood/ (Python 3.11+).

    python tools/blood/libs.py [--from DIR ...]

Each archive is taken from a DIR or Cargo's own download folder when it lies there, and else from its address. What does
not have the pinned SHA-256 is refused. A library with a [cargo] table is built here instead (cargo_lib.py). One that is
already there is left alone.
"""
import argparse
import hashlib
import io
import os
from pathlib import Path, PurePosixPath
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


def main():
    parser = argparse.ArgumentParser(prog="python tools/blood/libs.py")
    parser.add_argument("--from", dest="folders", type=Path, action="append", default=[], help="a folder that may hold the archives")
    folders = [*parser.parse_args().folders, *cargo_downloads()]
    try:
        for manifest in sorted((TREE / "libs").glob("*.toml")):
            print(f"{manifest.stem}: {install(manifest, folders)}")
    except (Refused, RuntimeError, subprocess.CalledProcessError, OSError, tarfile.TarError, zipfile.BadZipFile, KeyError) as refusal:
        print(f"libs.py: {refusal}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
