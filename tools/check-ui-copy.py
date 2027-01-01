"""Refuse technical text at the places the app draws ordinary labels (Python 3.11+).

usage: python tools/check-ui-copy.py [--root DIR] [--write-baseline]

A status names what happened and what to do; the cause a person can act on goes to its reason (on hover or focus) and everything
technical goes behind Details. So the label sinks below must not be handed text that only a log should hold. In the packages of
DRAWN, outside tests, the text a menu `m` is told to write (SINKS), or a field that is a label (SINK_FIELDS), is refused when it:

- is or interpolates a cause (a value named in CAUSES, such as `why` or `error`), which puts a path or a message of the system
  in the label;
- shows a path (a value named in PATHS);
- joins a list without `shown_names`, which bounds it with +N;
- is a placeholder (PLACEHOLDERS).

A reason, details, a copy and a report for diagnosis are no sinks: they are where technical text belongs.

A reason a player reads (ADR 1397) is written in the game's terms. The packages of SAID build the readings and their reasons, so
there, outside tests, a sentence (a text that starts with a capital or a `${..}` and holds a space) is refused when it names an
identifier: a CamelCase word such as a table, or a snake_case word such as a column key. A dataset's own documentation (the
folder facts/all, a `Descriptor`, `Column` or `Param`, the fields of DOC_FIELDS and the functions that make a column), what is
wrong with a damaged file (`Refused`, `Invalid`) and the text of an assertion, a log line or a dead end are no reasons and are
not read, and neither are the files of UNREAD.

The same sentences may not carry the recording's own vocabulary (VOCABULARY: a stretch, read (only) in part, partly read, between
reads, a dataset, an observation): missing data reads Not Recorded with its span. tools/ui-copy.allow lists the sentences that
still do, one `<file> <word>` per line, so a new one is refused and a listed one that no longer appears fails as stale.

A widget says what the recording holds and nothing about what it lacks (owner, December 2026). In the packages of PICTURED a label
that says it (BANNED_LABELS) is refused outright, and texts holding such words (DISCLAIMER) are counted per file and refused when a
file holds more than tools/ui-copy-disclaimers.json allows: the count only goes down.
"""
import argparse
from functools import cache
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import check_support
import source

DRAWN = ("app", "map", "tray", "ui")
SAID = ("facts", "views", "widget")
PICTURED = ("dash", "views", "widget")
SINKS = {"label": 0, "note": 0, "said": 0, "text": 0, "wrapped": 0}
SINK_FIELDS = {("Heading", "title"), ("Notice", "title"), ("Row", "label"), ("Status", "action"), ("Status", "quantity"), ("Status", "title")}
CAUSES = frozenset("why error err refused refusal problem technical cause os_error".split())
PATHS = frozenset("path paths".split())
MENU = "m"
UNREAD = {"pkg/facts/world/lines.blood": "the reasons of the score's lines, which name the tables they wait for as the app always has"}
NOISE = frozenset("clone to_owned to_vec".split())
PLACEHOLDERS = re.compile(r"\b(?:TODO|FIXME|XXX|TBD|lorem ipsum)\b|\?\?\?", re.IGNORECASE)
NOT_REASONS = frozenset("assert dbg eprint eprintln panic print println unreachable write_err write_out".split())
DOC_TYPES = frozenset("Column Descriptor Invalid Param Refused".split())
DOC_FIELDS = frozenset("key meaning missing title".split())
DOC_CALL = re.compile(r"(?:\w+_)?(?:column|figure|text)")
OWN_NAMES = re.compile(r"\b(?:BattlePlan|GitHub|DirectX|JavaScript|[KMG]iB)\b")
IDENTIFIER = re.compile(r"\b(?:[A-Z][a-z0-9]+[A-Z][A-Za-z0-9]*|[a-z][a-z0-9]*_[a-z0-9_]+|[A-Z][A-Z0-9]*_[A-Z0-9_]+)\b")
VOCABULARY = re.compile(r"\b(?:stretch(?:es)?|read (?:only )?in part|(?:only )?partly read|between reads?|datasets?|observations?)\b", re.IGNORECASE)
ALLOW = "tools/ui-copy.allow"
BANNED_LABELS = re.compile(r"Part Not Recorded|Parts Not Recorded|Name Not Recorded|Counted Since|Read In Part|Save Loaded|\u2014 Not Recorded|Columns Not Recorded|Hatching marks")
DASHES = ("\u2014", "\\u{2014}")
DISCLAIMER = re.compile(r"not recorded|could not be read|couldn(?:\u2019|\\u\{2019\})t be read|withheld|lower bound|\bat least\b|is not shown|are not shown|cannot show|"
                        r"before the recorder|before recording|not read\b|unread|read only in part|was made before|not counted|recording missed|recording gap", re.IGNORECASE)
