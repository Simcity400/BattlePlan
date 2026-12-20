"""Check compilation boundaries and report rebuild reach (Python 3.11+).

Reads workspace manifests without compiling or requiring a game installation.
Optional and target-specific edges are included conservatively. Development
dependencies are checked for layer violations but excluded from --impact.
"""

import argparse
from collections import deque
from fnmatch import fnmatchcase
import functools
from pathlib import Path
import re
import sys
import tomllib

_TOOLS = str(Path(__file__).resolve().parent)
if _TOOLS not in sys.path:
    sys.path.insert(0, _TOOLS)
import check_support
from dev_visual import separate_crates, visual_crates, workspace_graph


ROOT = Path(__file__).resolve().parents[1]
OLD_DASHBOARD = {"dashboard-base", "dashboard-core", "dashboard-effects", "dashboard-text"}
NEW_STACK = ("native-", "widget-", "scene-")
NEW_STACK_CRATES = {"dataset", "views", "timeline"}
LONGEST = 16
PRODUCT_DEPTH = {"app-shell": 16, "viewer-app": 13, "recorder-app": 10, "collector": 10}
DEPTH = {"viewer": 12, "viewer-foundation": 6, "views": 5, "dataset": 4, "native-*": 10}
NATIVE_TEST_CLOSURE = {"native-*": 25, "native-air": 17}
VISITORS = {"dashboard-text": 1, "replay-data": 1, "replay-frame": 4}
VISITOR = re.compile(r"\bimpl\b[^{;]*\b(?:RowsVisit|RowsPairVisit)\b[^{;]*\bfor\b")
ENGINE_LEAVES = {"engine-allocation", "engine-build", "engine-executable", "engine-heap", "engine-reference-values"}
APP_SIDE = {"replay-derive", "dataset", "recorder-derive"}
APP_SIDE_PREFIXES = ("dashboard", "viewer", "native-", "widget-", "app-", "recorder-derive-")


def path_to(graph, start, forbidden):
    pending = deque([(start, [start])])
    seen = set()
    while pending:
        name, path = pending.popleft()
        if name in seen:
            continue
        seen.add(name)
        if name != start and name in forbidden:
            return path
        pending.extend((dependency, path + [dependency])
                       for dependency in sorted(graph[name]))
    return None


def check(normal, all_targets):
    failures = []
    layers = {
        "replay-data": {"replay-frame", "replay-derive", "replay", "replay-identity", "game-base"},
        "replay-frame": {"replay-derive", "replay"},
        "replay-derive": {"replay"},
    }
    layers.update({
        name: {"replay-frame", "replay-derive", "replay"}
        for name in all_targets
        if name.startswith("replay-rows-")
    })
    content = {name for name in all_targets if name.startswith("content-reader")}
    for name, forbidden in layers.items():
        path = path_to(all_targets, name, forbidden | content)
        if path:
            failures.append(" -> ".join(path) + ": recording layers must stay independent")
    replay_consumers = {"collector-runtime", "collector-spool", "collector-player-commands"}
    for name in sorted(normal):
        if name.startswith("collector-") and name not in replay_consumers:
            path = path_to(normal, name, {"replay"})
            if path:
                failures.append(" -> ".join(path) + ": capture helpers must not pull in recording I/O")
    presented = {"recorder-forms", "dataset", "views"} | {name for name in all_targets if name.startswith(("native-", "widget-", "scene-"))}
    for name in sorted(normal):
        if name.startswith("collector"):
            path = path_to(normal, name, presented)
            if path:
                failures.append(" -> ".join(path) + ": the collector must not compile the dashboards' forms, folds, widgets or scenes")
    shown = {"recorder-forms", "dataset"} | {name for name in all_targets if name.startswith("widget-")}
    for name in ("replay", "recording"):
        path = path_to(normal, name, shown)
        if path:
            failures.append(" -> ".join(path) + ": the recording reader must not compile forms, folds or widgets")
    windows = "dashboard-game-window"
    viewer = {
        "viewer-runtime", "viewer-foundation", "viewer-gpu", "viewer-native-gui",
        "viewer-unit-reads", "viewer-engagements", "viewer-scene-base", "viewer-terrain",
        "viewer-map-modes",
        "viewer-map-icons", "viewer-borders", "viewer-map-text", "viewer-models",
        "viewer-buildings", "viewer-unit-history", "viewer-unit-models", "viewer-rail",
        "viewer-aircraft", "viewer-weather-effects", "viewer-world",
    }
    for name in sorted(normal):
        if name.startswith("dashboard") and name not in {windows, "dashboard"}:
            path = path_to(normal, name, viewer)
            if path:
                failures.append(" -> ".join(path) + f": only {windows} may depend on {path[-1]}")
    for dependency in sorted(viewer & normal.get("dashboard", set())):
        failures.append(f"dashboard -> {dependency}: depend on it through {windows}")
    readers = {name for name in normal if name.startswith("engine-")} - {
        "engine-allocation", "engine-reference-values", "engine-heap", "engine-sites", "engine-tga"
    }
    for name in sorted(normal):
        if name in {"game-base", "game-model", "game-values", "replay-data"} or name.startswith("replay-rows"):
            path = path_to(normal, name, readers)
            if path:
                failures.append(" -> ".join(path) + ": row contracts must not compile native readers")
    engines = {name for name in normal if name.startswith("engine-")} - ENGINE_LEAVES
    for name in sorted(normal):
        if name in APP_SIDE or name.startswith(APP_SIDE_PREFIXES):
            path = path_to(normal, name, engines)
            if path:
                failures.append(" -> ".join(path) + ": the app, map and dashboards reach engine crates only through "
                                + ", ".join(sorted(ENGINE_LEAVES)))
    return failures


