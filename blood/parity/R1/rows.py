"""Writes blood/pkg/record/tables/rows.blood, which says for every table what its rows are, or with --check compares it.

    python blood/parity/R1/rows.py [--check]

The rows of a table stand in `define_tables!` of crates/replay-data/src/rows.rs, their Blood struct somewhere below
blood/pkg/record/tables. A table whose struct is not there yet is named, and stops the program when it is asked for.
"""
from pathlib import Path
import re
import sys

TREE = Path(__file__).resolve().parents[2]
TABLES = TREE / "pkg" / "record" / "tables"
TARGET = TABLES / "rows.blood"
RUST = TREE.parent / "crates" / "replay-data" / "src" / "rows.rs"


def structs():
    found = {}
    for path in sorted(TABLES.rglob("*.blood")):
        if path.name.endswith("_tests.blood") or path == TARGET:
            continue
        text = path.read_text(encoding="utf-8")
        namespace = re.search(r"^namespace (\S+)", text, re.M)[1]
        for name in re.findall(r"^pub struct (\w+Row) \{", text, re.M):
            if name in found:
                sys.exit(f"{name} is in {found[name]} and in {namespace}")
            found[name] = namespace
    return found


def tables():
    text = RUST.read_text(encoding="utf-8").split("\ndefine_tables! {")[1]
    return [(match[1], int(match[2]), match[3].removeprefix("Shared")) for match in re.finditer(r"^(\w+) = (\d+) => \w+\((\w+)\),$", text, re.M)]


def snake(name):
    return re.sub(r"(?<=[a-z0-9])(?=[A-Z])|(?<=[A-Z])(?=[A-Z][a-z])", "_", name).lower()


