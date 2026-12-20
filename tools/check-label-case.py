"""Refuse a label in Title Case sites that starts a word in lowercase (Python 3.11+).

usage: python tools/check-label-case.py [--root DIR]

Titles, option labels and choices, view names, column heads and units are written in Title Case;
longer messages (explanations, errors, notices) are sentences and are not read here. Game names
come from the recording and never appear in these sites.

The sites read, in every crates/**/*.rs outside test code (tests/ and benches/ folders, tests.rs,
*_tests.rs and items behind #[cfg(test)]):

- the `label` of an `OptionSpec`, the `title` and `label` of a `View` and the `title` of a
  `StaticPreset` struct literal;
- each choice label, the second item of the `(key, label)` pairs of an `OptionKind::Choice` or
  `Plain::Choice` and of `between(...)`;
- the `.label(...)` and `.unit(...)` of a chain that starts at `ColumnSpec::new(...)`;
- the `label` and `title` of a struct literal whose struct the same file declares, as a table
  of column definitions does;
- the `label` and `title` argument of each call to a `const fn` the same file declares, as a
  helper that builds a column or an option does;
- the `find` field of a `Choices` literal, the `title` of an `EmptyState`, the search label and
  placeholder of a `PickerConfig`, the `discard` and `keep` buttons of a leave `Prompt` (whose
  question title is a sentence), and every `commit_label` field;
- in the crates that build what the user sees (`native-*`, `views`, `app-shell`, `app-ui`), the label
  argument of the calls in CALLS (table columns, card sections and figures, butterfly sides,
  buttons, menu items, picker entries, search fields and the placeholder of a menu field, the head
  of a catalogue card's match line, a table's counted end note, a widget's empty state, a breakdown
  part's name (a `PartSpec` or a `Part::named`), and a short label of two to five words the app itself writes into a cell with
  `known_text` or `template::known`, never a key or a sentence) and of every
  `.unit(...)`, the `empty` state of a `TableLook`, and the name a `WidgetInfo::labeled` gives a
  button; in the crates of TABLES also a status's `.action(...)` and `.quantity(...)`;
- in every crate, the status names of ALWAYS: the title of a `Status::new` or `Status::failed`, the
  title and action of a `status::failure`, and the text of a map HUD `show_pill`;
- in the crates of CRATE_CALLS, the label argument of that crate's own calls: the tray app's
  buttons, groups, headings, settings rows and switches, and the title of each notice it shows
  (`Notice::failed`, `warning`, `of` and `new`), whose failed operation leads in Title Case;
- in the crates of TABLES (the app's settings, map gear and menus), every label table: each
  string at the one `&str` place of a `const` typed as a list of tuples, such as
  `&[(Switch, &str)]` or `&[(&str, &[Item])]`, and of a tuple-list field of a struct literal
  whose struct the same file declares, and the `label` and `title` of such a literal even when the
  declaration marks those fields `pub`, as the map gear's switch, part, sound and quality tables
  and its `Item { label }` rows are. Elsewhere a `&str` in a tuple is as often a key.

A label written as a string (or as a string made owned with `.into()`, `.to_owned()` or
`.to_string()`) is read; one written as a constant is read when the same file defines
that constant as a string or a list of pairs, when its `crate::` path names the module of the same
crate that defines it as a string, or when exactly one checked file defines a string constant of
that name. A word is the text between spaces, slashes or hyphens, read from its first letter.
It passes when that letter is uppercase or when it, or the whole slashed unit it sits in
("km/h"), is a known unit (UNITS): every word is
capitalised, small words too ("Find A Country", "Number Of Ships"). Exits 1 naming the file, line
and label of each refusal.

PENDING names files another change is rebuilding, with the reason; they are not read until it
lands. A listed file with nothing to refuse fails until it is removed from the list.
"""
import argparse
import re
import sys
from pathlib import Path

_TOOLS = str(Path(__file__).resolve().parent)
if _TOOLS not in sys.path:
    sys.path.insert(0, _TOOLS)
import check_support

