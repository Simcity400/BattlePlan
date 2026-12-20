"""Refuse technical text at the places the app draws ordinary labels (Python 3.11+).

usage: python tools/check-ui-copy.py [--root DIR]

A status names what happened and what to do; the cause a person can act on goes to its reason
(on hover or focus) and everything technical goes behind Details. So the label sinks below must
not be handed text that only a log should hold. In the files of SCANNED, outside test code, an
argument of a label sink is refused when it:

- formats with Debug (`{:?}`, `{x:?}`), which prints raw keys and type names;
- is or interpolates a cause (a value named in CAUSES, such as `why` or `error`), which puts a path
  or an OS message in the label;
- shows a path (`.display()`);
- joins an unbounded list (`.join(...)` without `shown_names`, which bounds it with +N);
- is a placeholder (PLACEHOLDERS).

The sinks are the text of a menu row or note, an egui label or heading, a status's title, quantity
or action, a sidebar note and a map HUD pill. A status's reason and details, a copy and a
diagnostics report are not sinks: they are where technical text belongs. Exits 1 naming the file,
line, sink and what was refused.

A reason a player reads (ADR 1397) is written in the game's terms. The crates of REASON_SCANNED
build the readings and their reasons, so there, outside test code, a sentence (a string literal
that starts with a capital or a placeholder and holds a space) is refused when it names an identifier: a CamelCase
word such as a table or type name, or a snake_case word such as a column key. A dataset's own
documentation (a `ColumnSpec::new`, `Descriptor` or `ParamSpec`, and a `key`, `missing`, `meaning`
or `title` field), an attribute, and the text of a panic, assertion, log line or `write!` are not
reasons and are not read.

The same sentences and labels, and those of the widget crates in WIDGET_SCANNED, may not carry the
recording's own vocabulary (VOCABULARY: a stretch, read (only) in part, partly read, between reads, a dataset,
an observation): missing data reads Not Recorded with its span. tools/ui-copy.allow lists the
sentences that still do, one `<file> <word>` per line, so a new one is refused and a listed one
that no longer appears fails as stale.

A widget says what the recording holds and nothing about what it lacks (owner, December 2026). In the
crates of DISCLAIMER_SCANNED, outside test code, a mechanism that put such words on a widget (BANNED: a
tooltip note, a foot's part or dash key, an empty state's or an ask's reason) and a label that said
them (BANNED_LABELS) are refused outright. A string literal holding disclaimer wording (DISCLAIMER) is
counted per file and refused when a file holds more than tools/ui-copy-disclaimers.json allows: the
recordings' reasons that no widget draws any longer still sit in those crates, and the count only
goes down.
"""
import argparse
import importlib.util
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("check_label_case", Path(__file__).resolve().parent / "check-label-case.py")
LABELS = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(LABELS)

SCANNED = ("crates/app-ui/src", "crates/app-shell/src/card_rows.rs", "crates/app-base/src", "crates/app-content/src", "crates/app-kit/src", "crates/app-render/src/map.rs", "crates/chrome-controls/src", "crates/viewer/src/app/hud.rs")
SINKS = {
    (".", "text"): (0,),
    (".", "label"): (0,),
    (".", "wrapped"): (0,),
    (".", "note"): (0,),
    (".", "said"): (0,),
    (".", "heading"): (0,),
    (".", "colored_label"): (1,),
    (".", "notice"): (1,),
    (".", "notice_row"): (2,),
    (".", "show_pill"): (0,),
    (".", "quantity"): (0,),
    (".", "action"): (0,),
    ("Status", "new"): (1,),
    ("Status", "failed"): (0,),
    ("LibLine", "Note"): (0,),
}
CAUSES = frozenset("why error err e refused refusal problem technical cause os_error".split())
PLACEHOLDERS = re.compile(r"\b(?:TODO|FIXME|XXX|TBD|lorem ipsum)\b|\?\?\?", re.IGNORECASE)
DEBUG = re.compile(r"\{[A-Za-z_0-9]*:[^}]*\?\}")
NAMED_ARG = re.compile(r"\{([A-Za-z_][A-Za-z_0-9]*)(?::[^}]*)?\}")
REASON_SCANNED = ("crates/catalogue-native/src", "crates/dataset/src", "crates/views/src", "crates/widget-models/src", "crates/recorder-forms/src")
REASON_CRATES = "native-"
NOT_REASONS = frozenset("panic unreachable todo unimplemented assert assert_eq assert_ne debug_assert debug_assert_eq expect write writeln println eprintln format_args log trace debug info warn error".split())
DOC_TYPES = frozenset({"ColumnSpec", "Descriptor", "ParamSpec"})
DOC_FIELDS = frozenset({"key", "missing", "meaning", "title"})
PLACEHOLDER = re.compile(r"\{[^{}]*\}")
IDENTIFIER = re.compile(r"\b(?:[A-Z][a-z0-9]+[A-Z][A-Za-z0-9]*|[a-z][a-z0-9]*_[a-z0-9_]+|[A-Z][A-Z0-9]*_[A-Z0-9_]+)\b")
VOCABULARY = re.compile(r"\b(?:stretch(?:es)?|read (?:only )?in part|(?:only )?partly read|between reads?|datasets?|observations?)\b", re.IGNORECASE)
WIDGET_SCANNED = ("crates/widget-data/src", "crates/widget-core/src", "crates/app-render/src/dashboard")
ALLOW = "tools/ui-copy.allow"

