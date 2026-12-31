"""Refuses anything that would carry what belongs to the machine it was made on (Python 3.11+).

The one leak scanner: release artifacts use the artifact walk below; the repository's commit and
pull-request checks add git front ends over the same core, `Matcher.scan_bytes`.

It looks, in bytes, UTF-8 and UTF-16, case-insensitively and for each kind on its own, for these kinds:
- term: the private terms (names, home folders, private paths, private hosts), never kept in this
  repository. In order: the environment variable LEAK_GATE_TERMS (a JSON list, from the CI secret
  of that name); else `[leak] terms` in the dev config at BATTLEPLAN_DEV_CONFIG, or at
  %LOCALAPPDATA%\\BattlePlan\\dev\\config.toml ($XDG_CONFIG_HOME/battleplan/dev/config.toml
  elsewhere); with none, it refuses to run;
- user-path, steam-path: user folders on any drive, SteamLibrary folders after a path separator;
- email: addresses other than GitHub noreply ones;
- github-token, private-key, aws-key, slack-token, secret-key: credentials, including minisign
  and Tauri secret keys, an AWS key only in its own upper case, since lowered packed strings such as
  `SlovakiaSlovenian` read as one; updater-key: the updater key's private half (TAURI_SIGNING_PRIVATE_KEY);
- pdb, source-map: debug databases and source maps, which never ship.

tools/leak-gate.allow exempts path globs from one kind each; term and key kinds are never exempt.
It prints only `<file>: <kind> xN` and a total, never what matched, and exits 1 on any match.

usage: leak-gate.py PATH...   (folders whole; installers, Debian packages and archives opened with
7-Zip, tar archives in Python, whose links are scanned as the archive's bytes; an AppImage's SquashFS split from its runtime at the ELF's end and opened with unsquashfs where
it is installed, else 7-Zip). Of a Debian package, an xz archive, an AppImage and a setup only what is not packed is searched as it lies there: the rest is opened, and packed bytes
read as a mail address now and then by chance.
"""
import argparse
import base64
import fnmatch
import hashlib
import json
import multiprocessing
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
ALLOW = ROOT / "tools" / "leak-gate.allow"
LOCAL = b"abcdefghijklmnopqrstuvwxyz0123456789._%+-"
EMAIL = re.compile(rb"@(?<=[a-z0-9._%+-]{2}@)[a-z0-9-]{2,}(?:\.[a-z0-9-]+)*\.(?:com|org|net|io|dev|edu|gov|info|biz|me|co|uk|de|fr|"
                   rb"au|ca|us|eu|ru|jp|cn|nl|se|no|fi|ch|at|be|it|es|pl|cz|br|in|nz|app|xyz|ai|gg|sh|cc)(?![a-z0-9-])")
NOREPLY = re.compile(rb"@users\.noreply\.github\.com$|^noreply@github\.com$")
CRYPTOGAMS = b"cryptogams by <appro@openssl.org>"
USER_TAIL = rb"[\\/]+users[\\/]+[^\\/\x00\s\"']+"
RULES = {
    "user-path": [rb":(?<=[a-z]:)" + USER_TAIL, rb"c(?<=[\\/]c)" + USER_TAIL],
    "steam-path": [rb"[\/]steamlibrary"],
    "github-token": [rb"gh[pousr]_[a-z0-9]{30,}", rb"github_pat_[a-z0-9_]{30,}"],
    "private-key": [rb"-----begin[a-z ]*private key-----"],
    "slack-token": [rb"xox[abprs]-[a-z0-9-]{10,}"],
    "secret-key": [rb"encrypted secret key",
                   *(re.escape(base64.b64encode(b"untrusted comment: %s encrypted secret key" % tool)[:40].lower())
                     for tool in (b"rsign", b"minisign"))],
}
CASED = {
    "aws-key": [rb"AKIA[0-9A-Z]{16}"],
}
NEVER_EXEMPT = {"term", "updater-key", "github-token", "private-key", "aws-key", "slack-token", "secret-key"}
OPENED = {"Nsis", "zip", "7z", "Cab", "Rar", "gzip", "tar", "xz"}
BINARY = {"PE"}
ARCHIVES = {".exe", ".zip", ".7z", ".cab", ".gz", ".tar", ".xz"}
SQUASHFS = b"hsqs"