ROOT = Path(__file__).resolve().parents[1]
SCRIPT_DIGEST = check_support.script_digest(__file__)
UNITS = frozenset("eapm pp km/h kn".split())
FIELDS = {
    "OptionSpec": ("label",),
    "View": ("title", "label"),
    "StaticPreset": ("title",),
    "Choices": ("find",),
    "EmptyState": ("title",),
    "PickerConfig": ("search_label", "search_placeholder"),
    "TableLook": ("empty",),
    "Prompt": ("discard", "keep"),
}
ANY_FIELDS = frozenset(("commit_label",))
CALLS = {
    ("Column", "new"): (1,),
    ("Named", "button"): (0,),
    (None, "unset_entry"): (0,),
    (None, "butterfly"): (1, 2),
    (None, "section"): (1,),
    (None, "figure"): (1,),
    (None, "stock"): (1,),
    (None, "unit"): (0,),
    (".", "counted"): (1, 2),
    (".", "search"): (2, 3),
    (".", "button_as"): (4,),
    (None, "matched_line"): (0,),
    ("MenuItem", "new"): (0,),
    (".", "field"): (3,),
    (".", "field_with"): (3,),
    (".", "empty"): (0,),
    ("PartSpec", "new"): (1,),
    ("Part", "named"): (2,),
    (None, "known_text"): (0,),
    ("template", "known"): (0,),
}
CRATE_CALLS = {
    "recorder-app": {
        ("kit", "button"): (3,),
        (".", "button"): (2,),
        ("kit", "group"): (2,),
        ("kit", "heading"): (2,),
        (".", "top"): (2,),
        (".", "switch"): (1,),
        (".", "row"): (1,),
        ("Notice", "new"): (1,),
        ("Notice", "failed"): (0,),
        ("Notice", "warning"): (0,),
        ("Notice", "of"): (0,),
    },
}
STATUS_CALLS = {(".", "action"): (0,), (".", "quantity"): (0,)}
ALWAYS = {
    ("Status", "new"): (1,),
    ("Status", "failed"): (0,),
    ("status", "failure"): (0, 1),
    (".", "show_pill"): (0,),
}
CELL_WORDS = frozenset(("known_text label", "known label"))
NAMED_WHEN = {("WidgetInfo", "labeled"): (2, "Button")}
PENDING = {}
TABLES = frozenset(("app-ui",))
NAMED = frozenset(("label", "title"))
OWNED = ("into", "to_owned", "to_string")
SITE = re.compile(r"\bStatus\s*::\s*(?:new|failed)\b|\bstatus\s*::\s*failure\b|\.(?:show_pill|action|quantity)\s*\(|\bWidgetInfo\s*::\s*labeled\b|&\s*\[\s*\(|\b(?:OptionSpec|View|StaticPreset|Choices)\s*\{|::\s*Choice\s*\{|\bbetween\s*\(|\bColumnSpec\s*::\s*new\b|\bstruct\s+\w+\s*\{|\bconst\s+fn\b|\bcommit_label\b|\bColumn\s*::\s*new\b|\bNamed\s*::\s*button\b|\b(?:unset_entry|butterfly|section|figure|stock|unit|counted)\s*\(|\bMenuItem\s*::\s*new\b|\b(?:EmptyState|PickerConfig)\s*\{|\.field(?:_with)?\s*\(|\bPartSpec\s*::\s*new\b|\bPart\s*::\s*named\b|\bknown_text\s*\(|\btemplate\s*::\s*known\s*\(")
CHOICE_OWNERS = ("OptionKind", "Plain")
CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
WORD = re.compile(r"[^\s/-]+")
UNIT = re.compile(r"\S+")
OPEN = {"(": ")", "[": "]", "{": "}"}
CLOSE = frozenset(OPEN.values())
LEX_RE = re.compile(
    r'//[^\n]*|/\*|b?r(#*)"|b?"|\'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\\'\n])\'|\'\w*|[^\W\d]\w*|::|[^\s]'
)
LEX_BLOCK = re.compile(r"/\*|\*/")
LEX_STRING_END = check_support.RUST_STRING_END
CONST_STR_HINT = re.compile(
    r'\b(?:const|static)\s+[^\W\d]\w*[^;={}]*=\s*(?://[^\n]*\s*|/\*.*?\*/\s*)*(?:b?r#*)?"',
    re.DOTALL,
)
NON_PRODUCT_SITE_HINT = re.compile(
    r"\b(?:OptionSpec|View|StaticPreset|Choices|EmptyState|PickerConfig|TableLook|Choice|between|ColumnSpec|commit_label|label|title)\b"
)


