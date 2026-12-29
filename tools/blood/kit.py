"""Run the pinned Linux compiler. A test executable and its inventory travel together to the target."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

import graph
import libraries


def target_name(value):
    if value in ("windows", "x86_64-pc-windows-msvc"):
        return "windows"
    if value in ("linux", "x86_64-unknown-linux-gnu"):
        return "linux"
    raise SystemExit(f"Unknown target: {value}")


def selected_paths(root, paths):
    root = root.resolve()
    result = []
    for name in paths:
        path = (root / name).resolve()
        if not path.is_relative_to(root) or not path.exists():
            raise SystemExit(f"No such source in this workspace: {name}")
        result.append(path.relative_to(root).as_posix())
    return [] if "." in result else result


def sources(root):
    for base in ("pkg", "apps"):
        for path in sorted((root / base).rglob("*.blood")):
            yield "blood/" + path.relative_to(root).as_posix()
    if (root / "package.lock").is_file():
        yield "blood/package.lock"


def check(root, kit, target, paths):
    if not paths:
        paths = [manifest.parent.relative_to(root).as_posix() for manifest in graph.manifests(root)]
        if not paths:
            raise SystemExit(f"No workspace packages in {root}")
    for name in paths:
        path = root / name
        candidates = path.rglob("*.blood") if path.is_dir() else [path]
        if not any(source.suffix == ".blood" and source.name not in ("package.blood", "workspace.blood")
                   and source.is_file() for source in candidates):
            raise SystemExit(f"No sources matched {name}")
    command = [sys.executable, "-B", kit / "check.py", "--target", target, "--workspace", root, *paths]
    return subprocess.run(command).returncode


def check_derives(root, kit, target, paths):
    """The compiler expands derives during lowering. The standalone checker cannot diagnose their implementation."""
    import first

    with tempfile.TemporaryDirectory() as folder:
        tree = Path(folder)
        (tree / "blood").symlink_to(root, target_is_directory=True)
        files = list(sources(root))
        rows, _, missing = first.lists(folder, files, paths, str(kit / "std"), str(kit / "pkgs"), workspace=True)
        if missing:
            raise SystemExit("Missing packages: " + ", ".join(missing))
        selection = ["blood/" + path + ("" if path.endswith(".blood") else "/") for path in paths] or ["blood/"]
        sources_in_plan = [line.split(" ", 2)[2] for line in rows]
        for prefix in selection:
            if not any(path.startswith(prefix) for path in sources_in_plan):
                raise SystemExit(f"No sources matched {prefix}")
        listing = tree / "sources"
        listing.write_text("\n".join(rows) + "\n", encoding="utf-8")
        command = [kit / "blood-new", listing, threads(), "for", target, "upto", "judge", "first", *selection]
        return subprocess.run(command, cwd=tree).returncode


def threads():
    return os.environ.get("NEW_THREADS", str(os.cpu_count() or 1))


TEST = re.compile(r'(?m)^(?:[ \t]*@target\(os:\s*"(\w+)"\)\s*)?[ \t]*test\s+"((?:[^"\\]|\\.)*)"')


def inventory(root, files, paths, target, key=None):
    selected = tuple("blood/" + name + ("" if name.endswith(".blood") else "/") for name in paths)
    for file in files:
        if not file.endswith(".blood") or selected and not file.startswith(selected):
            continue
        text = (root / file.removeprefix("blood/")).read_text(encoding="utf-8")
        for system, name in TEST.findall(text):
            if system and system != target:
                continue
            if not key or re.search(re.escape(key), name, re.IGNORECASE):
                yield file, name


def compile_tests(root, kit, target, paths, dest, key=None):
    import new_side

    files = list(sources(root))
    expected = list(inventory(root, files, paths, target, key))
    if not expected:
        raise SystemExit(f"No tests for {target} in {paths or root}")
    dest.mkdir(parents=True, exist_ok=True)
    program = dest / ("tests.exe" if target == "windows" else "tests")
    manifest = dest / "tests.json"
    manifest.unlink(missing_ok=True)
    cases = sorted({file for file, _ in expected})
    with tempfile.TemporaryDirectory() as folder:
        tree = Path(folder)
        (tree / "blood").symlink_to(root, target_is_directory=True)
        work = tree / "work"
        why, took = new_side.compiled(folder, files, [case.removeprefix("blood/") for case in cases],
                                      "tests", str(program), str(work), str(kit / "pkgs"),
                                      more=("only", *cases), tests=True, target=target, level=0, known=set())
        print(f"{len(expected)} tests in {len(cases)} files for {target}: {took}", flush=True)
        if why or took.get("left"):
            for file in ("said", "left"):
                if (work / file).exists():
                    print((work / file).read_text(errors="replace"), file=sys.stderr)
            raise SystemExit(why or f"{took['left']} functions were left out")
    libraries.stage(root, target, dest)
    manifest.write_text(json.dumps(dict(target=target, tests=expected, key=key)), encoding="utf-8")


def run_tests(dest):
    plan = json.loads((dest / "tests.json").read_text(encoding="utf-8"))
    target = "windows" if sys.platform == "win32" else "linux"
    if plan["target"] != target or not plan["tests"]:
        raise SystemExit(f"No test plan for {target}")
    program = dest / ("tests.exe" if target == "windows" else "tests")
    expected = Counter(map(tuple, plan["tests"]))
    command = [program]
    if plan["key"]:
        matches = re.compile(re.escape(plan["key"]), re.IGNORECASE)
        command.extend(["0/1", *sorted({matches.search(name)[0] for _, name in expected})])
    with tempfile.TemporaryDirectory() as runtime:
        env = os.environ.copy()
        if target == "linux":
            env.update(LD_LIBRARY_PATH=str(dest), XDG_RUNTIME_DIR=runtime)
        done = subprocess.run(command, capture_output=True, encoding="utf-8", errors="replace", env=env)
    passed = Counter()
    lines = done.stdout.splitlines()
    for line in lines:
        if line.startswith("ok\t"):
            place, _, name = line[3:].partition(" ")
            passed[place.rsplit(":", 2)[0], name] += 1
        else:
            print(line)
    count = expected.total()
    total = r"\d+" if plan["key"] else str(count)
    complete = lines and re.fullmatch(rf"tests to {total}: passed {count}, failed 0, trapped 0, crashed 0", lines[-1])
    if done.returncode or expected != passed or not complete:
        if not complete:
            print(f"Missing or inconsistent final result for {count} tests", file=sys.stderr)
        print(done.stderr, file=sys.stderr)
        for label, cases in (("Not passed", expected - passed), ("Unexpected", passed - expected)):
            for (file, name), count in cases.items():
                print(f"{label} ({count}): {file} {name}", file=sys.stderr)
        return 1
    print(f"Executed and passed all {passed.total()} tests on {target}.")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("check", "check-derives", "test", "build", "lint", "run-tests"))
    parser.add_argument("paths", nargs="*")
    parser.add_argument("--kit", type=Path)
    parser.add_argument("--target", default=os.environ.get("BATTLEPLAN_TARGET") or "linux")
    parser.add_argument("--stage", type=Path)
    parser.add_argument("--against", help="compare the workspace lint warning list with this commit")
    parser.add_argument("-k")
    parser.add_argument("-o", "--output", dest="o", type=Path)
    parser.add_argument("--dev", action="store_true")
    parser.add_argument("--opt", type=int, choices=(0, 2))
    parser.add_argument("--emit", choices=("cdylib",))
    args = parser.parse_intermixed_args()
    if args.against and (args.command != "lint" or args.paths):
        parser.error("--against requires lint on the complete workspace")
    if args.command == "run-tests":
        if not args.stage:
            parser.error("run-tests requires --stage DIR")
        return run_tests(args.stage.resolve())
    if sys.platform != "linux":
        parser.error("Build on Ubuntu 24.04, using WSL on Windows.")
    root = Path.cwd()
    kit = args.kit.resolve()
    target = target_name(args.target)
    if args.command != "build":
        args.paths = selected_paths(root, args.paths)
    if args.command == "check":
        return check(root, kit, target, args.paths)
    if args.command == "lint":
        command = [kit / "lint", "--target", target, *args.paths]
        if args.against:
            import lint_warnings

            return lint_warnings.check(command, args.against)
        return subprocess.run(command).returncode
    sys.path.insert(0, str(kit))
    if args.command == "check-derives":
        return check_derives(root, kit, target, args.paths)
    import build

    if why := build.other_gcc(target == "windows"):
        raise SystemExit(why)
    if args.command == "test":
        if args.stage:
            compile_tests(root, kit, target, args.paths, args.stage.resolve(), args.k)
            return 0
        with tempfile.TemporaryDirectory() as folder:
            compile_tests(root, kit, target, args.paths, Path(folder), args.k)
            return run_tests(Path(folder))
    if len(args.paths) != 1 or not args.o:
        parser.error("build needs one package and -o FILE")
    entry = args.paths[0]
    if args.emit and "/" not in entry and not entry.endswith(".main"):
        entry += ".main"
    level = args.opt if args.opt is not None else (0 if args.dev else 2)
    command = [sys.executable, kit / "build.py", entry, "--target", target, "--level", str(level), "-o", args.o]
    return subprocess.run([*command, *(["--library"] if args.emit else [])]).returncode


if __name__ == "__main__":
    sys.exit(main())