def dev_config():
    if configured := os.environ.get("BATTLEPLAN_DEV_CONFIG"):
        return Path(configured)
    if os.name == "nt" and os.environ.get("LOCALAPPDATA"):
        return Path(os.environ["LOCALAPPDATA"]) / "BattlePlan" / "dev" / "config.toml"
    base = os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config")
    return Path(base) / "battleplan" / "dev" / "config.toml"


def private_terms():
    if os.environ.get("LEAK_GATE_TERMS"):
        source = "LEAK_GATE_TERMS"
        try:
            terms = json.loads(os.environ["LEAK_GATE_TERMS"])
        except ValueError:
            sys.exit("LEAK_GATE_TERMS is not a JSON list of strings.")
    else:
        config = dev_config()
        source = f"[leak] terms in {config}"
        if not config.is_file():
            sys.exit(f"No private terms: set LEAK_GATE_TERMS, or configure {source}.")
        try:
            terms = tomllib.loads(config.read_text(encoding="utf-8")).get("leak", {}).get("terms")
        except tomllib.TOMLDecodeError as error:
            sys.exit(f"{config} is not TOML: {error}")
    if not isinstance(terms, list) or not terms or not all(isinstance(term, str) and len(term) >= 3 for term in terms):
        sys.exit(f"{source} must be a non-empty list of strings of 3 characters or more.")
    return terms


def updater_key():
    secret = os.environ.get("TAURI_SIGNING_PRIVATE_KEY", "").strip()
    if not secret:
        return []
    forms = [secret]
    try:
        forms += [line for line in base64.b64decode(secret).decode("utf-8").splitlines() if len(line) >= 16]
    except ValueError:
        pass
    return forms


def literal_forms(strings):
    """Every slash variant of each string, lowered to UTF-8 bytes, longest first."""
    forms = set()
    for value in strings:
        forms |= {value, value.replace("\\", "/"), value.replace("/", "\\")}
    lowered = {form.encode("utf-8").lower() for form in forms}
    return sorted(lowered, key=lambda form: (-len(form), form))


def literal(strings):
    """One pattern for each string, also with its slashes turned the other way."""
    return b"|".join(re.escape(form) for form in literal_forms(strings))


NEEDLES = {
    "user-path": [(b"users",), (b"users",)],
    "steam-path": [(b"steamlibrary",)],
    "github-token": [(b"ghp_", b"gho_", b"ghu_", b"ghs_", b"ghr_"), (b"github_pat_",)],
    "private-key": [(b"-----begin",)],
    "slack-token": [(b"xox",)],
    "secret-key": [(b"encrypted secret key",),
                   *(tuple([base64.b64encode(b"untrusted comment: %s encrypted secret key" % tool)[:40].lower()])
                     for tool in (b"rsign", b"minisign"))],
    "aws-key": [(b"AKIA",)],
}


def load_allow(path=ALLOW):
    allow = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        parts = line.split()
        if len(parts) != 2:
            sys.exit(f"{path}:{number}: write one path glob and the one kind it exempts.")
        glob, kind = parts
        if kind in NEVER_EXEMPT:
            sys.exit(f"{path}:{number}: {kind} is never exempt.")
        allow.append((glob, kind))
    return allow


