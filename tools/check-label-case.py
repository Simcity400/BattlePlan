"""Refuse a label in Title Case sites that starts a word in lowercase (Python 3.11+).

usage: python tools/check-label-case.py [--root DIR]

Titles, option labels and choices, view names, column heads, buttons and units are written in Title Case; longer messages
(explanations, errors, notices) and what a screen reader says are sentences and are not read here. Game names come from the
recording and never appear in these sites. Read are, outside tests:

- in the packages of SHOWN, the fields of FIELDS in every struct literal, but those of SENTENCES, each with its reason;
- there too, the arguments of CALLS, the functions that make an option, a sheet, a control or a notice out of its name;
- in facts, the label and unit of a `Column`. A column whose label is its key has none of its own.

A value is read through `.Some(..)`, `if`, `match` and `??`, and through a constant: one of the same file, or one that a single
file of the workspace defines by that name. A word is the text between spaces, slashes or hyphens, read from its first letter. It
passes when that letter is uppercase, or when the word, or the slashed unit it sits in ("km/h"), is in UNITS: every word is
capitalised, small words too ("Find A Country", "Number Of Ships"), but for the name of the game. KEPT are labels that the app has
always written otherwise. Exits 1 naming the file, line and label of each refusal.
"""
import argparse
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import check_support
import source

SCRIPT_DIGEST = check_support.script_digest(__file__, source.__file__)
UNITS = frozenset("eapm pp km/h h/s kn".split())
KEPT = frozenset(("Resistance by State", "Include all installed mods"))
GAME = re.compile(r"\bHearts of Iron IV\b")
SHOWN = frozenset("app dash media publish recorder settings tray ui views widget".split())
FIELDS = frozenset("category choose commit_label discard empty find header keep label measure placeholder readout_header reworks_label short status title unit".split())
SENTENCES = {
    ("Choices", "label"): "the key that a choice's own label stands under",
    ("CipherPart", "title"): "what a screen reader says of a cipher's mark",
    ("Confirm", "title"): "a question",
    ("Country", "choose"): "the sentence of a widget that waits for a country",
    ("IconButton", "label"): "what a screen reader says of a button without words",
    ("NumberFormat", "unit"): "what stands right behind a number, such as s",
    ("Pick", "title"): "what a window of the system asks for",
    ("Prompt", "title"): "a question",
    ("Spec", "label"): "what a screen reader says of a chart",
    ("ViewSwitch", "label"): "what a screen reader says of the switch between a widget's views",
    ("Written", "status"): "an answer to an agent",
}
CALLS = {
    ("", "a_button"): (0,), ("", "branch_losses_sheet"): (1,), ("", "choice_offer"): (1,), ("", "choice_option"): (1,), ("", "chosen_from"): (1,),
    ("", "failed_notice"): (0,), ("", "plain_button"): (1,), ("", "sheet_of"): (2, 3), ("", "split_option"): (0,), ("", "toggle"): (1,), ("", "toggle_offer"): (1,),
    ("", "toggle_option"): (1,), ("", "toggled"): (1,), ("", "warning"): (0,), (".", "card_button"): (3,), (".", "group"): (2,), (".", "link"): (2,), (".", "switch"): (2,),
    ("Notice", "failed"): (0,), ("Notice", "new"): (1,), ("Question", "of"): (0,),
}
CONSTANT = re.compile(r'(?m)^[ \t]*(?:pub |priv )?const ([A-Z][A-Z0-9_]*)\s*(?::\s*str\s*)?=\s*"')
WORD = re.compile(r"[^\s/-]+")
UNIT = re.compile(r"\S+")


def bare(word):
    return word.lstrip("(\"'\u201c\u2018[\u00ab").rstrip(".,:;)\"'\u201d\u2019]\u00bb?!\u2026").lower()


def written(value):
    """A text as it is shown, as far as the check needs it: a letter written as a number becomes that letter."""
    return re.sub(r"\\u\{([0-9A-Fa-f]+)\}", lambda found: chr(int(found[1], 16)), value)


def lowercase_word(label):
    """The first word of a label that breaks Title Case, or None."""
    for token in UNIT.findall(GAME.sub("", written(label))):
        if bare(token) in UNITS:
            continue
        for word in WORD.findall(token):
            letters = word.lstrip("(\"'\u201c\u2018[\u00ab")
            if letters and letters[0].isalpha() and not letters[0].isupper() and bare(word) not in UNITS:
                return word
    return None


