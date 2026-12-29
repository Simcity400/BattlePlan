"""Our graphics library: vendor/bgpu as a file that can lie where wgpu-native does (Python 3.11+).

    python tools/blood.py bgpu [windows|linux|linux-static]   the folder that holds it, made first if there is none
    python tools/blood.py bgpu check|lint|test [..]    the compiler's own commands on vendor/bgpu
    python tools/blood.py bgpu proven                  check and test it, once for each state

It is a workspace of its own, so nothing that is done to the app reads it. One build serves every worktree, in the repository's Git
folder under the hash of the sources, the compiler and the system. `python tools/blood.py libs` lays it into
pkg/wgpu/lib, and `WGPU=wgpu-native` before it lays the other there. A program is the same with both: the file beside it
decides."""
import hashlib
import os
from pathlib import Path
import shutil
import sys
import tempfile

sys.path.append(str(Path(__file__).resolve().parents[1]))

import blood
from cargo_lib import lines
from tickets import Refused

FOLDER = blood.TREE / "vendor" / "bgpu"
SYSTEMS = {
    "windows": ("wgpu_native.dll", "x86_64-pc-windows-msvc", "bgpu_c.any"),
    "linux": ("libwgpu_native.so", blood.LINUX_TARGET, "bgpu_c"),
    "linux-static": ("libwgpu_native.a", blood.LINUX_TARGET, "bgpu_c"),
}
HERE = "windows" if os.name == "nt" else "linux"
NOTICES = ("LICENSE", "THIRD-PARTY-NOTICES.md")


def mark(system, tests=False):
    """What the library is made of: another source, compiler, system or way to build it makes another one. A test is only part of
    what is proven."""
    found = sorted((path.relative_to(FOLDER).as_posix(), path) for path in FOLDER.rglob("*")
                   if path.is_file() and not any(part.startswith(".blood") or part == "build" for part in path.relative_to(FOLDER).parts)
                   and (tests or not path.name.endswith("_tests.blood")))
    parts = [system.encode(), lines(blood.TREE / "toolchain" / "pin.toml"), lines(Path(__file__))]
    for name, path in found:
        parts += [name.encode(), lines(path)]
    return hashlib.sha256(b"\0".join(hashlib.sha256(part).digest() for part in parts)).hexdigest()


def built(system=HERE):
    """The folder that holds the finished library, which is made first if this repository has none."""
    shared = blood.shared() / "libs"
    folder, (name, target, root) = shared / f"bgpu-{system}-{mark(system)[:16]}", SYSTEMS[system]
    if folder.is_dir():
        if blood.glibc.check_file(folder / name, require_elf=system == "linux"):
            raise Refused(f"cached bgpu {folder / name} asks for a newer glibc or runtime than supported")
        return folder
    shared.mkdir(parents=True, exist_ok=True)
    print(f"bgpu for {system} is built once for this state of vendor/bgpu", file=sys.stderr, flush=True)
    with tempfile.TemporaryDirectory(dir=shared, prefix="new-", ignore_cleanup_errors=True) as staged:
        made, new = Path(staged) / "made" / name, Path(staged) / "library"
        made.parent.mkdir()
        emit = ["staticlib"] if system == "linux-static" else ["cdylib", *blood.FINAL]
        words = [root, "--emit", *emit, "--rt-prefix", "bgpu", "--target", target, "-o", str(made)]
        if code := blood.compiler("build", words, tree=FOLDER, BLOOD_CPU="generic", FRESH="1"):
            raise Refused(f"bgpu was not built: exit {code}" + (", which is a computer without memory left: ask again" if code == 247 else ""))
        if blood.wide_instructions(made):
            raise Refused("bgpu was built, but not for every processor")
        if blood.glibc.check_file(made, require_elf=system == "linux"):
            raise Refused("bgpu was built, but asks for a newer glibc or runtime than supported")
        new.mkdir()
        for path in (made, *(FOLDER / notice for notice in NOTICES)):
            shutil.copy2(path, new)
        if not folder.is_dir():
            new.rename(folder)
    return folder


def lies_in(folder):
    """Whether tools/blood/libs.py laid our library there, and not wgpu-native."""
    mark = Path(folder) / ".pinned"
    return mark.is_file() and mark.read_text(encoding="utf-8").split()[-1].startswith("bgpu-")


def proven():
    """Checks and tests the library unless this very state of it has passed."""
    passed = blood.shared() / "accepted" / f"bgpu-{mark(HERE, tests=True)}"
    if not passed.is_file():
        for command in ("check", "test"):
            if code := blood.compiler(command, [], tree=FOLDER, BLOOD_CPU="generic"):
                return code
        passed.parent.mkdir(parents=True, exist_ok=True)
        passed.touch()
    print("bgpu passes")
    return 0


def main(arguments):
    try:
        if arguments[:1] == ["proven"]:
            return proven()
        if arguments[:1] and arguments[0] in ("check", "lint", "test"):
            return blood.compiler(arguments[0], arguments[1:], tree=FOLDER)
        if len(arguments) > 1 or arguments and arguments[0] not in SYSTEMS:
            raise Refused(f"say one of {', '.join(SYSTEMS)}, or check, lint, test or proven")
        print(built(*arguments))
    except Refused as refusal:
        print(f"bgpu.py: {refusal}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
