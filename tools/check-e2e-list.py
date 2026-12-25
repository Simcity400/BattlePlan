"""Refuse a Rust end-to-end test that nothing takes over (Python 3.11+).

usage: python tools/check-e2e-list.py [--root DIR] [--left]

blood/e2e/tests.txt says for each test in crates/app-shell/tests/integration what becomes of it when the Blood version replaces
the Rust app. This fails, by name, on

  a test without a line, a line without its test, a test with two lines, or a section of a pull request with another number of
  lines than its head says;
  a surface, fate or state that the head of the list doesn't have;
  a line that names a table which isn't there or doesn't name the test, and a table that names a test whose line points elsewhere;
  a table (blood/e2e/SURFACE/asks/CASE.json) or a script of pictures (blood/e2e/SURFACE/CASE.json) with a command, an argument, a
  choice or a refusal that the command schema doesn't have, an expression that can't be read, or a field that no answer and no
  snapshot ever has (tools/blood/shapes.py);
  a widget view that no script shows.

--left prints what is still to be written: the lines without a table, the surfaces without any script, and the stable commands,
arguments and refusals that no script uses. The Rust tests and the schema are read from Git where crates/ is not checked out.
"""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent / "blood"))

import asks

TESTS = "crates/app-shell/tests/integration"
SCHEMA = "crates/app-agent/schema-v3.json"
VIEWS = f"{TESTS}/golden/widgets.txt"
LIST = "blood/e2e/tests.txt"
FATES = ("path", "script", "unit", "dropped")
STATES = ("not written", *asks.STATES)
TEST = re.compile(r"#\[test\]\s*(?:#\[[^\n]*\]\s*)*(?:pub(?:\([^)]*\))? )?fn (\$?\w+)")
MACRO = re.compile(r"(?m)^\s*([a-z]\w+) => \"[^\"]*\",$")
VIEW = re.compile(r"(?m)^## ([\w-]+/[\w-]+) \|")


class Tree:
    """The files of a checkout, or of its last commit where a folder is not checked out."""

    def __init__(self, root):
        self.root = root

    def git(self, *words):
        return subprocess.run(["git", "-C", str(self.root), *words], capture_output=True, encoding="utf-8", check=True).stdout

    def text(self, path):
        return asks.committed(path, self.root)

    def rust(self):
        folder = self.root / TESTS
        names = [path.name for path in folder.glob("*.rs")] if folder.is_dir() else [name.rsplit("/", 1)[1] for name in self.git("ls-tree", "--name-only", "HEAD", f"{TESTS}/").split() if name.endswith(".rs")]
        return {name: self.text(f"{TESTS}/{name}") for name in sorted(names)}


def tests_in(text):
    """The names of the tests of one file, those a macro makes included."""
    names = [found[1] for found in TEST.finditer(text)]
    made = MACRO.findall(text) if any(name.startswith("$") for name in names) else []
    return [name for name in names if not name.startswith("$")] + made


def read_list(text):
    """The surfaces of the head and, for each section, its declared count and its lines."""
    head, sections, current = [], {}, None
    for number, line in enumerate(text.splitlines(), 1):
        if section := re.fullmatch(r"\[([^\]]+)\](?: (\d+))?", line):
            current = sections.setdefault(section[1], (section[2] and int(section[2]), []))[1]
        elif current is None:
            head.append(line)
        elif line.strip():
            current.append((number, line.split(" | ")))
    return [line for line in head if re.fullmatch(r"[a-z-]+", line)], sections


