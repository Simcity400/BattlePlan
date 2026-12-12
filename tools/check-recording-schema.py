"""Enforce the ADR 1418 monotonic raw-schema baseline from recording format 1.

usage: python tools/check-recording-schema.py [--against REF]

Checks:
1. crates/recording-format/src/header.rs keeps FORMAT >= 1.
2. crates/recording-format/schema-v1.json is well-formed and holds unique
   recorded table IDs.
3. With --against REF, if crates/recording-format/schema-v1.json existed at
   the merge base with REF, the current baseline is a strict monotonic
   extension of it (no baseline table removed, renumbered, renamed, or
   re-shaped; no baseline column removed, renamed, reordered, or retyped; only new
   tables and new trailing columns may be added).
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
HEADER = ROOT / "crates/recording-format/src/header.rs"
SCHEMA_REL = "crates/recording-format/schema-v1.json"
SCHEMA = ROOT / SCHEMA_REL

FORMAT_RE = re.compile(r"pub\s+const\s+FORMAT\s*:\s*u32\s*=\s*(\d+)\s*;")
BASELINE_FORMAT = 1


def check_header() -> list[str]:
    format_match = FORMAT_RE.search(HEADER.read_text(encoding="utf-8"))
    if not format_match:
        return [f"{HEADER}: missing `pub const FORMAT: u32 = ...;`"]
    if int(format_match.group(1)) < BASELINE_FORMAT:
        return [f"{HEADER}: FORMAT ({format_match.group(1)}) is below the baseline format {BASELINE_FORMAT}"]
    return []


def validate_schema(data: dict, label: str) -> tuple[dict[int, dict], list[str]]:
    errors: list[str] = []
    by_id: dict[int, dict] = {}
    if data.get("format") != BASELINE_FORMAT:
        errors.append(f"{label}: format must be {BASELINE_FORMAT}")
    tables = data.get("tables")
    if not isinstance(tables, list) or not tables:
        errors.append(f"{label}: `tables` must be a non-empty list")
        return by_id, errors
    for entry in tables:
        tid = entry.get("id")
        name = entry.get("name")
        shape = entry.get("shape")
        columns = entry.get("columns")
        if not isinstance(tid, int) or tid < 0:
            errors.append(f"{label}: invalid table id {tid!r}")
            continue
        if tid in by_id:
            errors.append(f"{label}: duplicate table id {tid} ({name})")
            continue
        if not isinstance(name, str) or not name:
            errors.append(f"{label}: table {tid} missing name")
        if shape not in ("state", "log"):
            errors.append(f"{label}: table {name} ({tid}) has invalid shape {shape!r}")
        if not isinstance(columns, list):
            errors.append(f"{label}: table {name} ({tid}) missing columns list")
            continue
        for idx, col in enumerate(columns):
            if not isinstance(col.get("name"), str) or not col["name"]:
                errors.append(f"{label}: table {name} column {idx} missing name")
            if col.get("stored") not in ("number", "bytes"):
                errors.append(f"{label}: table {name} column {idx} has invalid stored kind {col.get('stored')!r}")
            if not isinstance(col.get("kind"), str) or not col["kind"]:
                errors.append(f"{label}: table {name} column {idx} missing kind")
        by_id[tid] = entry
    return by_id, errors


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
    parser.add_argument("--against", help="Compare schema-v1.json monotonically against merge base with REF")
    args = parser.parse_args()

    errors = check_header()
    if not SCHEMA.exists():
        errors.append(f"missing schema baseline {SCHEMA_REL}")
    else:
        try:
            current = json.loads(SCHEMA.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            errors.append(f"{SCHEMA_REL}: invalid JSON: {exc}")
            current = None
        if current is not None:
            new_tables, schema_errors = validate_schema(current, SCHEMA_REL)
            errors.extend(schema_errors)
            if args.against:
                previous = base_schema(args.against)
                if previous is not None:
                    old_tables, _ = validate_schema(previous, f"{args.against}:{SCHEMA_REL}")
                    errors.extend(check_monotonic(old_tables, new_tables))

    if errors:
        for err in errors:
            print(err, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
