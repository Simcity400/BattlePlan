"""Writes shows.blood: for every type of pkg/content that the comparison prints, a function that writes a value the way
Rust's `{:?}` does. The types are read from the package's own files, private fields included, as Rust's derive does.

usage: shows.py OUT TYPE ...        TYPE as it is called in Blood: content.save.Save
"""
from pathlib import Path
import re
import sys

PACKAGE = Path(__file__).parents[3] / "pkg" / "content"
WHOLE = {"u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"}
OPENED = re.compile(r"^(?:pub |priv )?(struct|enum) (\w+)(?:<[^>]*>)? \{", re.M)


def split(text, by=","):
    parts, depth, last = [], 0, 0
    for at, c in enumerate(text):
        if c in "<([{":
            depth += 1
        elif c in ">)]}" and text[at - 1:at + 1] != "->":
            depth -= 1
        elif depth == 0 and (c == by or c == "\n"):
            parts.append(text[last:at])
            last = at + 1
    parts.append(text[last:])
    return [part.strip() for part in parts if part.strip()]


def declared():
    types = {}
    for path in sorted(PACKAGE.rglob("*.blood")):
        if path.name.endswith("_tests.blood") or path.name == "package.blood":
            continue
        text = re.sub(r"^\s*///?.*$", "", path.read_text(encoding="utf-8"), flags=re.M)
        space = re.search(r"^namespace (\S+)", text, re.M).group(1)
        for found in OPENED.finditer(text):
            depth, at = 1, found.end()
            while depth:
                depth += {"{": 1, "}": -1}.get(text[at], 0)
                at += 1
            types[f"{space}.{found.group(2)}"] = (space, found.group(1), text[found.end():at - 1])
    return types


