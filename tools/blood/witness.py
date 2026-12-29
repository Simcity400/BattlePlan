"""Generate the native recorder's column dependencies from Blood, beside linux.py.

Run python tools/blood/witness.py [--check] [--report FILE]. Use the same Field and
Moved inventory, aliases and native numbers as the native build. Walk assignments
back from each recorded struct member, following helpers, intermediate rows and
alias constants. A row key is a dependency of every column in that row. An
unresolved source is a refusal, never an empty list of requirements.
"""
from collections import defaultdict, deque
from dataclasses import dataclass
from functools import cache
from pathlib import Path
import argparse
import re

import linux
import native_paths

PKG = linux.blood.TREE / "pkg"
GENERATED = PKG / "exe/linux/readers.blood"
DECL = re.compile(r"^(?:pub |priv )?(fn|const|struct) ([\w.]+)", re.M)
PATH = re.compile(r"\b[A-Za-z_]\w*(?:\.\w+)*")
STRUCT = re.compile(r"\b((?:\w+\.)*[A-Z]\w*)(?:<[^{};\n]+>)? *\{")
LET = re.compile(r"\blet (?:\.(?:Some|Ok)\()?(\w+)\)?(?:\s*:\s*[^=\n]+)?\s*=\s*(.+)")
ASSIGN = re.compile(r"\b(\w+(?:\.\w+)*)\s*=(?!=|>)\s*(.+)")
TYPED = re.compile(r"\b(\w+): *(?:view )?(?:\[|(?:Option|Vec)<)*((?:\w+\.)*[A-Z]\w*)")
READ = re.compile(r"\b(?:engine\.memory\.)?(?:Field|Moved)<[\w.]+, *([\w.]+)")
SITE = re.compile(r"exe\.Rva\s*\{\s*at:\s*(0x[\da-fA-F_]+|\d[\d_]*)")
FIELD = re.compile(r"(?:^|[,\n])\s*(?:@record\.rows\.Row\(([^)]*)\)\s*)?(?:pub |priv )?(\w+):\s*([^,\n}]+)")
WIDTH = {"u8": 1, "i8": 1, "bool": 1, "i16": 2, "u16": 2, "u32": 4, "i32": 4,
         "f32": 4, "u64": 8, "i64": 8, "f64": 8}


def clean(path, *, keep_names=False):
    text = linux.uncommented(path.read_bytes().decode("utf-8"))
    if keep_names:
        return text
    return re.sub(r'"(?:[^"\\\n]|\\.)*"', lambda m: " " * len(m[0]), text)


def split_fields(body):
    """Split at the constructor's level only. Calls, closures and nested structs can have commas."""
    depth = start = 0
    end = len(body)
    for mark in re.finditer(r"[][(){},\n]", body):
        ch = mark[0]
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            if not depth:
                end = mark.start()
                break
            depth -= 1
        elif not depth:
            yield body[start:mark.start()].strip()
            start = mark.end()
    yield body[start:end].strip()


def qualify(space, name):
    if name.startswith(("engine.", "collector.", "record.", "game.", "exe.")):
        return name
    return space + "." + name


@dataclass(frozen=True, order=True)
class Input:
    name: str
    owner: str
    offset: int
    width: int
    site: int = 0


