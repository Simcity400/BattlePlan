"""Recordings copied into scratch once, each with its SHA-256 in `<scratch>/recordings/recordings.json`. A run links its
recording into a fresh profile and checks afterwards that the copy is unchanged (size and modification time against
the manifest; `dev.py recordings --verify` rehashes)."""

import hashlib
import json
import os
import re
import shutil
from pathlib import Path

FOLDER = "recordings"
MANIFEST = "recordings.json"
CHUNK = 8 * 2 ** 20
NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}")


def folder(scratch):
    return Path(scratch) / FOLDER


def manifest(scratch):
    path = folder(scratch) / MANIFEST
    return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}


def save(scratch, entries):
    folder(scratch).mkdir(parents=True, exist_ok=True)
    (folder(scratch) / MANIFEST).write_text(json.dumps(entries, indent=1, sort_keys=True) + "\n", encoding="utf-8")


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        while chunk := handle.read(CHUNK):
            digest.update(chunk)
    return digest.hexdigest()


def stamp(path):
    info = Path(path).stat()
    return {"bytes": info.st_size, "mtimeNs": info.st_mtime_ns}


def valid_name(name):
    if not NAME.fullmatch(name or ""):
        raise ValueError(f"a recording name is letters, digits, '.', '_' and '-' (not {name!r})")
    return name


def add(scratch, source, name=None, expect=None):
    """Copies `source` into scratch as `<name>.battleplan` and hashes the copy. A copy made from the same source file,
    unchanged since (size and modification time), is kept; anything else is copied again."""
    source = Path(source).resolve(strict=True)
    name = valid_name(name or source.stem)
    entries = manifest(scratch)
    target = folder(scratch) / f"{name}.battleplan"
    entry = entries.get(name)
    if (entry and unchanged(scratch, name) and entry.get("source") == str(source)
            and entry.get("sourceStamp") == stamp(source) and (not expect or entry["sha256"] == expect)):
        return entry
    folder(scratch).mkdir(parents=True, exist_ok=True)
    partial = target.with_suffix(".partial")
    shutil.copyfile(source, partial)
    digest = sha256(partial)
    if expect and digest != expect:
        partial.unlink()
        raise ValueError(f"{source} has SHA-256 {digest}, not the expected {expect}")
    os.replace(partial, target)
    entries[name] = {"name": name, "file": target.name, "sha256": digest, "source": str(source), "sourceStamp": stamp(source),
                     **stamp(target)}
    save(scratch, entries)
    return entries[name]


def unchanged(scratch, name):
    entry = manifest(scratch).get(name)
    path = folder(scratch) / f"{name}.battleplan"
    return bool(entry) and path.is_file() and stamp(path) == {"bytes": entry["bytes"], "mtimeNs": entry["mtimeNs"]}


def get(scratch, name):
    valid_name(name)
    entries = manifest(scratch)
    if name not in entries:
        known = ", ".join(sorted(entries)) or "none"
        raise ValueError(f"no recording {name!r} in scratch (copied: {known}); copy it with `dev.py recordings --add <file>`")
    if not unchanged(scratch, name):
        raise ValueError(f"the scratch copy of {name} changed since it was hashed; copy it again")
    return {**entries[name], "path": str(folder(scratch) / entries[name]["file"])}


def verify(scratch):
    """Each copied recording's name, whether its bytes still hash to the manifest, and the hash found."""
    found = []
    for name, entry in sorted(manifest(scratch).items()):
        path = folder(scratch) / entry["file"]
        digest = sha256(path) if path.is_file() else None
        found.append({"name": name, "ok": digest == entry["sha256"], "sha256": digest, "expected": entry["sha256"]})
    return found


def link(entry, captures):
    """Places the recording in a profile's captures folder as a hard link (no second copy on disk)."""
    captures = Path(captures)
    captures.mkdir(parents=True, exist_ok=True)
    target = captures / entry["file"]
    if target.exists():
        target.unlink()
    os.link(entry["path"], target)
    return target
