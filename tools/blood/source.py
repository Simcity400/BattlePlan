"""Blood's source as the repository's checks read it: what is code, what is a word, what belongs to a test (Python 3.11+).

    mask('let a = "Red ${side.name}" // why')      'let a = "    ${side.name}"       '
    lex('.title("At ${hour} today")')              the tokens, a text's own before those of what stands in its ${..}
    is_test("pkg/map/view/view_tests.blood")       True

The grammar is that of compiler/syntax/parse: `//` to the end of the line and no other comment, `///` a doc; "..", a block of
three quotes, b"..", c"..", r"..", r#".."#; in the first two `$name` and `${..}` are code and `$$` is a dollar; '.' is one
character. A text that never ends takes the rest of the file, so a check of a broken file says too little and never too much.
"""
import re
from typing import NamedTuple

LITERAL = re.compile(r"""//[^\n]*|\"\"\"|(?<!\w)[bc]?"|(?<!\w)r(\#*)"|"|'(?:\\(?:u\{[^}\n]*\}|x[0-9A-Fa-f]{2}|.)|[^\\'\n])'""")
HOLE = re.compile(LITERAL.pattern + r"|[{}]")
PIECE = re.compile(r'["\\$]')
PLAIN_END = re.compile(r'[^"\\]*(?:\\.[^"\\]*)*"', re.DOTALL)
NAME = re.compile(r"[A-Za-z_]\w*")
WORDS = re.compile(r"r\#[^\W\d]\w*|[^\W\d]\w*|0[xXoObB]\w+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d[\d_]*)?(?:_?[iuf]\d+)?|=>|->|[=!<>]=|\.\.|\S")
INLINE_TEST = re.compile(r'(?m)^[ \t]*test\s+"')
OPEN = {"(": ")", "[": "]", "{": "}", "${": "}"}
CLOSE = frozenset(OPEN.values())


class Token(NamedTuple):
    """`kind` is word, number, text, bytes, character, sign or doc. The value of a text is what stands between its quotes, with
    `${}` for each piece of code in it; that code follows as tokens of its own between the signs `${` and `}`."""
    kind: str
    value: str
    at: int


def blank(part):
    return " " * len(part) if "\n" not in part else "\n".join(" " * len(line) for line in part.split("\n"))


def text_end(text, at, quotes, seen):
    """Where the text whose first letter is at `at` ends, behind its quotes. `seen` gets each run of letters as ("letters", start,
    end), each `$name` as ("name", start, end) and, for each `${..}`, what stands in it."""
    begin, length = at, len(text)
    while (found := PIECE.search(text, at)) is not None:
        at = found.start()
        if found[0] == '"':
            if not text.startswith(quotes, at):
                at += 1
                continue
            seen.append(("letters", begin, at))
            return at + len(quotes)
        if found[0] == "\\" or text.startswith("$$", at):
            at += 2
        elif text.startswith("${", at):
            seen.append(("letters", begin, at))
            seen.append(("open", at, at + 2))
            at = begin = code_end(text, at + 2, seen)
        elif (name := NAME.match(text, at + 1)) is not None:
            seen += [("letters", begin, at), ("name", at + 1, name.end())]
            at = begin = name.end()
        else:
            at += 1
    seen.append(("letters", begin, length))
    return length


def literal_end(text, found, seen):
    """Goes over the literal or comment that LITERAL found and answers where it ends."""
    start, end, what = found.start(), found.end(), found[0]
    if what.startswith("//"):
        seen.append(("doc" if what.startswith("///") else "comment", start, end))
    elif what[0] == "'":
        seen.append(("character", start, end))
    elif found[1] is not None:
        close = text.find('"' + found[1], end)
        close = len(text) if close < 0 else close
        seen += [("text", start, end), ("letters", end, close), ("end", close, close)]
        end = min(len(text), close + 1 + len(found[1]))
    elif what in ('b"', 'c"'):
        rest = PLAIN_END.match(text, end)
        close = rest.end() - 1 if rest else len(text)
        seen += [("bytes", start, end), ("letters", end, close), ("end", close, close)]
        end = min(len(text), close + 1)
    else:
        seen.append(("text", start, end))
        end = text_end(text, end, what, seen)
        seen.append(("end", end, end))
    return end


def code_end(text, at, seen):
    """Goes over the code of a `${..}` and answers the place behind its closing brace."""
    depth = 0
    while (found := HOLE.search(text, at)) is not None:
        if found[0] == "{":
            depth += 1
            at = found.end()
        elif found[0] == "}":
            at = found.end()
            if not depth:
                seen.append(("close", at - 1, at))
                return at
            depth -= 1
        else:
            at = literal_end(text, found, seen)
    seen.append(("close", len(text), len(text)))
    return len(text)