DISCLAIMER_SCANNED = ("crates/app-render/src/dashboard/page_read.rs", "crates/widget-", "crates/views/", "crates/native-", "crates/app-details/", "crates/app-details-ui/", "crates/viewer-game-windows/", "crates/viewer-window-host/", "crates/app-ui/src/table_menu.rs", "crates/app-ui/src/popovers.rs")
BANNED = re.compile(r"\b(?:part_not_recorded|part_reasons|NOT_RECORDED_KEY|said_scope|empty_because|none_because|nothing_because|shown_note|expand_note|end_why|hit_note|gives_reason|since_words)\b|\.because\(|\bTarget::Note\b|\bTooltip::new\([^;]*\)\s*\.note\(")
BANNED_LABELS = re.compile(r"Part Not Recorded|Parts Not Recorded|Name Not Recorded|Counted Since|Read In Part|Save Loaded|\u2014 Not Recorded|Columns Not Recorded|Hatching marks")
DISCLAIMER = re.compile(r"not recorded|could not be read|couldn\u2019t be read|withheld|lower bound|\bat least\b|is not shown|are not shown|cannot show|before the recorder|before recording|not read\b|unread|read only in part|was made before|not counted|recording missed|recording gap", re.IGNORECASE)
DASH_MARKS = ("\u2014", "\\u{2014}")
BASELINE = Path(__file__).resolve().parent / "ui-copy-disclaimers.json"


def scanned(root):
    for entry in SCANNED:
        path = root / entry
        files = [path] if path.is_file() else sorted(path.glob("**/*.rs"))
        for file in files:
            relative = file.relative_to(root)
            if LABELS.checked(relative):
                yield relative


def format_args(tokens, a, b):
    """(format string, argument names) of each format! call between a and b."""
    out = []
    for i in range(a, b - 3):
        if tokens[i][1] == "format" and tokens[i + 1][1] == "!" and tokens[i + 2][1] == "(" and tokens[i + 3][0] == "string":
            end = LABELS.closing(tokens, i + 2)
            parts = LABELS.items(tokens, i + 3, end)
            names = [tokens[x][1] for x, y in parts[1:] if y - x == 1 and tokens[x][0] == "ident"]
            out.append((tokens[i + 3][1], names))
    return out


def problems(tokens, a, b):
    """What an argument spanning tokens a..b hands a label sink that it should not."""
    found = []
    values = [t[1] for t in tokens[a:b]]
    bare = [v for v in values if v not in ("&", "*", ".", "(", ")", "clone", "as_str", "as_deref", "to_string", "to_owned", "unwrap_or_default")]
    if len(bare) == 1 and bare[0] in CAUSES:
        found.append(f"the cause {bare[0]!r}")
    for text, names in format_args(tokens, a, b):
        if DEBUG.search(text):
            found.append("Debug formatting")
        named = set(NAMED_ARG.findall(text)) | set(names)
        if named & CAUSES:
            found.append(f"the cause {sorted(named & CAUSES)[0]!r}")
    if "display" in values and any(values[k] == "." and values[k + 1] == "display" for k in range(len(values) - 1)):
        found.append("a path")
    if any(values[k] == "." and values[k + 1] == "join" for k in range(len(values) - 1)) and "shown_names" not in values:
        found.append("an unbounded joined list")
    for kind, value, _ in tokens[a:b]:
        if kind == "string" and PLACEHOLDERS.search(value):
            found.append(f"the placeholder {value!r}")
    return found


