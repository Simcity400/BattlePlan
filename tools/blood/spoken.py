"""Record the spoken trees and keyboard paths of both apps on the same two-day campaign.

    python tools/blood.py ticket card -- python tools/blood/spoken.py --program rust --out REF
    python tools/blood.py ticket card -- python tools/blood/spoken.py --program FILE --out RUN --against REF

Optional positional names restrict both runs to the same surfaces. Each JSON contains the complete
tree (including actions and bounds), the Tab walk, and the focus and tree after F6, Shift+F6 and Escape.
The comparison reports differences by role, name, value and actions, reading order and keyboard order.
It keeps even intentional differences such as Rust's second group per widget. The spoken/reading-order
table checks the two allowed arrangements. Only the disposable profile path varies between runs.
"""
import argparse
import collections
import json
from pathlib import Path
import sys

import asks


def settings(section):
    return {"app": {"Go": {"Settings": section}}}


SURFACES = {
    "dashboard": ("usual", []),
    "tall": ("tall", []),
    "header": ("tall", [{"key": "Tab"}]),
    "edit": ("usual", [{"press": "Edit Layout"}]),
    "edit-tall": ("tall", [{"press": "Edit Layout"}]),
    "widget-menu": ("tall", [{"key": "Tab"}, 2, {"key": "shift+F10"}]),
    "archive": ("usual", [{"press": "Archive"}]),
    "notices": ("usual", [{"press": "Notices"}]),
    "details": ("usual", [{"press": "Recording Details"}]),
    "folders": ("usual", [settings("Folders")]),
    "appearance": ("usual", [settings("Appearance")]),
    "widgets": ("usual", [settings("Widgets")]),
    "keys": ("usual", [settings("KeyBindings")]),
    "about": ("usual", [settings("About")]),
    "search": ("usual", [settings("Appearance"), 20, {"press": "Search Settings"}, 2, {"text": "scale"}]),
}


def focus(tree):
    """Two widgets or links may have the same name. Keep their occurrence in reading order."""
    seen = collections.Counter()
    for node in tree:
        key = node["role"], node["label"]
        seen[key] += 1
        if node["focused"] and node["role"] != "Window":
            return [*key, seen[key]]
    return None


def capture(name, program):
    fixture, steps = SURFACES[name]
    start = [{"opened": "$(campaign)"}, *steps, 20]
    with asks.a_folder() as folder:
        table = asks.Table({"recordings": {"campaign": "two-days"}}, program, folder,
                           asks.private_environment(folder, program), asks.recording)
        try:
            def play(profile, tail):
                table.run([{"fresh": profile}, {"pages": {"fixture": fixture}}, {"play": start + tail}])

            play("keys", [{"snapshot": "initial"}, {"key": "F6"}, 2, {"snapshot": "forward"},
                          {"key": "shift+F6"}, 2, {"snapshot": "back"}, {"key": "Escape"}, 2])
            result = {step: table.names[step].accessibility for step in ("initial", "forward", "back", "end")}
            tree = result["initial"]
            if not tree:
                raise asks.Wrong("no spoken tree")
            # A widget can take several presses while its group keeps focus. Walk out of
            # the first stop before looking for its return, even when labels repeat.
            widgets = table.names["initial"].dashboard.widgets
            # On the tall fixture all widgets are identical. Each hidden frame gains
            # its header and body controls only once the keyboard scrolls it into view.
            extra = 0
            if fixture == "tall" and any(node["role"] == "Group" and node["label"] == widgets[0].name for node in tree):
                extra = len(widgets[0].semantics) * sum(widget.hidden for widget in widgets)
            paths = [folder / f"tab-{index}.json" for index in range(len(tree) + extra + 1)]
            play("tabs", [action for path in paths for action in ({"key": "Tab"}, 2, {"snapshot": str(path)})])
            walk = []
            left = False
            for path in paths:
                stop = focus(json.loads(path.read_text(encoding="utf-8"))["accessibility"])
                if not walk and not stop:
                    continue
                walk.append(stop)
                if stop != walk[0]:
                    left = True
                elif left:
                    break
            result["folder"] = str(folder)
            result["tabs"] = walk
            result["returned"] = left and walk[-1] == walk[0]
            return result
        finally:
            table.end()


def spoken(tree, folder):
    def words(text):
        return text.replace(folder, "$(folder)") if text and folder else text

    for node in tree:
        if node["role"] == "GenericContainer" and not node["label"] and not node["value"]:
            continue
        yield node["role"], words(node["label"]), words(node["value"]), tuple(sorted(node["actions"]))


def by_role(nodes):
    roles = collections.defaultdict(collections.Counter)
    for role, label, value, actions in nodes:
        roles[role][label, value, actions] += 1
    return roles


def in_common(nodes, other):
    """Keep the reading order of matching items even when one program adds controls."""
    left = collections.Counter(other)
    for node in nodes:
        if left[node]:
            left[node] -= 1
            yield node


def compare(reference, run):
    differences = {}
    for step in ("initial", "forward", "back", "end"):
        first = list(spoken(reference[step], reference.get("folder")))
        second = list(spoken(run[step], run.get("folder")))
        before, after = by_role(first), by_role(second)
        for role in sorted(before.keys() | after.keys()):
            if before[role] != after[role]:
                differences[f"{step} {role}"] = {
                    "missing": list((before[role] - after[role]).elements()),
                    "extra": list((after[role] - before[role]).elements()),
                }
        for old, new in zip(in_common(first, second), in_common(second, first)):
            if old != new:
                differences[f"{step} first change in reading order"] = [old, new]
                break
        if focus(reference[step]) != focus(run[step]):
            differences[f"{step} focus"] = [focus(reference[step]), focus(run[step])]
    if reference["tabs"] != run["tabs"]:
        differences["tabs"] = [reference["tabs"], run["tabs"]]
    if not reference["returned"] or not run["returned"]:
        differences["returned"] = [reference["returned"], run["returned"]]
    return differences


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--program", required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--against", type=Path)
    parser.add_argument("names", nargs="*", metavar="SURFACE")
    args = parser.parse_args()
    if unknown := set(args.names) - SURFACES.keys():
        parser.error(f"unknown surfaces {sorted(unknown)}, choose from {list(SURFACES)}")
    if args.against and args.out.resolve() == args.against.resolve():
        parser.error("choose a different output folder for the second program")
    program = asks.rusts() if args.program == "rust" else Path(args.program).resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=True)
    failed = False
    for name in args.names or SURFACES:
        try:
            run = capture(name, program)
            path = args.out / f"{name}.json"
            if args.against:
                reference = json.loads((args.against / path.name).read_text(encoding="utf-8"))
                run["differences"] = compare(reference, run)
            path.write_text(json.dumps(run, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
            changed = len(run.get("differences", {}))
            failed |= bool(changed) or not run["returned"]
            print(f"{name}: {len(run['initial'])} nodes, {len(run['tabs'])} Tabs, "
                  f"returned {run['returned']}, {changed} differences", flush=True)
        except (asks.Wrong, OSError, ValueError) as error:
            print(f"{name}: {error}", file=sys.stderr, flush=True)
            failed = True
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