BASELINE = "tools/ui-copy-disclaimers.json"


def files(root, packages):
    """(path, text) for each file of these packages that ships."""
    tree = check_support.workspace(root)
    for package in packages:
        for path in sorted((tree / "pkg" / package).rglob("*.blood")):
            if not source.is_test(path.name) and path.name != "package.blood":
                yield path.relative_to(root).as_posix(), path.read_text(encoding="utf-8")


@cache
def read(text):
    """The tokens of a file and which of them stand in a test. Several scans ask for the same file."""
    tests = source.test_spans(text)
    tokens = source.lex(text)
    return tokens, [source.within(tests, token.at) for token in tokens] if tests else [False] * len(tokens)


def last_name(tokens, start, end):
    """The value that a plain expression names, `x.y.why` or `why.clone()`, else None."""
    said = " ".join(token.value if token.kind in ("word", "sign") else "?" for token in tokens[start:end])
    plain = re.fullmatch(r"(?:\w+ \. )*?(\w+)(?: \. \w+ \( \))*", said)
    return plain[1] if plain and all(word in NOISE for word in re.findall(r"(\w+) \( \)", said)) else None


def problems(tokens, start, end):
    """What a label is handed that it should not be."""
    found, shown = [], [last_name(tokens, start, end)]
    for at in range(start, end):
        kind, value, _ = tokens[at]
        if kind == "sign" and value == "${":
            shown.append(last_name(tokens, at + 1, source.closing(tokens, at)))
        elif kind == "text" and PLACEHOLDERS.search(value):
            found.append(f"the placeholder {value!r}")
    found += [f"the cause {name!r}" for name in shown if name in CAUSES] + [f"the path {name!r}" for name in shown if name in PATHS]
    said = " ".join(token.value for token in tokens[start:end] if token.kind != "text")
    if ". join (" in said and "shown_names" not in said:
        found.append("an unbounded joined list")
    return list(dict.fromkeys(found))


def refusals(text):
    """(line, sink, problem) for each label sink that is handed technical text."""
    tokens, tested = read(text)
    out = []
    for at, (kind, value, place) in enumerate(tokens[:-2]):
        if kind != "word" or tested[at] or not at:
            continue
        before, after = tokens[at - 1].value, tokens[at + 1].value
        if after == "(" and before == "." and tokens[at - 2].value == MENU and value in SINKS:
            arguments = source.items(tokens, at + 2, source.closing(tokens, at + 1))
            spans = arguments[SINKS[value]:SINKS[value] + 1]
        elif after == "{" and value[:1].isupper() and any(name == value for name, _ in SINK_FIELDS):
            spans = [(first + 2, end) for first, end in source.items(tokens, at + 2, source.closing(tokens, at + 1))
                     if end - first > 2 and tokens[first + 1].value == ":" and (value, tokens[first].value) in SINK_FIELDS]
        else:
            continue
        out += [(source.line_of(text, place), value, problem) for start, end in spans for problem in problems(tokens, start, end)]
    return out


@cache
def sentences(text):
    """(line, sentence) for each sentence outside documentation, dead ends and tests."""
    return list(spoken(text))