class Readers:
    def __init__(self, pkg, numbers=None):
        self.defs = {}
        self.structs = {}
        self.producers = defaultdict(list)
        self.names = {}
        self.contents = defaultdict(set)
        self.returns = defaultdict(set)
        self.unit_reads = defaultdict(set)
        self.unit_methods = defaultdict(set)
        self.unit_functions = defaultdict(set)
        self.params = {}
        self.inputs = defaultdict(set)
        self.methods = defaultdict(set)
        self.methods_of = defaultdict(set)
        self.roots = defaultdict(set)
        self.named = defaultdict(set)
        self.aliases = defaultdict(set)
        self.reverse = defaultdict(set)
        self.emits = defaultdict(set)
        self.pkg = pkg
        self.schema = self.tables()
        self.inventory(numbers or linux.numbers(pkg / "engine"))
        for package in ("engine", "collector"):
            for path in sorted((pkg / package).rglob("*.blood")):
                if path.name.endswith("_tests.blood"):
                    continue
                source = path.with_suffix(".linux")
                self.index(clean(source if source.is_file() else path))
        # Keep both the embedded member and its effective displacement.
        # Inlined comparisons often use the latter directly.
        for name, (space, code) in self.defs.items():
            expression = re.search(r"offset:\s*([\w.]+)\.offset\s*\+\s*([\w.]+)\.offset\s*\}", code)
            field = READ.search(code)
            if not expression or not field or name in self.inputs:
                continue
            parent = self.inputs.get(qualify(space, expression[1]), ())
            child = self.inputs.get(qualify(space, expression[2]), ())
            for outer in parent:
                for inner in child:
                    self.inputs[name].add(Input(name.removeprefix("engine."), outer.owner,
                                                outer.offset + inner.offset, WIDTH.get(field[1], 0)))
        for name, (space, code) in self.defs.items():
            if name in self.inputs and name not in self.params:
                continue
            self.constructors(name, space, code)
        for name, (space, code) in self.defs.items():
            if not space.startswith("collector."):
                continue
            for at in re.finditer(r"\.(\w+)\b", code):
                if at[1] in self.schema and space.startswith("collector."):
                    self.roots[at[1]].add(name)
            for mention in re.findall(r"\b(?:record\.tables\.domains\.\w+\.)?\w+Row\b", code):
                if mention.startswith("record."):
                    self.emits[mention].add(name)
        for name in self.params:
            for callee in self.calls(name):
                self.reverse[callee].add(name)
            if name.startswith("collector."):
                space, code = self.defs[name]
                for reader in self.unit_reads[name]:
                    owner = reader if reader in self.structs else reader.rpartition(".")[0]
                    self.unit_methods[space].update(call for call in self.methods_of.get(owner, ())
                                                    if "." + call.rsplit(".", 1)[-1] + "(" in code)
                self.unit_functions[space].update(self.calls(name))

    def tables(self):
        rows = clean(self.pkg / "record/tables/rows.blood").split("pub enum TableRows {", 1)[1].split("}", 1)[0]
        types = dict(re.findall(r"(\w+)\(Vec<([\w.]+)>\)", rows))
        for path in sorted((self.pkg / "record/tables").rglob("*.blood")):
            if path.name.endswith("_tests.blood") or path.name in ("rows.blood", "table.blood") and path.parent.name == "tables":
                continue
            text = clean(path, keep_names=True)
            space = re.search(r"namespace ([\w.]+)", text)[1]
            for found in re.finditer(r"pub struct (\w+) *\{([^}]*)\}", text):
                row = qualify(space, found[1])
                fields = []
                for field in FIELD.finditer(found[2]):
                    attributes = field[1] or ""
                    override = re.search(r'name: *"([^"]+)"', attributes)
                    self.names[row, field[2]] = override[1] if override else field[2]
                    fields.append((field[2], "key_shift" in attributes or "in_key" in attributes))
                self.structs[row] = fields
        missing = [name for name in types.values() if not self.structs.get(name)]
        if missing:
            raise ValueError(f"unknown row types: {missing[:10]}")
        enum = clean(self.pkg / "record/tables/table.blood").split("pub enum Table {", 1)[1].split("}", 1)[0]
        if list(types) != re.findall(r"^\s*(\w+)\s*$", enum, re.M):
            raise ValueError("TableRows and Table are in different orders")
        return types

    def inventory(self, numbers):
        found, _, known = numbers
        sources = {path: text for path, _, text in linux.sources(self.pkg / "engine")}
        for p in found:
            number = known[p.kind, p.name, p.value]
            if p.kind not in linux.FIELDS:
                if number.evidence == "no line" or p.kind == "Decimal":
                    continue
                self.inputs["engine." + p.name].add(Input(p.name, "", number.native or 0, 0))
                continue
            text = sources[p.path]
            before = text[text.rfind("\n", 0, p.start) + 1:p.start]
            typed = READ.search(before)
            kind = typed[1].rsplit(".", 1)[-1] if typed else ""
            name = p.constant or f"{p.name}@{p.value:x}"
            symbol = "engine." + p.constant
            if not p.constant:
                functions = [m for m in DECL.finditer(text, 0, p.start) if m[1] == "fn"]
                if not functions:
                    raise ValueError(f"unnamed field outside function in {p.path}")
                symbol = qualify("engine." + p.path.parent.name, functions[-1][2])
            offset = number.native
            widths = [(0, WIDTH.get(kind, 0))]
            if kind == "List":
                widths = [(0, 8), (12, 4)]
            for extra, width in widths:
                value = Input(name, p.name, (offset or 0) + extra, width if offset is not None else 0)
                self.inputs[symbol].add(value)

    def index(self, source):
        ns = re.search(r"^namespace ([\w.]+)", source, re.M)
        if not ns:
            return
        space = ns[1]
        for source_row, row in re.findall(r"<(engine\.\w+\.\w+), *(record\.tables\.[\w.]+)>", source):
            self.aliases[row].add(source_row)
        reads = set(re.findall(r"\bengine\.\w+\.\w+(?:\.\w+)?", source))
        starts = list(DECL.finditer(source))
        for i, match in enumerate(starts):
            name = qualify(space, match[2])
            end = starts[i + 1].start() if i + 1 < len(starts) else len(source)
            code = source[match.end():end].strip()
            if match[1] == "struct":
                body = code.partition("{")[2].partition("}")[0]
                self.structs[name] = [(m[2], False) for m in FIELD.finditer(body)]
                for field in FIELD.finditer(body):
                    for t in PATH.findall(field[3]):
                        if t.rsplit(".", 1)[-1][:1].isupper():
                            self.contents[name, field[2]].add(qualify(space, t))
                continue
            if match[1] == "const" and (site := SITE.search(code)):
                self.inputs[name].add(Input(name.removeprefix("engine."), "", 0, 0, int(site[1], 0)))
            self.defs[name] = space, code
            if match[1] == "fn":
                self.unit_reads[name] = reads
                params = code.partition("(")[2].partition(")")[0]
                self.params[name] = re.findall(r"(?:^|,)\s*(?:mut |move )?(\w+)\s*:", params)
                if returns := re.search(r"\)\s*->\s*(?:view )?([^\n{]+)", code):
                    self.returns[name] = {qualify(space, t) for t in PATH.findall(returns[1])}
                if "." in match[2]:
                    self.methods[space, match[2].split(".")[-1]].add(name)
                    self.methods_of[name.rpartition(".")[0]].add(name)

    def constructors(self, name, space, code):
        for create in STRUCT.finditer(code):
            target = qualify(space, create[1])
            if target not in self.structs or target == name:
                continue
            for word in split_fields(code[create.end():]):
                key, _, rhs = word.partition(":")
                if key.isidentifier():
                    self.producers[target, key].append((name, rhs or key))
        for arg, type_name in TYPED.findall(code):
            self.named[name, arg].add(qualify(space, type_name))
        # The type can also come from a saved vector, a comprehension
        # or the result type of an engine reader.
        for variable, expr in re.findall(r"\bfor (\w+) in ([\w.]+)", code):
            self.named[name, variable].update(self.value_types(name, expr))
        for variable, expr in LET.findall(code):
            for path in PATH.findall(expr):
                self.named[name, variable].update(self.value_types(name, path))
                self.named[name, variable].update(self.returns.get(qualify(space, path), ()))
        # Swapping an optional collector out of its saved slot preserves
        # the receiver type of methods invoked through the pattern binding.
        swapped = r"\bstd\.mem\.replace\(mut ([\w.]+), \.None\) is \.Some\((\w+)\)"
        for path, binding in re.findall(swapped, code):
            self.named[name, binding].update(self.value_types(name, path))
        for write in re.finditer(r"\b(\w+)(?:\[[^\n]*?\])?\.(\w+)\s*=(?!=|>)\s*(.+)", code):
            for target in self.named[name, write[1]]:
                if target in self.structs:
                    self.producers[target, write[2]].append((name, write[3]))

    def value_types(self, name, path):
        head, *fields = path.split(".")
        possible = set(self.named.get((name, head), ()))
        for member in fields:
            possible = {typ for owner in possible for typ in self.contents.get((owner, member), ())}
        return possible

    @cache
    def arguments(self, name, parameter):
        """Resolve a value passed into a row helper from its callers."""
        params = self.params.get(name, ())
        if parameter not in params:
            return []
        position = params.index(parameter)
        out = []
        short = name.rsplit(".", 1)[-1]
        for caller in self.reverse[name]:
            if not caller.startswith("engine."):
                continue
            space, code = self.defs[caller]
            for use in re.finditer(r"\b((?:\w+\.)*" + re.escape(short) + r")\s*\(", code):
                index = position
                if qualify(space, use[1]) != name:
                    receiver, _, method = use[1].rpartition(".")
                    if not any(t + "." + method == name for t in self.value_types(caller, receiver)):
                        continue
                    index -= 1
                values = [word for word in split_fields(code[use.end():]) if word]
                if 0 <= index < len(values):
                    out.append((caller, values[index]))
        return out

    @cache
    def locals_of(self, name):
        values = defaultdict(list)
        for line in self.defs[name][1].splitlines():
            assigned = LET.search(line) or ASSIGN.search(line)
            if assigned:
                values[assigned[1]].append(assigned[2])
            # Many keys are slot numbers. Readers validate the stored
            # member against the slot and then keep the slot itself.
            if guard := re.search(r"\bif (.*?) != (\w+) *\{ *(?:fail |return )", line):
                values[guard[2]].append(guard[1])
            if pair := re.search(r"\blet \(([^()]+)\)\s*=\s*(.+)", line):
                items = list(split_fields(pair[2][1:])) if pair[2].startswith("(") else []
                for i, item in enumerate(pair[1].split(",")):
                    values[item.strip()].append(items[i] if i < len(items) else pair[2])
        return values

    def symbols(self, name, expr):
        """Resolve the longest qualified symbol before looking at methods."""
        space = self.defs[name][0]
        # A method may be called on a freshly authenticated receiver,
        # without binding it to a local first.
        for factory, method in re.findall(r"\b([\w.]+)\([^()\n]*\)\??\.(\w+)\(", expr):
            for owner in self.returns.get(qualify(space, factory), ()):
                if owner + "." + method in self.defs:
                    yield owner + "." + method
        for match in PATH.finditer(expr):
            spelling = match[0]
            full = qualify(space, spelling)
            while len(full) > len(space) or full.startswith(("engine.", "collector.")):
                if full in self.inputs or full in self.defs:
                    yield full
                    break
                if "." not in full:
                    break
                full = full.rpartition(".")[0]
            else:
                if "." not in spelling or expr[match.end():match.end() + 1] != "(":
                    continue
                obj, _, method = spelling.rpartition(".")
                candidates = self.methods[space, method]
                typed = {t + "." + method for t in self.value_types(name, obj)}
                named = [t for t in typed if t in self.defs]
                yield from named or (candidates if len(candidates) == 1 else ())

    @cache
    def calls(self, name):
        return set(self.symbols(name, self.defs[name][1])) if name in self.defs else set()

    def reached(self, symbols):
        """Transitive constants and calls, including mutually recursive helpers."""
        todo = list(symbols)
        seen, result = set(), set()
        while todo:
            name = todo.pop()
            if name in seen:
                continue
            seen.add(name)
            result.update(self.inputs.get(name, ()))
            if name not in self.inputs or name.rsplit(".", 1)[-1].islower() or ".offset +" in self.defs.get(name, ("", ""))[1]:
                todo.extend(self.calls(name) - seen)
        return result

    @cache
    def types_in(self, name):
        space, code = self.defs[name]
        return {qualify(space, s) for s in PATH.findall(code) if qualify(space, s) in self.structs}

    @cache
    def trace(self, typename, field):
        """Slice one initializer at a time. A sibling value is not a use."""
        todo = deque([(typename, field)])
        seen, symbols = set(), set()
        visited = set()
        while todo:
            target, column = todo.popleft()
            if (target, column) in seen:
                continue
            seen.add((target, column))
            pending = list(self.producers[target, column])
            if target.startswith("engine."):
                # Callers also construct partial rows as inputs to helpers.
                # Resolve those through their actual enclosing reader.
                own = [(fn, value) for fn, value in pending if self.defs[fn][0] == target.rpartition(".")[0]]
                pending = own or [(fn, value) for fn, value in pending if fn.startswith("engine.")]
            while pending:
                name, part = pending.pop()
                if (name, part) in visited:
                    continue
                visited.add((name, part))
                local = self.locals_of(name)
                symbols.update(self.symbols(name, part))
                for token in PATH.finditer(part):
                    path = token[0]
                    if part[token.end():token.end() + 1] == "(" and path.count(".") > 1:
                        path = path.rpartition(".")[0]
                    head, _, rest = path.partition(".")
                    if head in ("engine", "collector", "std", "record", "game"):
                        continue
                    if rest:
                        parent, _, member = path.rpartition(".")
                        candidates = self.value_types(name, parent)
                        sources = {(t, member) for t in candidates if t != target and (t, member) in self.producers}
                        if target.startswith("record.") and not sources:
                            candidates = self.aliases[target] or self.by_row[target.rsplit(".", 1)[1]]
                            sources = {(t, member) for t in candidates if (t, member) in self.producers}
                        if not sources and not candidates and name.startswith("collector."):
                            sources = {(t, member) for t in self.types_in(name)
                                       if t.startswith("engine.") and (t, member) in self.producers}
                        if sources:
                            todo.extend(sources)
                            continue
                    pending.extend((name, value) for value in local.get(head, ()))
                    if not rest and head not in local and name.startswith("engine.") and path == part.strip():
                        pending.extend(self.arguments(name, head))
        return self.reached(symbols)

    @cache
    def acquisitions(self, space):
        """Reads that enter an opaque saved projection through a unit method."""
        roots = self.unit_methods[space] | self.unit_functions[space]
        # Hooks in a separate package publish their own queue, which
        # the table writer drains. Include that package's engine readers.
        hooks = {name.rpartition(".")[0] for name in roots if name.startswith("collector.")}
        for hook in hooks:
            if hook != space:
                roots.update(self.unit_functions[hook])
        return self.reached({name for name in roots if name.startswith("engine.")})

    def enclosing(self, table, row):
        """Readers can hand off through a saved list or a callback. Follow the
        table constants and method calls to the acquisition sites as well."""
        roots = set(self.roots[table])
        for name in list(roots):
            if name.split(".")[-1].isupper():
                roots.update(self.reverse[name])
        for fn in self.emits[row]:
            space, code = self.defs[fn]
            for source in re.findall(r"\bengine\.\w+\.\w+", code):
                if source in self.defs:
                    roots.add(source)
            if fn.count(".") > space.count(".") + 1:
                owner = fn.rpartition(".")[0]
                roots.update(n for n in (owner + ".read", owner + ".walk") if n in self.defs)
        # The functions writing these rows may be called through callbacks.
        # Try the method and the reader that own their storage first.
        local = {self.defs[fn][0] for fn in self.emits[row]}
        direct = {root for root in roots if self.defs[root][0] in local or root.startswith("engine.")}
        inputs = self.reached(direct)
        if not inputs:
            for unit in local:
                inputs.update(self.acquisitions(unit))
        if not inputs:
            inputs = self.reached(roots)
        return inputs

    def derived_tables(self):
        """Some derived data, such as temperature content, uses domain row types."""
        facts = clean(self.pkg / "record/tables/facts.blood")
        body = facts.split("fn Table.is_derived", 1)[1].split("}", 1)[0]
        condition = body.split("let id = Table.id(table)", 1)[1]
        derived = set()
        for test in condition.strip().split("||"):
            test = test.strip().strip("()")
            if interval := re.fullmatch(r"id >= (\d+) && id <= (\d+)", test):
                derived.update(range(int(interval[1]), int(interval[2]) + 1))
            elif single := re.fullmatch(r"id == (\d+)", test):
                derived.add(int(single[1]))
            else:
                raise ValueError(f"unknown derived table condition {test!r}")
        return derived

    def columns(self):
        self.by_row = defaultdict(set)
        for name in self.structs:
            if name.startswith("engine."):
                self.by_row[name.rsplit(".", 1)[-1]].add(name)
        schedule = clean(self.pkg / "record/tables/schedule.blood")
        retired = set(re.findall(r"\.(\w+)", schedule.split("fn Table.is_retired", 1)[1].split("}", 1)[0]))
        derived = self.derived_tables()
        reviewed = native_paths.projections(self, Input)
        unresolved = Input("unresolved reader", "", 0, 0)
        # Where a projection is opaque, include possible inputs from its
        # acquisition unit that no other projection has accounted for.
        projected = {v for i, (table, row) in enumerate(self.schema.items())
                     if i not in derived and table not in retired
                     for field, _ in self.structs[row] for v in self.trace(row, field)}
        for number, (table, row) in enumerate(self.schema.items()):
            if number in derived or table in retired:
                continue
            fields = self.structs[row]
            possible = self.enclosing(table, row)
            for space in {self.defs[fn][0] for fn in self.emits[row] | self.roots[table]}:
                possible.update(self.acquisitions(space) - projected)
            # The singleton lists used to find the row are required for
            # its key. A one-row table has no key to carry that requirement.
            singleton = not any(key for _, key in fields)
            roots = {v for v in possible if v.owner == "world.GameState"}
            index = 0
            for field, key in sorted(fields, key=lambda pair: not pair[1]):
                origins = set(self.trace(row, field))
                if not origins or all(v.site and "VTABLE" in v.name for v in origins):
                    # Opaque callbacks supply a set of possible reads, never a
                    # positive assertion that one of those reads is sufficient.
                    origins.update(possible)
                    origins.add(unresolved)
                else:
                    owners = {v.owner for v in origins if v.owner}
                    if (key or singleton) and owners - {"world.GameState"}:
                        origins.update(roots)
                    for owner in owners:
                        origins.update(self.inputs.get("engine." + owner + ".VTABLE_RVA", ()))
                name = table + "." + self.names[row, field]
                yield number, -1 if key else index, name, reviewed.get(name, origins)
                index += not key