def written():
    found = structs()
    listed = tables()
    held = [(name, f"{found[row]}.{row}") for name, _, row in listed if row in found]
    missing = [name for name, _, row in listed if row not in found]
    rest = "        _ => no_rows(table)\n" if missing else ""

    def by_table(arm):
        return "".join(f"        .{name} => {arm(name, row)}\n" for name, row in held) + rest

    def by_rows(arm):
        return "".join(f"        .{name}(held) => {arm(name, row)}\n" for name, row in held)

    out = f"""/// The rows of every table by its number: where the kind of table is known only while the program runs. Written by
/// blood/parity/R1/rows.py. Code that knows its table uses the struct of its rows and `record.rows` directly.
namespace record.tables

/// The rows of one table, by key.
pub enum TableRows {{
{"".join(f"    {name}(Vec<{row}>){chr(10)}" for name, row in held)}}}

pub fn Table.columns(table: Table) -> Vec<record.rows.Column> {{
    match table {{
{by_table(lambda name, row: f"record.rows.Row.columns<{row}>()")}    }}
}}

pub fn Table.key_bits(table: Table) -> u64 {{
    match table {{
{by_table(lambda name, row: f"record.rows.Row.key_bits<{row}>()")}    }}
}}

pub fn TableRows.empty(table: Table) -> TableRows {{
    match table {{
{by_table(lambda name, row: f".{name}([])")}    }}
}}

pub fn TableRows.table(rows: TableRows) -> Table {{
    match rows {{
{by_rows(lambda name, row: f".{name}").replace("(held)", "(_)")}    }}
}}

pub fn TableRows.len(rows: TableRows) -> u64 {{
    match rows {{
{by_rows(lambda name, row: "held.len()")}    }}
}}

/// Refuses rows that no table can hold, as `record.rows.check_rows` does.
pub fn TableRows.check(rows: TableRows) fails {{ record.Invalid }} {{
    match rows {{
{by_rows(lambda name, row: "record.rows.check_rows(held)?")}    }}
}}

/// Refuses rows that can't tell one of their columns, as `record.rows.check_all_told` does.
pub fn TableRows.check_told(rows: TableRows, kept: [u64]) fails {{ record.Invalid }} {{
    match rows {{
{by_rows(lambda name, row: "record.rows.check_all_told(held, kept)?")}    }}
}}

/// Brings every number to the step it is stored in.
pub fn TableRows.round(move rows: TableRows) -> TableRows {{
    match move rows {{
{by_rows(lambda name, row: f".{name}(rounded(move held))")}    }}
}}

pub fn TableRows.put(rows: TableRows, mut out: std.bytes.Bytes) fails {{ record.Invalid }} {{
    match rows {{
{by_rows(lambda name, row: "record.rows.put_rows(held, mut out)?")}    }}
}}

pub fn TableRows.take(table: Table, count: u64, bytes: [u8], mut at: u64) -> TableRows fails {{ record.Invalid }} {{
    match table {{
{by_table(lambda name, row: f".{name}(record.rows.take_rows(count, bytes, mut at)?)")}    }}
}}

/// Writes what turned `old` into `rows`, and says which rows that are.
pub fn TableRows.put_changes_from(rows: TableRows, old: TableRows, mut out: std.bytes.Bytes) -> record.rows.RowChanges fails {{ record.Invalid }} {{
    match rows {{
{by_rows(lambda name, row: f"{snake(name)}_changes(held, old, mut out)?")}    }}
}}

// One function a table: the compiler can't make a single one of this many tests.
{"".join(f"priv fn {snake(name)}_changes(rows: Vec<{row}>, old: TableRows, mut out: std.bytes.Bytes) -> record.rows.RowChanges fails {{ record.Invalid }} {{ if old is .{name}(before) {{ changes_of(rows, before, mut out)? }} else {{ other_table()? }} }}{chr(10)}" for name, row in held)}

/// What the rows change in a table that stands in columns, as `record.rows.find_told` finds it.
pub fn TableRows.find_told(rows: TableRows, kept: [u64], by_key: Option<[u32]>, table: record.columnar.table.Table, texts: record.columnar.texts.Texts, mut told: record.rows.ToldChanges) -> bool fails {{ record.Invalid }} {{
    match rows {{
{by_rows(lambda name, row: "record.rows.find_told(held, kept, by_key, table, texts, mut told)?")}    }}
}}

/// Gives a batch what `find_told` found.
pub fn TableRows.push_told(rows: TableRows, told: record.rows.ToldChanges, mut batch: record.columnar.writer.Batch, mut cells: record.rows.Cells) fails {{ record.Invalid }} {{
    match rows {{
{by_rows(lambda name, row: "record.rows.push_told(held, told, mut batch, mut cells)?")}    }}
}}

/// Writes what `find_told` found as a frame of the spool holds it.
pub fn TableRows.put_told(rows: TableRows, told: record.rows.ToldChanges, table: record.columnar.table.Table, mut out: std.bytes.Bytes) fails {{ record.Invalid }} {{
    match rows {{
{by_rows(lambda name, row: "record.rows.put_told(held, told, table, mut out)?")}    }}
}}

pub fn TableRows.take_changes_onto(move old: TableRows, bytes: [u8], mut at: u64) -> TableRows fails {{ record.Invalid }} {{
    match move old {{
{by_rows(lambda name, row: f".{name}(record.rows.take_changes_onto(move held, bytes, mut at)?)")}    }}
}}

/// The key of one row, and its cells behind those that `cells` already holds.
pub fn TableRows.put_cells(rows: TableRows, row: u64, mask: u64, mut cells: record.rows.Cells) -> uint.U128 fails {{ record.Invalid }} {{
    match rows {{
{by_rows(lambda name, row: "cells_of(held, row, mask, mut cells)?")}    }}
}}

/// Adds the row of a key from its cells. Columns that `mask` leaves out stay blank.
pub fn TableRows.push_from_cells(move rows: TableRows, key: uint.U128, mask: u64, cells: record.rows.Cells) -> TableRows fails {{ record.Invalid }} {{
    match move rows {{
{by_rows(lambda name, row: f".{name}(with_row(move held, key, mask, cells)?)")}    }}
}}

priv fn rounded<T: record.rows.Row>(move rows: Vec<T>) -> Vec<T> {{
    record.rows.round_rows(mut rows)
    rows
}}

priv fn cells_of<T: record.rows.Row>(rows: [T], row: u64, mask: u64, mut cells: record.rows.Cells) -> uint.U128 fails {{ record.Invalid }} {{
    record.rows.put_row_cells(rows[row], mask, mut cells)?
    record.rows.Row.key(rows[row])
}}

priv fn with_row<T: record.rows.Row>(move rows: Vec<T>, key: uint.U128, mask: u64, cells: record.rows.Cells) -> Vec<T> fails {{ record.Invalid }} {{
    rows.push(record.rows.row_from_cells(key, mask, cells)?)
    rows
}}

priv fn changes_of<T: record.rows.Row>(rows: [T], old: [T], mut out: std.bytes.Bytes) -> record.rows.RowChanges fails {{ record.Invalid }} {{
    let found = record.rows.changed_rows(rows, old)
    let _ = record.rows.put_row_changes(found, rows, old, mut out)?
    found
}}

@cold
priv fn other_table() -> record.rows.RowChanges fails {{ record.Invalid }} {{ fail record.Invalid {{ why: "table rows have different types" }} }}
"""
    if missing:
        out += """
/// The structs of these rows are not written yet.
priv fn no_rows<T>(table: Table) -> T {
    assert false
    no_rows(table)
}
"""
    return out, missing


def main():
    text, missing = written()
    if missing:
        print(f"{len(missing)} tables have no struct yet: {' '.join(missing[:12])} ..")
    if "--check" not in sys.argv[1:]:
        TARGET.write_text(text, encoding="utf-8", newline="\n")
    elif TARGET.read_text(encoding="utf-8") != text:
        sys.exit(f"{TARGET} is not what this script writes: run it without --check")


main()
