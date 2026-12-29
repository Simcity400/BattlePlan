"""Check the native game layout, the list of what each column reads, and link the Linux collector's C before a Blood build.

    python3 tools/blood/linux_probe.py      Linux, with Clang and binutils
"""
from collections import defaultdict
from pathlib import Path
import re
import subprocess
import sys
import tempfile

import linux
import graph
from tickets import Refused


def link_inputs(manifest):
    """The lists that apply on Linux, including what both systems share."""
    inputs = defaultdict(list)
    for link in re.findall(r"\b(?:common|linux):\s*Link\s*\{([^{}]*)\}", linux.uncommented(manifest)):
        for field, items in re.findall(r"(\w+):\s*\[([^\]]*)\]", link):
            inputs[field].extend(re.findall(r'"([^"]+)"', items))
    return inputs


# The Windows DLL alone publishes these entries (dll.c, files.c, notes.c, walk.c).
# The Linux library installs its own hooks and takes its session from the preload.
WINDOWS_CORE = {
    "core_occupied", "core_family_stands", "core_family_is_there", "core_stay", "core_session_at",
    "core_walk", "core_walk_at", "core_walk_had_run", "core_has_run_since", "core_walk_out",
    "core_walk_word", "core_walk_ends", "core_walk_stack", "core_note_way",
}


def check_core(source, defined):
    """Check the reverse direction too. A Blood-only caller leaves no undefined C symbol."""
    source = linux.uncommented(source)
    declared = {}
    for service, body in re.findall(r"\bextern\s+service\s+(NativeCore|Core)\s*\{([^{}]*)\}", source):
        for name, symbol in re.findall(r'\bfn\s+(\w+)\s*\([^)]*\)[^="{}]*=\s*"(\w+)"', body):
            declared[f"{service}.{name}"] = symbol
    code = re.sub(r'"(?:[^"\\]|\\.)*"', '""', source)
    called = set(re.findall(r'\b((?:NativeCore|Core)\.\w+)\s*\(', code))
    missing = called - declared.keys()
    if missing:
        raise Refused("Collector service has no declaration for " + ", ".join(sorted(missing)))
    missing = set(declared.values()) - WINDOWS_CORE - defined
    if missing:
        raise Refused("Linux has no definition for collector service " + ", ".join(sorted(missing)))


def check(root, tree, out):
    engine = tree / "pkg" / "engine"
    if lines := [*linux.left(engine, *linux.numbers(engine))]:
        raise Refused("\n".join(["the native layout is not whole (`python tools/blood.py linux left`)", *lines]))
    # In a game that nobody knows a column is withheld by what its reader reads. A list of yesterday judges it by something else.
    if (tree / "pkg/exe/linux/readers.blood").is_file():
        import witness
        if not witness.is_current():
            raise Refused("the collector or the engine reads something else than readers.blood says: python tools/blood/witness.py")
    linux.blood.join.join(tree / "pkg")
    packages = graph.packages(root)
    # These packages supply the native side of the collector. Its other
    # dependencies include third-party archives installed by the full build.
    collector = {"collector_linux", "collector", "engine", "sys"}
    programs = graph.below(packages, {"battleplan", "battleplan_cli", "battleplan_linux_recorder"})
    objects = []
    for name in sorted(collector | programs):
        folder = root / packages[name].folder
        inputs = link_inputs((folder / "package.blood").read_text(encoding="utf-8"))
        sources = inputs["c_sources"]
        for source in sources:
            if not (folder / source).is_file():
                raise Refused(f"{name}: no Linux source {source}")
        if name not in collector or not sources:
            continue
        includes = [f"-I{path}" for path in inputs["include_dirs"]]
        target = out / f"{name}.o"
        subprocess.run(["clang", "-fPIC", "-nostdlib", "-r", *inputs["c_flags"], *includes,
                        *sources, "-o", target], cwd=folder, check=True)
        objects.append(target)

    # Calls back into Blood are resolved only when Blood links the library. A
    # call into another C file must already have an implementation on Linux.
    library = out / "native.o"
    subprocess.run(["ld", "-r", *objects, "-o", library], check=True)
    undefined = subprocess.check_output(["nm", "-u", library], text=True)
    app = root / packages["collector_linux"].folder
    exports = {symbol for path in app.glob("*.blood")
               for symbol in re.findall(r'@export\("(\w+)"\)', linux.uncommented(path.read_text(encoding="utf-8")))}
    missing = set(re.findall(r"\bU ((?:core|slots|sys|engine|crew|collector)_\w+)", undefined)) - exports
    if missing:
        raise Refused("Linux collector has no definition for " + ", ".join(sorted(missing)))
    core = tree / "pkg/collector/core"
    source = "\n".join(path.read_text(encoding="utf-8") for path in core.glob("*.blood") if not path.name.endswith("_tests.blood"))
    defined = subprocess.check_output(["nm", "-g", "--defined-only", library], text=True)
    check_core(source, {line.split()[-1] for line in defined.splitlines() if line.strip()})
    print("Linux layout, sources, collector C linkage and core services pass")


if __name__ == "__main__":
    try:
        with tempfile.TemporaryDirectory() as temp:
            check(linux.blood.ROOT, linux.blood.TREE, Path(temp).resolve())
    except (OSError, Refused, subprocess.CalledProcessError) as error:
        sys.exit(f"linux_probe: {error}")