def refusals(text):
    """(line, sink, problem) for each label sink handed technical text, outside test items."""
    tokens = LABELS.lex(text)
    skip = LABELS.test_spans(text)
    out = []
    for i, (kind, value, offset) in enumerate(tokens):
        if kind != "ident" or i + 1 >= len(tokens) or tokens[i + 1][1] != "(" or any(x <= offset < y for x, y in skip):
            continue
        before = tokens[i - 1][1] if i else ""
        if before == "fn":
            continue
        owner = tokens[i - 2][1] if before == "::" and i >= 2 else "." if before == "." else None
        at = SINKS.get((owner, value))
        if not at:
            continue
        args = LABELS.items(tokens, i + 2, LABELS.closing(tokens, i + 1))
        for index in at:
            if index < len(args):
                for problem in problems(tokens, *args[index]):
                    out.append((text.count("\n", 0, offset) + 1, value, problem))
    return out


def reason_files(root):
    paths = [root / entry for entry in REASON_SCANNED]
    paths += sorted(path / "src" for path in (root / "crates").glob(Path(REASON_CRATES).name + "*") if path.is_dir())
    for path in paths:
        for file in sorted(path.glob("**/*.rs")):
            relative = file.relative_to(root)
            if LABELS.checked(relative):
                yield relative


def unread(tokens):
    """Token spans that hold no reason: dataset documentation, attributes and the text of panics,
    assertions, logs and writes."""
    out = []
    for i, (kind, value, _) in enumerate(tokens[:-1]):
        after = tokens[i + 1][1]
        if value == "#" and after == "[":
            out.append((i, LABELS.closing(tokens, i + 1)))
        elif kind != "ident":
            continue
        elif value in DOC_TYPES and after == "{":
            out.append((i, LABELS.closing(tokens, i + 1)))
        elif value in DOC_TYPES and after == "::" and i + 3 < len(tokens) and tokens[i + 3][1] == "(":
            out.append((i, LABELS.closing(tokens, i + 3)))
        elif value in DOC_FIELDS and after == ":" and i + 2 < len(tokens):
            out.append((i, i + 2))
        elif value in NOT_REASONS and after in ("!", "(") and tokens[i - 1][1] != "fn":
            at = i + 2 if after == "!" else i + 1
            if at < len(tokens) and tokens[at][1] in ("(", "[", "{"):
                out.append((i, LABELS.closing(tokens, at)))
    return out


def sentences(text):
    """(line, sentence) for each sentence or label (a string literal that starts with a capital or a
    placeholder and holds a space) outside documentation, panics and tests."""
    tokens = LABELS.lex(text)
    skip = LABELS.test_spans(text)
    spans = unread(tokens)
    for i, (kind, value, offset) in enumerate(tokens):
        if kind != "string" or " " not in value.strip() or not (value[:1].isupper() or value[:1] == "{"):
            continue
        if any(x <= offset < y for x, y in skip) or any(x <= i <= y for x, y in spans):
            continue
        yield text.count("\n", 0, offset) + 1, value


def reason_refusals(text):
    """(line, identifier, sentence) for each sentence outside documentation, panics and tests that
    names an identifier."""
    return [(line, found.group(), value) for line, value in sentences(text) if (found := IDENTIFIER.search(PLACEHOLDER.sub("", value)))]


def vocabulary_refusals(text):
    """(line, word, sentence) for each sentence or label that carries the recording's vocabulary."""
    return [(line, found.group().lower(), value) for line, value in sentences(text) if (found := VOCABULARY.search(PLACEHOLDER.sub("", value)))]


def allowed_vocabulary(root):
    path = root / ALLOW
    if not path.exists():
        return set()
    entries = (line.split("#", 1)[0].split() for line in path.read_text(encoding="utf-8").splitlines())
    return {(entry[0], entry[1].lower()) for entry in entries if len(entry) >= 2}


