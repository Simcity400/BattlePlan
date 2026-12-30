"""Ask the pinned kit's front end once and report both refusals and unresolved locations."""
import contextlib
import hashlib
import io
import os
from pathlib import Path
import re
import sys
import tempfile

import graph


def verdict(report):
    lines = report.splitlines()
    if not lines:
        print("No compiler answer", file=sys.stderr)
        return 76
    print(lines[0], file=sys.stderr)
    held = [line for line in lines if line.startswith("HELD BACK ")]
    for line in held:
        print(line, file=sys.stderr)
    found = re.findall(r"(?m)^FIRST ANSWER (\w+): (\S+?:\d+:\d+): (.*)$", report)
    if found:
        for rule, place, words in found:
            print(rule, place, words, sep="\t")
        return 1
    summary = re.fullmatch(r"first answer: finds nothing, .* \(([1-9]\d*) files, silent on (\d+)\)", lines[0])
    if not summary or int(summary[2]) != len(held) or len(lines) != len(held) + 1:
        return 76
    return 4 if held else 0


def ask(root, kit, target, paths):
    import first
    import build

    os.environ.update(FIRST_TARGET=target, FIRST_SECONDS="120")
    with tempfile.TemporaryDirectory() as folder:
        tree = Path(folder)
        build.lay(str(root), str(tree / "blood"))
        if missing := [name for name in paths if not (tree / "blood" / name).exists()]:
            print("Missing from compiler workspace:", ", ".join(missing), file=sys.stderr)
            return 76
        files = {}
        for path in (tree / "blood").rglob("*"):
            if path.name.endswith((".blood", "package.lock")) and path.is_file():
                files[path.relative_to(tree).as_posix()] = hashlib.sha256(path.read_bytes()).hexdigest()
        with contextlib.redirect_stderr(io.StringIO()) as report:
            first.answer(folder, files, paths, str(kit / "front"), str(kit / "pkgs"),
                         ["all", "-quote_or_hole", "-not_exhaustive_perhaps"])
    return verdict(report.getvalue())


def check(root, kit, target, paths):
    if not paths:
        paths = [manifest.parent.relative_to(root).as_posix() for manifest in graph.manifests(root)]
        if not paths:
            raise SystemExit(f"No workspace packages in {root}")
    for name in paths:
        path = root / name
        candidates = path.rglob("*.blood") if path.is_dir() else [path]
        if not any(source.suffix == ".blood" and source.name not in ("package.blood", "workspace.blood")
                   and source.is_file() for source in candidates):
            raise SystemExit(f"No sources matched {name}")
    return ask(root, kit, target, paths)
