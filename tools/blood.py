"""Build and test BattlePlan with the pinned Linux compiler (Python 3.11+).

    python tools/blood.py setup [--from DIR] [--offline]    verify the compiler and install libraries
    python tools/blood.py check|test|lint [PATH ...]         run the compiler in this workspace
    python tools/blood.py build PROGRAM [--dev]              build an app, tool or library
    python tools/blood.py ci [--base REF]                     run the pre-merge checks
    python tools/blood.py ticket [KIND -- COMMAND ...]       list or take a machine ticket
    python tools/blood.py config [NAME VALUE]                read or set shared machine settings

BATTLEPLAN_TARGET selects linux or windows. Cross compilation needs the SDK in BLOOD_XWIN.
A Windows test job runs the binaries produced on Linux with tools/blood/run_tests.py.
"""
import argparse
import contextlib
from collections import deque
from concurrent.futures import ProcessPoolExecutor
import filecmp
from functools import cache
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]

from build_state import write_json
from check_support import git_common_dir, workspace
import glibc
import graph
import join
import native_names
import started
import switch_tables
import tickets
from tickets import Refused

TREE = workspace(ROOT)
EXE, LIBRARY = (".exe", ".dll") if os.name == "nt" else ("", ".so")
PARTS = ("blood-new", "build.py", "first.py", "new_side.py", "packages.py", "std", "plain", "win")
KIT = (*PARTS, "pkgs", "licences", "SHA256SUMS", "check.py", "front", "lint", "lint-front", "blood-lint")
ELSEWHERE = {"build", "check", "lint", "test"}
PROGRAMS = {"battleplan": "battleplan", "cli": "battleplan-cli", "recorder": "battleplan-recorder", "collector": "collector"}
OWN_TOOLS = {"inputshim": "inputshim", "inputshim-inject": "inputshim-inject"}
LIBRARIES = {"collector", "inputshim"}
NATIVE = {"linux-recorder": ("recorder_linux", "battleplan-linux-recorder"), "linux-collector": ("collector_linux", "libbattleplan_collector.so")}
LINUX_PROGRAMS = {"linux-app": "battleplan", "linux-cli": "cli", **{name: folder for name, (folder, _) in NATIVE.items()}}
LINUX_TARGET = "x86_64-unknown-linux-gnu"
SETTINGS = {"from": "", "boat": "", "quiet": "", "heavy": "2", "card": "2"}
FINAL = ("--opt", "2")
BMI2 = rb"\t(?:bzhi|mulx|pdep|pext|rorx|sarx|shlx|shrx)[lq]?\b"
WIDE = re.compile(rb"\tv(?!err\b|erw\b)\w+\b|\tk\w+\b|" + BMI2)


@cache
def shared():
    return git_common_dir(ROOT) / "blood"


