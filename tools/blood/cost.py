"""What it costs to check, test, lint and build so many lines of the port: python tools/blood.py cost [PARTS [TABLES]]

It writes a workspace of made-up code to build/cost, in the proportions of the Rust code. Each part is one folder of
some 340 lines: stored rows with their derives, a reader of game objects, folds over rows, a JSON answer, a case of an enum
and a test. 68 parts, the usual number, are 23,000 lines. Then it runs each step and prints its time and memory.
"""
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys
import tempfile
import time

import refused
import blood

TREE = refused.TREE
OUT = TREE / "build" / "cost"
WORDS = "army fleet wing depot route hill river port rail convoy raid focus idea trade fuel steel crew staff order front".split()
TYPES = ["u32", "u32", "i64", "i64", "u64", "i32", "u8", "u16", "Option<i64>", "Option<u64>", "Vec<u32>", "record.rows.Recorded<Option<i32>>"]
NUMBERS = ("i64", "u32", "u64", "i32", "u16", "u8")


def rounded(field, kind):
    return kind == "i64" and field[-1] in "369"


def wide(field, kind):
    return f"row.{field}" + ("" if kind == "i64" else ".to_i64()")


def row(name, fields):
    detail = f"{name[:-3]}Detail"
    stored = "\n".join(f"    {'@record.rows.Row(step: 1000, rounding: .TowardZero) ' if rounded(field, kind) else ''}pub {field}: {kind}" for field, kind in fields)
    return f"""@derive(Eq, record.rows.Value, std.Json)
pub struct {detail} {{
    pub kind: i32
    pub count: u32
    pub names: Vec<u32>
    pub target: Option<u64>
}}

@derive(Eq, record.rows.Row)
@record.rows.Row(key_bits: 64)
pub struct {name} {{
    @record.rows.Row(key_shift: 32) pub country: u32
    @record.rows.Row(key_shift: 0) pub index: u32
{stored}
    @record.rows.Row(nested: true) pub detail: record.rows.Recorded<Option<{detail}>>
}}

pub fn {name}.changes(rows: [{name}], old: [{name}]) -> std.bytes.Bytes fails {{ record.Invalid }} {{
    let out = std.bytes.Bytes.new()
    let _ = record.rows.put_changes_from(rows, old, mut out)?
    out
}}

pub fn {name}.after(move old: Vec<{name}>, bytes: [u8]) -> Vec<{name}> fails {{ record.Invalid }} {{
    let at: u64 = 0
    let rows = record.rows.take_changes_onto(move old, bytes, mut at)?
    record.codec.finish(bytes, at)?
    rows
}}
"""


def reader(name, thing, numbers):
    places = "\n".join(f"priv const {thing}.{field.upper()}: engine.memory.Field<{thing}, {kind}> = engine.memory.Field {{ offset: {0x20 + 8 * at:#x} }}" for at, (field, kind) in enumerate(numbers))
    reads = "\n".join(f'    row.{field} = object.expect({thing}.{field.upper()}, "{field} unreadable")?' for field, _ in numbers)
    return f"""/// The game's object behind the first table.
@derive(Copy)
pub struct {thing} {{}}
{places}
priv const {thing}.NEXT: engine.memory.Field<{thing}, engine.memory.Object<{thing}>> = engine.memory.Field {{ offset: 0x10 }}

pub fn {thing}.read_into(object: engine.memory.Object<{thing}>, mut row: {name}) needs {{ engine.memory.Memory }} fails {{ engine.memory.Refused }} {{
{reads}
}}

pub fn {thing}.read_all(first: engine.memory.Object<{thing}>, country: u32) -> Vec<{name}> needs {{ engine.memory.Memory }} fails {{ engine.memory.Refused, record.Invalid }} {{
    let rows: Vec<{name}> = []
    let object = first
    for index in 0u32..10_000 {{
        if object.address == 0 {{ break }}
        let row: {name} = record.rows.Row.blank(uint.U128.from_halves(0, (country.to_u64() << 32) | index.to_u64()))
        {thing}.read_into(object, mut row)?
        rows.push(move row)
        object = object.expect({thing}.NEXT, "next unreadable")?
    }}
    rows
}}
"""


