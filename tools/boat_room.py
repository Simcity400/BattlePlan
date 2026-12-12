"""The room a Boat machine keeps for a job: its build trees are a cache, freed before a job that would not fit (ADR 1001)."""
from pathlib import Path
import shutil

GIB = 2 ** 30
NEED_BYTES = 20 * GIB
NO_ROOM = 77
WINDOWS = "x86_64-pc-windows-msvc"
TREES = ("target", "target-linux")
STALE = ("target-test",)


def cache_budget_gib(disk_bytes):
    """The size the shared compile cache may grow to on a machine: four fifths of its disk. What really bounds it is the room every job needs, which the cache is told to keep free."""
    return max(10, int(disk_bytes * 4 / 5 / GIB))


def job_tree(mode, args):
    """The build tree and profile a runner job compiles into."""
    if mode == "headless":
        return "target-linux", "release"
    flags = args[:args.index("--")] if "--" in args else args
    profile = "debug"
    for index, arg in enumerate(flags):
        if arg == "--release":
            profile = "release"
        elif arg == "--profile" and index + 1 < len(flags):
            profile = flags[index + 1]
        elif arg.startswith("--profile="):
            profile = arg.split("=", 1)[1]
    return "target", {"dev": "debug", "test": "debug", "bench": "release"}.get(profile, profile)


def profiles(root, tree):
    """Each profile folder of a build tree, with its Windows twin, keyed by name."""
    found = {}
    for base in (root / tree, root / tree / WINDOWS):
        if base.is_symlink():
            break
        if base.is_dir():
            for path in base.iterdir():
                if path.is_dir() and not path.is_symlink() and path.name != WINDOWS:
                    found.setdefault(path.name, []).append(path)
    return found


def candidates(root, tree, profile):
    """What a job may free, in order: trees no tool writes, every other profile least recently built first, then its own whole tree."""
    stale = [[root / name] for name in STALE]
    others = [paths for name in TREES for key, paths in profiles(root, name).items() if (name, key) != (tree, profile)]
    others.sort(key=lambda paths: max(path.stat().st_mtime for path in paths))
    return [*stale, *others, [root / tree]]


def make_room(root, need, tree, profile, *, free=None, remove=shutil.rmtree, say=print):
    """Frees build caches until `need` bytes are free; False when the machine cannot hold the job even without them."""
    free = free or (lambda: shutil.disk_usage(root).free)
    for group in candidates(Path(root), tree, profile):
        if free() >= need:
            return True
        present = [path for path in group if not path.is_symlink() and path.exists()]
        for path in present:
            remove(path)
        if present:
            names = ", ".join(path.relative_to(root).as_posix() for path in present)
            say(f"Boat room: removed {names}; {free() / GIB:.1f} GiB free, the job needs {need / GIB:.0f} GiB")
    if free() >= need:
        return True
    say(f"Boat room: {free() / GIB:.1f} GiB free with every build cache removed; the job needs {need / GIB:.0f} GiB")
    return False