def vocabulary_scan(root):
    files = list(reason_files(root))
    for entry in WIDGET_SCANNED:
        files += [file.relative_to(root) for file in sorted((root / entry).glob("**/*.rs")) if LABELS.checked(file.relative_to(root))]
    allow = allowed_vocabulary(root)
    seen, lines = set(), []
    for relative in files:
        for line, word, _ in vocabulary_refusals((root / relative).read_text(encoding="utf-8")):
            key = (relative.as_posix(), word)
            seen.add(key)
            if key not in allow:
                lines.append(f"{relative.as_posix()}:{line}: user text says {word!r}, the recording's own word; say what is not recorded and when (ADR 1397)")
    lines += [f"{ALLOW}: stale entry {file} {word} matches no sentence" for file, word in sorted(allow - seen)]
    return lines


def reason_files(root):
    paths = [root / entry for entry in REASON_SCANNED]
    paths += sorted(path / "src" for path in (root / "crates").glob(REASON_CRATES + "*") if path.is_dir())
    for path in paths:
        for file in sorted(path.glob("**/*.rs")):
            relative = file.relative_to(root)
            if LABELS.checked(relative):
                yield relative


def reason_scan(root):
    lines = []
    for relative in reason_files(root):
        for line, word, _ in reason_refusals((root / relative).read_text(encoding="utf-8")):
            lines.append(f"{relative.as_posix()}:{line}: a reason names {word!r}; say it in the game's terms (ADR 1397)")
    return lines


def widget_files(root):
    for file in sorted((root / "crates").glob("*/src/**/*.rs")):
        relative = file.relative_to(root)
        if relative.as_posix().startswith(DISCLAIMER_SCANNED) and LABELS.checked(relative):
            yield relative


def disclaimers(text):
    """(banned, counted) for a file: each mechanism or label refused outright as (line, what), and the
    disclaimer literals counted, outside test code and the text of panics, assertions and logs."""
    tokens = LABELS.lex(text)
    skip = LABELS.test_spans(text)
    spans = unread(tokens)
    banned = []
    code = text
    for x, y in sorted(skip, reverse=True):
        code = code[:x] + "\n" * code.count("\n", x, y) + code[y:]
    for found in BANNED.finditer(code):
        banned.append((code.count("\n", 0, found.start()) + 1, found.group()))
    counted = 0
    for i, (kind, value, offset) in enumerate(tokens):
        if kind != "string" or any(x <= offset < y for x, y in skip) or any(x <= i <= y for x, y in spans):
            continue
        found = BANNED_LABELS.search(value)
        if found:
            banned.append((text.count("\n", 0, offset) + 1, found.group()))
        elif value in DASH_MARKS:
            banned.append((text.count("\n", 0, offset) + 1, "a dash as a missing value"))
        elif DISCLAIMER.search(value):
            counted += 1
    return banned, counted


def disclaimer_counts(root):
    out = {}
    for relative in widget_files(root):
        out[relative.as_posix()] = disclaimers((root / relative).read_text(encoding="utf-8"))
    return out


def disclaimer_scan(root, baseline):
    lines = []
    for path, (banned, counted) in disclaimer_counts(root).items():
        for line, what in banned:
            lines.append(f"{path}:{line}: {what!r} puts words about what the recording lacks on a widget; show the value or leave it blank")
        allowed = baseline.get(path, 0)
        if counted > allowed:
            lines.append(f"{path}: {counted} string(s) word what the recording lacks, more than the {allowed} allowed; a widget shows the value, a dash or nothing, never why")
    return lines


def scan(root):
    lines = []
    for relative in scanned(root):
        text = (root / relative).read_text(encoding="utf-8")
        for line, sink, problem in refusals(text):
            lines.append(f"{relative.as_posix()}:{line}: {sink} is handed {problem}; give it a status name and put the rest in its reason or behind Details")
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--write-baseline", action="store_true", help="record each file's disclaimer count as its allowance")
    args = parser.parse_args(argv)
    if args.write_baseline:
        counts = {path: counted for path, (_, counted) in disclaimer_counts(args.root).items() if counted}
        BASELINE.write_text(json.dumps(dict(sorted(counts.items())), indent=1) + "\n", encoding="utf-8")
        print(f"ui-copy: {sum(counts.values())} disclaimer string(s) in {len(counts)} file(s) recorded")
        return 0
    baseline = json.loads(BASELINE.read_text(encoding="utf-8")) if BASELINE.exists() else {}
    lines = scan(args.root) + reason_scan(args.root) + vocabulary_scan(args.root) + disclaimer_scan(args.root, baseline)
    for line in lines:
        print(line)
    if lines:
        print(f"ui-copy: {len(lines)} label(s) handed technical text")
        return 1
    print("ui-copy: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