def folds(name, numbers):
    first = numbers[:5]
    sums = "\n".join(f"        answers[place].total_{field} = answers[place].total_{field}.wrapping_add({wide(field, kind)})" for field, kind in first)
    lists = "\n".join(f"""/// The rows whose {field} lies above `least`, largest first.
pub fn top_{field}(rows: [{name}], least: i64, limit: u64) -> Vec<(u32, i64)> {{
    let found = [(row.country, {wide(field, kind)}) for row in rows if {wide(field, kind)} > least]
    found.sort_by {{ a, b => b.1.cmp(a.1) }}
    found.truncate(limit)
    found
}}

pub fn describe_{field}(row: {name}) -> str {{
    let value = {wide(field, kind)}
    if value == 0 {{ return "no {field.replace('_', ' ')}" }}
    if value < 0 {{ "{field}: lost ${{value.unsigned_abs()}} in ${{row.country}}" }} else {{ "{field}: ${{game.text.fixed(value.to_f64() / 1000.0, 2)}} in ${{row.country}}" }}
}}
""" for field, kind in numbers)
    return f"""@derive(Eq, std.Json)
@std.Json(rename_all: "camelCase")
pub struct Answer {{ pub country: u32, pub rows: u64, {', '.join(f'pub total_{field}: i64' for field, _ in first)}, pub note: Option<str> }}

pub fn answers(rows: [{name}]) -> Vec<Answer> {{
    let places: Map<u32, u64> = Map.new()
    let answers: Vec<Answer> = []
    for row in rows {{
        let place: u64 = match places.get_cloned(row.country) {{
            .Some(place) => place
            .None => {{
                let _ = places.insert(row.country, answers.len())
                answers.push(Answer {{ country: row.country, rows: 0, {', '.join(f'total_{field}: 0' for field, _ in first)}, note: .None }})
                answers.len() - 1
            }}
        }}
        answers[place].rows += 1
{sums}
    }}
    answers.sort_by {{ a, b => b.rows.cmp(a.rows) }}
    answers
}}

{lists}"""


LAYER = """/// What the made-up parts have in common.
namespace facts

pub struct Refused { pub why: str }

@deriver(sys.cases.derive_cases)
pub trait Layer {
    fn name(layer: Self) -> str from {}
    fn step(mut layer: Self, hour: i32, mut drawn: Vec<u32>) fails { Refused }
}
"""


