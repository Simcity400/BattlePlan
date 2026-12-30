"""Shared fast primitives for repository check scripts (Python 3.11+).

Provides:

- `git_cat_batch`: reads many `<rev>:<path>` blobs in a single `git cat-file --batch` call.
- `CheckCache`: content-addressed SQLite cache in the shared git common directory
  (never in the user's data folder or the working tree), automatically keyed by script digest.
- `load_ci_snapshot`: loads the per-run git listing and diff snapshot written by `tools/ci.py`
  so concurrent check jobs avoid repeating the same git queries.
"""
from functools import cache
import hashlib
import json
import os
from pathlib import Path

import sqlite3
import subprocess

CACHE_ENV = "BATTLEPLAN_CHECK_CACHE"
SNAPSHOT_ENV = "BATTLEPLAN_CI_SNAPSHOT"
CACHE_SCHEMA_VERSION = 1


def blank_keep_newlines(segment):
    """Replace every non-newline character with a space, keeping length and line breaks."""
    if "\n" not in segment:
        return " " * len(segment)
    return "\n".join(" " * len(part) for part in segment.split("\n"))


def workspace(root):
    """The folder holding workspace.blood in a checkout or a nested workspace."""
    root = Path(root)
    return root if (root / "workspace.blood").is_file() else root / "blood"


def compared_with(root, ref):
    """The commit that a check compares HEAD with: the merge base with `ref`, or nothing when there is none. CI's plan has found it
    already, and its runners have no history to look for it."""
    snapshot = load_ci_snapshot(root)
    if snapshot and snapshot.get("ratchet_base") == ref:
        return ref
    return subprocess.run(["git", "merge-base", "HEAD", ref], cwd=root, capture_output=True, text=True).stdout.strip()


def git_cat_batch(root, specs):
    """Read many Git object specs (such as `<rev>:<path>`) in one `git cat-file --batch` call.

    Returns `{spec: bytes | None}` where missing or non-blob objects map to None.
    """
    unique = list(dict.fromkeys(specs))
    if not unique:
        return {}
    payload = ("\n".join(unique) + "\n").encode("utf-8")
    result = subprocess.run(
        ["git", "cat-file", "--batch"],
        cwd=root,
        input=payload,
        capture_output=True,
        check=True,
    )
    raw = result.stdout
    out = {}
    at = 0
    for spec in unique:
        nl = raw.index(b"\n", at)
        header = raw[at:nl].split()
        at = nl + 1
        if len(header) == 3 and header[1] == b"blob":
            size = int(header[2])
            out[spec] = raw[at:at + size]
            at += size + 1
        elif len(header) >= 3 and header[1] in (b"tree", b"commit", b"tag"):
            size = int(header[2])
            out[spec] = None
            at += size + 1
        else:
            out[spec] = None
    return out


def parse_name_status_entries(output):
    """Parse NUL-delimited `git diff --name-status -M -z` output into `(status, old, new)` tuples."""
    fields = output.split("\0")
    entries = []
    index = 0
    limit = len(fields) - 1
    while index < limit:
        status = fields[index]
        if not status:
            break
        if status[0] in ("R", "C"):
            if index + 2 >= len(fields):
                break
            entries.append((status, fields[index + 1], fields[index + 2]))
            index += 3
        else:
            if index + 1 >= len(fields):
                break
            entries.append((status, fields[index + 1], fields[index + 1]))
            index += 2
    return entries


