"""Keep the agent interface's JSON contract additive (ADR 1433) (Python 3.11+).

usage: python tools/check-agent-schema.py [--against REF]

crates/app-agent/schema-v2.json is the committed `battleplan-cli schema` document; the app's
command-line test (`agent_cli`) fails when the program prints anything else. This check fails when, against REF's copy
of the same schema version, anything was taken away or changed rather than added:
- a command (other than an unstable `dev` one) is gone, or its effect or confirm rule changed;
- an argument is gone or changed type, an optional argument became required, or the positional
  arguments were reordered;
- a result field is gone or changed type (giving a type to a field that had none is an addition);
- an error code is gone;
- the cell states, error classes or exit codes changed.
Raising schemaVersion allows anything. Exits 1 on any failure.
"""
import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_REL = "crates/app-agent/schema-v2.json"


def kinds(schema):
    found = schema.get("type")
    if found is None and "enum" in schema and all(isinstance(choice, str) for choice in schema["enum"]):
        return ["string"]
    if found is None and "anyOf" in schema:
        return sorted(json.dumps(one, sort_keys=True) for one in schema["anyOf"])
    return found if isinstance(found, list) else [found]


def fields(schema, path, problems, against, defs_before, defs_after):
    if not against:
        return
    if "anyOf" in against and "anyOf" in schema and len(against["anyOf"]) == len(schema["anyOf"]):
        for at, (before, after) in enumerate(zip(against["anyOf"], schema["anyOf"])):
            fields(after, f"{path}|{at}", problems, before, defs_before, defs_after)
        return
    if "$ref" in schema and "$ref" not in against:
        named = defs_after.get(schema["$ref"].removeprefix("#/$defs/"))
        if named is not None:
            fields(named, path, problems, against, defs_before, defs_after)
            return
    if "$ref" in against or "$ref" in schema:
        if against.get("$ref") != schema.get("$ref"):
            problems.append(f"{path}: its type changed ({against.get('$ref') or against.get('type')} to {schema.get('$ref') or schema.get('type')})")
        return
    if kinds(against) != kinds(schema) and not set(map(str, kinds(against))) <= set(map(str, kinds(schema))):
        problems.append(f"{path}: its type changed from {kinds(against)} to {kinds(schema)}")
        return
    before, after = against.get("properties", {}), schema.get("properties", {})
    for name, field in before.items():
        if name not in after:
            problems.append(f"{path}.{name}: removed")
        else:
            fields(after[name], f"{path}.{name}", problems, field, defs_before, defs_after)
    if "items" in against and "items" in schema:
        fields(schema["items"], f"{path}[]", problems, against["items"], defs_before, defs_after)


def compare(before, after):
    problems = []
    if after.get("schemaVersion") != before.get("schemaVersion"):
        return problems
    for key in ("cellStates", "exitCodes"):
        if before.get(key) != after.get(key):
            problems.append(f"{key} changed: a new schemaVersion is needed")
    error_before = before.get("$defs", {}).get("Error", {}).get("properties", {}).get("class", {})
    error_after = after.get("$defs", {}).get("Error", {}).get("properties", {}).get("class", {})
    if error_before != error_after:
        problems.append("the error classes changed: a new schemaVersion is needed")
    for name, defined in before.get("$defs", {}).items():
        if name not in after.get("$defs", {}):
            problems.append(f"$defs.{name}: removed")
        else:
            fields(after["$defs"][name], f"$defs.{name}", problems, defined, before["$defs"], after["$defs"])
    now = {command["name"]: command for command in after.get("commands", [])}
    for command in before.get("commands", []):
        name = command["name"]
        if command.get("unstable"):
            continue
        if name not in now:
            problems.append(f"{name}: the command was removed")
            continue
        head = now[name]
        for key in ("effect", "confirm"):
            if command.get(key) != head.get(key):
                problems.append(f"{name}: its {key} changed from {command.get(key)!r} to {head.get(key)!r}")
        args_before, args_after = command["args"].get("properties", {}), head["args"].get("properties", {})
        for arg, schema in args_before.items():
            if arg not in args_after:
                problems.append(f"{name}: the argument {arg} was removed")
            elif kinds(schema) != kinds(args_after[arg]):
                problems.append(f"{name}: the argument {arg} changed type")
            elif "enum" in schema and not set(schema["enum"]) <= set(args_after[arg].get("enum", [])):
                problems.append(f"{name}: the argument {arg} lost a choice")
        for arg in set(head["args"].get("required", [])) - set(command["args"].get("required", [])):
            problems.append(f"{name}: the argument {arg} became required")
        positional = command.get("positional", [])
        if head.get("positional", [])[:len(positional)] != positional:
            problems.append(f"{name}: its positional arguments were reordered")
        fields(head["result"], f"{name}.result", problems, command["result"], before.get("$defs", {}), after.get("$defs", {}))
        codes_after = {error["code"] for error in head.get("errors", [])}
        for error in command.get("errors", []):
            if error["code"] not in codes_after:
                problems.append(f"{name}: the error code {error['code']} was removed")
    return problems


def at(ref):
    shown = subprocess.run(["git", "show", f"{ref}:{SCHEMA_REL}"], cwd=ROOT, capture_output=True, text=True)
    return json.loads(shown.stdout) if shown.returncode == 0 else None


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--against")
    args = parser.parse_args(argv)
    try:
        current = json.loads((ROOT / SCHEMA_REL).read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        print(f"{SCHEMA_REL}: {error}", file=sys.stderr)
        return 1
    problems = []
    if args.against:
        base = subprocess.run(["git", "merge-base", "HEAD", args.against], cwd=ROOT, capture_output=True, text=True).stdout.strip() or args.against
        before = at(base)
        if before is not None:
            problems = compare(before, current)
    for problem in problems:
        print(f"{SCHEMA_REL}: {problem}", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