def lex(text):
    """(kind, value, offset) for each identifier, string literal and punctuation; comments are skipped."""
    out = []
    pos = 0
    length = len(text)
    search_token = LEX_RE.search
    find = text.find
    string_end = LEX_STRING_END.match
    block_iter = LEX_BLOCK.finditer
    while (m := search_token(text, pos)) is not None:
        start = m.start()
        tok = m.group()
        end = m.end()
        first = tok[0]
        if first == "'" or tok.startswith("//"):
            pos = end
        elif tok == "/*":
            depth = 0
            close_pos = length
            for edge in block_iter(text, start):
                depth += 1 if edge.group() == "/*" else -1
                if not depth:
                    close_pos = edge.end()
                    break
            pos = close_pos
        elif m.group(1) is not None:
            if start > 0 and (text[start - 1].isalnum() or text[start - 1] == "_"):
                prefix_end = end - 1 - len(m.group(1))
                out.append(("ident", text[start:prefix_end], start))
                pos = prefix_end
                continue
            close = '"' + m.group(1)
            body_end = find(close, end)
            if body_end < 0:
                out.append(("string", text[end:length], start))
                pos = length
            else:
                out.append(("string", text[end:body_end], start))
                pos = body_end + len(close)
        elif tok == '"' or tok == 'b"':
            if tok == 'b"' and start > 0 and text[start - 1].isalnum():
                out.append(("ident", "b", start))
                pos = start + 1
                continue
            rest = string_end(text, end)
            if rest is None:
                out.append(("string", text[end:length], start))
                pos = length
            else:
                out.append(("string", text[end:rest.end() - 1], start))
                pos = rest.end()
        elif tok == "::":
            out.append(("punct", "::", start))
            pos = end
        elif first.isalpha() or first == "_":
            out.append(("ident", tok, start))
            pos = end
        else:
            out.append(("punct", tok, start))
            pos = end
    return out


def test_spans(text):
    """Byte spans of items behind #[cfg(test)]."""
    spans = []
    for m in CFG_TEST.finditer(text):
        i, depth = m.end(), 0
        while i < len(text):
            ch = text[i]
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                if depth == 0:
                    i += 1
                    break
            elif ch == ";" and depth == 0:
                i += 1
                break
            i += 1
        spans.append((m.start(), i))
    return spans


def closing(tokens, i):
    """The index of the bracket that closes the one at i."""
    depth = 0
    for j in range(i, len(tokens)):
        kind, value, _ = tokens[j]
        if kind != "punct":
            continue
        if value in OPEN:
            depth += 1
        elif value in CLOSE:
            depth -= 1
            if depth == 0:
                return j
    return len(tokens) - 1


def items(tokens, start, end):
    """The comma-separated items between start and end (exclusive), as token index ranges."""
    out, depth, first = [], 0, start
    for j in range(start, end):
        kind, value, _ = tokens[j]
        if kind == "punct" and value in OPEN:
            depth += 1
        elif kind == "punct" and value in CLOSE:
            depth -= 1
        elif kind == "punct" and value == "," and depth == 0:
            out.append((first, j))
            first = j + 1
    if first < end:
        out.append((first, end))
    return out


def constants(tokens):
    """Each `const NAME: ... = <value>;` in the file, as its value's token range."""
    out = {}
    for i, (kind, value, _) in enumerate(tokens):
        if kind != "ident" or value not in ("const", "static") or i + 2 >= len(tokens) or tokens[i + 1][0] != "ident":
            continue
        name, j, depth = tokens[i + 1][1], i + 2, 0
        while j < len(tokens) and not (tokens[j][1] == "=" and depth == 0):
            if tokens[j][1] in OPEN:
                depth += 1
            elif tokens[j][1] in CLOSE:
                depth -= 1
            elif tokens[j][1] == ";" and depth == 0:
                break
            j += 1
        if j >= len(tokens) or tokens[j][1] != "=":
            continue
        k, depth = j + 1, 0
        while k < len(tokens) and not (tokens[k][1] == ";" and depth == 0):
            if tokens[k][1] in OPEN:
                depth += 1
            elif tokens[k][1] in CLOSE:
                depth -= 1
            k += 1
        out.setdefault(name, (j + 1, k))
    return out