@cache
def git_common_dir(root):
    """Absolute path of the repository's shared Git common directory, or None outside Git."""
    try:
        done = subprocess.run(
            ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
            cwd=root,
            capture_output=True,
            text=True,
            encoding="utf-8",
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
    except OSError:
        return None
    if done.returncode != 0:
        return None
    text = done.stdout.strip()
    return Path(text) if text else None


def content_digest(data):
    """16-byte blake2b digest of bytes or str."""
    raw = data if isinstance(data, (bytes, bytearray, memoryview)) else data.encode("utf-8", errors="surrogatepass")
    return hashlib.blake2b(raw, digest_size=16).digest()


@cache
def script_digest(*paths):
    """Short hex digest of the given script files and this module, to invalidate caches on edits."""
    hasher = hashlib.blake2b(digest_size=8)
    hasher.update(f"v{CACHE_SCHEMA_VERSION}:".encode("ascii"))
    seen = set()
    for path in (Path(__file__).resolve(), *(Path(p).resolve() for p in paths)):
        if path in seen:
            continue
        seen.add(path)
        try:
            hasher.update(path.read_bytes())
        except OSError:
            hasher.update(str(path).encode("utf-8", errors="replace"))
    return hasher.hexdigest()


def cache_path(root):
    """Location of the check cache SQLite file, or None when disabled or outside Git."""
    override = os.environ.get(CACHE_ENV)
    if override is not None:
        cleaned = override.strip()
        if not cleaned or cleaned.lower() in ("0", "off", "false", "none"):
            return None
        return Path(cleaned)
    common = git_common_dir(Path(root).resolve())
    if common is None or not common.is_dir():
        return None
    return common / "battleplan-check-cache.sqlite3"


class CheckCache:
    """Content-hash SQLite cache safe for concurrent readers and writers across worktrees."""

    def __init__(self, root):
        self.db = None
        path = cache_path(root)
        if path is None:
            return
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            db = sqlite3.connect(path, timeout=5.0)
            db.execute("PRAGMA journal_mode=WAL")
            db.execute("PRAGMA synchronous=NORMAL")
            db.execute("PRAGMA busy_timeout=5000")
            db.execute(
                "CREATE TABLE IF NOT EXISTS entries ("
                "ns TEXT NOT NULL, "
                "digest BLOB NOT NULL, "
                "value BLOB NOT NULL, "
                "PRIMARY KEY (ns, digest)) WITHOUT ROWID"
            )
            self.db = db
        except (OSError, sqlite3.Error):
            self.db = None

    def get_many(self, namespace, digests):
        """Return `{digest: decoded_json}` for cached entries in `namespace`."""
        if self.db is None or not digests:
            return {}
        unique = list(dict.fromkeys(digests))
        found = {}
        try:
            for start in range(0, len(unique), 500):
                chunk = unique[start:start + 500]
                placeholders = ",".join("?" * len(chunk))
                rows = self.db.execute(
                    f"SELECT digest, value FROM entries WHERE ns = ? AND digest IN ({placeholders})",
                    [namespace, *chunk],
                )
                for digest, raw in rows:
                    try:
                        found[digest] = json.loads(raw)
                    except ValueError:
                        pass
        except sqlite3.Error:
            return {}
        return found

    def put_many(self, namespace, items):
        """Store `{digest: json_serializable}` entries in `namespace` in one transaction."""
        if self.db is None or not items:
            return
        rows = [
            (namespace, digest, json.dumps(value, separators=(",", ":")).encode("utf-8"))
            for digest, value in items.items()
        ]
        try:
            with self.db:
                self.db.executemany(
                    "INSERT OR REPLACE INTO entries (ns, digest, value) VALUES (?, ?, ?)",
                    rows,
                )
        except sqlite3.Error:
            pass

    def close(self):
        if self.db is not None:
            try:
                self.db.close()
            except sqlite3.Error:
                pass
            self.db = None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


_SNAPSHOT_CACHE = {}


def load_ci_snapshot(root):
    """Return the precomputed CI snapshot dict when `BATTLEPLAN_CI_SNAPSHOT` matches `root`."""
    path_str = os.environ.get(SNAPSHOT_ENV)
    if not path_str:
        return None
    resolved_root = os.path.normcase(str(Path(root).resolve()))
    key = (path_str, resolved_root)
    if key in _SNAPSHOT_CACHE:
        return _SNAPSHOT_CACHE[key]
    try:
        data = json.loads(Path(path_str).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        _SNAPSHOT_CACHE[key] = None
        return None
    if os.path.normcase(str(Path(data.get("root", "")).resolve())) != resolved_root:
        _SNAPSHOT_CACHE[key] = None
        return None
    _SNAPSHOT_CACHE[key] = data
    return data