class Writer:
    def __init__(self):
        self.types, self.names, self.done, self.lines = declared(), {}, [], []

    def full(self, name, space):
        if name.startswith(("std.", "game.")) or name in ("Option", "Vec", "Result", "Box"):
            return name
        if name in self.types:
            return name
        while space:
            if f"{space}.{name}" in self.types:
                return f"{space}.{name}"
            space = space.rpartition(".")[0]
        raise SystemExit(f"no type {name}")

    def spelled(self, text, space):
        """The type with every name written in full."""
        text = text.strip()
        if text in WHOLE or text in ("bool", "str", "f32", "f64"):
            return text
        if text.startswith("("):
            return "(" + ", ".join(self.spelled(part, space) for part in split(text[1:-1])) + ")"
        if text.startswith("["):
            inner, length = split(text[1:-1], ";")
            return f"[{self.spelled(inner, space)}; {length}]"
        name, _, inner = text.partition("<")
        name = self.full(name, space)
        return name + ("<" + ", ".join(self.spelled(part, space) for part in split(inner[:-1])) + ">" if inner else "")

    def show(self, text):
        """The name of the function that writes a value of this type."""
        if text not in self.names:
            self.names[text] = f"show_{len(self.names)}"
            self.lines.append(self.body(self.names[text], text))
        return self.names[text]

    def body(self, own, text):
        head = f"fn {own}(mut out: std.bytes.Bytes, x: {text}) {{"
        put = lambda word: f"out.push_str({quoted(word)})"
        if text in WHOLE:
            return f"{head} out.push_{'u' if text[0] == 'u' else 'i'}64(x.to_{'u' if text[0] == 'u' else 'i'}64()) }}" if text not in ("u64", "i64") else f"{head} out.push_{text}(x) }}"
        if text == "bool":
            return f'{head} out.push_str(if x {{ "true" }} else {{ "false" }}) }}'
        if text == "str":
            return f"{head}\n    let quoted = \"\"\n    content.push_quoted(mut quoted, x)\n    out.push_str(quoted)\n}}"
        if text.startswith("("):
            parts = split(text[1:-1])
            lines = [put("(")]
            for at, part in enumerate(parts):
                lines += ([put(", ")] if at else []) + [f"{self.show(part)}(mut out, x.{at})"]
            return "\n    ".join([head, *lines, put(")")]) + "\n}"
        if text.startswith("["):
            return self.listed(head, split(text[1:-1], ";")[0], put)
        name, _, inner = text.partition("<")
        parts = split(inner[:-1])
        if name == "Vec":
            return self.listed(head, parts[0], put)
        if name == "Option":
            return f"{head}\n    if x is .Some(own) {{\n        {put('Some(')}\n        {self.show(parts[0])}(mut out, own)\n        {put(')')}\n    }} else {{\n        {put('None')}\n    }}\n}}"
        if name == "Result":
            return f"{head}\n    match x {{\n        .Ok(own) => {{\n            {put('Ok(')}\n            {self.show(parts[0])}(mut out, own)\n        }}\n        .Err(own) => {{\n            {put('Err(')}\n            {self.show(parts[1])}(mut out, own)\n        }}\n    }}\n    {put(')')}\n}}"
        if name == "std.BTreeMap":
            return f"{head}\n    {put('{')}\n    let first = true\n    x.for_each {{ key, value =>\n        if !first {{ {put(', ')} }}\n        first = false\n        {self.show(parts[0])}(mut out, key)\n        {put(': ')}\n        {self.show(parts[1])}(mut out, value)\n    }}\n    {put('}')}\n}}"
        if name == "std.BTreeSet":
            return f"{head}\n    {put('{')}\n    let first = true\n    x.for_each {{ key =>\n        if !first {{ {put(', ')} }}\n        first = false\n        {self.show(parts[0])}(mut out, key)\n    }}\n    {put('}')}\n}}"
        if name == "game.number.Wide":
            return f"{head} out.push_str(\"$x\") }}"
        space, kind, inside = self.types[name]
        short = name.rpartition(".")[2]
        if kind == "struct":
            lines = [put(short + (" { " if split(inside) else ""))]
            for at, (field, of) in enumerate(fields(inside)):
                lines += [put((", " if at else "") + field.removeprefix("r#") + ": "), f"{self.show(self.spelled(of, space))}(mut out, x.{field})"]
            return "\n    ".join([head, *lines, *([put(" }")] if split(inside) else [])]) + "\n}"
        arms = []
        for case in split(inside):
            label, bracket, rest = re.match(r"(\w+)\s*([({]?)(.*)", case, re.S).groups()
            if not bracket:
                arms.append(f".{label} => {put(label)}")
            elif bracket == "(":
                held = split(rest.rstrip()[:-1])
                binds = [f"a{at}" for at in range(len(held))]
                lines = [put(label + "(")]
                for at, of in enumerate(held):
                    lines += ([put(", ")] if at else []) + [f"{self.show(self.spelled(of, space))}(mut out, a{at})"]
                arms.append(f".{label}({', '.join(binds)}) => {{\n            " + "\n            ".join([*lines, put(")")]) + "\n        }")
            else:
                held = fields(rest.rstrip()[:-1])
                lines = [put(label + " { ")]
                for at, (field, of) in enumerate(held):
                    lines += [put((", " if at else "") + field.removeprefix("r#") + ": "), f"{self.show(self.spelled(of, space))}(mut out, {field})"]
                arms.append(f".{label} {{ {', '.join(field for field, _ in held)} }} => {{\n            " + "\n            ".join([*lines, put(" }")]) + "\n        }")
        return head + "\n    match x {\n        " + "\n        ".join(arms) + "\n    }\n}"

    def listed(self, head, of, put):
        return f"{head}\n    {put('[')}\n    for at in 0..x.len() {{\n        if at > 0 {{ {put(', ')} }}\n        {self.show(of)}(mut out, x[at])\n    }}\n    {put(']')}\n}}"


def quoted(word):
    return '"' + word.replace("\\", "\\\\").replace('"', '\\"').replace("$", "$$") + '"'


def fields(inside):
    found = []
    for part in split(inside):
        name, of = re.sub(r"^(?:@\S+ )?(?:pub |priv )?", "", part).split(":", 1)
        found.append((name.strip(), of.split(" = ")[0].strip()))
    return found


def main():
    out, *wanted = sys.argv[1:]
    writer = Writer()
    named = [(name, writer.show(writer.spelled(name, ""))) for name in wanted]
    heads = [f"/// Writes a `{name}` as Rust's `{{:?}}` does.\nfn {name.rpartition('.')[2].lower()}_shown(mut out: std.bytes.Bytes, x: {name}) {{ {function}(mut out, x) }}" for name, function in named]
    save = [f"    out.push_str({quoted(field + ': ')})\n    {writer.show(writer.spelled(of, 'content.save'))}(mut out, save.{field})\n    out.push_byte('\\n')" for field, of in fields(writer.types["content.save.Save"][2])]
    heads.append("/// A save, each of its fields on a line.\nfn save_lines(mut out: std.bytes.Bytes, save: content.save.Save) {\n" + "\n".join(save) + "\n}")
    Path(out).write_text("/// Made by shows.py; not in the repository.\nnamespace parity_c4\n\n" + "\n\n".join(heads + writer.lines) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
