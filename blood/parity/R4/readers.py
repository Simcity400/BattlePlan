"""Writes pkg/record/layout/readers_list.blood from readers.txt (Python 3.11+).

    python blood/parity/R4/readers.py

A line of readers.txt is `READER TABLE FIELD ...` with READER map, page or both. Whoever changes a line raises VERSION in readers.blood.
"""
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
SCHEMA = ROOT / "crates" / "recording-format" / "schema-v1.json"
LAYOUT = ROOT / "blood" / "pkg" / "record" / "layout"
READERS = {"map": 1, "page": 2, "both": 3}


def main():
    tables = {table["name"]: table for table in json.loads(SCHEMA.read_text(encoding="utf-8"))["tables"]}
    found = {}
    for line in (LAYOUT / "readers.txt").read_text(encoding="utf-8").splitlines():
        reader, name, *fields = line.split()
        columns = [column["name"] for column in tables[name]["columns"]]
        for field in fields:
            if field not in columns:
                sys.exit(f"{name} has no field {field}")
            found[tables[name]["id"], columns.index(field)] = READERS[reader]
    numbers = [str(table << 16 | column << 2 | reader) for (table, column), reader in sorted(found.items())]
    lines = [", ".join(numbers[at:at + 12]) for at in range(0, len(numbers), 12)]
    text = "/// Which columns the map and the pages read, by table, column and reader. Made out of readers.txt by blood/parity/R4/readers.py.\nnamespace record.layout\n\n"
    text += f"const READERS: [u32; {len(numbers)}] = [\n    " + ",\n    ".join(lines) + "\n]\n"
    (LAYOUT / "readers_list.blood").write_text(text, encoding="utf-8", newline="\n")
    print(len(numbers), "columns")


if __name__ == "__main__":
    main()
