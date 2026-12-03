"""Check compilation boundaries and report rebuild reach (Python 3.11+).

Reads workspace manifests without compiling or requiring a game installation.
Optional and target-specific edges are included conservatively. Development
dependencies are checked for layer violations but excluded from --impact.
"""

import argparse
from collections import deque
import functools
from pathlib import Path
import re
import tomllib


ROOT = Path(__file__).resolve().parents[1]
GENERATED_TABLES = {"cfg(all())", "cfg(all(windows))", 'cfg(all(target_os = "linux"))'}
OLD_DASHBOARD = {"dashboard", "dashboard-text", "dashboard-query", "dashboard-base", "dashboard-core", "dashboard-effects", "dashboard-follow"} | {
    f"dashboard-{product}" for product in
    ("air", "economy", "intelligence", "land", "naval", "players", "politics", "production", "research", "wars", "world")
}
NEW_STACK = ("native-", "widget-", "scene-")
NEW_STACK_CRATES = {"dataset", "views", "timeline", "bake"}
OLD_STACK_EXCEPTIONS = {
    ("bake", "catalogue"): "bake's stored-state property sweeps every catalogued dataset, and a dev-dependency never reaches a crate above bake",
    ("native-players", "dashboard-base"): "its clock test compares the new clock with the old campaign clock",
    ("native-players", "dashboard-players"): "its clock test compares the new clock with the old campaign clock",
}
RECORDING_EXCEPTIONS = {"dashboard-declare": "a recording crate in all but name: replay-recording writes its summaries"}
DEPTH = {"app-shell": 38, "viewer": 37, "viewer-foundation": 25, "bake": 21, "views": 17, "dataset": 16, "native-*": 18}
NATIVE_TEST_CLOSURE = {"native-*": 117, "native-air": 117, "native-players": 157}
VISITORS = {"dashboard-text": 3, "replay-data": 1, "replay-frame": 4, "replay-tools": 1}
VISITOR = re.compile(r"\bimpl\b[^{;]*\b(?:RowsVisit|RowsPairVisit)\b[^{;]*\bfor\b")