def test_reach(normal, all_targets, root):
    pending = deque([(dependency, [root, dependency]) for dependency in sorted(all_targets[root])])
    paths = {}
    while pending:
        name, path = pending.popleft()
        if name in paths:
            continue
        paths[name] = path
        pending.extend((dependency, path + [dependency]) for dependency in sorted(normal[name]))
    return paths


def depth(normal):
    walking = set()

    @functools.cache
    def longest(name):
        walking.add(name)
        found = 1 + max((longest(dependency) for dependency in normal[name] if dependency not in walking), default=0)
        walking.discard(name)
        return found
    return longest


def visitors(root, crates):
    counts = {}
    snapshot = check_support.load_ci_snapshot(ROOT) if Path(root).resolve() == ROOT.resolve() else None
    if snapshot and "tree" in snapshot:
        crate_set = set(crates)
        for rel in snapshot["tree"]:
            if not rel.startswith("crates/") or not rel.endswith(".rs"):
                continue
            parts = rel.split("/")
            if len(parts) < 4 or parts[2] != "src" or parts[1] not in crate_set:
                continue
            if parts[-1].endswith("tests.rs") or "tests" in parts[3:-1]:
                continue
            data = (root / rel).read_bytes()
            if b"RowsVisit" not in data and b"RowsPairVisit" not in data:
                continue
            found = len(VISITOR.findall(data.decode("utf-8")))
            if found:
                counts[parts[1]] = counts.get(parts[1], 0) + found
        return counts
    for name in crates:
        source = root / "crates" / name / "src"
        for path in source.rglob("*.rs") if source.is_dir() else []:
            if path.name.endswith("tests.rs") or "tests" in path.relative_to(source).parts[:-1]:
                continue
            data = path.read_bytes()
            if b"RowsVisit" not in data and b"RowsPairVisit" not in data:
                continue
            found = len(VISITOR.findall(data.decode("utf-8")))
            if found:
                counts[name] = counts.get(name, 0) + found
    return counts


