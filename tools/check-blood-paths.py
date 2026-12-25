"""Refuse `std.path.join(` in Blood product code (Python 3.11+).

usage: python tools/check-blood-paths.py [ROOT]

`std.path.join` always inserts `/`, which Windows refuses with error 123 (ERROR_INVALID_NAME)
inside verbatim long-form folders (`\\\\?\\...`, `\\\\?\\UNC\\...`). Product code under
`blood/pkg` and `blood/apps` (excluding `blood/apps/parity` and `*_tests.blood`) must use
`sys.files.join` for filesystem paths, or `std.path.join_in(.Posix, ...)` for slash-separated
keys.

Comments and plain string/byte/char literal text are ignored; `${...}` interpolations inside
strings are checked as code. Exits 1 on any finding.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
JOIN_CALL = re.compile(r"\bstd\s*\.\s*path\s*\.\s*join\s*\(")
REASON = (
    "`std.path.join(` always inserts `/`, which Windows refuses (error 123) in verbatim "
    "`\\\\?\\` folders; use `sys.files.join` for filesystem paths, or "
    "`std.path.join_in(.Posix, ...)` for slash-separated keys."
)


def mask_blood(text):
    """Return `text` with comments and literal text blanked while keeping newlines, length,
    and `${...}` interpolations as code."""
    out = list(text)
    n = len(text)

    def blank(lo, hi):
        for k in range(lo, hi):
            if out[k] != "\n":
                out[k] = " "

    def scan(i, stop_at_brace):
        depth = 0
        while i < n:
            c = text[i]
            if stop_at_brace:
                if c == "{":
                    depth += 1
                    i += 1
                    continue
                if c == "}":
                    if depth == 0:
                        return i + 1
                    depth -= 1
                    i += 1
                    continue
            if c == "/" and i + 1 < n and text[i + 1] == "/":
                start = i
                end = text.find("\n", i + 2)
                i = n if end < 0 else end
                blank(start, i)
                continue
            if c == "/" and i + 1 < n and text[i + 1] == "*":
                start = i
                i += 2
                cdepth = 1
                while i < n and cdepth > 0:
                    if text[i] == "/" and i + 1 < n and text[i + 1] == "*":
                        cdepth += 1
                        i += 2
                    elif text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                        cdepth -= 1
                        i += 2
                    else:
                        i += 1
                blank(start, i)
                continue
            if c == "b" and i + 1 < n and text[i + 1] == '"' and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
                start = i
                i += 2
                while i < n:
                    if text[i] == "\\":
                        i += 2
                    elif text[i] == '"':
                        i += 1
                        break
                    else:
                        i += 1
                blank(start, i)
                continue
            if c == '"':
                seg_start = i
                i += 1
                while i < n:
                    ch = text[i]
                    if ch == "\\":
                        i += 2
                    elif ch == "$" and i + 1 < n and text[i + 1] == "$":
                        i += 2
                    elif ch == "$" and i + 1 < n and text[i + 1] == "{":
                        blank(seg_start, i + 2)
                        i = scan(i + 2, True)
                        seg_start = i - 1
                        blank(seg_start, i)
                        seg_start = i
                    elif ch == '"':
                        i += 1
                        break
                    else:
                        i += 1
                blank(seg_start, i)
                continue
            if c == "'" and i + 1 < n:
                start = i
                if text[i + 1] == "\\" and i + 2 < n:
                    j = i + 3
                    if text[i + 2] == "u" and j < n and text[j] == "{":
                        close = text.find("}", j + 1)
                        j = close + 1 if close >= 0 else n
                    elif text[i + 2] == "x":
                        j = i + 5
                    if j < n and text[j] == "'":
                        blank(start, j + 1)
                        i = j + 1
                        continue
                elif i + 2 < n and text[i + 2] == "'":
                    blank(start, i + 3)
                    i += 3
                    continue
            i += 1
        return i

    scan(0, False)
    return "".join(out)


def product_files(root=ROOT):
    """Yield every Blood product source file under `blood/pkg` and `blood/apps` (excluding
    `blood/apps/parity` and `*_tests.blood`)."""
    blood = root / "blood"
    found = []
    for sub in ("pkg", "apps"):
        base = blood / sub
        if not base.is_dir():
            continue
        for path in base.rglob("*.blood"):
            rel = path.relative_to(root).as_posix()
            if rel.startswith("blood/apps/parity/") or path.name.endswith("_tests.blood"):
                continue
            found.append((rel, path))
    found.sort()
    return found


def scan_text(text):
    """Return 1-based line numbers of `std.path.join(` calls in `text`."""
    if JOIN_CALL.search(text) is None:
        return []
    masked = mask_blood(text)
    return [masked.count("\n", 0, match.start()) + 1 for match in JOIN_CALL.finditer(masked)]


def check_tree(root=ROOT):
    """Return formatted failure lines for all offending product files under `root`."""
    failures = []
    for rel, path in product_files(root):
        try:
            data = path.read_bytes()
        except OSError:
            continue
        if b"join" not in data or b"path" not in data:
            continue
        for line in scan_text(data.decode("utf-8", errors="replace")):
            failures.append(f"{rel}:{line}: {REASON}")
    return failures


def main(argv=None):
    args = sys.argv[1:] if argv is None else argv
    if len(args) > 1 or (args and args[0] in ("-h", "--help")):
        print(__doc__.strip())
        return 0 if args and args[0] in ("-h", "--help") else 2
    root = Path(args[0]).resolve() if args else ROOT
    failures = check_tree(root)
    if failures:
        print("\n".join(failures))
        print(f"{len(failures)} forbidden `std.path.join(` call(s) in Blood product code.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
