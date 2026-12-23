"""Writes blood/pkg/record/tables/table.blood, the list of all recorded tables, or with --check compares it.

    python blood/parity/R1/tables.py [--check]

The list is the recording format's schema: crates/recording-format/schema-v1.json.
"""
import json
from pathlib import Path
import sys

TREE = Path(__file__).resolve().parents[2]
SCHEMA = TREE.parent / "crates" / "recording-format" / "schema-v1.json"
TARGET = TREE / "pkg" / "record" / "tables" / "table.blood"

HEAD = """/// The list of all recorded tables. Written by blood/parity/R1/tables.py from the recording format's schema.
namespace record.tables

/// A table of a recording. Its place in this list is its number in every recording, so a new table goes last and none
/// ever moves.
@derive(Copy, Eq, std.Ord, std.Hash, std.arena.Ordinal)
pub enum Table {
"""


def main():
    tables = json.loads(SCHEMA.read_text(encoding="utf-8"))["tables"]
    if [table["id"] for table in tables] != list(range(len(tables))):
        sys.exit("the tables' numbers are no longer 0, 1, 2 and so on: Table needs numbers of its own")
    text = HEAD + "".join(f"    {table['name']}\n" for table in tables) + "}\n\n" + f"pub const TABLE_COUNT: u64 = {len(tables)}\n"
    if "--check" not in sys.argv[1:]:
        TARGET.write_text(text, encoding="utf-8", newline="\n")
    elif TARGET.read_text(encoding="utf-8") != text:
        sys.exit(f"{TARGET} is not what the schema says: run this script without --check")


main()
