"""Keep the recorded-table schema baseline from losing anything a pull request's base had (ADR 1418).

usage: python tools/check-recording-schema.py --against REF

crates/recording-format/schema-v1.json is written from the table registry by the app-shell
end-to-end test recording_schema, which also refuses any change to a table or column the file
already lists. A pull request can still edit the file and the registry together, so this check
compares the file with its copy at the merge base with REF: no table removed, renamed, re-shaped
or given another key width, and no column removed, renamed, reordered or retyped. Only new tables
and new trailing columns may appear. Exits 1 on any failure.
"""
import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_REL = "crates/recording-format/schema-v1.json"
SCHEMA = ROOT / SCHEMA_REL


def tables_by_id(data: dict) -> dict[int, dict]:
    return {entry["id"]: entry for entry in data.get("tables", [])}


def base_schema(against: str) -> dict | None:
    mb = subprocess.run(
        ["git", "merge-base", against, "HEAD"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if mb.returncode != 0:
        return None
    rev = mb.stdout.strip()
    show = subprocess.run(
        ["git", "show", f"{rev}:{SCHEMA_REL}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if show.returncode != 0:
        return None
    return json.loads(show.stdout)


def check_monotonic(old_tables: dict[int, dict], new_tables: dict[int, dict]) -> list[str]:
    errors: list[str] = []
    for tid, old in sorted(old_tables.items()):
        new = new_tables.get(tid)
        if new is None:
            errors.append(f"breaking schema change: table {old['name']} (id {tid}) was removed from {SCHEMA_REL}")
            continue
        if new["name"] != old["name"]:
            errors.append(f"breaking schema change: table id {tid} renamed from {old['name']} to {new['name']}")
        if new["shape"] != old["shape"]:
            errors.append(f"breaking schema change: table {old['name']} (id {tid}) shape changed from {old['shape']} to {new['shape']}")
        if new.get("key_bits") != old.get("key_bits"):
            errors.append(f"breaking schema change: table {old['name']} (id {tid}) key_bits changed from {old.get('key_bits')} to {new.get('key_bits')}")
        old_cols = old["columns"]
        new_cols = new["columns"]
        if len(new_cols) < len(old_cols):
            errors.append(f"breaking schema change: table {old['name']} (id {tid}) shrank from {len(old_cols)} to {len(new_cols)} columns")
            continue
        for idx, (oc, nc) in enumerate(zip(old_cols, new_cols)):
            if oc.get("name") != nc.get("name"):
                errors.append(
                    f"breaking schema change: table {old['name']} column {idx} "
                    f"changed from {oc.get('name')} to {nc.get('name')}"
                )
            if oc["kind"] != nc["kind"] or oc["stored"] != nc["stored"]:
                errors.append(
                    f"breaking schema change: table {old['name']} (id {tid}) column {idx} ({oc.get('name', '')}) "
                    f"changed from {oc['kind']}/{oc['stored']} to {nc['kind']}/{nc['stored']}"
                )
    return errors


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--against", required=True, help="the ref whose merge base holds the schema this one must extend")
    args = parser.parse_args()
    try:
        current = json.loads(SCHEMA.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        print(f"{SCHEMA_REL}: {exc}", file=sys.stderr)
        return 1
    previous = base_schema(args.against)
    errors = [] if previous is None else check_monotonic(tables_by_id(previous), tables_by_id(current))
    for err in errors:
        print(err, file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