SHARED = {}
MODULES = {}
CRATE = [None]


def module_of(relative):
    """(crate, module path) of a checked file: crates/app-shell/src/frame/layout.rs is
    ("app-shell", ("frame", "layout")); lib.rs and mod.rs name their folder."""
    parts = relative.parts
    if len(parts) < 4 or parts[2] != "src":
        return None
    inner = [*parts[3:-1], relative.stem]
    if inner[-1] in ("lib", "main", "mod"):
        inner.pop()
    return parts[1], tuple(inner)


def _string_constants_from_tokens(tokens):
    return {name: tokens[a][1] for name, (a, b) in constants(tokens).items() if b - a == 1 and tokens[a][0] == "string"}


def _file_string_constants(text):
    if ('"' not in text) or ("const" not in text and "static" not in text):
        return {}
    return _string_constants_from_tokens(lex(text))


def module_constants(paths, root):
    """The string constants of each checked file, by (crate, module path)."""
    out = {}
    for path in paths:
        at = module_of(path.relative_to(root))
        if at is None:
            continue
        found = _file_string_constants(path.read_text(encoding="utf-8"))
        if found:
            out[at] = found
    return out


def shared_constants(texts):
    """The string constants defined by name in exactly one of the texts."""
    found = {}
    for text in texts:
        for name, value in _file_string_constants(text).items():
            found.setdefault(name, []).append(value)
    return {name: values[0] for name, values in found.items() if len(values) == 1}


_COLLECT_EXT = None


def strings(tokens, span, consts, seen=()):
    """The string a value is: a literal, a constant this file defines as one, or a constant (by
    name or path) that exactly one checked file defines as one."""
    a, b = span
    if b - a == 1 and tokens[a][0] == "string":
        return [tokens[a]]
    if b - a == 5 and tokens[a][0] == "string" and [t[1] for t in tokens[a + 1:b]] in ([".", name, "(", ")"] for name in OWNED):
        return [tokens[a]]
    path = tokens[a:b]
    if path and len(path) % 2 == 1 and all(t[0] == "ident" if k % 2 == 0 else t[1] == "::" for k, t in enumerate(path)):
        name = path[-1][1]
        if len(path) == 1 and name in consts and name not in seen:
            return strings(tokens, consts[name], consts, (*seen, name))
        if _COLLECT_EXT is not None:
            return [("ext", tuple(t[1] for t in path[::2]), path[-1][2], name in consts)]
        if len(path) > 1 and path[0][1] == "crate" and CRATE[0] is not None:
            module = tuple(t[1] for t in path[2:-1:2])
            found = MODULES.get((CRATE[0], module), {}).get(name)
            if found is not None:
                return [("string", found, path[-1][2])]
        if name in SHARED and (len(path) > 1 or name not in consts):
            return [("string", SHARED[name], path[-1][2])]
    return []


def pair_labels(tokens, span, consts, seen=()):
    """The labels of a `&[(key, label), ...]` value, following a constant this file defines."""
    a, b = span
    if b - a == 1 and tokens[a][0] == "ident" and tokens[a][1] in consts and tokens[a][1] not in seen:
        return pair_labels(tokens, consts[tokens[a][1]], consts, (*seen, tokens[a][1]))
    while a < b and tokens[a][1] == "&":
        a += 1
    if a >= b or tokens[a][1] != "[":
        return []
    out = []
    for x, y in items(tokens, a + 1, closing(tokens, a)):
        if tokens[x][1] != "(":
            continue
        parts = items(tokens, x + 1, closing(tokens, x))
        if len(parts) == 2:
            out += strings(tokens, parts[1], consts)
    return out


