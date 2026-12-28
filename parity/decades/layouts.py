"""Writes down what the cells and keys of every table are made of, for parity_decades (Python 3.11+).

    python parity/decades/layouts.py OUT.tsv

The rows are declared in pkg/record/tables; a program that must move the dates and handles inside values of every shape needs the same as
data. One line each, words apart by tabs:

    L NUMBER KIND [ARGUMENT ..]      a shape: byte, unsigned, signed, handle, nothing, option OF, list OF, array COUNT OF, last OF,
                                     struct NAME:SHAPE .., unknown WHY
    T TABLE KEY_BITS                 a table; its keys and columns follow
    K SHIFT WIDTH KIND NAME          a part of its key
    C NAME TYPE SHAPE                a column, in the order of its fields; SHAPE is - unless the column holds a value of a shape

A shape that isn't known is no fault: whoever reads a cell with it leaves it as it is and counts it."""
import pathlib
import re
import sys

BLOOD = pathlib.Path(__file__).resolve().parents[2]
PLAIN = {"u8": "byte", "i8": "byte", "bool": "byte", "u16": "unsigned", "u32": "unsigned", "i16": "signed", "i32": "signed", "i64": "signed", "u64": "handle"}
WIDTH = {"u8": 8, "i8": 8, "bool": 1, "u16": 16, "u32": 32, "i32": 32, "u64": 64, "i64": 64, "Option<u32>": 33, "Option<u64>": 65}


def without_comments(text):
    return re.sub(r"(?m)//.*$", "", text)


def split(text, by=","):
    """The parts of a list, not of the lists inside it."""
    parts, depth, held = [], 0, ""
    for at, letter in enumerate(text):
        if letter in "<([{":
            depth += 1
        elif letter in ">)]}" and text[at - 1:at + 1] != "->":
            depth -= 1
        if letter == by and depth == 0:
            parts.append(held.strip())
            held = ""
        else:
            held += letter
    return [part for part in [*parts, held.strip()] if part]


class Declared:
    def __init__(self):
        self.structs, self.enums, self.by_hand = {}, {}, set()
        for path in sorted((BLOOD / "pkg").rglob("*.blood")):
            if path.name.endswith("_tests.blood"):
                continue
            text = path.read_text(encoding="utf-8")
            if "record.rows" not in text and "namespace record.rows" not in text and "record/tables" not in path.as_posix():
                continue
            text = without_comments(text)
            space = re.search(r"^namespace\s+([\w.]+)", text, re.M)
            space = space[1] if space else ""
            for found in re.finditer(r"impl(?:<[^{]*?>)?\s+(?:record\.rows\.)?Value\s+for\s+([\w.]+)", text):
                self.by_hand.add(self.full(space, found[1]))
            for found in re.finditer(r"^(?:pub |priv )?(struct|enum) (\w+)(<[^>{]*>)? *\{", text, re.M):
                end, depth = found.end(), 1
                while depth:
                    depth += {"{": 1, "}": -1}.get(text[end], 0)
                    end += 1
                head = self.head_of(text, found.start())
                body = text[found.end():end - 1]
                (self.structs if found[1] == "struct" else self.enums)[f"{space}.{found[2]}"] = (space, head, body, [one.split(":")[0].strip() for one in (found[3] or "").strip("<>").split(",") if one])

    @staticmethod
    def full(space, name):
        return name if "." in name else f"{space}.{name}"

    @staticmethod
    def head_of(text, at):
        """The marks before a declaration, back to the end of what stands before them."""
        lines, held = text[:at].splitlines(), []
        for line in reversed(lines):
            if not line.strip() or line.startswith(("}", "{", "fn", "pub", "priv", "const", "namespace")):
                break
            if line.rstrip().endswith("}") and not line.startswith((" ", "@", ")")):
                break
            held.append(line)
        return "\n".join(reversed(held))

    def find(self, among, space, name):
        parts = space.split(".")
        for upto in range(len(parts), -1, -1):
            whole = ".".join([*parts[:upto], name])
            if whole in among:
                return whole
        return None

    @staticmethod
    def fields(body):
        for part in split(body.replace("\n", ",\n")):
            found = re.match(r"(?s)((?:@[\w.]+\((?:[^()]|\([^()]*\))*\)\s*)*)(?:pub |priv )?(?:r#)?(\w+)\s*:\s*(.+?)(?:\s=\s.*)?$", part)
            if found:
                yield found[1], found[2], found[3].strip()