def workspace_graph(root):
    workspace = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    shared = workspace["workspace"].get("dependencies", {})
    manifests = {}
    for pattern in workspace["workspace"]["members"]:
        for directory in root.glob(pattern):
            manifest = directory / "Cargo.toml"
            if manifest.is_file():
                package = tomllib.loads(manifest.read_text(encoding="utf-8"))
                manifests[package["package"]["name"]] = package
    normal = {name: set() for name in manifests}
    all_targets = {name: set() for name in manifests}
    for name, manifest in manifests.items():
        targets = manifest.get("target", {})
        scopes = [manifest, *(scope for cfg, scope in targets.items() if cfg not in GENERATED_TABLES)]
        for scope in scopes:
            for kind in ("dependencies", "build-dependencies", "dev-dependencies"):
                for alias, spec in scope.get(kind, {}).items():
                    if isinstance(spec, dict) and spec.get("workspace"):
                        spec = shared[alias]
                    dependency = spec.get("package", alias) if isinstance(spec, dict) else alias
                    if dependency not in manifests:
                        continue
                    all_targets[name].add(dependency)
                    if kind != "dev-dependencies":
                        normal[name].add(dependency)
    return normal, all_targets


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
    facades = {"engine", "content-reader"}
    for name, dependencies in all_targets.items():
        for dependency in sorted(dependencies & facades):
            failures.append(f"{name} -> {dependency}: depend on the owning libraries")
    layers = {
        "replay-data": {"replay-frame", "replay-derive", "replay"},
        "replay-rows": {"replay-frame", "replay-derive", "replay"},
        "replay-frame": {"replay-derive", "replay"},
        "replay-derive": {"replay"},
    }
    layers.update({
        name: {"replay-frame", "replay-derive", "replay"}
        for name in all_targets
        if name.startswith(("replay-rows-", "replay-tables-"))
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
        if name in {"game-base", "game-model", "replay-data"} or name.startswith(("replay-rows", "replay-tables-")):
            path = path_to(normal, name, readers)
            if path:
                failures.append(" -> ".join(path) + ": row contracts must not compile native readers")
    return failures


def test_reach(normal, all_targets, root, skipped=frozenset()):
    pending = deque([(dependency, [root, dependency]) for dependency in sorted(all_targets[root] - skipped)])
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
    for name in crates:
        source = root / "crates" / name / "src"
        for path in source.rglob("*.rs") if source.is_dir() else []:
            if path.name.endswith("tests.rs") or "tests" in path.relative_to(source).parts[:-1]:
                continue
            found = len(VISITOR.findall(path.read_text(encoding="utf-8")))
            if found:
                counts[name] = counts.get(name, 0) + found
    return counts


def ratchets(normal, all_targets, root):
    failures, notes = [], []
    new_stack = sorted(name for name in all_targets if name.startswith(NEW_STACK) or name in NEW_STACK_CRATES)
    for name in new_stack:
        skipped = frozenset(dependency for owner, dependency in OLD_STACK_EXCEPTIONS if owner == name)
        paths = test_reach(normal, all_targets, name, skipped)
        for forbidden in sorted((OLD_DASHBOARD | {"catalogue"}) & paths.keys()):
            failures.append(" -> ".join(paths[forbidden]) + ": the new stack's builds and tests must not compile catalogue or the old dashboard")
    for name in sorted(normal):
        if name.startswith("replay"):
            paths = test_reach(normal, all_targets, name)
            for reached in sorted(dependency for dependency in paths if dependency.startswith("dashboard") and dependency not in RECORDING_EXCEPTIONS):
                failures.append(" -> ".join(paths[reached]) + ": recording crates must not compile a dashboard")
    longest = depth(normal)
    for pattern, recorded in DEPTH.items():
        for name in sorted(n for n in normal if n == pattern or (pattern.endswith("*") and n.startswith(pattern[:-1]))):
            found = longest(name)
            if found > recorded:
                failures.append(f"{name}: its longest chain of normal dependencies is {found} crates, above the recorded {recorded}")
            elif found < recorded and pattern == name:
                notes.append(f"{name}: its longest chain is {found} crates; lower the recorded number from {recorded}")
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
        if name.startswith("replay-tables-"):
            continue
        recorded = VISITORS.get(name, 0)
        if count > recorded:
            failures.append(f"{name}: {count} generic row visitors outside the table shards, above the recorded {recorded}; dispatch through each table's row operations")
        elif count < recorded:
            notes.append(f"{name}: {count} generic row visitors; lower the recorded number from {recorded}")
    return failures, notes


def affected(graph, changed):
    reverse = {name: set() for name in graph}
    for name, dependencies in graph.items():
        for dependency in dependencies:
            reverse[dependency].add(name)
    pending = [changed]
    seen = set()
    while pending:
        name = pending.pop()
        if name not in seen:
            seen.add(name)
            pending.extend(reverse[name])
    return sorted(seen)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--impact", metavar="PACKAGE", help="list possible normal-build dependents")
    args = parser.parse_args()
    normal, all_targets = workspace_graph(ROOT)
    failures = check(normal, all_targets)
    ratcheted, notes = ratchets(normal, all_targets, ROOT)
    failures += ratcheted
    for note in notes:
        print(note)
    if failures:
        raise SystemExit("Compilation boundary violations:\n" + "\n".join(failures))
    print(f"PASS: {len(normal)} crates preserve compilation boundaries.")
    if args.impact:
        if args.impact not in normal:
            parser.error(f"unknown workspace package: {args.impact}")
        impacted = affected(normal, args.impact)
        print(f"{len(impacted)} possible rebuilds, including {args.impact}:")
        print("\n".join(impacted))


if __name__ == "__main__":
    main()