def pieces(text):
    """Every comment and literal of a file, in the order they stand, as (what, start, end)."""
    seen, at = [], 0
    while (found := LITERAL.search(text, at)) is not None:
        at = literal_end(text, found, seen)
    return seen


def mask(text):
    """The text with comments, docs and the letters of its literals blanked, line ends and length kept: what is left is code."""
    out, at = [], 0
    for what, start, end in pieces(text):
        if what in ("comment", "doc", "letters"):
            out += [text[at:start], blank(text[start:end])]
            at = end
        elif what == "character":
            out += [text[at:start + 1], blank(text[start + 1:end - 1])]
            at = end - 1
    return "".join([*out, text[at:]])


def lex(text, docs=False):
    """The tokens of a file. Comments are left out, and docs too unless they are asked for."""
    out, holding, at = [], [], 0

    def words(until):
        out.extend(Token("word" if (value := found[0])[0].isalpha() or value[0] == "_" else "number" if value[0].isdigit() else "sign", value.removeprefix("r#"), found.start())
                   for found in WORDS.finditer(text, at, until))

    for what, start, end in pieces(text):
        if what == "letters":
            holding[-1][1].append(text[start:end])
            at = end
            continue
        if what == "name":
            holding[-1][1].append("${}")
            holding[-1][2].extend([Token("sign", "${", start - 1), Token("word", text[start:end], start), Token("sign", "}", end)])
            at = end
            continue
        if what == "open":
            holding[-1][1].append("${}")
            holding.append([None, out, None])
            out = [Token("sign", "${", start)]
            at = end
            continue
        if what == "close":
            words(start)
            inner, (_, out, _) = [*out, Token("sign", "}", start)], holding.pop()
            holding[-1][2].extend(inner)
            at = end
            continue
        if what == "end":
            token, letters, inner = holding.pop()
            out[token] = out[token]._replace(value="".join(letters))
            out.extend(inner)
            at = max(at, end)
            continue
        words(start)
        at = end
        if what in ("text", "bytes"):
            holding.append([len(out), [], []])
            out.append(Token(what, "", start))
        elif what == "character" or what == "doc" and docs:
            out.append(Token(what, text[start:end], start))
    words(len(text))
    return [token for token in out if token.value not in ('"', "#") or token.kind != "sign"]


def closing(tokens, at):
    """The index of the token that closes the bracket at `at`."""
    depth = 0
    for index in range(at, len(tokens)):
        kind, value, _ = tokens[index]
        if kind == "sign":
            depth += (value in OPEN) - (value in CLOSE)
            if not depth:
                return index
    return len(tokens) - 1


def items(tokens, start, end):
    """What stands between the commas from `start` to `end`, each as (first, behind the last)."""
    out, depth, first = [], 0, start
    for index in range(start, end):
        kind, value, _ = tokens[index]
        if kind != "sign":
            continue
        depth += (value in OPEN) - (value in CLOSE)
        if value == "," and not depth:
            out.append((first, index))
            first = index + 1
    return [*out, (first, end)] if first < end else out


def struct_fields(tokens):
    """(type, field, first token of its value, behind its last) for each field of each struct literal."""
    for at, (kind, value, _) in enumerate(tokens):
        if kind != "sign" or value != "{" or not at or tokens[at - 1].kind != "word" or not tokens[at - 1].value[:1].isupper():
            continue
        end = closing(tokens, at)
        starts, depth = [], 0
        for index in range(at, end):
            token = tokens[index]
            if token.kind == "sign" and token.value != "..":
                depth += (token.value in OPEN) - (token.value in CLOSE)
            elif depth == 1 and tokens[index - 1].value not in (".", ":") and (token.value == ".." and tokens[index - 1].value in ("{", ",") or token.kind == "word" and tokens[index + 1].value == ":"):
                starts.append(index)
        for start, after in zip(starts, [*starts[1:], end]):
            if tokens[start].value != "..":
                yield tokens[at - 1].value, tokens[start].value, start + 2, after


def line_of(text, at):
    return text.count("\n", 0, at) + 1


def is_test(path):
    """Whether a file holds only tests, by the names that Blood gives them."""
    name = path.rsplit("/", 1)[-1]
    return name in ("tests.blood", "spec.blood") or name.endswith(("_tests.blood", "_spec.blood"))


def test_spans(text, code=None):
    """Where the tests stand that lie among other code, as (start, end)."""
    if "test" not in text:
        return []
    code, spans = mask(text) if code is None else code, []
    for found in INLINE_TEST.finditer(code):
        at = code.find("{", found.end())
        depth, end = 0, len(code)
        for bracket in re.compile(r"[{}]").finditer(code, max(at, 0)) if at >= 0 else ():
            depth += 1 if bracket[0] == "{" else -1
            if not depth:
                end = bracket.end()
                break
        spans.append((found.start(), end))
    return spans


def within(spans, at):
    return any(start <= at < end for start, end in spans)