def fields(tokens, brace):
    """Each `name: value` of the struct literal whose brace is at index brace."""
    out = {}
    for a, b in items(tokens, brace + 1, closing(tokens, brace)):
        if b - a >= 3 and tokens[a][0] == "ident" and tokens[a + 1][1] == ":":
            out[tokens[a][1]] = (a + 2, b)
    return out


def declared(tokens, brace):
    """Each `name: type` of the struct declaration whose brace is at index brace, past any
    `pub` or `pub(...)`."""
    out = {}
    for a, b in items(tokens, brace + 1, closing(tokens, brace)):
        if a < b and tokens[a][1] == "pub":
            a += 1
            if a < b and tokens[a][1] == "(":
                a = closing(tokens, a) + 1
        if b - a >= 3 and tokens[a][0] == "ident" and tokens[a + 1][1] == ":":
            out[tokens[a][1]] = (a + 2, b)
    return out


def text_places(tokens, span):
    """The one tuple place typed `&str` in a type written `&[(A, B, ...)]`, outermost list only;
    a tuple with two text places pairs a key with its label, which the choice sites read."""
    a, b = span
    while a < b and tokens[a][1] == "&":
        a += 1
    if a + 1 >= b or tokens[a][1] != "[" or tokens[a + 1][1] != "(":
        return ()
    parts = items(tokens, a + 2, closing(tokens, a + 1))
    places = tuple(k for k, (x, y) in enumerate(parts) if y - x == 2 and tokens[x][1] == "&" and tokens[x + 1][1] == "str")
    return places if len(places) == 1 else ()


def table_labels(tokens, span, places, consts, seen=()):
    """The strings at the given tuple places of a `&[(...), ...]` value."""
    a, b = span
    if b - a == 1 and tokens[a][0] == "ident" and tokens[a][1] in consts and tokens[a][1] not in seen:
        return table_labels(tokens, consts[tokens[a][1]], places, consts, (*seen, tokens[a][1]))
    while a < b and tokens[a][1] == "&":
        a += 1
    if a >= b or tokens[a][1] != "[":
        return []
    out = []
    for x, _ in items(tokens, a + 1, closing(tokens, a)):
        if tokens[x][1] != "(":
            continue
        parts = items(tokens, x + 1, closing(tokens, x))
        out += [t for place in places if place < len(parts) for t in strings(tokens, parts[place], consts)]
    return out


def typed_constants(tokens):
    """Each `const NAME: <type> = <value>;` in the file, as (type range, value range)."""
    out = {}
    for name, (a, b) in constants(tokens).items():
        if name == "fn":
            continue
        i = a - 2
        while i > 0 and tokens[i][1] != ":":
            i -= 1
        out[name] = ((i + 1, a - 1), (a, b))
    return out


def labelled(tokens, tables=False):
    """The structs this file declares with a label or title field (public fields too where it
    holds label tables), and the label or title parameter positions of the const fns it declares."""
    structs, makers = {}, {}
    for i, (kind, value, _) in enumerate(tokens):
        if kind != "ident" or i + 2 >= len(tokens) or tokens[i + 1][0] != "ident":
            continue
        if value == "struct" and tokens[i + 2][1] == "{":
            names = NAMED.intersection(declared(tokens, i + 2) if tables else fields(tokens, i + 2))
            if names:
                structs[tokens[i + 1][1]] = names
        elif value == "fn" and i and tokens[i - 1][1] == "const" and tokens[i + 2][1] == "(":
            params = items(tokens, i + 3, closing(tokens, i + 2))
            at = {tokens[a][1]: index for index, (a, _) in enumerate(params) if tokens[a][1] in NAMED}
            if at:
                makers[tokens[i + 1][1]] = at
    return structs, makers