def saved():
    try:
        return json.loads((shared() / "settings.json").read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {}


def setting(name):
    return os.environ.get(f"BATTLEPLAN_BLOOD_{name.upper()}") or saved().get(name) or SETTINGS[name]


def quiet_file():
    return Path(setting("quiet") or shared() / "QUIET")


def played():
    """Whether the game runs under a ticket now. Beside a play one program that draws is enough: more would be in its measures."""
    folder = shared() / "tickets"
    with tickets.gate(folder):
        return any("game" in one["kinds"] and one["state"] == "holds" and one.get("plays_game", True) for one in tickets.requests(folder).values())


def ticket(kinds, why, *, plays_game=None):
    room = {"heavy": int(setting("heavy")), "card": int(setting("card")), "game": 1}
    return tickets.ticket(shared() / "tickets", kinds, ROOT.name, why, room, quiet_file(), plays_game=plays_game)


def sha256(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def long_path(folder):
    """Windows' store includes nested directories named by full hashes."""
    if os.name == "nt" and not str(folder).startswith("\\\\"):
        return Path("\\\\?\\" + str(folder.absolute()))
    return folder


def fingerprint(folder):
    """Hash the kit by path, size and SHA-256, omitting FFI summaries the compiler generates during a locked load."""
    folder = long_path(folder)
    summaries = folder / "pkgs/ffi-symbols"
    alias = folder / "front/std"
    linked = alias.is_symlink()
    if linked and alias.readlink() != Path("../std"):
        raise Refused(f"{alias} must point to the toolchain's std")
    lines = []
    for part in KIT:
        root = folder / part
        for path in (root, *root.rglob("*")):
            if path.is_file() and summaries not in path.parents:
                line = f"{path.relative_to(folder).as_posix()} {path.stat().st_size} {sha256(path)}\n"
                lines.append(line)
                if linked and part == "std":
                    lines.append("front/" + line)
    return hashlib.sha256("".join(sorted(lines)).encode()).hexdigest()


def pinned():
    pin = tomllib.loads((TREE / "toolchain" / "pin.toml").read_text(encoding="utf-8"))["release"]
    folder = os.environ.get("BATTLEPLAN_BLOOD_KIT")
    return pin, Path(folder) if folder else shared() / "toolchains" / pin["toolchain"][:16]


def toolchain():
    pin, folder = pinned()
    compiler = folder / PARTS[0]
    if not compiler.is_file():
        raise Refused("The compiler this tree is pinned to is not installed: python tools/blood.py setup")
    if sha256(compiler) != pin["compiler"]:
        raise Refused(f"{compiler} is not the pinned compiler: delete {folder}, then python tools/blood.py setup")
    if fingerprint(folder) != pin["toolchain"]:
        raise Refused(f"{folder} no longer holds the pinned toolchain")
    return folder


def environment(folder, compiles=True, **more):
    limits = {} if not compiles or "timing" in tickets.held() else {"NEW_THREADS": "4"}
    return {**limits, **os.environ, "BLOOD_NO_RELR": "1", "BATTLEPLAN_BLOOD_KIT": str(folder), **more}


def driver(folder):
    return [sys.executable, "-B", str(ROOT / "tools/blood/kit.py"), "--kit", str(folder)]


def located(arguments, tree=None):
    """Write a path into the workspace from where the compiler runs."""
    found, tree = [], tree or TREE
    for word in arguments:
        path = Path(os.path.abspath(word))
        rewrite = not word.startswith("-") and not (tree / word).exists() and path.exists() and tree in path.parents
        found.append(path.relative_to(tree).as_posix() if rewrite else word)
    return found


def kind(command, arguments):
    """Whether a compiler command fills the computer: the first one of a checkout, one over everything, a release build."""
    named = any(not word.startswith("-") for word in arguments)
    release = command == "build" and "--dev" not in arguments or "--release" in arguments
    cold = not (TREE / "build").is_dir()
    return "heavy" if cold or release or command in ("check", "lint", "test") and not named else "light"


def compiler(command, arguments, needs=None, tree=None, **more):
    """Run in the app's workspace, or in `tree` for a library with a workspace of its own."""
    where = tree or TREE
    if tree is None and command in ("build", "check", "test"):
        native_names.check(TREE)
    if command == "build":
        more["BLOOD_NO_RELR"] = "1"
    if command in ELSEWHERE and needs is None and not os.environ.get("HERE") and (script := setting("boat")):
        if tree is None:
            join.join(TREE / "pkg")
        code = subprocess.call([sys.executable, script, command, *located(arguments, tree)], cwd=where, env={**os.environ, **more})
        if code != 75:
            return code
    folder = toolchain()
    weight = "heavy" if more.get("FRESH") else kind(command, arguments)
    with ticket([needs or weight], " ".join([command, *arguments])):
        if tree is None:
            join.join(TREE / "pkg")
        return tickets.run([*driver(folder), command, *located(arguments, tree)], environment(folder, **more), cwd=where)


def llvm(name):
    """A program of LLVM, on PATH or where its installer puts it."""
    usual = Path(os.environ.get("ProgramFiles", "")) / "LLVM" / "bin" / f"{name}{EXE}"
    return shutil.which(name) or (str(usual) if usual.is_file() else None)


def lacking():
    """What a build needs from this computer and does not find."""
    required = ["gcc", "g++", "llvm-objdump"]
    if os.environ.get("BATTLEPLAN_TARGET") == "windows":
        required += ["x86_64-w64-mingw32-gcc", "x86_64-w64-mingw32-g++"]
    return [name for name in required if not shutil.which(name)]


def unpack_kit(archive, out):
    """Only ordinary files under a known component can enter the installation."""
    with tarfile.open(archive) as files:
        members = {PurePosixPath(member.name): member for member in files if member.isfile()}
        top = min((path.parent for path in members if path.name == PARTS[0]), key=lambda path: len(path.parts), default=None)
        if top is None:
            raise Refused(f"{archive} holds no {PARTS[0]}")
        alias = top / "front/std"
        linked = False
        for member in files:
            if member.issym() or member.islnk():
                if linked or not member.issym() or PurePosixPath(member.name) != alias or member.linkname != "../std":
                    raise Refused(f"Unexpected link in {archive}: {member.name}")
                linked = True
        if linked and any(path == alias or alias in path.parents for path in members):
            raise Refused(f"Conflicting files under {alias}")
        for path, member in members.items():
            if top not in path.parents:
                continue
            place = path.relative_to(top)
            if place.parts[0] not in KIT or ".." in place.parts or "\\" in member.name or ":" in member.name:
                continue
            (out / place).parent.mkdir(parents=True, exist_ok=True)
            with files.extractfile(member) as held, (out / place).open("wb") as file:
                shutil.copyfileobj(held, file, 1 << 20)
            (out / place).chmod(0o755 if len(place.parts) == 1 or member.mode & 0o111 else 0o644)
        if linked:
            shutil.copytree(out / "std", out / "front/std")


def install(source, offline=False):
    """Check the archive before extracting, then check the complete installation, even on a cache hit."""
    pin, folder = pinned()
    if folder.is_dir():
        if fingerprint(folder) != pin["toolchain"]:
            raise Refused(f"{folder} no longer holds the pinned toolchain")
        return folder
    source = Path(source).resolve() if source else None
    folder.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=long_path(folder.parent), prefix="new-") as staged:
        copy = Path(staged) / "toolchain"
        if source and (source / PARTS[0]).is_file():
            for part in KIT:
                item = long_path(source) / part
                if item.is_dir():
                    shutil.copytree(item, copy / part)
                elif item.is_file():
                    copy.mkdir(exist_ok=True)
                    shutil.copyfile(item, copy / part)
                    (copy / part).chmod(0o755)
        else:
            name = pin.get("archive", "toolchain.tar.gz")
            archive = source / name if source else None
            if not archive or not archive.is_file():
                address = pin.get("address") or os.environ.get("BATTLEPLAN_BLOOD_ARCHIVE")
                if offline or not address:
                    raise Refused(f"Name the folder holding {name} with setup --from DIR, or set BATTLEPLAN_BLOOD_ARCHIVE to its URL")
                archive = Path(staged) / name
                with urllib.request.urlopen(address, timeout=120) as answer, archive.open("wb") as file:
                    shutil.copyfileobj(answer, file, 1 << 20)
            if "sha256" in pin and sha256(archive) != pin["sha256"]:
                raise Refused(f"{name} does not have the pinned SHA-256 {pin['sha256']}")
            unpack_kit(archive, copy)
        if not all((copy / part).exists() for part in PARTS):
            raise Refused(f"The toolchain needs {', '.join(PARTS)}")
        if (found := fingerprint(copy)) != pin["toolchain"] or sha256(copy / PARTS[0]) != pin["compiler"]:
            raise Refused(f"{source or name} holds toolchain {found} with compiler {sha256(copy / PARTS[0])}, but toolchain/pin.toml names {pin['toolchain']}")
        try:
            copy.rename(long_path(folder))
        except OSError:
            if not folder.is_dir() or fingerprint(folder) != pin["toolchain"]:
                raise
    return folder


def setup(arguments):
    parser = argparse.ArgumentParser(prog="python tools/blood.py setup")
    parser.add_argument("--from", dest="source", default=setting("from"), help="folder with the kit and library archives")
    parser.add_argument("--offline", action="store_true", help="use only local files and the verified cache")
    args = parser.parse_args(arguments)
    if missing := lacking():
        raise Refused(f"This computer lacks {', '.join(missing)}")
    kit = install(args.source, args.offline)
    print(f"compiler: {kit}", flush=True)
    libraries = [sys.executable, str(ROOT / "tools" / "blood" / "libs.py")]
    if args.source:
        libraries.extend(["--from", args.source])
    if args.offline:
        libraries.append("--offline")
    if code := subprocess.run(libraries, env=environment(kit)).returncode:
        return code
    return 0


CORE_KEEP_WIDE = [*(("vextractf128", {f"ymm{number}"}) for number in range(16)), ("vzeroupper", set()), *(("vinsertf128", {f"ymm{number}"}) for number in range(16))]


def native_watch_wide():
    """The same of `core_native_watch` in apps/collector_linux/native/stubs.S: `core_wide` says there what the processor and the system have, and
    each stretch keeps or gives back all sixteen registers in the width that it found."""
    def every(kind, *before):
        return [form for number in range(16) for form in (*((name, {f"xmm{number}"}) for name in before), ("vmovaps", {f"{kind}{number}"}))]

    def joined(kind):
        return [("vorps", {f"{kind}{at}", f"{kind}{at + step}"}) for step in (1, 2, 4, 8) for at in range(0, 16, 2 * step)]

    end = ("vzeroupper", set())
    return [*every("ymm", "vmovq"), *joined("ymm"), ("vextractf128", {"ymm0", "xmm1"}), ("vptest", {"xmm1"}), end,
            *every("zmm", "vmovq"), *joined("zmm"), ("vextractf64x4", {"zmm0", "ymm1"}), ("vextractf128", {"ymm0", "xmm2"}), ("vptest", {"ymm1"}), ("vptest", {"xmm2"}), end,
            *every("zmm", "vmovq"), end, *every("ymm", "vmovq"), end, *every("xmm", "vmovq"),
            *every("zmm"), end, *every("ymm"), *every("xmm")]


KEEPS_WIDE = {"collector": CORE_KEEP_WIDE, "linux-collector": native_watch_wide()}


def wide_form(line):
    """What an instruction does, and with which wide registers, however its operands are written."""
    does = line.partition("\t")[2]
    return does.split()[0], set(re.findall(r"%([xyz]mm\d+)", does))


def without(allowed, found):
    """The instructions but for the one stretch that is allowed, whole and once."""
    forms = [wide_form(line) for line in found]
    for at in range(len(found) - len(allowed) + 1 if allowed else 0):
        if forms[at:at + len(allowed)] == allowed:
            return found[:at] + found[at + len(allowed):]
    return found


DOOR = re.compile(r"cmpl\t\$0x1, \S+\(%rip\)\s+# (0x[0-9a-f]+).*\nje\t(0x\w+).*\njg\t(0x\w+).*\njmp\t(0x\w+).*")
EVEX = re.compile(r"^[0-9a-f]+:\s+(?:(?:26|2e|36|3e|64|65|67)\s+)*62\s")


def behind_the_door(start, end, lines, choices):
    """What is wrong with the section `wide`, by its own instructions."""
    door = DOOR.fullmatch("\n".join(line.partition("\t")[2].strip() for line in lines[:4]))
    if not door:
        return [f"its first instructions aren't the door: {' / '.join(lines[:4])}"]
    choice, avx2, avx512, words = (int(one, 16) for one in door.groups())
    if choice not in choices:
        return [f"the door reads {choice:#x} instead of the CPU selection"]
    if not (start < avx2 < end and start < avx512 < end) or start <= words < end:
        return [f"the door leads elsewhere: {' / '.join(lines[:4])}"]
    wrong = []
    for line in lines[4:]:
        at = int(line.partition(":")[0], 16)
        if (re.search(BMI2, line.encode())
                or at < min(avx2, avx512) and WIDE.search(line.encode())
                or avx2 <= at and not avx2 < avx512 <= at and (EVEX.match(line) or re.search(r"%zmm|%k\d", line))):
            wrong.append(line)
    return wrong


def wide_exports(program, start, end):
    """PE exports use 32-bit RVAs, including those without names."""
    headers = native_names.pe_headers(program)
    base = re.search(r"^ImageBase\s+([0-9a-fA-F]+)", headers, re.M)
    table = headers.partition("Export Table:")[2]
    if not table:
        return []
    exports = re.findall(r"^\s*\d+\s+(0x[0-9a-f]+)\b", table, re.M)
    if not exports:
        raise Refused(f"llvm-objdump could not read the exports of {program}")
    addresses = (int(base[1], 16) + int(rva, 16) for rva in exports)
    return [f"export at {address:#x} bypasses the CPU check" for address in addresses if start < address < end]


def wide_section(program):
    """Where the section `wide` of a program begins and ends, or two zeros."""
    listed = subprocess.run([llvm("llvm-objdump"), "-h", str(program)], capture_output=True, text=True)
    if listed.returncode:
        raise Refused(f"llvm-objdump could not read {program}")
    found = re.search(r"^\s*\d+ wide +([0-9a-f]+) ([0-9a-f]+)", listed.stdout, re.M)
    return (int(found[2], 16), int(found[2], 16) + int(found[1], 16)) if found else (0, 0)


def from_outside(start, end, lines, data):
    """What leads into the section past its door: instructions of the rest of the program, and addresses that lie in its data."""
    inside = lambda word: start < int(word, 16) < end
    wrong = [line for line in lines if any(inside(word) for word in re.findall(r"0x([0-9a-f]+)", line.partition("\t")[2]))]
    for page in range(start >> 12, (end - 1 >> 12) + 1):
        low, *rest = (page << 12).to_bytes(8, "little")[1:]
        for found in re.finditer(b"(?=(.[" + b"".join(re.escape(bytes([low | one])) for one in range(16)) + b"]" + re.escape(bytes(rest)) + b"))", data, re.S):
            if start < (address := int.from_bytes(found[1], "little")) < end:
                wrong.append(f"the data at {found.start():#x} of the file names {address:#x}")
    return wrong


READERS = 8
AVX512_LIMIT = [b"movl\t$0x2, %edx", b"cmpl\t%edx, %eax", b"cmoval\t%edx, %eax"]
CPU_STORE = re.compile(rb"\tmovl\t%eax, \S*\(%rip\)\s+# (0x[0-9a-f]+)")


def stretches(program, count):
    """The addresses of a program in up to `count` parts, each but the first from where a function begins, so that reading them one by
    one meets every instruction that reading it in one go does."""
    starts = switch_tables.functions(program) if count > 1 else []
    cuts = sorted({starts[len(starts) * at // count] for at in range(1, count)}) if len(starts) >= count else []
    return list(zip([0, *cuts], [*cuts, None]))


def read_stretch(program, begin, stop, start, end):
    """What a stretch of the program holds: wide instructions, those of the section `wide` (from `start` to `end`), others that name a place in
    it, where a function asks for the CPU, and which calls' results are kept."""
    seeks = [WIDE.pattern, *(b"0x%x[0-9a-f]{3}\\b" % page for page in (range(start >> 12, (end - 1 >> 12) + 1) if end else ()))]
    wanted, wide, inside, others = re.compile(b"|".join(seeks)), [], [], []
    probes, stores = [], []
    previous = deque(maxlen=1 + len(AVX512_LIMIT))
    last_return, state = max(begin - 1, 0), None
    display = [] if end else ["--no-show-raw-insn"]
    display += [f"--start-address={begin:#x}"] if begin else []
    display += [f"--stop-address={stop:#x}"] if stop else []
    with subprocess.Popen([llvm("llvm-objdump"), "-d", *display, str(program)], stdout=subprocess.PIPE) as listing:
        section = b""
        for line in listing.stdout:
            if line.startswith(b"Disassembly of section "):
                section = line.split()[-1].rstrip(b":")
                previous.clear()
                last_return, state = max(begin - 1, 0), None
            elif section == b"wide":
                if b"\t" in line:
                    inside.append(line.decode(errors="replace").strip())
            else:
                if wanted.search(line):
                    (wide if WIDE.search(line) else others).append(line.decode(errors="replace").strip())
                if end:
                    if b"\tret" in line:
                        last_return = int(line.partition(b":")[0], 16)
                        state = None
                    elif b"\txgetbv" in line:
                        state = int(line.partition(b":")[0], 16)
                    elif state and b"\tcpuid" in line:
                        probes.append((last_return, state))
                        state = None
                    elif previous and b"\tmovl\t%eax," in line and (store := CPU_STORE.search(line)):
                        entry = previous[-1]
                        if len(previous) == previous.maxlen:
                            probe, *limit = previous
                            if [step.partition(b"\t")[2].strip() for step in limit] == AVX512_LIMIT:
                                entry = probe
                        call = re.search(rb"\tcallq\t(0x[0-9a-f]+)", entry)
                        if call:
                            stores.append((int(call[1], 16), int(store[1], 16)))
                    previous.append(line)
    if listing.returncode:
        raise Refused(f"llvm-objdump could not read {program}")
    return wide, inside, others, probes, stores


def read_code(program, start, end, count):
    """`read_stretch` of the whole program, `count` stretches at once."""
    parts = stretches(program, count)
    if len(parts) == 1:
        return read_stretch(program, 0, None, start, end)
    with ProcessPoolExecutor(len(parts)) as pool:
        read = [pool.submit(read_stretch, program, *part, start, end) for part in parts]
        return tuple([one for found in lists for one in found] for lists in zip(*(each.result() for each in read)))


def wide_code(program, allowed=(), count=None):
    """The instructions of a finished program that a processor without AVX could meet, but for the stretch that is `allowed`."""
    start, end = wide_section(program)
    wide, inside, others, probes, stores = read_code(program, start, end, count or min(os.cpu_count() or 1, READERS))
    suspects = switch_tables.instructions(program, wide + others)
    wrong = without(allowed, [line for line in suspects if WIDE.search(line.encode())])
    if end:
        choices = {word for target, word in stores if any(before < target <= read for before, read in probes)}
        wrong.extend(behind_the_door(start, end, inside, choices))
        wrong.extend(from_outside(start, end, suspects, Path(program).read_bytes()))
        wrong.extend(wide_exports(program, start, end))
    return wrong


def wide_instructions(program, allowed=()):
    """Reject unsupported instructions and unguarded entry points in the finished program."""
    found = wide_code(program, allowed)
    if found:
        print(f"{program} fails the CPU check: {len(found)} problems, first {found[0]}", file=sys.stderr)
    return 1 if found else 0


def output_options(arguments):
    """The build flags that choose a name. Skip values of other flags before the entry."""
    options = {}
    words = iter(arguments)
    for word in words:
        flag, equal, value = word.partition("=")
        if flag in ("-o", "--output"):
            options["-o"] = value if equal else next(words, "")
        elif word.startswith("-o"):
            options["-o"] = word[2:]
        elif flag in ("--target", "--emit", "--opt", "--lto", "--pgo", "--db", "--rt-prefix", "--emit-header",
                      "--state-type", "--std-store", "--out-dir", "-L", "-l"):
            options[flag] = value if equal else next(words, "")
        elif word in ("--dylib", "--cdylib", "--staticlib"):
            options["--emit"] = word[2:]
        elif word == "--emit-ir":
            options["--emit-ir"] = True
        elif not word.startswith("-"):
            options.setdefault("entry", word)
    return options


def built_output(arguments):
    """Explicit output or the last component of the entry before .main, as in cli_build_default_out."""
    options = output_options(arguments)
    if options.get("-o"):
        return TREE / options["-o"]
    entry = options.get("entry", "").strip().removesuffix(".main")
    stem = next((part.strip() for part in reversed(entry.split(".")) if part.strip()), "")
    if not stem or "/" in entry or "\\" in entry:
        raise Refused("cannot determine the output of blood build")
    target = options.get("--target", os.environ.get("BATTLEPLAN_TARGET") or sys.platform)
    windows = "windows" in target or target == "win32"
    if options.get("--emit") == "staticlib":
        return TREE / (f"{stem}.lib" if windows else f"lib{stem}.a")
    if target.startswith("wasm"):
        return TREE / f"{stem}.wasm"
    if options.get("--emit") in ("cdylib", "dylib"):
        if windows:
            return TREE / f"{stem}.dll"
        return TREE / (f"lib{stem}.dylib" if "darwin" in target else f"lib{stem}.so")
    return TREE / (f"{stem}.exe" if windows else stem)


def checked_output(path, linux):
    if not linux:
        return glibc.check_file(path)
    return glibc.check_file(path, require_elf=True)


def linux_libraries(folder):
    """The recorder and the desktop both ship the shared graphics library."""
    source = TREE / "pkg" / "wgpu" / "lib" / "libwgpu_native.so"
    if glibc.check_file(source, require_elf=True):
        return 1
    for path in folder.glob("*.so*"):
        if path.is_file() and glibc.check_file(path, require_elf=True):
            return 1
    with tempfile.TemporaryDirectory(dir=folder) as temp:
        staged = Path(temp) / source.name
        shutil.copy2(source, staged)
        os.replace(staged, folder / source.name)
    return 0


def build(arguments):
    name = arguments[0] if arguments else ""
    if "--final" in arguments and "--dev" in arguments:
        raise Refused("a build is --dev or --final, not both")
    linux = name in LINUX_PROGRAMS
    programs = {**PROGRAMS, **OWN_TOOLS}
    final = "--final" in arguments or (linux or name in programs) and "--dev" not in arguments
    settings, more = (FINAL, {"FRESH": "1"}) if final else ((), {})
    arguments = [word for word in arguments if word != "--final"]
    if not linux and name not in programs:
        options = output_options(arguments)
        out = built_output(arguments)
        output = [] if options.get("-o") else ["-o", str(out)]
        code = compiler("build", [*arguments, *settings, *output], BLOOD_CPU="generic", BLOOD_NO_RELR="1", **more)
        if code:
            return code
        if options.get("--emit-ir") or options.get("--emit") == "ir":
            if not out.is_dir():
                raise Refused(f"{out} is not an IR directory")
            return 0
        return checked_output(out, options.get("--target") == LINUX_TARGET and options.get("--emit") != "staticlib")
    if arguments[1:] not in ([], ["--dev"]):
        raise Refused(f"build {name} takes only --dev")
    folder = LINUX_PROGRAMS.get(name, name)
    manifest = TREE / "apps" / folder / "package.blood"
    if not manifest.is_file():
        raise Refused(f"apps/{folder} is not written yet")
    package = re.search(r'Package\s*\{\s*name:\s*"([^"]+)"', manifest.read_text(encoding="utf-8"))[1]
    library = name in LIBRARIES or name == "linux-collector"
    stem = NATIVE[name][1] if name in NATIVE else programs[folder]
    windows = not linux and os.environ.get("BATTLEPLAN_TARGET") == "windows"
    suffix = LIBRARY if library else EXE
    if windows:
        suffix = ".dll" if library else ".exe"
    if linux:
        suffix = ""
    out = TREE / "build" / ("dev" if "--dev" in arguments else "release") / f"{stem}{suffix}"
    out.parent.mkdir(parents=True, exist_ok=True)
    entry = [package, "--emit", "cdylib"] if library else [f"{package}.main"]
    if name == "linux-app":
        entry = ["apps/battleplan"]
    if linux:
        entry.extend(["--target", LINUX_TARGET])
    if name in ("linux-app", "linux-recorder") and linux_libraries(out.parent):
        return 1
    command = [*entry, *arguments[1:], *settings, "-o", str(out)]
    if name in OWN_TOOLS:
        return compiler("build", command, BLOOD_CPU="generic", BLOOD_NO_RELR="1", **more) or wide_instructions(out) or glibc.check_file(out)
    import stamp

    made = stamp.facts(os.environ)
    with stamp.written(made):
        if name in NATIVE:
            code = hook("linux", ["build", *entry, "--dev" if "--dev" in arguments else "--final", "-o", str(out)])
        else:
            code = compiler("build", command, BLOOD_CPU="generic", BLOOD_NO_RELR="1", **more)
    if code == 0:
        stamp.finish(out, name, made, dev="--dev" in arguments)
        if name in ("battleplan", "linux-app", "recorder", "linux-recorder"):
            shipped = lay_libraries(out.parent)
            if not linux and out.suffix == ".exe":
                native_names.check_beside(out, shipped)
    return code or wide_instructions(out, KEEPS_WIDE.get(name, ())) or checked_output(out, linux)


def lay_libraries(folder):
    """Lay the libraries beside the program, skipping identical files held open by a running app."""
    from packages import libraries

    sources = libraries(ROOT)
    for name, source in sources.items():
        laid = folder / name
        if name.endswith(".dll" if os.environ.get("BATTLEPLAN_TARGET") == "windows" else LIBRARY) and source.is_file() and not (laid.is_file() and filecmp.cmp(source, laid, shallow=False)):
            shutil.copy2(source, laid)
    return sources


def under_ticket(arguments):
    at = arguments.index("--") if "--" in arguments else len(arguments)
    parser = argparse.ArgumentParser(prog="python tools/blood.py ticket", usage="%(prog)s [KIND[,KIND] [--why TEXT] [--cores N] -- COMMAND ...]")
    parser.add_argument("kinds", nargs="?", type=lambda text: text.split(","))
    parser.add_argument("--why", help="what the others read while they wait (the command itself, if not given)")
    parser.add_argument("--cores", type=int, help="run on so many cores of two threads")
    asked, command = parser.parse_args(arguments[:at]), arguments[at + 1:]
    if not arguments:
        with tickets.gate(shared() / "tickets"):
            live = tickets.requests(shared() / "tickets")
            quieted = tickets.silence(quiet_file(), live)
        print("\n".join([*([quieted] if quieted else []), *map(tickets.described, live.values())]) or "Nobody holds a ticket.")
        return 0
    if not asked.kinds or not command or set(asked.kinds) - set(tickets.KINDS):
        parser.error(f"name one or more of {', '.join(tickets.KINDS)}, then -- and the command")
    if (threads := 2 * (asked.cores or 0)) > os.cpu_count():
        raise Refused(f"This computer has {os.cpu_count()} threads, not {threads}")
    if not (program := shutil.which(command[0]) or shutil.which(command[0] + EXE)):
        raise Refused(f"There is no program {command[0]}")
    game = "game" in asked.kinds
    first = game and "game" not in tickets.held()
    with ticket(asked.kinds, asked.why or " ".join(command)), tickets.game_lock() if first else contextlib.nullcontext() as lock:
        env = {**os.environ, **({"BLOOD_THREADS": str(threads), "NEW_THREADS": str(threads)} if threads else {})}
        return tickets.run([program, *command[1:]], env, cores=asked.cores, everything=game, lock=lock, memory=started.MEMORY if "card" in asked.kinds else 0)


def config(arguments):
    if arguments:
        if len(arguments) != 2 or arguments[0] not in SETTINGS:
            raise Refused(f"config NAME VALUE, with one of {', '.join(SETTINGS)}")
        name, value = arguments
        value = value if name in ("heavy", "card") else os.path.abspath(value)
        write_json(shared() / "settings.json", {**saved(), name: str(int(value)) if name in ("heavy", "card") else value})
    for name in SETTINGS:
        print(f"{name}: {quiet_file() if name == 'quiet' else setting(name) or 'not set'}")
    return 0


def packages(tests=False):
    """The folders of the workspace's packages, or of those that have tests."""
    found = sorted(path.parent for part in ("pkg", "apps") for path in (TREE / part).rglob("package.blood"))
    return [path.relative_to(TREE).as_posix() for path in found if not tests or graph.has_tests(path)]


def uncommitted():
    """1 when the workspace has files that Git does not know, or Blood sources that it is told to ignore and no command writes:
    they are read here, and missing wherever this is merged."""
    def listed(*asked):
        return subprocess.run(["git", "ls-files", "--others", "--exclude-standard", *asked], cwd=ROOT, stdout=subprocess.PIPE, encoding="utf-8", check=True).stdout.splitlines()

    home = "" if TREE == ROOT else f"{TREE.relative_to(ROOT).as_posix()}/"
    left = listed("--", home or ".")
    hidden = listed("--ignored", "--", f"{home}pkg/*.blood", f"{home}apps/*.blood")
    written = {os.path.normpath(f"{home}pkg/{name}") for name in join.JOINED}
    left += [name for name in hidden if os.path.normpath(name) not in written]
    if left:
        print("Not in Git, so nobody else gets them:", *left, sep="\n", file=sys.stderr)
    return 1 if left else 0


def accepted():
    """The file that says this compiler passed this acceptance test, which takes long and is run once for each pin."""
    files = sorted(path for path in (TREE / "toolchain" / "faults").rglob("*") if path.is_file())
    parts = [pinned()[0]["toolchain"], *(f"{path.relative_to(TREE).as_posix()} {sha256(path)}" for path in files)]
    return shared() / "accepted" / hashlib.sha256("\n".join(parts).encode()).hexdigest()


def repository_tool(*command):
    """One of the repository's own checks, which fill the processor."""
    with ticket(["heavy"], " ".join(command)):
        return tickets.run([sys.executable, *command], dict(os.environ), cwd=ROOT)


def ci(arguments):
    """Runs every check that must pass before a merge and stops at the first that does not."""
    parser = argparse.ArgumentParser(prog="python tools/blood.py ci")
    parser.add_argument("--base", default="origin/main", help="what the change is compared with (default origin/main)")
    base = parser.parse_args(arguments).base
    steps = [("uncommitted", uncommitted),
             ("text", lambda: repository_tool("tools/ci.py", "check", "--base", base)),
             ("tool tests", lambda: repository_tool("tools/test-python.py")),

             ("check", lambda: compiler("check", [])),
             *((f"lint {folder}", lambda folder=folder: compiler("lint", [folder])) for folder in packages()),
             *((f"test {folder}", lambda folder=folder: compiler("test", [folder], BLOOD_CPU="generic")) for folder in packages(tests=True)),
             *((f"build {name}", lambda name=name: build([name])) for name in PROGRAMS if (TREE / "apps" / name / "package.blood").is_file()),
             *((f"build {name}", lambda name=name: build([name])) for name, (folder, _) in NATIVE.items()
               if os.name != "nt" and (TREE / "apps" / folder / "package.blood").is_file()),
             *([("bgpu", lambda: hook("bgpu", ["proven"]))] if (ROOT / "tools" / "blood" / "bgpu.py").is_file() else []),
             *((name, lambda name=name: hook(name, [])) for name in ("unread", "refused", "faults") if (ROOT / "tools" / "blood" / f"{name}.py").is_file()),
             *([("judge", lambda: hook("judge", [str(TREE / "build" / "release")]))] if (ROOT / "tools" / "blood" / "judge.py").is_file() else []),
             *([] if accepted().is_file() else [("accept", lambda: hook("accept", []))])]
    for at, (name, step) in enumerate(steps):
        print(f"== {name}", flush=True)
        started = time.monotonic()
        code = step()
        print(f"== {name}: {'pass' if code == 0 else f'FAIL (exit {code})'} in {time.monotonic() - started:.1f} s", flush=True)
        if code:
            print(f"Stopped there; not run: {', '.join(rest for rest, _ in steps[at + 1:]) or 'nothing'}")
            return code
    print(f"All {len(steps)} steps pass")
    return 0


def hook(name, arguments):
    script = ROOT / "tools" / "blood" / f"{name}.py"
    if not script.is_file():
        raise Refused(f"{name} is no command of this tool and there is no tools/blood/{name}.py; see python tools/blood.py")
    with ticket(["light"], f"the joined files for {name}"):
        join.join(TREE / "pkg")
    return tickets.run([sys.executable, str(script), *arguments], {**os.environ, "PYTHONIOENCODING": "utf-8:replace"})


OWN = {"setup": setup, "build": build, "ci": ci, "ticket": under_ticket, "config": config}


def main(argv):
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")
    if not argv or argv[0] in ("-h", "--help"):
        print(__doc__)
        return 0 if argv else 2
    command, arguments = argv[0], argv[1:]
    try:
        if command in OWN:
            code = OWN[command](arguments)
        elif command in ELSEWHERE:
            code = compiler(command, arguments)
        else:
            code = hook(command, arguments)
    except (Refused, RuntimeError, OSError, tarfile.TarError) as refusal:
        print(f"blood.py {command}: {refusal}", file=sys.stderr)
        return 2
    return code - 2 ** 32 if code >= 2 ** 31 else code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
