"""Refuse `std.path.join` in Blood product code (Python 3.11+).

usage: python tools/check-blood-paths.py [ROOT]

`std.path.join` always inserts `/`, which Windows refuses with error 123 (ERROR_INVALID_NAME)
inside verbatim long-form folders (`\\\\?\\...`, `\\\\?\\UNC\\...`). Product code under
`blood/pkg` and `blood/apps` (excluding `blood/apps/parity` and `*_tests.blood`) must use
`sys.files.join` for filesystem paths, or `std.path.join_in(.Posix, ...)` for slash-separated
keys.

Linux `/proc` paths (such as `blood/pkg/exe/linux/running.blood:24-25`, `"$process/auxv"` and
`"$process/maps"`) are fixed procfs texts and intentionally keep `/`, as do game-file keys,
archive keys, URLs, and schema references.

The scanner reads Blood tokens across comments, newlines, indirect references (`let f =
std.path.join`, `(std.path.join)(a, b)`), imports (`use std.path.join`, `use std.path.{join}`),
and `${...}` interpolations inside string literals. Plain string/byte/char literal text and
comments are ignored. Exits 1 on any finding.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REASON = (
    "`std.path.join` always inserts `/`, which Windows refuses (error 123) in verbatim "
    "`\\\\?\\` folders; use `sys.files.join` for filesystem paths, or "
    "`std.path.join_in(.Posix, ...)` for slash-separated keys."
)


def tokenize_blood(text):
    """Yield `(kind, value, line)` tokens for Blood source, skipping comments and plain literal
    text while recursively tokenizing `${...}` string interpolations."""
    tokens = []
    n = len(text)
    line = 1

    def is_ident_start(ch):
        return ch.isalpha() or ch == "_"

    def is_ident_part(ch):
        return ch.isalnum() or ch == "_"

    def scan(i, stop_at_brace):
        nonlocal line
        depth = 0
        while i < n:
            c = text[i]
            if c == "\n":
                line += 1
                i += 1
                continue
            if c.isspace():
                i += 1
                continue
            if stop_at_brace:
                if c == "{":
                    depth += 1
                    tokens.append(("PUNCT", "{", line))
                    i += 1
                    continue
                if c == "}":
                    if depth == 0:
                        return i + 1
                    depth -= 1
                    tokens.append(("PUNCT", "}", line))
                    i += 1
                    continue
            if c == "/" and i + 1 < n and text[i + 1] == "/":
                end = text.find("\n", i + 2)
                if end < 0:
                    return n
                i = end
                continue
            if c == "/" and i + 1 < n and text[i + 1] == "*":
                i += 2
                cdepth = 1
                while i < n and cdepth > 0:
                    if text[i] == "\n":
                        line += 1
                        i += 1
                    elif text[i] == "/" and i + 1 < n and text[i + 1] == "*":
                        cdepth += 1
                        i += 2
                    elif text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                        cdepth -= 1
                        i += 2
                    else:
                        i += 1
                continue
            if c == "b" and i + 1 < n and text[i + 1] == '"' and (i == 0 or not is_ident_part(text[i - 1])):
                i += 2
                while i < n:
                    ch = text[i]
                    if ch == "\\":
                        if i + 1 < n and text[i + 1] == "\n":
                            line += 1
                        i += 2
                    elif ch == "\n":
                        line += 1
                        i += 1
                    elif ch == '"':
                        i += 1
                        break
                    else:
                        i += 1
                tokens.append(("LIT", "bytes", line))
                continue
            if c == '"':
                i += 1
                while i < n:
                    ch = text[i]
                    if ch == "\\":
                        if i + 1 < n and text[i + 1] == "\n":
                            line += 1
                        i += 2
                    elif ch == "\n":
                        line += 1
                        i += 1
                    elif ch == "$" and i + 1 < n and text[i + 1] == "$":
                        i += 2
                    elif ch == "$" and i + 1 < n and text[i + 1] == "{":
                        i = scan(i + 2, True)
                    elif ch == '"':
                        i += 1
                        break
                    else:
                        i += 1
                tokens.append(("LIT", "str", line))
                continue
            if c == "'" and i + 1 < n:
                if text[i + 1] == "\\" and i + 2 < n:
                    j = i + 3
                    if text[i + 2] == "u" and j < n and text[j] == "{":
                        close = text.find("}", j + 1)
                        j = close + 1 if close >= 0 else n
                    elif text[i + 2] == "x":
                        j = i + 5
                    if j < n and text[j] == "'":
                        tokens.append(("LIT", "char", line))
                        i = j + 1
                        continue
                elif i + 2 < n and text[i + 2] == "'":
                    tokens.append(("LIT", "char", line))
                    i += 3
                    continue
            if c == "r" and i + 2 < n and text[i + 1] == "#" and is_ident_start(text[i + 2]):
                start_line = line
                j = i + 2
                while j < n and is_ident_part(text[j]):
                    j += 1
                tokens.append(("IDENT", text[i + 2:j], start_line))
                i = j
                continue
            if is_ident_start(c):
                start_line = line
                j = i + 1
                while j < n and is_ident_part(text[j]):
                    j += 1
                tokens.append(("IDENT", text[i:j], start_line))
                i = j
                continue
            tokens.append(("PUNCT", c, line))
            i += 1
        return i

    scan(0, False)
    return tokens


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
    """Return 1-based line numbers of forbidden `std.path.join` references in `text`."""
    if "join" not in text or "path" not in text:
        return []
    tokens = tokenize_blood(text)
    count = len(tokens)
    lines = []
    i = 0
    while i + 4 < count:
        if (
            (i == 0 or tokens[i - 1][:2] != ("PUNCT", "."))
            and tokens[i][:2] == ("IDENT", "std")
            and tokens[i + 1][:2] == ("PUNCT", ".")
            and tokens[i + 2][:2] == ("IDENT", "path")
            and tokens[i + 3][:2] == ("PUNCT", ".")
        ):
            nxt = tokens[i + 4]
            if nxt[:2] == ("IDENT", "join"):
                lines.append(tokens[i][2])
                i += 5
                continue
            if nxt[:2] == ("PUNCT", "{"):
                j = i + 5
                depth = 1
                while j < count and depth > 0:
                    if tokens[j][:2] == ("PUNCT", "{"):
                        depth += 1
                    elif tokens[j][:2] == ("PUNCT", "}"):
                        depth -= 1
                    elif depth == 1 and tokens[j][:2] == ("IDENT", "join"):
                        if tokens[j - 1][:2] != ("IDENT", "as"):
                            lines.append(tokens[j][2])
                    j += 1
                i = j
                continue
        i += 1
    return lines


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
        print(f"{len(failures)} forbidden `std.path.join` reference(s) in Blood product code.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