class Shapes:
    def __init__(self, declared):
        self.declared, self.lines, self.known = declared, [], {}

    def add(self, *words):
        line = "\t".join(str(word) for word in words)
        if line not in self.known:
            self.known[line] = len(self.lines)
            self.lines.append(line)
        return self.known[line]

    def of(self, space, kind, given=None, above=()):
        given = given or {}
        kind = kind.strip()
        if kind in given:
            return given[kind]
        if kind in PLAIN:
            return self.add(PLAIN[kind])
        if found := re.fullmatch(r"\[(.+);\s*(\d+)\]", kind, re.S):
            return self.add("array", found[2], self.of(space, found[1], given, above))
        if found := re.fullmatch(r"([\w.]+)<(.+)>", kind, re.S):
            name, inner = found[1].split(".")[-1], split(found[2])
            if name == "Option":
                return self.add("option", self.of(space, inner[0], given, above))
            if name in ("Vec",):
                return self.add("list", self.of(space, inner[0], given, above))
            if name in ("Recorded", "Box"):
                return self.of(space, inner[0], given, above)
            if name == "Unwritten":
                return self.add("nothing")
            if name == "Witnessed":
                return self.add("last", self.of(space, inner[0], given, above))
            return self.named(space, found[1], [self.of(space, one, given, above) for one in inner], above)
        if kind.split(".")[-1] == "Nothing":
            return self.add("nothing")
        return self.named(space, kind, [], above)

    def named(self, space, name, given, above):
        whole = self.declared.find(self.declared.by_hand, space, name)
        if whole:
            return self.add("unknown", f"{whole} is written by hand")
        whole = self.declared.find(self.declared.enums, space, name)
        if whole:
            head = self.declared.enums[whole][1]
            wide = re.search(r"kind:\s*\.(\w+)", head)
            if "record.rows.Value" not in head or not wide:
                return self.add("unknown", f"{whole} is no number")
            return self.add("byte" if wide[1] == "U8" else "unsigned")
        whole = self.declared.find(self.declared.structs, space, name)
        if not whole:
            return self.add("unknown", f"{name} was not found")
        if whole in above:
            return self.add("unknown", f"{whole} holds itself")
        own, head, body, names = self.declared.structs[whole]
        if "record.rows.Value" not in head:
            return self.add("unknown", f"{whole} derives no value")
        inside = dict(zip(names, given))
        fields = [f"{field}:{self.of(own, kind, inside, (*above, whole))}" for _, field, kind in self.declared.fields(body)]
        return self.add("struct", *fields)


def main():
    declared = Declared()
    shapes = Shapes(declared)
    listed = (BLOOD / "pkg/record/tables/rows.blood").read_text(encoding="utf-8")
    listed = listed[listed.index("pub enum TableRows"):]
    listed = listed[:listed.index("\n}")]
    out, lost = [], []
    for table, path in re.findall(r"^    (\w+)\(Vec<([\w.]+)>\)", listed, re.M):
        if path not in declared.structs:
            lost.append(f"{table}: {path}")
            continue
        space, head, body, _ = declared.structs[path]
        bits = re.search(r"key_bits:\s*(\d+)", head)
        out.append(f"T\t{table}\t{bits[1] if bits else 0}")
        for marks, name, kind in declared.fields(body):
            shift = re.search(r"key_shift:\s*(\d+)", marks)
            if shift or "in_key: true" in marks:
                out.append(f"K\t{shift[1] if shift else '-'}\t{WIDTH.get(kind, 0)}\t{kind}\t{name}")
                continue
            called = re.search(r'name:\s*"([^"]+)"', marks)
            nested = "nested: true" in marks
            out.append(f"C\t{called[1] if called else name}\t{kind}\t{shapes.of(space, kind) if nested else '-'}")
    lines = [f"L\t{number}\t{line}" for number, line in enumerate(shapes.lines)]
    pathlib.Path(sys.argv[1]).write_text("\n".join([*lines, *out]) + "\n", encoding="utf-8", newline="\n")
    unknown = [line for line in shapes.lines if line.startswith("unknown")]
    print(f"{len(shapes.lines)} shapes, {sum(line[0] == 'T' for line in out)} tables, {len(lost)} tables without a struct {lost[:5]}, {len(unknown)} shapes unknown:")
    print("\n".join(unknown))


if __name__ == "__main__":
    main()