def tables(tokens):
    """(token, site) for each label in a label table: a const typed as a list of tuples with
    `&str` places, and a tuple-list field of a struct literal whose struct this file declares."""
    consts = constants(tokens)
    out = []
    for name, (kind, value) in typed_constants(tokens).items():
        places = text_places(tokens, kind)
        if places:
            out += [(t, f"{name} table") for t in table_labels(tokens, value, places, consts)]
    shapes = {}
    for i, (kind, value, _) in enumerate(tokens):
        if kind == "ident" and value == "struct" and i + 2 < len(tokens) and tokens[i + 1][0] == "ident" and tokens[i + 2][1] == "{":
            typed = {field: text_places(tokens, span) for field, span in declared(tokens, i + 2).items()}
            typed = {field: places for field, places in typed.items() if places}
            if typed:
                shapes[tokens[i + 1][1]] = typed
    for i, (kind, value, _) in enumerate(tokens):
        before = tokens[i - 1][1] if i else ""
        if kind == "ident" and value in shapes and i + 1 < len(tokens) and tokens[i + 1][1] == "{" and before not in ("struct", "enum", "impl", "for", "union", "trait"):
            for field, span in fields(tokens, i + 1).items():
                if field in shapes[value]:
                    out += [(t, f"{value} {field}") for t in table_labels(tokens, span, shapes[value][field], consts)]
    return out


def cell_word(text):
    """Whether a text the app writes into a cell is a short label (two to five words, no full stop)
    rather than a key (one lowercase word) or a sentence."""
    return 2 <= len(text.split()) <= 5 and "." not in text


def sites(tokens, calls=True, tables_too=False):
    """(token, site) for each label string in a Title Case site; the CALLS sites are read only
    when calls is set, and the label tables only when tables_too is."""
    consts = constants(tokens)
    structs, makers = labelled(tokens, tables_too)
    out = []
    for i, (kind, value, _) in enumerate(tokens):
        if kind != "ident" or i + 1 >= len(tokens):
            continue
        before = tokens[i - 1][1] if i else ""
        after = tokens[i + 1][1]
        if value in ANY_FIELDS and after == ":" and before in ("{", ","):
            end = i + 2
            depth = 0
            while end < len(tokens) and not (depth == 0 and tokens[end][1] in (",", "}")):
                if tokens[end][1] in OPEN:
                    depth += 1
                elif tokens[end][1] in CLOSE:
                    depth -= 1
                end += 1
            out += [(t, value) for t in strings(tokens, (i + 2, end), consts)]
            continue
        if after == "(" and before != "fn":
            owner = tokens[i - 2][1] if before == "::" and i >= 2 else "." if before == "." else None
            at = ALWAYS.get((owner, value), ())
            if calls:
                at = (*at, *(CALLS.get((owner, value)) or CALLS.get((None, value)) or CRATE_CALLS.get(CRATE[0], {}).get((owner, value)) or ()))
            if tables_too:
                at = (*at, *STATUS_CALLS.get((owner, value), ()))
            when = NAMED_WHEN.get((owner, value)) if calls else None
            if at or when:
                args = items(tokens, i + 2, closing(tokens, i + 1))
                for index in at:
                    if index < len(args):
                        out += [(t, f"{value} label") for t in strings(tokens, args[index], consts)]
                if when and args and when[0] < len(args) and any(t[1] == when[1] for t in tokens[args[0][0]:args[0][1]]):
                    out += [(t, f"{value} name") for t in strings(tokens, args[when[0]], consts)]
        if after == "{" and before not in ("struct", "enum", "impl", "for", "union", "trait"):
            if value in FIELDS or value in structs:
                for name, span in fields(tokens, i + 1).items():
                    if name in FIELDS.get(value, ()) or name in structs.get(value, ()):
                        out += [(t, f"{value} {name}") for t in strings(tokens, span, consts)]
            elif value == "Choice" and before == "::" and i >= 2 and tokens[i - 2][1] in CHOICE_OWNERS:
                span = fields(tokens, i + 1).get("choices")
                if span:
                    out += [(t, "choice label") for t in pair_labels(tokens, span, consts)]
        elif value in makers and after == "(" and before != "fn":
            args = items(tokens, i + 2, closing(tokens, i + 1))
            for name, index in makers[value].items():
                if index < len(args):
                    out += [(t, f"{value} {name}") for t in strings(tokens, args[index], consts)]
        elif value == "between" and after == "(" and before != "fn":
            args = items(tokens, i + 2, closing(tokens, i + 1))
            if len(args) == 1:
                out += [(t, "choice label") for t in pair_labels(tokens, args[0], consts)]
        elif value == "ColumnSpec" and after == "::" and i + 3 < len(tokens) and tokens[i + 2][1] == "new" and tokens[i + 3][1] == "(":
            j = closing(tokens, i + 3) + 1
            while j + 2 < len(tokens) and tokens[j][1] == "." and tokens[j + 1][0] == "ident" and tokens[j + 2][1] == "(":
                end = closing(tokens, j + 2)
                if tokens[j + 1][1] in ("label", "unit"):
                    out += [(t, f"ColumnSpec {tokens[j + 1][1]}") for t in strings(tokens, (j + 3, end), consts)]
                j = end + 1
    if tables_too:
        out += tables(tokens)
    return out