class Matcher:
    """The kinds to look for, compiled once."""

    def __init__(self, terms, key_forms, allow):
        rules = {"term": [literal(terms)], **RULES}
        needles = {"term": [tuple(literal_forms(terms))], **NEEDLES}
        if key_forms:
            rules["updater-key"] = [literal(key_forms)]
            needles["updater-key"] = [tuple(literal_forms(key_forms))]
        self.patterns = [
            (kind, re.compile(pattern), needles[kind][index])
            for kind, patterns in rules.items()
            for index, pattern in enumerate(patterns)
        ]
        self.cased = [
            (kind, re.compile(pattern), NEEDLES[kind][index])
            for kind, patterns in CASED.items()
            for index, pattern in enumerate(patterns)
        ]
        self.allow = allow
        self._content_cache = {}

    def exempt(self, name, kind):
        return kind not in NEVER_EXEMPT and any(kind == allowed and fnmatch.fnmatchcase(name, glob) for glob, allowed in self.allow)

    def _scan_content(self, data):
        key = (len(data), hashlib.blake2b(data, digest_size=16).digest()) if len(data) >= 65536 else None
        if key is not None and key in self._content_cache:
            return self._content_cache[key]
        counts = {}
        u0 = data[:len(data) - (len(data) % 2)].decode("utf-16-le", errors="replace").encode("latin-1", errors="replace")
        u1 = data[1:len(data) - ((len(data) - 1) % 2)].decode("utf-16-le", errors="replace").encode("latin-1", errors="replace")
        for view in (data, u0, u1):
            for kind, pattern, needles in self.cased:
                if any(needle in view for needle in needles):
                    if found := sum(1 for _ in pattern.finditer(view)):
                        counts[kind] = counts.get(kind, 0) + found
        for view in (data.lower(), u0.lower(), u1.lower()):
            for kind, pattern, needles in self.patterns:
                if any(needle in view for needle in needles):
                    if found := sum(1 for _ in pattern.finditer(view)):
                        counts[kind] = counts.get(kind, 0) + found
            if b"@" in view:
                if found := addresses(view):
                    counts["email"] = counts.get("email", 0) + found
        if key is not None:
            self._content_cache[key] = counts
        return counts

    def scan_bytes(self, name, data):
        """(kind, count) for each kind found in `data`, the contents of `name`."""
        counts = dict(self._scan_content(data))
        lowered = name.lower()
        if lowered.endswith(".pdb"):
            counts["pdb"] = 1
        if lowered.endswith((".js.map", ".css.map")):
            counts["source-map"] = 1
        return [(kind, count) for kind, count in counts.items() if not self.exempt(name, kind)]


def addresses(view):
    """The email addresses in `view`, one per @ and each judged whole, less GitHub noreply ones
    and upstream OpenSSL/AWS-LC CRYPTOGAMS assembly attributions."""
    count = 0
    for match in EMAIL.finditer(view):
        before = view[max(0, match.start() - 8):match.start()]
        full = before[len(before.rstrip(LOCAL)):] + match.group()
        if NOREPLY.search(full):
            continue
        if full == b"appro@openssl.org" and view[max(0, match.start() - 20):match.end() + 1] == CRYPTOGAMS:
            continue
        count += 1
    return count



def seven_zip():
    found = shutil.which("7z") or (r"C:\Program Files\7-Zip\7z.exe" if os.name == "nt" else None)
    if not found or not Path(found).exists():
        sys.exit("7-Zip was not found, so installers could not be opened.")
    return found


def archive_type(tool, path, label):
    listed = subprocess.run([tool, "l", "-slt", str(path)], capture_output=True)
    found = re.search(rb"^Type = (\S+)", listed.stdout, re.MULTILINE) if listed.returncode == 0 else None
    if not found:
        sys.exit(f"{label} could not be identified (7-Zip exit {listed.returncode}), so it was not checked.")
    return found.group(1).decode()


def files(paths):
    for path in paths:
        if path.is_dir():
            yield from (entry for entry in sorted(path.rglob("*")) if entry.is_file() and not entry.is_symlink())
        elif path.is_file():
            yield path
        else:
            sys.exit(f"{path} does not exist.")


def unpacked_part(path, label, kind):
    """What an archive that is opened holds beside its packed bytes: a Debian package's member headers, an AppImage's runtime, a setup's own
    program. An xz archive holds nothing else, and a tar archive is accounted for in `open_tar`."""
    if path.suffix.lower() == ".deb":
        return b"\n".join(header for header, _ in deb_members(path, label))
    if path.suffix.lower() == ".appimage":
        with open(path, "rb") as file:
            return file.read(squashfs_offset(path, label))
    if kind == "Nsis":
        with open(path, "rb") as file:
            head = file.read(1 << 20)
            at = int.from_bytes(head[0x3C:0x40], "little")
            table = at + 24 + int.from_bytes(head[at + 20:at + 22], "little")
            sections = [head[table + 40 * one:table + 40 * one + 40] for one in range(int.from_bytes(head[at + 6:at + 8], "little"))]
            if head[at:at + 4] != b"PE\0\0" or not sections or len(sections[-1]) != 40:
                sys.exit(f"{label} is a setup without a program of its own, so it was not checked.")
            file.seek(0)
            return file.read(max(int.from_bytes(one[16:20], "little") + int.from_bytes(one[20:24], "little") for one in sections))
    return b"" if kind in ("tar", "xz") else path.read_bytes()


