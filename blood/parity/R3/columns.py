"""Makes a list of columns by number, as bench.py wants it, out of one by name (Python 3.11+).

    python blood/parity/R3/columns.py NAMES > LIST

A line of NAMES is `Table field field ...`; `*` stands for every field, and `values` for `values[0]`, `values[1]` and so on.
"""
import json
from pathlib import Path
import sys

SCHEMA = Path(__file__).resolve().parents[3] / "crates" / "recording-format" / "schema-v1.json"


def main():
    tables = {table["name"]: table for table in json.loads(SCHEMA.read_text(encoding="utf-8"))["tables"]}
    chosen = set()
    for line in Path(sys.argv[1]).read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        name, *fields = line.split()
        columns = [column["name"] for column in tables[name]["columns"]]
        for field in fields:
            found = [at for at, column in enumerate(columns) if field in ("*", column, column.split("[")[0].split(".")[0])]
            if not found and field != "alive":
                sys.exit(f"{name} has no field {field}")
            chosen.update((tables[name]["id"], at) for at in found)
    sys.stdout.reconfigure(newline="\n")
    for table, field in sorted(chosen):
        print(table, field)


if __name__ == "__main__":
    main()