def list_findings(surfaces, sections, rust):
    found = []
    for file, text in rust.items():
        there, listed = tests_in(text), [parts[0] for _, parts in sections.get(file, (None, []))[1]]
        found += [f"{file}: {name} has no line in {LIST}" for name in there if name not in listed]
        found += [f"{LIST}: {file} has no test {name}" for name in listed if name not in there]
    for section, (count, lines) in sections.items():
        if section not in rust and not section.startswith("#"):
            found.append(f"{LIST}: there is no file {section}")
        if section.startswith("#") and count != len(lines):
            found.append(f"{LIST}: {section} says {count} tests and has {len(lines)}")
        seen = set()
        for number, parts in lines:
            if len(parts) != 5:
                found.append(f"{LIST}:{number}: a line has five parts, not {len(parts)}")
                continue
            name, surface, fate, by, state = parts
            if name in seen:
                found.append(f"{LIST}:{number}: {name} has a line already")
            seen.add(name)
            if surface not in surfaces:
                found.append(f"{LIST}:{number}: the head names no surface {surface}")
            if fate not in FATES:
                found.append(f"{LIST}:{number}: no fate is called {fate}")
            elif fate in ("unit", "dropped"):
                if state != "-" or ": " not in by:
                    found.append(f"{LIST}:{number}: {fate} says who or why, with a colon, and has the state -")
            elif state not in STATES:
                found.append(f"{LIST}:{number}: no state is called {state}")
            elif ("/" in by) != (state != "not written"):
                found.append(f"{LIST}:{number}: {by} goes with 'not written' only as a surface, and with every other state only as SURFACE/CASE")
            elif "/" not in by and by not in surfaces:
                found.append(f"{LIST}:{number}: the head names no surface {by}")
    return found


def table_findings(sections, tables, schema, surfaces):
    """`tables` holds each table of blood/e2e by its name."""
    found, points = [], {f"{section} {parts[0]}": parts[3] for section, (_, lines) in sections.items() if section != asks.ALONE for _, parts in lines if len(parts) == 5 and "/" in parts[3] and parts[2] in ("path", "script")}
    for name, script in tables.items():
        found += [f"blood/e2e/{name}: {trouble}" for trouble in asks.faults(script, schema)]
        if name.split("/")[0] not in surfaces:
            found.append(f"blood/e2e/{name}: the head of {LIST} names no surface {name.split('/')[0]}")
        for test in script.get("from", ()):
            if points.get(test) != name:
                found.append(f"blood/e2e/{name}: it takes over `{test}`, but its line in {LIST} points to {points.get(test, 'no table')}")
    alone, listed = {name for name, script in tables.items() if not script.get("from")}, {parts[0] for _, parts in sections.get(asks.ALONE, (0, []))[1]}
    found += [f"blood/e2e/{name}: no Rust test asks this, so it needs a line of its own below [{asks.ALONE}] in {LIST}" for name in sorted(alone - listed)]
    found += [f"{LIST}: {name} below [{asks.ALONE}] is no table without a Rust test" for name in sorted(listed - alone)]
    for test, by in points.items():
        if by not in tables:
            found.append(f"{LIST}: `{test}` points to {by}, which isn't there")
        elif test not in tables[by].get("from", ()):
            found.append(f"{LIST}: `{test}` points to {by}, whose \"from\" doesn't name it")
    return found


def picture_words(script):
    """The commands of a script of pictures (tools/blood/e2e.py), each with the refusal it expects."""
    for step in script.get("steps", ()):
        if isinstance(step, list):
            yield step, None
        elif "fails" in step:
            yield step["words"], step["fails"]


def picture_findings(pictures, schema):
    found = []
    for name, script in pictures.items():
        for words, refused in picture_words(script):
            if (trouble := asks.wrong_words(words, schema)) and not (refused or "").startswith("args."):
                found.append(f"blood/e2e/{name}: `{' '.join(words)}`: {trouble}")
        if "stack" not in script:
            found.append(f"blood/e2e/{name}: without a stack a session looks up the folders of whoever sits at this computer")
    return found


def words_used(tables, pictures):
    """Every text of every script, for what the coverage asks."""
    yield from (text for script in tables.values() for text in asks.texts(script))
    yield from (text for script in pictures.values() for text in asks.texts(script.get("steps", [])))


def views_missing(golden, pictures):
    named = {text for script in pictures.values() for text in asks.texts(script.get("steps", []))}
    return sorted(set(VIEW.findall(golden)) - named - {"map/default"})