def squashfs_offset(path, label):
    """Where an AppImage's SquashFS starts: the end of its runtime's ELF section headers."""
    with open(path, "rb") as file:
        header = file.read(64)
        if header[:4] != b"\x7fELF" or header[4] != 2 or header[5] != 1:
            sys.exit(f"{label} is not a 64-bit little-endian ELF AppImage, so it was not checked.")
        offset = int.from_bytes(header[0x28:0x30], "little") + int.from_bytes(header[0x3A:0x3C], "little") * int.from_bytes(header[0x3C:0x3E], "little")
        file.seek(offset)
        if file.read(4) != SQUASHFS:
            sys.exit(f"{label} holds no SquashFS after its runtime, so it was not checked.")
    return offset


def open_appimage(path, label, tool, inside):
    """The AppImage's SquashFS split from its runtime and extracted into `inside`."""
    offset = squashfs_offset(path, label)
    image = inside.parent / f"{inside.name}.squashfs"
    with open(path, "rb") as source, open(image, "wb") as out:
        source.seek(offset)
        shutil.copyfileobj(source, out, 1 << 20)
    unsquashfs = shutil.which("unsquashfs")
    command = ([unsquashfs, "-no-xattrs", "-quiet", "-no-progress", "-f", "-d", str(inside), str(image)] if unsquashfs
               else [tool, "x", "-y", "-tSquashFS", f"-o{inside}", str(image)])
    opened = subprocess.run(command, capture_output=True)
    image.unlink()
    if opened.returncode != 0:
        sys.exit(f"{label}'s SquashFS could not be opened ({Path(command[0]).name} exit {opened.returncode}), so it was not checked.")


def deb_members(path, label):
    """The ar members of a Debian package, control and data archives both: the header and what lies behind it."""
    with open(path, "rb") as file:
        if file.read(8) != b"!<arch>\n":
            sys.exit(f"{label} is not an ar archive, so it was not checked.")
        while header := file.read(60):
            if len(header) != 60 or header[58:60] != b"`\n":
                sys.exit(f"{label} has a damaged ar member header, so it was not checked.")
            name = header[:16].decode("ascii", "replace").strip().rstrip("/")
            size = int(header[48:58].decode("ascii").strip() or 0)
            if not name or "/" in name or "\\" in name or name in (".", ".."):
                sys.exit(f"{label} has an ar member named {name!r}, so it was not checked.")
            yield header, (name, file.read(size))
            file.read(size % 2)


def open_tar(path, label, inside, matcher, found):
    """A tar archive accounted for member by member: each member's header (name, link target,
    owners, extended records) scanned under its name, and its regular files written into `inside`
    to be scanned under theirs, with their own exemptions. Links are neither made nor followed."""
    try:
        with tarfile.open(path) as tar:
            for member in tar:
                parts = [part for part in PurePosixPath(member.name).parts if part != "."]
                named = f"{label}/{'/'.join(parts)}"
                header = "\n".join([member.name, member.linkname, member.uname, member.gname,
                                    *(f"{key}={value}" for key, value in member.pax_headers.items())])
                found.extend((named, kind, count) for kind, count in matcher.scan_bytes(named, header.encode("utf-8", "surrogateescape")))
                if not member.isfile():
                    continue
                if not parts or member.name.startswith("/") or ".." in parts:
                    sys.exit(f"{label} has a member named {member.name!r}, so it was not checked.")
                target = inside.joinpath(*parts)
                target.parent.mkdir(parents=True, exist_ok=True)
                with tar.extractfile(member) as source, open(target, "wb") as out:
                    shutil.copyfileobj(source, out, 1 << 20)
    except (tarfile.TarError, OSError) as error:
        sys.exit(f"{label} could not be opened (tar: {error}), so it was not checked.")


_FORK_MATCHER = None


def _fork_scan_path(path_str):
    data = Path(path_str).read_bytes()
    return path_str, _FORK_MATCHER._scan_content(data)