def lowercase_word(label, site=None):
    """The first word of a label that breaks Title Case, or None; a cell's text is read only when
    it is a short label, not a key or a sentence."""
    if site in CELL_WORDS and not cell_word(label):
        return None
    for token in UNIT.findall(label):
        if bare(token) in UNITS:
            continue
        for word in WORD.findall(token):
            letters = word.lstrip("(\"'“‘[«")
            if not letters or not letters[0].isalpha() or letters[0].isupper():
                continue
            if bare(word) in UNITS:
                continue
            return word
    return None


def bare(word):
    return word.lstrip("(\"'“‘[«").rstrip(".,:;)\"'”’]»?!…").lower()


def checked(relative):
    parts = relative.parts
    if len(parts) < 3 or parts[0] != "crates" or relative.suffix != ".rs":
        return False
    if any(part in ("tests", "benches", "examples") for part in parts[2:-1]):
        return False
    return not (relative.name == "tests.rs" or relative.name.endswith("_tests.rs") or relative.name.endswith("_test.rs"))


def product(relative):
    """Whether a checked file builds what the user sees, where the CALLS sites are labels: the
    native views, their shared parts, the desktop app and the tray app. Elsewhere those calls take keys."""
    crate = relative.parts[1]
    return crate.startswith("native-") or crate in ("views", "app-shell", "app-ui") or crate in CRATE_CALLS


def refusals(text, calls=True, tables_too=False):
    """(line, site, label, word) for each label that breaks Title Case, outside test items; the
    CALLS sites are read only when calls is set, the label tables only when tables_too is."""
    skip = test_spans(text)
    out, done = [], set()
    for (_, label, offset), site in sites(lex(text), calls, tables_too):
        if offset in done or any(a <= offset < b for a, b in skip):
            continue
        done.add(offset)
        word = lowercase_word(label, site)
        if word:
            out.append((text.count("\n", 0, offset) + 1, site, label, word))
    return sorted(out)


def _analyze_file(text, calls, tables_too, crate_key):
    """Pure per-file extraction suitable for content-hash caching: string constants plus local
    refusal entries and unresolved external constant site references."""
    has_consts = '"' in text and ("const" in text or "static" in text) and CONST_STR_HINT.search(text) is not None
    if calls or tables_too:
        has_site = SITE.search(text) is not None
    else:
        has_site = NON_PRODUCT_SITE_HINT.search(text) is not None and SITE.search(text) is not None
    if not has_consts and not has_site:
        return [{}, []]
    tokens = lex(text)
    file_consts = _string_constants_from_tokens(tokens) if has_consts else {}
    if not has_site:
        return [file_consts, []]
    skip = test_spans(text)
    global _COLLECT_EXT
    held_crate = CRATE[0]
    CRATE[0] = crate_key or None
    _COLLECT_EXT = True
    try:
        raw_sites = sites(tokens, calls, tables_too)
    finally:
        _COLLECT_EXT = None
        CRATE[0] = held_crate
    entries = []
    local_done = set()
    for item, site in raw_sites:
        kind = item[0]
        if kind == "string":
            _, label, offset = item
            if offset in local_done or any(a <= offset < b for a, b in skip):
                continue
            local_done.add(offset)
            word = lowercase_word(label, site)
            if word:
                entries.append(["lit", offset, text.count("\n", 0, offset) + 1, site, label, word])
        else:
            _, path_parts, offset, in_local = item
            if offset in local_done or any(a <= offset < b for a, b in skip):
                continue
            entries.append(["ext", offset, text.count("\n", 0, offset) + 1, site, list(path_parts), in_local])
    return [file_consts, entries]


