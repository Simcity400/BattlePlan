"""Refuse Blood source that makes the compiler gather far more than it needs (Python 3.11+).

usage: python tools/check-blood-reach.py [ROOT] [--write] [--show TYPE]

1. A type that reaches over a thousand others through its fields and cases. For each definition
   that names a type the compiler walks everything that lies in it, so such a type is paid for
   again by every function that takes it. Give a function the parts that it uses, side by side.
   Those that are there already stand in tools/blood-reach.txt; one that is not there fails, and
   so does one that has become small and still stands there. `--write` writes the list anew.
2. A constant that asks `Table.columns()`, itself or through a function. That one function calls
   the rows of every table, and the compiler gathers and runs all of them for each constant: a
   fifth of a second each, 84 seconds of a processor for the recorder's 400. Ask
   `Table.column_place` (`record.derive.column_at`, `mask_of`, `derived.kit.column`, `map.hour.number`).
   The few that need a column's step stand in the same list.

A reckoning from the text: our source writes names out in full. `--show` tells by which field a
type reaches how much.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MOST = 1000
HEAD = re.compile(
    r"^(?:@\S+(?:\(.*?\))?\s+)*(?:pub\s+|priv\s+)?(?:linear\s+|error\s+|extern\s+)*"
    r"(struct|enum|error|trait|service|bundle|fn|const|impl|layer|type|test|law)\b\s*(.*)"
)
NAME = re.compile(r"[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*")
PLAIN = re.compile(r"//[^\n]*|\"(?:[^\"\\]|\\.)*\"|'(?:[^'\\\n]|\\[^\n][^'\n]*)'", re.S)
TYPES = ("struct", "enum", "error", "bundle", "trait", "service")
EVERY_TABLE = re.compile(r"\btable\.columns\(\)|\bTable\.[A-Z]\w*\.columns\(\)|\bTable\.columns\(")


def definitions(text):
    """Yield `(kind, full name, namespace, line, body)` for each definition of a source."""
    space, current, depth = "", None, 0
    found = []
    for number, line in enumerate(PLAIN.sub(lambda match: "\n" * match[0].count("\n"), text).split("\n"), 1):
        if depth == 0:
            if line.startswith("namespace "):
                space = line.split()[1]
                continue
            head = HEAD.match(line)
            if head:
                name = NAME.match(head[2])
                current = [head[1], f"{space}.{name[0] if name else ''}", space, number, []]
                found.append(current)
        if current is not None:
            current[4].append(line)
        depth = max(0, depth + sum(map(line.count, "{([")) - sum(map(line.count, "})]")))
    return [(kind, name, space, number, "\n".join(body)) for kind, name, space, number, body in found]


def read_tree(root):
    """All definitions of the product: `pkg` and the programs, without tests, parity and the guide."""
    everything = []
    for base in (root / "pkg", root / "apps"):
        for path in sorted(base.rglob("*.blood")) if base.is_dir() else ():
            place = path.relative_to(root).as_posix()
            if path.name.endswith("_tests.blood") or path.name == "package.blood" or "/parity/" in place or place.startswith("pkg/guide/"):
                continue
            everything += [(place, *one) for one in definitions(path.read_text(encoding="utf-8", errors="replace"))]
    return everything


def resolve(word, space, known):
    """What a word names: in its own namespace, else written out in full. A case or a function of a type names the type."""
    parts = word.split(".")
    for cut in range(len(parts), 0, -1):
        head = ".".join(parts[:cut])
        for full in (f"{space}.{head}", head):
            if full in known:
                return full
    return None


def type_edges(everything):
    places = {name: (place, line) for place, kind, name, _, line, _ in everything if kind in TYPES}
    edges = {}
    for _, kind, name, space, _, body in everything:
        if kind in TYPES:
            named = {resolve(match[0], space, places) for match in NAME.finditer(body)}
            edges[name] = named - {None, name}
    return places, edges


def reach(start, edges, without=None):
    seen, todo = {start}, [start]
    while todo:
        for one in edges.get(todo.pop(), ()):
            if one not in seen and one != without:
                seen.add(one)
                todo.append(one)
    return len(seen) - 1


def constants_over_every_table(everything):
    """The constants that reach `Table.columns()`, each with the function that asks it."""
    bodies = {name: (space, body) for _, kind, name, space, _, body in everything if kind in ("fn", "const")}
    asks, found = {}, {}

    def who_asks(name):
        if name not in asks:
            asks[name] = None  # a function that calls itself
            space, body = bodies[name]
            if EVERY_TABLE.search(body):
                asks[name] = name
            else:
                called = dict.fromkeys(match[0] for match in NAME.finditer(body.partition("=" if name.rpartition(".")[2].isupper() else "{")[2]))
                for word in called:
                    full = next((one for one in (f"{space}.{word}", word) if one in bodies and one != name), None)
                    if full and who_asks(full):
                        asks[name] = asks[full]
                        break
        return asks[name]

    for place, kind, name, _, line, _ in everything:
        if kind == "const" and who_asks(name):
            found[name] = (f"{place}:{line}: the constant `{name}` asks the columns of every table (in `{asks[name]}`): ask `Table.column_place`")
    return found


def main(argv=None):
    args = list(sys.argv[1:] if argv is None else argv)
    if "-h" in args or "--help" in args:
        print(__doc__.strip())
        return 0
    write = "--write" in args
    shown = args[args.index("--show") + 1] if "--show" in args else None
    rest = [one for one in args if one not in ("--write", "--show", shown)]
    root = Path(rest[0]).resolve() if rest else ROOT
    sys.setrecursionlimit(20000)
    everything = read_tree(root)
    places, edges = type_edges(everything)
    if shown:
        whole = reach(shown, edges)
        print(f"{shown} reaches {whole} types")
        for one in sorted(edges[shown], key=lambda one: -reach(one, edges))[:25]:
            print(f"{reach(one, edges):6}  {one}  (through it alone: {whole - reach(shown, edges, one)})")
        return 0
    large = {name: size for name in edges if (size := reach(name, edges)) > MOST}
    kept = root / "tools" / "blood-reach.txt"
    if write:
        asking = constants_over_every_table(everything)
        kept.write_text("".join(f"{name}\n" for name in [*sorted(large), *sorted(asking)]), encoding="utf-8", newline="\n")
        print(f"{len(large)} types reach over {MOST} others, {len(asking)} constants ask every table: {kept}")
        return 0
    allowed = set(kept.read_text(encoding="utf-8").split()) if kept.is_file() else set()
    constants = {name for _, kind, name, *_ in everything if kind == "const"}
    failures = [f"{places[name][0]}:{places[name][1]}: `{name}` reaches {large[name]} other types, over {MOST}: `python tools/check-blood-reach.py --show {name}` says by which field" for name in sorted(large.keys() - allowed)]
    failures += [f"tools/blood-reach.txt: `{name}` {'reaches no more than ' + str(MOST) if name in edges else 'is gone'}: take it off the list" for name in sorted(allowed - large.keys() - constants)]
    asking = constants_over_every_table(everything)
    failures += [told for name, told in asking.items() if name not in allowed]
    if failures:
        print("\n".join(failures))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