def walk(path, label, matcher, tool, scratch, depth, found, pending=None):
    suffix = path.suffix.lower()
    kind = archive_type(tool, path, label) if suffix in ARCHIVES else None
    if suffix in (".appimage", ".deb") or kind in ("tar", "xz", "Nsis"):
        found.extend((label, one, count) for one, count in matcher.scan_bytes(label, unpacked_part(path, label, kind)))
    elif pending is not None:
        pending.append((label, path))
    else:
        found.extend((label, one, count) for one, count in matcher.scan_bytes(label, path.read_bytes()))
    if suffix in (".appimage", ".deb"):
        inside = Path(tempfile.mkdtemp(dir=scratch))
        if path.suffix.lower() == ".deb":
            for _, (name, data) in deb_members(path, label):
                (inside / name).write_bytes(data)
        else:
            open_appimage(path, label, tool, inside)
        for entry in files([inside]):
            walk(entry, f"{label}/{entry.relative_to(inside).as_posix()}", matcher, tool, scratch, depth + 1, found, pending)
        return
    if kind is None:
        return
    if kind in BINARY and not path.name.lower().endswith("-setup.exe"):
        return
    if kind not in OPENED:
        sys.exit(f"{label} is a {kind} file the gate cannot open, so it was not checked.")
    if depth >= 4:
        sys.exit(f"{label} nests archives too deep to open.")
    inside = Path(tempfile.mkdtemp(dir=scratch))
    if kind == "tar":
        open_tar(path, label, inside, matcher, found)
    else:
        opened = subprocess.run([tool, "x", "-y", f"-o{inside}", str(path)], capture_output=True)
        if opened.returncode != 0:
            sys.exit(f"{label} could not be opened ({kind}, 7-Zip exit {opened.returncode}), so it was not checked.")
    for entry in files([inside]):
        walk(entry, f"{label}/{entry.relative_to(inside).as_posix()}", matcher, tool, scratch, depth + 1, found, pending)


def scan_pending(pending, matcher, found):
    """Scan collected `(label, path)` items, parallelizing unique large files on POSIX."""
    global _FORK_MATCHER
    large_by_key = {}
    large_keys = {}
    for label, path in pending:
        size = path.stat().st_size
        if size >= 1 << 20:
            h = hashlib.blake2b(digest_size=16)
            with open(path, "rb") as f:
                for chunk in iter(lambda: f.read(1 << 20), b""):
                    h.update(chunk)
            key = (size, h.digest())
            large_keys[(label, path)] = key
            large_by_key.setdefault(key, path)
    scanned_large = {}
    if os.name == "posix" and len(large_by_key) >= 2:
        _FORK_MATCHER = matcher
        ctx = multiprocessing.get_context("fork")
        workers = min(len(large_by_key), os.cpu_count() or 1, 4)
        paths = [str(p) for p in large_by_key.values()]
        with ctx.Pool(workers) as pool:
            by_path = dict(pool.map(_fork_scan_path, paths))
        _FORK_MATCHER = None
        for key, path in large_by_key.items():
            scanned_large[key] = by_path[str(path)]
    for label, path in pending:
        key = large_keys.get((label, path))
        if key is not None and key in scanned_large:
            counts = dict(scanned_large[key])
            lowered = label.lower()
            if lowered.endswith(".pdb"):
                counts["pdb"] = 1
            if lowered.endswith((".js.map", ".css.map")):
                counts["source-map"] = 1
            found.extend((label, kind, count) for kind, count in counts.items() if not matcher.exempt(label, kind))
        else:
            found.extend((label, kind, count) for kind, count in matcher.scan_bytes(label, path.read_bytes()))


def report(found, checked):
    for label, kind, count in found:
        print(f"{label}: {kind} x{count}")
    total = sum(count for _, _, count in found)
    print(f"Leak gate: {checked} files checked, {total} matches.")
    return 1 if total else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("paths", nargs="+", type=Path)
    args = parser.parse_args()
    matcher = Matcher(private_terms(), updater_key(), load_allow())
    tool = seven_zip()
    found = []
    pending = []
    with tempfile.TemporaryDirectory() as scratch:
        given = list(files(args.paths))
        for path in given:
            try:
                label = path.resolve().relative_to(Path.cwd().resolve()).as_posix()
            except ValueError:
                label = path.name
            walk(path, label, matcher, tool, scratch, 0, found, pending)
        scan_pending(pending, matcher, found)
    sys.exit(report(found, len(given)))


if __name__ == "__main__":
    main()