def values(tokens, start, end):
    """The texts and constants that a value can be, as (text or None, name or None, place)."""
    out, held = [], []
    for at in range(start, end):
        kind, value, place = tokens[at]
        before = tokens[at - 1] if at > start else source.Token("sign", "", 0)
        after = tokens[at + 1].value if at + 1 < end else ""
        if kind == "sign" and value in source.OPEN:
            some = value == "(" and before.value == "Some" or value == "(" and before.kind == "sign" and before.value not in (")", "]", "}")
            block = value == "{" and not (before.kind == "word" and before.value[:1].isupper())
            held.append((some or block) and all(held))
        elif kind == "sign" and value in source.CLOSE:
            if held:
                held.pop()
        elif not all(held) or before.value in ("==", "!=", "|", "is") or after in ("=>", "|", "==", "!="):
            continue
        elif kind == "text":
            out.append((value, None, place))
        elif kind == "word" and value.isupper() and after not in ("(", "{", ".", "["):
            out.append((None, value, place))
    return out


def calls(tokens):
    """(owner, name, its arguments) for each call; the owner is "" for a plain name, a type, or "." for anything else."""
    for at, (kind, value, _) in enumerate(tokens[:-1]):
        if kind == "word" and tokens[at + 1].value == "(" and (not at or tokens[at - 1].value != "fn"):
            owner = "" if not at or tokens[at - 1].value != "." else tokens[at - 2].value if at > 1 and tokens[at - 2].value[:1].isupper() else "."
            yield owner, value, source.items(tokens, at + 2, source.closing(tokens, at + 1))


def sites(package, tokens):
    """(text or None, name or None, place, what the site is) for each value in a Title Case site."""
    out = []
    if package == "facts":
        columns = {}
        for kind, field, start, end in source.struct_fields(tokens):
            if kind == "Column" and field in ("key", "label", "unit"):
                found = values(tokens, start, end)
                if field == "key":
                    columns = {"key": [value for value, _, _ in found]}
                elif not (field == "label" and [value for value, _, _ in found] == columns.get("key")):
                    out += [(*value, f"Column {field}") for value in found]
        return out
    for kind, field, start, end in source.struct_fields(tokens):
        if field in FIELDS and (kind, field) not in SENTENCES:
            out += [(*value, f"{kind} {field}") for value in values(tokens, start, end)]
    for owner, name, arguments in calls(tokens):
        for index in CALLS.get((owner, name), ()):
            if index < len(arguments):
                out += [(*value, f"{name} label") for value in values(tokens, *arguments[index])]
    return out


def constants(text):
    """The texts that a file gives a name."""
    found = {}
    for constant in CONSTANT.finditer(text):
        token = next((token for token in source.lex(text[constant.end() - 1:text.find("\n", constant.end())]) if token.kind == "text"), None)
        if token:
            found[constant[1]] = token.value
    return found


def analysed(package, text):
    """What one file says, for the cache: its constants, and its sites as [line, site, label or None, constant's name or None]."""
    tests = source.test_spans(text)
    found = sites(package, source.lex(text)) if package in SHOWN or package == "facts" else []
    return [constants(text), [[source.line_of(text, place), site, label, name] for label, name, place, site in found if not source.within(tests, place)]]


def files(root):
    """(package, path, text) for every file of pkg/ and apps/ that ships."""
    tree = check_support.workspace(root)
    for part in ("pkg", "apps"):
        for path in sorted((tree / part).rglob("*.blood")):
            name = path.relative_to(tree).as_posix()
            if not source.is_test(name) and not name.startswith("apps/parity/") and path.name != "package.blood":
                yield name.split("/")[1], path.relative_to(root).as_posix(), path.read_text(encoding="utf-8")


def scan(root):
    read = [(package, name, text, check_support.content_digest(text)) for package, name, text in files(root)]
    found = {}
    with check_support.CheckCache(root) as cache:
        for package in sorted({package for package, *_ in read}):
            space = f"label_case:{SCRIPT_DIGEST}:{package if package in SHOWN or package == 'facts' else ''}"
            texts = {digest: text for own, _, text, digest in read if own == package}
            kept = cache.get_many(space, list(texts))
            new = {digest: analysed(package, text) for digest, text in texts.items() if digest not in kept}
            cache.put_many(space, new)
            found.update({(package, digest): answer for digest, answer in {**kept, **new}.items()})
    named = {}
    for package, _, _, digest in read:
        for name, value in found[package, digest][0].items():
            named.setdefault(name, set()).add(value)
    lines = []
    for package, path, _, digest in read:
        own, places = found[package, digest]
        for line, site, label, name in sorted(places, key=lambda place: place[0]):
            if label is None:
                label = own.get(name) or (next(iter(named[name])) if len(named.get(name, ())) == 1 else None)
            if label is not None and label not in KEPT and (word := lowercase_word(label)):
                lines.append(f"{path}:{line}: {site} {label!r}: {word!r} starts in lowercase; write it in Title Case")
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    lines = scan(parser.parse_args(argv).root.resolve())
    print("\n".join([*lines, f"label-case: {len(lines)} label(s) not in Title Case" if lines else "label-case: OK"]))
    return 1 if lines else 0


if __name__ == "__main__":
    sys.exit(main())