def ratchets(normal, all_targets, root):
    failures, notes = [], []
    new_stack = sorted(name for name in all_targets if name.startswith(NEW_STACK) or name in NEW_STACK_CRATES)
    for name in new_stack:
        paths = test_reach(normal, all_targets, name)
        for forbidden in sorted((OLD_DASHBOARD | {"catalogue"}) & paths.keys()):
            failures.append(" -> ".join(paths[forbidden]) + ": the new stack's builds and tests must not compile catalogue or the old dashboard")
    for name in sorted(normal):
        if name.startswith("replay"):
            paths = test_reach(normal, all_targets, name)
            for reached in sorted(dependency for dependency in paths if dependency.startswith("dashboard")):
                failures.append(" -> ".join(paths[reached]) + ": recording crates must not compile a dashboard")
    longest = depth(normal)
    for pattern, recorded in (PRODUCT_DEPTH | DEPTH).items():
        for name in sorted(n for n in normal if n == pattern or (pattern.endswith("*") and n.startswith(pattern[:-1]))):
            found = longest(name)
            if found > recorded:
                failures.append(f"{name}: its longest chain of normal dependencies is {found} crates, above the recorded {recorded}")
            elif found < recorded and pattern == name:
                notes.append(f"{name}: its longest chain is {found} crates; lower the recorded number from {recorded}")
    deepest = max(sorted(normal), key=longest)
    if longest(deepest) > LONGEST:
        failures.append(f"{deepest}: the workspace's longest chain of normal dependencies is {longest(deepest)} crates, above the recorded {LONGEST}")
    elif longest(deepest) < LONGEST:
        notes.append(f"the workspace's longest chain is {longest(deepest)} crates, ending at {deepest}; lower the recorded number from {LONGEST}")
    natives = {name: len(test_reach(normal, all_targets, name)) for name in normal if name.startswith("native-")}
    for name, count in sorted(natives.items()):
        recorded = NATIVE_TEST_CLOSURE.get(name, NATIVE_TEST_CLOSURE["native-*"])
        if count > recorded:
            failures.append(f"{name}: its test build compiles {count} workspace crates, above the recorded {recorded}")
    for pattern, recorded in NATIVE_TEST_CLOSURE.items():
        counts = [count for name, count in natives.items() if name == pattern or (pattern == "native-*" and name not in NATIVE_TEST_CLOSURE)]
        if counts and max(counts) < recorded:
            notes.append(f"{pattern}: the largest test build compiles {max(counts)} workspace crates; lower the recorded number from {recorded}")
    for name, count in sorted(visitors(root, normal).items()):
        recorded = VISITORS.get(name, 0)
        if count > recorded:
            failures.append(f"{name}: {count} generic row visitors, above the recorded {recorded}; dispatch through the row operations each row crate's `row_ops!` makes")
        elif count < recorded:
            notes.append(f"{name}: {count} generic row visitors; lower the recorded number from {recorded}")
    return failures, notes


def dependents(graph):
    reverse = {name: set() for name in graph}
    for name, dependencies in graph.items():
        for dependency in dependencies:
            reverse[dependency].add(name)
    return reverse


def affected(graph, changed):
    return sorted(dependencies(dependents(graph), [changed]))


def rebuild_summary(graph, products):
    reverse = dependents(graph)
    reach = {name: dependencies(reverse, [name]) for name in sorted(graph)}
    for product in [None, *products]:
        scope = dependencies(graph, [product]) if product else set(graph)
        counts = {name: len(reach[name] & scope) for name in reach if name in scope}
        worst = max(counts.values())
        names = ", ".join(name for name, count in counts.items() if count == worst)
        yield f"{product or 'workspace'}: up to {worst} of {len(scope)} possible rebuilds from {names}"


def dependencies(graph, roots):
    pending = list(roots)
    found = set()
    while pending:
        name = pending.pop()
        if name not in found:
            found.add(name)
            pending.extend(graph[name])
    return found


def visual_boundaries(normal, visual, profile, separate=frozenset()):
    failures = []
    binary = "app-dev"
    groups = {name for name in normal if name.startswith("dev-dylib-")}
    dev = dependencies(normal, [binary])
    grouped = dependencies(normal, groups)
    for leaf in sorted(visual):
        if profile.get(leaf, {}).get("opt-level") != 0:
            failures.append(f"{leaf}: set [profile.dev-app.package.{leaf}] opt-level = 0 in Cargo.toml")
        if leaf not in normal[binary]:
            failures.append(f"{leaf}: link the registered visual crate directly from {binary}")
        if leaf in grouped:
            paths = [path for group in groups if (path := path_to(normal, group, {leaf}))]
            path = min(paths, key=lambda p: (len(p), p)) if paths else [leaf]
            failures.append(f"{' -> '.join(path)}: keep visual crate {leaf} outside every dev dylib; wire it at app startup")
        for parent in sorted(dev):
            if parent != binary and leaf in normal[parent]:
                failures.append(f"{parent} -> {leaf}: a {leaf} edit rebuilds {parent}; move this dependency to {binary}")
    for name in sorted(dev - grouped - visual - {binary}):
        failures.append(f"{name}: register this editable crate in workspace.metadata.dev-app.visual or link the heavy crate through a dev dylib")
    for group in sorted(groups - dev):
        failures.append(f"{group}: connect the dev dylib to {binary}'s link feature")
    for name in sorted(separate):
        if name not in normal:
            failures.append(f"{name}: workspace.metadata.dev-app.separate names no workspace crate")
        elif name in dev:
            failures.append(f"{' -> '.join(path_to(normal, binary, {name}))}: {binary} links {name}; remove it from workspace.metadata.dev-app.separate")
    for name in sorted(normal.keys() - dev - {"app-shell"}):
        if any(fnmatchcase(name, pattern) for pattern in DEPTH):
            path = path_to(normal, name, visual)
            if path:
                failures.append(f"{' -> '.join(path)}: keep visual leaves out of heavy crates; wire the painter at app startup")
    return failures


