"""Keep the repository's prose pointing at things that exist (Python 3.11+).

usage: python tools/check-docs.py

Over the files Git tracks or would add, outside vendor/ and LICENSES/:
- `doc-file`: a Markdown file other than README.md, AGENTS.md, the pull request template and the
  ADRs in docs/adr/. Decisions go in an ADR; everything else belongs in code, types and tests.
- `dead-link`: a relative Markdown link whose file, or whose heading anchor in a Markdown file,
  does not exist.
- `adr-number`: `ADR NNNN` naming a number no file in docs/adr/ starts with.
Exits 1 on any failure.
"""
import re
import subprocess
import sys
from functools import cache
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]
ADR_DIR = "docs/adr/"
ALLOWED_DOCS = {"README.md", "AGENTS.md", ".github/pull_request_template.md"}
SKIPPED = ("vendor/", "LICENSES/")
LINK = re.compile(r"(?<!!)\[[^\]\n]*\]\(([^)\s]+)\)|<img\s[^>]*src=\"([^\"]+)\"")
ADR_MENTION = re.compile(r"\bADR (\d{4})(?![\w])")
TEXT_SUFFIXES = {".md", ".rs", ".py", ".mjs", ".ts", ".tsx", ".toml", ".ps1", ".yml", ".yaml", ".json"}


def tracked(root=ROOT):
    listed = subprocess.run(["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
                            cwd=root, capture_output=True, check=True).stdout.decode("utf-8")
    return sorted(name for name in listed.split("\0") if name and (root / name).is_file())


def slug(heading):
    text = re.sub(r"[`*_~]|\[([^\]]*)\]\([^)]*\)", r"\1", heading.strip().lower())
    return re.sub(r"\s", "-", re.sub(r"[^\w\- ]", "", text))


def anchors(text):
    found, seen = set(), {}
    fenced = False
    for line in text.splitlines():
        if line.lstrip().startswith("```"):
            fenced = not fenced
        elif not fenced and (match := re.match(r"#{1,6}\s+(.*?)\s*#*\s*$", line)):
            base = slug(match.group(1))
            count = seen.get(base, 0)
            seen[base] = count + 1
            found.add(base if count == 0 else f"{base}-{count}")
    return found


def links(text):
    fenced = False
    for number, line in enumerate(text.splitlines(), 1):
        if line.lstrip().startswith("```"):
            fenced = not fenced
            continue
        if fenced:
            continue
        for match in LINK.finditer(re.sub(r"`[^`]*`", "", line)):
            target = match.group(1) or match.group(2)
            if not re.match(r"[a-z][a-z0-9+.-]*:", target, re.IGNORECASE):
                yield number, target


def check(names, read):
    failures = []
    present = set(names)
    directories = {str(PurePosixPath(name).parent) for name in names} | {
        str(parent) for name in names for parent in PurePosixPath(name).parents}
    adr_numbers = {PurePosixPath(name).name[:4] for name in names if name.startswith(ADR_DIR)}

    @cache
    def headings(name):
        return anchors(read(name))

    for name in names:
        if name.startswith(SKIPPED):
            continue
        if name.endswith(".md") and name not in ALLOWED_DOCS and not name.startswith(ADR_DIR):
            failures.append(f"{name}: doc-file: record the decision in an ADR under {ADR_DIR}, or say it in code, types or tests")
        if PurePosixPath(name).suffix not in TEXT_SUFFIXES:
            continue
        text = read(name)
        for number in sorted({m.group(1) for m in ADR_MENTION.finditer(text)} - adr_numbers):
            failures.append(f"{name}: adr-number: ADR {number} has no file in {ADR_DIR}")
        if not name.endswith(".md"):
            continue
        for line, target in links(text):
            path, _, anchor = target.partition("#")
            resolved = "/".join(_normal(PurePosixPath(name).parent / path)) if path else name
            if resolved not in present and resolved.rstrip("/") not in directories:
                failures.append(f"{name}:{line}: dead-link: {target}")
            elif anchor and resolved.endswith(".md") and resolved in present and anchor.lower() not in headings(resolved):
                failures.append(f"{name}:{line}: dead-link: {target} (no such heading)")
    return failures


def _normal(path):
    parts = []
    for part in PurePosixPath(path).parts:
        if part == "..":
            if parts:
                parts.pop()
        elif part != ".":
            parts.append(part)
    return parts or ["."]


def main():
    names = tracked()
    failures = check(names, lambda name: (ROOT / name).read_text(encoding="utf-8", errors="replace"))
    for failure in failures:
        print(failure)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
