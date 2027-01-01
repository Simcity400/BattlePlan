"""Run the pinned Linux compiler. A test executable and its inventory travel together to the target."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile

from check import check
import graph
import libraries
from run_tests import FILES, run_tests
import shares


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
        found = [(Path(at).as_posix(), name) for at, _, names in os.walk(root / base) for name in names if name.endswith(".blood")]
        top = len(root.as_posix().rstrip("/")) + 1
        for file in sorted((f"{at[top:]}/{name}" for at, name in found), key=lambda file: file.split("/")):
            yield "blood/" + file
    if (root / "package.lock").is_file():
        yield "blood/package.lock"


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


def cases(root, files, paths, target):
    """Each test that this target has: its file, its name, and the place under which the program lists it."""
    selected = tuple("blood/" + name + ("" if name.endswith(".blood") else "/") for name in paths)
    for file in files:
        if not file.endswith(".blood") or selected and not file.startswith(selected):
            continue
        text = (root / file.removeprefix("blood/")).read_text(encoding="utf-8")
        lines, counted = 1, 0
        for found in TEST.finditer(text) if "test" in text else ():
            system, name = found.groups()
            if system and system != target:
                continue
            start = text.rindex("test", 0, found.start(2))
            lines, counted = lines + text.count("\n", counted, start), start
            yield file, name, f"{lines}:{start - text.rfind(chr(10), 0, start)}"


NAMED = re.compile(r'"((?:pkg|apps)/[\w./-]+)"')


def pack_files(root, cases, archive):
    """What the tests read of the repository, for a machine without a checkout: every file below pkg and apps that is no source,
    and every source and folder of sources that a test names."""
    tracked = subprocess.run(["git", "ls-files", "-z", "--", "pkg", "apps"], cwd=root, capture_output=True, text=True, encoding="utf-8", check=True).stdout.split("\0")[:-1]
    said = {name.rstrip("/") for case in cases for name in NAMED.findall((root / case).read_text(encoding="utf-8"))}
    named = tuple(name + "/" if (root / name).is_dir() else name for name in said)
    with tarfile.open(archive, "w") as files:
        for name in tracked:
            if not name.endswith(".blood") or name.startswith(named):
                files.add(root / name, name)


def kept_c(kit, target):
    """The C that the kit has compiled for this system, whoever asked for it."""
    return list((kit.parent / ("keep-windows" if target == "windows" else "keep")).glob("*.o"))


def stages(report):
    """The seconds by the clock of the compiler's stages, out of its own report."""
    said = report.read_text(encoding="utf-8", errors="replace") if report.is_file() else ""
    found = {"front": re.search(r"in all ([\d.]+) s", said), "making": re.search(r"(?m)^make and back ([\d.]+) s", said)}
    return {stage: float(time[1]) for stage, time in found.items() if time}


def compile_tests(root, kit, target, files, found, dest, key=None):
    """Builds the tests `found`, as `cases` tells them, out of the sources `files`."""
    import new_side

    expected = [(file, name) for file, name, _ in found]
    dest.mkdir(parents=True, exist_ok=True)
    program = dest / ("tests.exe" if target == "windows" else "tests")
    manifest = dest / "tests.json"
    manifest.unlink(missing_ok=True)
    chosen = sorted({file for file, _ in expected})
    named = [file.removeprefix("blood/") for file in chosen]
    if os.environ.get("BATTLEPLAN_ALL_C"):
        named += [package.folder for package in graph.packages(root).values() if package.has_tests and package.folder.startswith("pkg/")]
    with tempfile.TemporaryDirectory() as folder:
        tree = Path(folder)
        (tree / "blood").symlink_to(root, target_is_directory=True)
        work = tree / "work"
        kept = {path.name for path in kept_c(kit, target)}
        why, took = new_side.compiled(folder, files, named,
                                      "tests", str(program), str(work), str(kit / "pkgs"),
                                      more=("only", *chosen), tests=True, target=target, level=0, known=set())
        took |= stages(work / "said")
        took["C compiled"] = sum(path.name not in kept for path in kept_c(kit, target))
        print(f"{len(expected)} tests in {len(chosen)} files for {target}: {took}", flush=True)
        if why or took.get("left"):
            for file in ("said", "left"):
                if (work / file).exists():
                    print((work / file).read_text(errors="replace"), file=sys.stderr)
            raise SystemExit(why or f"{took['left']} functions were left out")
    libraries.stage(root, target, dest)
    known = shares.seconds([(file.removeprefix("blood/"), name) for file, name in expected], target)
    manifest.write_text(json.dumps(dict(target=target, tests=expected, key=key, places=[f"{file}:{place}" for file, _, place in found], seconds=[one for one, _ in known], waits=[waits for _, waits in known])), encoding="utf-8")