def spoken(text):
    tokens, tested = read(text)
    skipped = 0
    for at, (kind, value, place) in enumerate(tokens):
        if at < skipped:
            continue
        after = tokens[at + 1].value if at + 1 < len(tokens) else ""
        if kind == "word" and (after == "{" and value in DOC_TYPES or after == "(" and (value in NOT_REASONS or DOC_CALL.fullmatch(value) and tokens[at - 1].value != ".")):
            skipped = source.closing(tokens, at + 1)
        elif kind == "word" and value == "assert":
            skipped = next((index for index in range(at, len(tokens)) if text.count("\n", place, tokens[index].at)), len(tokens))
        elif kind == "text" and not tested[at] and " " in value.strip() and (value[:1].isupper() or value.startswith("${}")):
            if not (at > 1 and tokens[at - 1].value == ":" and tokens[at - 2].value in DOC_FIELDS):
                yield source.line_of(text, place), value


def read_reasons(root):
    """(path, text) for each file whose sentences a player may read."""
    return ((name, text) for name, text in files(root, SAID) if "pkg/facts/all/" not in name and not any(name.endswith(unread) for unread in UNREAD))


def reason_scan(root):
    lines = []
    for name, text in read_reasons(root):
        lines += [f"{name}:{line}: a reason names {found[0]!r}; say it in the game's terms (ADR 1397)"
                  for line, value in sentences(text) if (found := IDENTIFIER.search(OWN_NAMES.sub("", value.replace("${}", " "))))]
    return lines


def vocabulary_scan(root):
    path = root / ALLOW
    entries = [line.split("#", 1)[0].split() for line in path.read_text(encoding="utf-8").splitlines()] if path.is_file() else []
    allowed, seen, lines = {(entry[0], entry[1].lower()) for entry in entries if len(entry) > 1}, set(), []
    for name, text in read_reasons(root):
        for line, value in sentences(text):
            if found := VOCABULARY.search(value.replace("${}", " ")):
                word = found[0].lower().split()[-1]
                seen.add((name, word))
                if (name, word) not in allowed:
                    lines.append(f"{name}:{line}: user text says {found[0].lower()!r}, the recording's own word; say what is not recorded and when (ADR 1397)")
    return lines + [f"{ALLOW}: stale entry {name} {word} matches no sentence" for name, word in sorted(allowed - seen)]


def disclaimers(text):
    """(banned, counted) for a file: each label refused outright as (line, what), and how many texts say what is missing."""
    tokens, tested = read(text)
    banned, counted = [], 0
    for (kind, value, place), test in zip(tokens, tested):
        if kind != "text" or test:
            continue
        if found := BANNED_LABELS.search(value):
            banned.append((source.line_of(text, place), found[0]))
        elif value in DASHES:
            banned.append((source.line_of(text, place), "a dash as a missing value"))
        elif DISCLAIMER.search(value):
            counted += 1
    return banned, counted


def disclaimer_scan(root, baseline):
    lines = []
    for name, text in files(root, PICTURED):
        banned, counted = disclaimers(text)
        lines += [f"{name}:{line}: {what!r} puts words about what the recording lacks on a widget; show the value or leave it blank" for line, what in banned]
        if counted > baseline.get(name, 0):
            lines.append(f"{name}: {counted} text(s) word what the recording lacks, more than the {baseline.get(name, 0)} allowed; a widget shows the value or nothing, never why")
    return lines


def scan(root):
    return [f"{name}:{line}: {sink} is handed {problem}; give it a status name and put the rest in its reason or behind Details"
            for name, text in files(root, DRAWN) for line, sink, problem in refusals(text)]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--write-baseline", action="store_true", help="take each file's count of disclaimers as what it may hold")
    args = parser.parse_args(argv)
    root = args.root.resolve()
    if args.write_baseline:
        counts = {name: counted for name, text in files(root, PICTURED) if (counted := disclaimers(text)[1])}
        (root / BASELINE).write_text(json.dumps(dict(sorted(counts.items())), indent=1) + "\n", encoding="utf-8", newline="\n")
        print(f"ui-copy: {sum(counts.values())} text(s) in {len(counts)} file(s) recorded")
        return 0
    baseline = json.loads((root / BASELINE).read_text(encoding="utf-8")) if (root / BASELINE).is_file() else {}
    lines = scan(root) + reason_scan(root) + vocabulary_scan(root) + disclaimer_scan(root, baseline)
    print("\n".join([*lines, f"ui-copy: {len(lines)} text(s) refused" if lines else "ui-copy: OK"]))
    return 1 if lines else 0


if __name__ == "__main__":
    sys.exit(main())