def part(number, tables):
    """The code of one part, its test and what the program calls of it."""
    pick = random.Random(number)
    space = f"facts.part_{number:03}"
    rows = [(f"{pick.choice(WORDS).title()}{at}Row", [(f"{pick.choice(WORDS)}_{i}", pick.choice(TYPES)) for i in range(pick.randint(8, 16))]) for at in range(tables)]
    name, fields = rows[0]
    thing = f"{name[:-3]}Object"
    numbers = [(field, kind) for field, kind in fields if kind in NUMBERS]
    plain = next(field for field, kind in numbers if not rounded(field, kind))
    badge = f"""pub struct Badge {{ pub shown: Vec<u32>, pub hour: i32 }}
impl facts.Layer for Badge {{
    fn name(layer: Badge) -> str {{ "badge {number}" }}
    fn step(mut layer: Badge, hour: i32, mut drawn: Vec<u32>) fails {{ facts.Refused }} {{
        layer.hour = hour
        for owner in layer.shown {{ drawn.push(owner) }}
    }}
}}
@derive(facts.Layer)
pub enum AnyBadge {{ One(Box<Badge>), Other(Badge) }}
"""
    code = "\n".join([f"/// The tables of part {number} and what is drawn from them.\nnamespace {space}\n", *(row(*table) for table in rows), reader(name, thing, numbers), folds(name, numbers), badge])
    test = f"""namespace {space}

test "changes of part {number} go there and back" {{
    let old: Vec<{name}> = [record.rows.Row.blank(uint.U128.from_u64(i)) for i in 0u64..20]
    let new = old.clone()
    new[3].{plain} = 7
    let _ = new.remove(9)?
    let changes = {name}.changes(new, old)?
    assert {name}.after(move old, changes)? == new
    assert answers(new)[0].rows == 19
    assert top_{plain}(new, 0, 5).len() == 1
}}
"""
    calls = [f"    count += {space}.top_{field}(rows, 0, 9).len()\n    for row in rows {{ count += {space}.describe_{field}(row).len() }}" for field, _ in numbers]
    calls += [f"    count += {space}.{table}.changes({space}.{table}.after([], bytes)?, [])?.len()" for table, _ in rows]
    reached = f"""priv fn part_{number:03}(bytes: [u8]) -> u64 needs {{ engine.memory.Memory }} fails {{ engine.memory.Refused, record.Invalid }} {{
    let rows = {space}.{thing}.read_all(engine.memory.Object {{ address: 0x1000 }}, {number})?
    let count = rows.len() + std.json.encode({space}.answers(rows)).len()
""" + "\n".join(calls) + "\n    count\n}\n"
    return code, test, reached


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def workspace(parts, tables):
    """Writes the workspace beside copies of the packages it stands on, and returns how many lines were made up."""
    shutil.rmtree(OUT, ignore_errors=True)
    packages = {}
    for name in ("sys", "game", "record", "engine"):
        refused.needed(name, packages)
    for package in packages:
        shutil.copytree(TREE / "pkg" / package, OUT / "pkg" / package, ignore=shutil.ignore_patterns("*_tests.blood", "vectors"))
    shutil.copy(TREE / "package.lock", OUT)
    write(OUT / "workspace.blood", 'Workspace { members: ["pkg/*"] }\n')
    ours = ", ".join([refused.dep("uint", "bloods"), *map(refused.dep, ("sys", "game", "record", "engine"))])
    write(OUT / "pkg/facts/package.blood", f'Package {{\n    name: "facts"\n    caps: [.Fs, .Scheduler]\n    deps: [{ours}]\n}}\n')
    write(OUT / "pkg/facts/facts.blood", LAYER)
    write(OUT / "pkg/cost/package.blood", f'Package {{\n    name: "cost"\n    entry: "cost.main"\n    caps: [.Fs, .Scheduler, .Stdio]\n    deps: [Dep {{ name: "facts", allow_ffi: true, caps: [.Fs, .Scheduler] }}, {ours}]\n}}\n')
    made = [part(number, tables) for number in range(parts)]
    for number, (code, test, _) in enumerate(made):
        write(OUT / f"pkg/facts/part_{number:03}/part_{number:03}.blood", code)
        write(OUT / f"pkg/facts/part_{number:03}/part_{number:03}_tests.blood", test)
    calls = "\n".join(f"        count += part_{number:03}([]) ?? 1" for number in range(parts))
    program = "/// Reaches every part, so that a build compiles all of them.\nnamespace cost\n\n" + "\n".join(reached for _, _, reached in made) + f"""
pub fn main() needs {{ std.sys.Stdio }} fails {{ std.sys.IoError }} {{
    let count: u64 = 0
    provide {{ engine.memory.Memory.Recorded(engine.memory.Image.new([])) }} {{
{calls}
    }}
    std.sys.Stdio.write_out("$count\\n")?
}}
"""
    write(OUT / "pkg/cost/main.blood", program)
    return sum(text.count("\n") for texts in made for text in texts)


def change(path, old, new):
    """An edit as an agent would make it, for the step after it."""
    text = (OUT / path).read_text(encoding="utf-8")
    if old not in text:
        raise SystemExit(f"cost: {path} no longer holds {old!r}")
    write(OUT / path, text.replace(old, new, 1))


def step(name, *arguments):
    kit = blood.toolchain()
    started = time.monotonic()
    with tempfile.TemporaryFile() as output:
        with subprocess.Popen([*blood.driver(kit), *arguments], cwd=OUT, env=blood.environment(kit),
                              stdout=output, stderr=subprocess.STDOUT) as child:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
        seconds = time.monotonic() - started
        print(f"{name}: {seconds:.1f} s, {usage.ru_maxrss / 1024:.1f} MiB", flush=True)
        if child.returncode:
            output.seek(0)
            raise SystemExit(f"{name}: exit {child.returncode}\n{output.read().decode('utf-8', 'replace')}")


def main(arguments):
    parts, tables = map(int, [*arguments, *("68", "3")[len(arguments):]])
    print(f"{workspace(parts, tables)} lines in {parts} parts, {parts * tables} tables", flush=True)
    here, there = "pkg/facts/part_003/part_003.blood", "pkg/facts/part_004/part_004.blood"
    step("first check", "check")
    step("check, nothing changed", "check")
    change(here, "/// The game's object", "pub fn one_more() -> u64 { 7 }\n\n/// The game's object")
    step("check after a new function", "check")
    change(there, "    pub count: u32\n", "    pub count: u64\n")
    step("check after a changed field", "check")
    step("test one folder", "test", "pkg/facts/part_003")
    step("test every folder", "test", "pkg/facts")
    step("lint", "lint")
    step("first release build", "build", "cost.main", "-o", "cost-release")
    change(here, "{ 7 }", "{ 8 }")
    step("release build after one line", "build", "cost.main", "-o", "cost-release")
    step("dev build", "build", "cost.main", "--dev", "-o", "cost-dev")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
