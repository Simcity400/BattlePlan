"""Refuse new instances of code patterns review keeps finding (Python 3.11+).

usage: python tools/check-patterns.py --against REF
       python tools/check-patterns.py --count

- test-clock: a test that sleeps or reads the wall's clock. In Blood `std.sys.Clock.sleep`, `now` and `wall` in a file of tests or
  an inline test, unless it provides `Clock.Test` or `Clock.Fixed`; `setTimeout` or `setInterval` in a `*.test.*` file of
  JavaScript; `Start-Sleep` or `::Sleep(` in a `*.tests.ps1` file of PowerShell.
- fixed-token: a hexadecimal number from 0x100 to 0x7FFF that Blood code outside tests reads as a number of a keyword or a modifier
  of the game: a direct operand of `==` or `!=`, a pattern of a `match` arm, an element of a list of such numbers, or the value of a
  `u16` or `u32` constant. These numbers move with the game's builds, so each has one row in HOMES, which is held against the
  game's file, and is read by its name there. A mask in a comparison is no operand: `x & 0x400 != 0`. The packages of OUTSIDE
  read formats and tables that are not the game's.

Code from before a rule may keep what it has: `--against REF` compares each file that the working tree changes or adds since the
merge base with REF with the same file there, at its old name when it was renamed, and refuses more of a pattern than it had. A
base without a workspace.blood has nothing to compare with, and says so. `--count` prints each rule's total. Comments and texts
are never read as code. Exits 1 on any refusal.
"""
import argparse
import difflib
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import check_support
import source

RULES = ("test-clock", "fixed-token")
HOMES = {"pkg/game/values/fixed_tokens.blood", "pkg/game/values/modifier_keys.blood"}
OUTSIDE = re.compile(r"(?:blood/)?pkg/(?:codec|draw|game/text|glyph|guide|lua|shade|sys|ui|value|wgpu|widget|window|x86)/")
JS_TEST = re.compile(r"\.test\.(?:ts|tsx|mts|js|mjs|cjs)$")
PS_TEST = re.compile(r"\.tests\.ps1$", re.IGNORECASE)
JS_CLOCK = re.compile(r"\bset(?:Timeout|Interval)\s*\(")
PS_CLOCK = re.compile(r"\bStart-Sleep\b|::Sleep\s*\(", re.IGNORECASE)
CLOCK = re.compile(r"\bClock\.(?:sleep|now|wall)\b")
MADE_CLOCK = re.compile(r"\bClock\.(?:Test|Fixed)\b")
HEX = r"0x[0-9A-Fa-f_]+(?:_?[iu]\d+)?\b"
NUMBER = re.compile(r"0x([0-9A-Fa-f_]+?)(?:_?[iu]\d+)?\b")
COMPARED = re.compile(rf"[=!]=\s*(?:{HEX})|(?<![&|^+*/%-] )(?<![<>]{{2}} )(?<!\w){HEX}(?=\s*[=!]=)")
LISTED = re.compile(rf"\[\s*(?:{HEX}\s*,\s*)+{HEX}\s*,?\s*\]")
NAMED = re.compile(rf"\bconst\s+\w+\s*:\s*(?:u16|u32|\[\s*u(?:16|32)\s*;[^\]]*\])\s*=\s*(?:{HEX}|\[[\s,\w]*\])[ \t]*$", re.MULTILINE)
ARM = re.compile(r"(?m)(?:^|[,{])[^\n,{}]*=>")


def fixed_tokens(code, tests):
    """Where code outside tests writes a number that the game gives a keyword."""
    found = set()
    for pattern in (COMPARED, LISTED, NAMED, ARM):
        for place in pattern.finditer(code):
            for number in NUMBER.finditer(code, place.start(), place.end()):
                if 0x100 <= int(number[1].replace("_", "") or "0", 16) <= 0x7FFF and not source.within(tests, number.start()):
                    found.add(number.start())
    return sorted(found)


def matches(name, text):
    """{rule: [line, ...]} for a file, or nothing when no rule reads it."""
    if name.endswith(".blood"):
        code = source.mask(text)
        tests = [(0, len(text))] if source.is_test(name) else source.test_spans(text, code)
        clocks = [] if MADE_CLOCK.search(code) else [found.start() for found in CLOCK.finditer(code) if source.within(tests, found.start())]
        tokens = [] if name.removeprefix("blood/") in HOMES or OUTSIDE.match(name) or "0x" not in code else fixed_tokens(code, tests)
        return {"test-clock": [source.line_of(text, at) for at in clocks], "fixed-token": [source.line_of(text, at) for at in tokens]}
    pattern = JS_CLOCK if JS_TEST.search(name) else PS_CLOCK if PS_TEST.search(name) else None
    return {} if pattern is None else {"test-clock": [source.line_of(text, found.start()) for found in pattern.finditer(text)]}


