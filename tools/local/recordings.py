"""Recordings copied into scratch once, each with its SHA-256 in `<scratch>/recordings/recordings.json`. A run links its
recording into a fresh profile and checks afterwards that the copy is unchanged (size and modification time against
the manifest; `dev.py recordings --verify` rehashes). The recordings folder must be a plain folder inside scratch, and
every file in it is named from a validated recording name, never from the manifest."""

import hashlib
import json
import os
import shutil
import time
import uuid
from pathlib import Path

import scratch as scratch_folder

FOLDER = "recordings"
MANIFEST = "recordings.json"
CHUNK = 8 * 2 ** 20
FORBIDDEN = set('<>:"/\\|?*')
RESERVED = {"con", "prn", "aux", "nul", *(f"com{n}" for n in range(1, 10)), *(f"lpt{n}" for n in range(1, 10))}


def folder(scratch):
    path = Path(scratch) / FOLDER
    if scratch_folder.is_link(path):
        raise ValueError(f"{path} is a link; the recordings folder must be a plain folder inside scratch")
    return scratch_folder.within(path, scratch)


def valid_name(name):
    """A recording name is one Windows file name component (the recorder's own names, spaces and dashes included)."""
    if (not name or len(name) > 120 or any(ch in FORBIDDEN or ord(ch) < 32 for ch in name) or name != name.strip(" .")
            or name.split(".")[0].lower() in RESERVED):
        raise ValueError(f"{name!r} is not a single plain file name")
    return name


def path_of(scratch, name):
    return folder(scratch) / f"{valid_name(name)}.battleplan"


def manifest(scratch):
    path = folder(scratch) / MANIFEST
    return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}


class ManifestLock:
    """Serialises read-merge-write of the manifest between agents importing at once."""

    def __init__(self, scratch, seconds=600):
        self.path, self.seconds = folder(scratch) / ".manifest.lock", seconds

    def __enter__(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        deadline = time.monotonic() + self.seconds
        while True:
            try:
                os.close(os.open(self.path, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
                return self
            except FileExistsError:
                if time.monotonic() >= deadline:
                    raise RuntimeError(f"another import has held {self.path} for {self.seconds} s")
                time.sleep(0.5)

    def __exit__(self, *_):
        self.path.unlink()


def publish(scratch, name, entry):
    """Adds one entry to the manifest; the caller holds ManifestLock across the file it names and this."""
    entries = manifest(scratch)
    entries[name] = entry
    staged = folder(scratch) / f".{MANIFEST}.{uuid.uuid4().hex}"
    staged.write_text(json.dumps(entries, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    os.replace(staged, folder(scratch) / MANIFEST)


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        while chunk := handle.read(CHUNK):
            digest.update(chunk)
    return digest.hexdigest()


def stamp(path):
    info = Path(path).stat()
    return {"bytes": info.st_size, "mtimeNs": info.st_mtime_ns}


def add(scratch, source, name=None, expect=None):
    """Copies `source` into scratch as `<name>.battleplan` and hashes the copy. A copy made from the same source file,
    unchanged since (size and modification time), is kept; anything else is copied again."""
    source = Path(source).resolve(strict=True)
    name = valid_name(name or source.stem)
    target = path_of(scratch, name)
    entry = manifest(scratch).get(name)
    if (entry and unchanged(scratch, name) and entry.get("source") == str(source)
            and entry.get("sourceStamp") == stamp(source) and (not expect or entry["sha256"] == expect)):
        return entry
    target.parent.mkdir(parents=True, exist_ok=True)
    partial = target.parent / f".{name}.{uuid.uuid4().hex}.partial"
    try:
        shutil.copyfile(source, partial)
        digest = sha256(partial)
        if expect and digest != expect:
            raise ValueError(f"{source} has SHA-256 {digest}, not the expected {expect}")
        with ManifestLock(scratch):
            os.replace(partial, target)
            entry = {"name": name, "file": target.name, "sha256": digest, "source": str(source), "sourceStamp": stamp(source),
                     **stamp(target)}
            publish(scratch, name, entry)
    finally:
        partial.unlink(missing_ok=True)
    return entry


def unchanged(scratch, name):
    entry = manifest(scratch).get(name)
    path = path_of(scratch, name)
    return bool(entry) and path.is_file() and stamp(path) == {"bytes": entry["bytes"], "mtimeNs": entry["mtimeNs"]}


def get(scratch, name):
    path = path_of(scratch, name)
    entries = manifest(scratch)
    if name not in entries:
        known = ", ".join(sorted(entries)) or "none"
        raise ValueError(f"no recording {name!r} in scratch (copied: {known}); copy it with `dev.py recordings --add <file>`")
    if not unchanged(scratch, name):
        raise ValueError(f"the scratch copy of {name} changed since it was hashed; copy it again")
    return {**entries[name], "file": path.name, "path": str(path)}


def verify(scratch):
    """Each copied recording's name, whether its bytes still hash to the manifest, and the hash found."""
    found = []
    for name, entry in sorted(manifest(scratch).items()):
        path = path_of(scratch, name)
        digest = sha256(path) if path.is_file() else None
        found.append({"name": name, "ok": digest == entry["sha256"], "sha256": digest, "expected": entry["sha256"]})
    return found


def link(entry, captures):
    """Places the recording in a profile's captures folder as a hard link (no second copy on disk)."""
    captures = Path(captures)
    captures.mkdir(parents=True, exist_ok=True)
    target = captures / f"{valid_name(entry['name'])}.battleplan"
    if target.exists():
        target.unlink()
    os.link(entry["path"], target)
    return target