def uncovered(schema, tables, pictures):
    """The stable commands, arguments and refusals that no script uses, as agent_contract.rs asks of the Rust tests."""
    commands, flags, codes, tools = set(), set(), set(), set()

    def words(given):
        if command := asks.command_of(given, schema):
            commands.add(command["name"])
        flags.update(word for word in given if word.startswith("--"))

    def step(asked):
        if isinstance(asked, list):
            words(asked[0])
            codes.update(line[6:] for line in asked[1:] if line.startswith("fails "))
            return
        for given in [*asked.get("each", []), *(asked[kind] for kind in ("begin", "until") if kind in asked)]:
            words(given)
        codes.update(line[6:] for line in asked.get("so", []) if line.startswith("fails "))
        for part in asked.get("do", []):
            step(part)
        tools.update(asks.texts(asked))

    for script in tables.values():
        for asked in script["steps"]:
            step(asked)
    for script in pictures.values():
        for given, refused in picture_words(script):
            words(given)
            codes.add(refused)
    said = " ".join(tools | codes - {None})
    stable = [command for command in schema["commands"] if not command["unstable"]]
    kebab = lambda name: "--" + re.sub("[A-Z]", lambda letter: "-" + letter[0].lower(), name)
    left = [f"command {command['name']}" for command in stable if command["name"] not in commands]
    left += [f"argument {command['name']} {kebab(name)}" for command in stable for name in command["args"]["properties"] if name not in command["positional"] and kebab(name) not in flags]
    left += [f"refusal {code}" for code in sorted({error["code"] for command in stable for error in command["errors"]}) if code not in said]
    return left


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--left", action="store_true")
    asked = parser.parse_args()
    tree, folder = Tree(asked.root), asked.root / "blood" / "e2e"
    surfaces, sections = read_list(tree.text(LIST))
    schema = json.loads(tree.text(SCHEMA))
    tables = {f"{path.parent.parent.name}/{path.stem}": json.loads(path.read_text(encoding="utf-8")) for path in sorted(folder.glob("*/asks/*.json"))}
    pictures = {f"{path.parent.name}/{path.stem}": json.loads(path.read_text(encoding="utf-8")) for path in sorted(folder.glob("*/*.json")) if not path.name.endswith(".kept.json")}
    found = list_findings(surfaces, sections, tree.rust()) + table_findings(sections, tables, schema, surfaces) + picture_findings(pictures, schema)
    found += [f"no script of blood/e2e shows the widget view {view}" for view in views_missing(tree.text(VIEWS), pictures)]
    for line in found:
        print(line)
    lines = [parts for section, (_, part) in sections.items() if section != asks.ALONE for _, parts in part]
    by_table = {parts[3]: parts[4] for _, part in sections.values() for _, parts in part if len(parts) == 5 and parts[3] in tables}
    if asked.left:
        drawn = {name.split("/")[0] for name in [*tables, *pictures]}
        print("\n".join([*(f"to write: {parts[1]}: {parts[0]}" for parts in lines if parts[-1] == "not written"), *(f"surface without a script: {surface}" for surface in surfaces if surface not in drawn),
                         *(f"no script uses {what}" for what in uncovered(schema, tables, pictures))]))
    if found:
        print(f"FAIL {len(found)} fault(s) in the list of the end-to-end tests or in their scripts")
        return 1
    count = lambda what: sum(parts[2] == what for parts in lines)
    print(f"ok end-to-end tests: {len(lines)} lines, {', '.join(f'{count(fate)} {fate}' for fate in FATES)}; {len(tables)} tables, {len(pictures)} scripts of pictures, {sum(parts[-1] == 'not written' for parts in lines)} lines still without a table")
    print(", ".join(f"{sum(held == state for held in by_table.values())} {state}" for state in asks.STATES if state in by_table.values()))
    return 0


if __name__ == "__main__":
    sys.exit(main())
