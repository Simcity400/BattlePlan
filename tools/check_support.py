"""Shared fast primitives for repository check scripts (Python 3.11+).

Provides:
- `mask_rust`: linear-time Rust masker that blanks comments and string/char literal
  contents while keeping newlines and length identical.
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
import re
import sqlite3
import subprocess

RUST_SCAN = re.compile(r'//|/\*|"|\'')
RUST_CHAR_LIT = re.compile(r"'(?:\\(?:x[0-9A-Fa-f]{2}|u\{[0-9A-Fa-f_]+\}|.)|[^\\'\n])'")
RUST_TOKEN = re.compile(
    r"""//|/\*|(?<![\w'])(?:b|c)?r(#*)"|(?<![\w'])[bc]?"|'(?:\\(?:x[0-9A-Fa-f]{2}|u\{[0-9A-Fa-f_]+\}|.)|[^\\'\n])'"""
)
RUST_BLOCK = re.compile(r"/\*|\*/")
RUST_STRING_END = re.compile(r'[^"\\]*(?:\\.[^"\\]*)*"', re.DOTALL)

CACHE_ENV = "BATTLEPLAN_CHECK_CACHE"
SNAPSHOT_ENV = "BATTLEPLAN_CI_SNAPSHOT"
CACHE_SCHEMA_VERSION = 1


def blank_keep_newlines(segment):
    """Replace every non-newline character with a space, keeping length and line breaks."""
    if "\n" not in segment:
        return " " * len(segment)
    return "\n".join(" " * len(part) for part in segment.split("\n"))


def _raw_string_hashes(text, quote_pos, bound):
    """If `text[quote_pos]` opens a Rust raw string (`r#*"`, `br#*"`, `cr#*"`) starting at or
    after `bound`, return the `#*` string; otherwise None."""
    pos = quote_pos - 1
    while pos >= bound and text[pos] == "#":
        pos -= 1
    if pos < bound or text[pos] != "r":
        return None
    prefix_start = pos
    if prefix_start > bound and text[prefix_start - 1] in ("b", "c"):
        prev = prefix_start - 2
        if prev < bound or not (text[prev].isalnum() or text[prev] in ("_", "'")):
            prefix_start -= 1
    if prefix_start > bound and (text[prefix_start - 1].isalnum() or text[prefix_start - 1] in ("_", "'")):
        return None
    return text[pos + 1:quote_pos]


def mask_rust(text):
    """The Rust text with comments and the insides of string and char literals blanked, newlines
    and length kept, so what is left is code."""
    out = []
    at = 0
    length = len(text)
    search = RUST_SCAN.search
    find = text.find
    string_match = RUST_STRING_END.match
    char_match = RUST_CHAR_LIT.match
    block_iter = RUST_BLOCK.finditer
    while (found := search(text, at)) is not None:
        start = found.start()
        token = found.group()
        if token == "'":
            lit = char_match(text, start)
            if lit is None:
                if start + 1 > at:
                    out.append(text[at:start + 1])
                at = start + 1
                continue
            if start > at:
                out.append(text[at:start])
            end = lit.end()
            out.append("'" + " " * (end - start - 2) + "'")
            at = end
            continue
        if token == "//":
            if start > at:
                out.append(text[at:start])
            end = find("\n", start)
            end = length if end < 0 else end
            out.append(" " * (end - start))
            at = end
        elif token == "/*":
            if start > at:
                out.append(text[at:start])
            depth = 0
            end = length
            for edge in block_iter(text, start):
                depth += 1 if edge.group() == "/*" else -1
                if not depth:
                    end = edge.end()
                    break
            out.append(blank_keep_newlines(text[start:end]))
            at = end
        else:
            hashes = _raw_string_hashes(text, start, at)
            if hashes is not None:
                close = find('"' + hashes, start + 1)
                inner = length if close < 0 else close
                end = min(length, inner + 1 + len(hashes))
            else:
                rest = string_match(text, start + 1)
                inner = rest.end() - 1 if rest else length
                end = min(length, inner + 1)
            out.append(text[at:start + 1])
            if inner > start + 1:
                out.append(blank_keep_newlines(text[start + 1:inner]))
            if end > inner:
                out.append(text[inner:end])
            at = end
    if at < length:
        out.append(text[at:])
    return "".join(out)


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