def number(value):
    """The base-32 alphabet of exe.linux.take_number."""
    while True:
        digit = (value & 31) | (32 if value > 31 else 0)
        yield chr(digit + (49 if digit >= 44 else 48))
        value >>= 5
        if not value:
            return


def runs(indices):
    """Encode a sorted dependency set as runs. An odd delta carries a count of further consecutive inputs."""
    previous = 0
    at = 0
    while at < len(indices):
        first = last = indices[at]
        at += 1
        while at < len(indices) and indices[at] == last + 1:
            last += 1
            at += 1
        yield 2 * (first - previous) + (last != first)
        if last != first:
            yield last - first
        previous = last


def pack(columns, readers):
    data = []
    def put(*parts):
        for part in parts:
            if isinstance(part, str):
                data.extend(number(len(part)))
                data.append(part)
            else:
                data.extend(number(part))
    inputs = sorted({item for _, _, _, deps in columns for item in deps})
    by_input = {value: i for i, value in enumerate(inputs)}
    put(len(inputs))
    # An integer read through different receivers can denote the same
    # vocabulary (for example MISSION and REPAIR_LAST_MISSION). A change in
    # its comparisons is negative evidence only, never a layout witness.
    groups = {}
    shared = {"ship.TaskForce.MISSION": "mission", "parts.NavalMission.KIND": "mission",
              "ship.TaskForce.REPAIR_LAST_MISSION": "mission"}
    for item in inputs:
        # A class with no known table has no witness. A singleton's own
        # methods are identified by RTTI as in exe.linux.extra_classes.
        table = readers.inputs.get("engine." + item.owner + ".VTABLE_RVA", ())
        site = next((s.site for s in table if s.site), 0)
        group = shared.get(item.name, (item.owner, item.name))
        enum = groups.setdefault(group, len(groups) + 1) if item.width and not item.site else 0
        put(item.name, item.owner, item.offset, item.width, item.site, site, enum)
    dependencies = {}
    rows = []
    for table, index, name, deps in columns:
        indices = tuple(sorted(by_input[d] for d in deps))
        group = dependencies.setdefault(indices, len(dependencies))
        rows.append((table, index + 1, name, group))
    put(len(dependencies))
    for indices in dependencies:
        put(len(indices), *runs(indices))
    for row in rows:
        put(*row)
    return ('/// Generated by tools/blood/witness.py from the engine and collector readers.\n'
            'namespace exe.linux\n\npriv const READERS: str = "' + "".join(data) + '"\n')