def build_program(command, output, *, env=None):
    """Keep the linker report and expose outputs only after every called C function was resolved."""
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as work, tempfile.TemporaryDirectory(dir=output.parent, prefix=".blood-") as stage:
        pending = Path(stage) / output.name
        done = subprocess.run([*command, "--keep", work, "-o", pending], env=env)
        if done.returncode:
            return done.returncode
        report = Path(work) / "said"
        if not report.is_file() or not report.stat().st_size:
            print(f"{output.name}: missing compiler report", file=sys.stderr)
            return 1
        with report.open(encoding="utf-8", errors="replace") as lines:
            missing = [line.rstrip() for line in lines if "no library has" in line]
        if missing:
            for line in missing:
                print(f"{output.name}: {line}", file=sys.stderr)
            return 1
        imports = pending.with_suffix(".lib")
        if imports != pending and imports.is_file():
            imports.replace(output.with_suffix(".lib"))
        pending.replace(output)
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("check", "check-derives", "test", "build", "lint"))
    parser.add_argument("paths", nargs="*")
    parser.add_argument("--kit", type=Path)
    parser.add_argument("--target", default=os.environ.get("BATTLEPLAN_TARGET") or "linux")
    parser.add_argument("--stage", type=Path)
    parser.add_argument("--against", help="compare the workspace lint warning list with this commit")
    parser.add_argument("--share", metavar="AT/COUNT", help="test only one machine's share of the files")
    parser.add_argument("-k")
    parser.add_argument("-o", "--output", dest="o", type=Path)
    parser.add_argument("--dev", action="store_true")
    parser.add_argument("--opt", type=int, choices=(0, 2))
    parser.add_argument("--emit", choices=("cdylib",))
    args = parser.parse_intermixed_args()
    if args.against and (args.command != "lint" or args.paths):
        parser.error("--against requires lint on the complete workspace")
    if sys.platform != "linux":
        parser.error("Build on Ubuntu 24.04, using WSL on Windows.")
    root = Path.cwd()
    kit = args.kit.resolve()
    target = target_name(args.target)
    if args.command != "build":
        args.paths = selected_paths(root, args.paths)
    if args.command == "check":
        sys.path[:0] = [str(kit / "front"), str(kit)]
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
        files = list(sources(root))
        found = sorted(cases(root, files, args.paths, target), key=lambda one: one[0])
        if args.share:
            at, count = map(int, args.share.split("/")[:2])
            tested = {file for file, _, _ in found}
            share = {"blood/" + file for file in shares.share([file.removeprefix("blood/") for file in tested], target, at, count)}
            print(f"share {at} of {count}: {len(share)} of {len(tested)} files with tests", flush=True)
            if not share:
                raise SystemExit("A machine without a file: plan fewer")
            found = [one for one in found if one[0] in share]
        read = {file.removeprefix("blood/") for file, _, _ in found}
        if args.k:
            found = [one for one in found if re.search(re.escape(args.k), one[1], re.IGNORECASE)]
        if not found:
            raise SystemExit(f"No tests for {target} in {args.paths or root}")
        if args.stage:
            compile_tests(root, kit, target, files, found, args.stage.resolve(), args.k)
            pack_files(root, read, args.stage / FILES)
            return 0
        with tempfile.TemporaryDirectory() as folder:
            compile_tests(root, kit, target, files, found, Path(folder), args.k)
            return run_tests(Path(folder))
    if len(args.paths) != 1 or not args.o:
        parser.error("build needs one package and -o FILE")
    entry = args.paths[0]
    if args.emit and "/" not in entry and not entry.endswith(".main"):
        entry += ".main"
    level = args.opt if args.opt is not None else (0 if args.dev else 2)
    command = [sys.executable, kit / "build.py", entry, "--target", target, "--level", str(level)]
    if args.emit:
        command.append("--library")
    return build_program(command, args.o)


if __name__ == "__main__":
    sys.exit(main())