def _checked_paths(root):
    if root.resolve() == ROOT.resolve():
        snapshot = check_support.load_ci_snapshot(ROOT)
        if snapshot and "tree" in snapshot:
            out = []
            for name in snapshot["tree"]:
                if name.startswith("crates/") and name.endswith(".rs"):
                    rel = Path(name)
                    if checked(rel):
                        out.append(root / rel)
            return sorted(out)
    return [path for path in sorted((root / "crates").glob("**/*.rs")) if checked(path.relative_to(root))]


def scan(root):
    lines = []
    paths = _checked_paths(root)
    items = []
    by_ns = {}
    for path in paths:
        relative = path.relative_to(root)
        rel_posix = relative.as_posix()
        crate = relative.parts[1]
        calls = product(relative)
        tables_too = crate in TABLES
        crate_key = crate if crate in CRATE_CALLS else ""
        text = path.read_text(encoding="utf-8")
        digest = check_support.content_digest(text)
        ns = f"label_case:{SCRIPT_DIGEST}:{int(calls)}:{int(tables_too)}:{crate_key}"
        items.append((path, relative, rel_posix, crate, calls, tables_too, crate_key, text, digest, ns))
        by_ns.setdefault(ns, []).append((digest, text, calls, tables_too, crate_key))
    analyzed = {}
    with check_support.CheckCache(root) as cache_store:
        for ns, group in by_ns.items():
            cached = cache_store.get_many(ns, [entry[0] for entry in group])
            new_entries = {}
            for digest, text, calls, tables_too, crate_key in group:
                if digest in cached:
                    analyzed[(ns, digest)] = cached[digest]
                elif digest in new_entries:
                    analyzed[(ns, digest)] = new_entries[digest]
                else:
                    result = _analyze_file(text, calls, tables_too, crate_key)
                    new_entries[digest] = result
                    analyzed[(ns, digest)] = result
            if new_entries:
                cache_store.put_many(ns, new_entries)
    shared_all = {}
    MODULES.clear()
    for _, relative, _, _, _, _, _, _, digest, ns in items:
        file_consts, _ = analyzed[(ns, digest)]
        if file_consts:
            for name, value in file_consts.items():
                shared_all.setdefault(name, []).append(value)
            at = module_of(relative)
            if at is not None:
                MODULES[at] = file_consts
    SHARED.clear()
    SHARED.update({name: values[0] for name, values in shared_all.items() if len(values) == 1})
    for name in sorted(PENDING):
        path = root / name
        if not path.is_file():
            lines.append(f"{name}: listed in PENDING but missing; remove it from the list")
        elif not refusals(path.read_text(encoding="utf-8")):
            lines.append(f"{name}: listed in PENDING but every label is in Title Case; remove it from the list")
    for _, _, rel_posix, crate, _, _, _, _, digest, ns in items:
        if rel_posix in PENDING:
            continue
        _, entries = analyzed[(ns, digest)]
        if not entries:
            continue
        out = []
        done = set()
        for entry in entries:
            if entry[0] == "lit":
                _, offset, line, site, label, word = entry
                if offset in done:
                    continue
                done.add(offset)
                out.append((line, site, label, word))
            else:
                _, offset, line, site, path_parts, in_local = entry
                if offset in done:
                    continue
                name = path_parts[-1]
                found_label = None
                if len(path_parts) > 1 and path_parts[0] == "crate":
                    module = tuple(path_parts[1:-1])
                    found_label = MODULES.get((crate, module), {}).get(name)
                if found_label is None and name in SHARED and (len(path_parts) > 1 or not in_local):
                    found_label = SHARED[name]
                if found_label is None:
                    continue
                done.add(offset)
                word = lowercase_word(found_label, site)
                if word:
                    out.append((line, site, found_label, word))
        for line, site, label, word in sorted(out):
            lines.append(f"{rel_posix}:{line}: {site} {label!r}: {word!r} starts in lowercase; write it in Title Case")
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args(argv)
    lines = scan(args.root)
    for line in lines:
        print(line)
    if lines:
        print(f"label-case: {len(lines)} label(s) not in Title Case")
        return 1
    print("label-case: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