def whole():
    """The readers of this tree, with what join.py makes of every hooks.def: without it a tree that was never built gives another list."""
    linux.blood.join.join(PKG)
    return Readers(PKG)


def is_current():
    """Whether readers.blood says what today's readers read."""
    readers = whole()
    return GENERATED.read_bytes() == pack(list(readers.columns()), readers).encode("ascii")


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument("--report", type=Path)
    arguments.add_argument("--check", action="store_true")
    options = arguments.parse_args()
    readers = whole()
    columns = list(readers.columns())
    data = pack(columns, readers).encode("ascii")
    print(len(readers.schema), "tables,", len(columns), "columns and keys,",
          len(set.union(*(deps for _, _, _, deps in columns))), "inputs,",
          sum(any(d.name.startswith("unresolved") for d in deps) for _, _, _, deps in columns), "unresolved")
    if options.report:
        with options.report.open("w", encoding="utf8") as out:
            for _, index, name, deps in columns:
                print(name, index, *(d.name for d in sorted(deps)), sep="\t", file=out)
    if options.check:
        if GENERATED.read_bytes() != data:
            raise SystemExit("The native reader dependencies changed. Run python tools/blood/witness.py")
    else:
        GENERATED.write_bytes(data)


if __name__ == "__main__":
    main()