def is_read(name):
    return name.endswith(".blood") or bool(JS_TEST.search(name) or PS_TEST.search(name))


def git(*arguments, check=True):
    done = subprocess.run(["git", *arguments], cwd=ROOT, capture_output=True)
    if done.returncode and check:
        sys.exit(f"git {' '.join(arguments)} failed: {done.stderr.decode(errors='replace').strip()}")
    return "" if done.returncode else done.stdout.decode("utf-8", errors="replace")


def changes(base):
    """[(old name or None, new name)] for the files that the working tree changes or adds since `base`."""
    snapshot = check_support.load_ci_snapshot(ROOT)
    if snapshot and snapshot.get("ratchet_base") == base and "name_status_M" in snapshot:
        entries, untracked = snapshot["name_status_M"], snapshot.get("untracked", ())
    else:
        entries = check_support.parse_name_status_entries(git("diff", "--name-status", "-M", "-z", base, "--"))
        untracked = [name for name in git("ls-files", "-z", "--others", "--exclude-standard").split("\0") if name]
    changed = [(None if status.startswith("A") else old, new) for status, old, new in entries if not status.startswith("D")]
    return [(old, new) for old, new in [*changed, *((None, name) for name in untracked)] if is_read(new)]


def added_lines(before, after):
    added = set()
    for tag, _, _, start, end in difflib.SequenceMatcher(None, before.splitlines(), after.splitlines(), autojunk=False).get_opcodes():
        if tag in ("replace", "insert"):
            added.update(range(start + 1, end + 1))
    return added


def grown(pairs, before, after):
    """A line for each file that has more of a pattern than it had. `before` and `after` give a file's text by its name."""
    lines = []
    for old, new in pairs:
        text, was = after(new), before(old) if old and is_read(old) else ""
        had = matches(old, was) if was else {}
        for rule, found in matches(new, text).items():
            if len(found) > len(had.get(rule, ())):
                fresh = sorted(set(found) & added_lines(was, text)) or found
                lines.append(f"{new}: {rule}: {len(had.get(rule, ()))} at the base, {len(found)} now; new at line {', '.join(map(str, fresh))}")
    return lines


def against(ref):
    base = git("merge-base", "HEAD", ref, check=False).strip()
    if not base:
        sys.exit(f"No merge base with {ref}: fetch it, or pass another --against.")
    if not git("ls-tree", "--name-only", base, "--", "workspace.blood", check=False).strip():
        print(f"{base[:10]} has no workspace.blood, so there is nothing to compare with.")
        return 0
    pairs = changes(base)
    held = check_support.git_cat_batch(ROOT, [f"{base}:{old}" for old, _ in pairs if old])
    lines = grown(pairs, lambda name: (held.get(f"{base}:{name}") or b"").decode("utf-8", errors="replace"),
                  lambda name: (ROOT / name).read_text(encoding="utf-8", errors="replace"))
    print("\n".join([*lines, "No new instances of refused patterns." if not lines else f"{len(lines)} file(s) add instances of a refused pattern; see `python tools/check-patterns.py --help`."]))
    return 1 if lines else 0


def count(root):
    totals = dict.fromkeys(RULES, 0)
    for path in sorted(path for folder in ("pkg", "apps", "tools") for path in (check_support.workspace(root) / folder).rglob("*") if is_read(path.name) and path.is_file()):
        for rule, lines in matches(path.relative_to(root).as_posix(), path.read_text(encoding="utf-8", errors="replace")).items():
            totals[rule] += len(lines)
    print("\n".join(f"{rule}: {total}" for rule, total in totals.items()))
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--against", metavar="REF", default="origin/main", help="refuse files with more instances than at the merge base with REF (default: %(default)s)")
    mode.add_argument("--count", action="store_true", help="print each rule's total")
    parser.add_argument("--root", type=Path, default=ROOT, help="with --count, another checkout")
    args = parser.parse_args(argv)
    return count(args.root.resolve()) if args.count else against(args.against)


if __name__ == "__main__":
    sys.exit(main())