def dylib_links(root, normal, visual):
    failures = []
    shared = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"].get("dependencies", {})
    for name in sorted(n for n in normal if n == "app-dev" or n.startswith("dev-dylib-")):
        manifest = tomllib.loads((root / "crates" / name / "Cargo.toml").read_text(encoding="utf-8"))
        if name != "app-dev" and "dylib" not in manifest.get("lib", {}).get("crate-type", []):
            failures.append(f"{name}: build the dev group as a dylib")
        features = manifest.get("features", {})
        pending = ["link", "default"]
        active = set()
        while pending:
            entry = pending.pop()
            if entry not in active:
                active.add(entry)
                pending.extend(features.get(entry, ()))
        linked = set()
        for scope in (manifest, *manifest.get("target", {}).values()):
            for alias, spec in scope.get("dependencies", {}).items():
                if not isinstance(spec, dict):
                    linked.add(alias)
                    continue
                if spec.get("workspace") and isinstance(shared.get(alias), dict):
                    spec = {**shared[alias], **spec}
                package = spec.get("package", alias)
                linked.add(package)
                if package.startswith("dev-dylib-") and not (
                    {f"{alias}/link", f"{alias}?/link"} & active or "link" in spec.get("features", ())
                ):
                    failures.append(f"{name}: enable {alias}/link so the dev build links the {package} group")
                required = name != "app-dev" or package in visual or package.startswith("dev-dylib-")
                if required and spec.get("optional") and not (
                    alias in active or f"dep:{alias}" in active or any(f.startswith(alias + "/") for f in active)
                ):
                    failures.append(f"{name}: enable dep:{alias} in the link feature so the dev build links {package}")
        if name == "app-dev":
            for leaf in sorted(set(visual) - linked):
                failures.append(f"{leaf}: declare a normal dependency in {name} so the dev binary links this visual crate")
    return failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--impact", metavar="PACKAGE", help="list possible normal-build dependents")
    args = parser.parse_args()
    normal, all_targets = workspace_graph(ROOT)
    failures = check(normal, all_targets)
    profile = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8")).get("profile", {}).get("dev-app", {}).get("package", {})
    visual = visual_crates(ROOT)
    failures += visual_boundaries(normal, visual, profile, separate_crates(ROOT))
    failures += dylib_links(ROOT, normal, visual)
    ratcheted, notes = ratchets(normal, all_targets, ROOT)
    failures += ratcheted
    for note in notes:
        print(note)
    if failures:
        raise SystemExit("Compilation boundary violations:\n" + "\n".join(failures))
    print(f"PASS: {len(normal)} crates preserve compilation boundaries.")
    for line in rebuild_summary(normal, PRODUCT_DEPTH):
        print(line)
    if args.impact:
        if args.impact not in normal:
            parser.error(f"unknown workspace package: {args.impact}")
        impacted = affected(normal, args.impact)
        print(f"{len(impacted)} possible rebuilds, including {args.impact}:")
        print("\n".join(impacted))
        if args.impact in visual:
            dev = sorted(set(impacted) & dependencies(normal, ["app-dev"]))
            print(f"dev-app rebuilds {len(dev)} crates: {', '.join(dev)}")


if __name__ == "__main__":
    main()
