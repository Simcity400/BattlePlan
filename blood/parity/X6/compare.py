"""Shows that pkg/x86 and pkg/lua answer as iced-x86 and the Rust app's defines do (Python 3.11+).

    python blood/parity/X6/compare.py --game DIR [--mod DIR ...] --work DIR [--only PART ...]
    python blood/parity/X6/compare.py --game DIR --work DIR --wrong [--only PART ...]

--game and --mod are folders that hold common/defines; hoi4.exe lies in the first. The programs, the cases and the answers
stay in --work, outside the repository. What the Rust side built there is used again while its sources are older. PART is made, facts, cases, noise, game, functions, lua or tests.

  made       the generated Blood files are what the oracle writes, and pkg/x86's own test expects what it says
  facts      every register, memory size and mnemonic; codes with names; a decoder that jumps about
  cases      every opcode in every context with every ModRM byte, six times with random operands, now and then cut short
  noise      random bytes, decoded at every place
  game       the game's code section, decoded at every place
  functions  each function of the game, walked from its start to its end
  lua        scripts of our own, and the defines of the game and of each mod
  tests      the packages' own tests, which need no Rust

--wrong puts one wrong value after the other into the code of each package and shows that a comparison finds it, and the
package's own tests too, because only they stay when the Rust code goes. It works on a copy in --work.
"""
import argparse
from itertools import zip_longest
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import tomllib

ROOT = Path(__file__).resolve().parents[3]
TREE = ROOT / "blood"
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import blood

OWN = TREE / "apps" / "parity" / "X6"
EXE = ".exe" if os.name == "nt" else ""
CRATES = {"lazy_static": ("1.5.1", "2018", []), "iced_x86": ("1.22.0", "2021", ["std", "decoder", "encoder", "op_code_info", "instr_info"])}
PARTS = ["made", "facts", "cases", "noise", "game", "functions", "lua", "tests"]

WRONG = [
    ("pkg/x86/decoder.blood", "f.rex = 0\n    }", "}", "cases"),
    ("pkg/x86/decoder.blood", "if mode == 1 { distance *= unit.to_u64() }", "", "cases"),
    ("pkg/x86/decoder.blood", "number >= 4 && rex != 0", "number >= 4 && rex == 0", "cases"),
    ("pkg/x86/tables.blood", "Shape { operands: 1, count: 2, flow: .Next, memory: .UInt8", "Shape { operands: 1, count: 2, flow: .Next, memory: .Int8", "cases"),
    ("pkg/x86/names.blood", ".RAX, .RCX, .RDX, .RBX", ".RAX, .RCX, .RBX, .RDX", "facts"),
    ("pkg/x86/instruction.blood", "i.len() - behind - size", "i.len() - size", "cases"),
    ("pkg/x86/writes.blood", "1 + (i.displacement & 31)", "(i.displacement & 31)", "cases"),
    ("pkg/x86/writes.blood", "has(shape, REPEATS) && i.is_repeated { f(", "has(shape, REPEATS) { f(", "tests"),
    ("pkg/x86/writes.blood", "let is_written = false", "let is_written = full == .RSP", "tests"),
    ("pkg/x86/writes.blood", "if register == full {", "if register == full && full != .RSP {", "tests"),
    ("pkg/x86/writes.blood", "f(i.registers[n].full_register())", "f(i.registers[n])", "tests"),
    ("pkg/x86/writes.blood", "if has(shape, WRITES_MASK) { f(mask_register(i.mask.to_u64())) }", "", "tests"),
    ("pkg/x86/writes.blood", "i.registers[0].number() ^ 1", "i.registers[0].number()", "tests"),
    ("pkg/lua/native/script.c", "s->steps++ < s->most_steps", "s->steps++ <= s->most_steps", "lua"),
    ("pkg/lua/native/script.c", "enum { FIRST = 10, LAST = 11 }", "enum { FIRST = 10, LAST = 10 }", "lua"),
    ("pkg/lua/native/script.c", "#define HELD_BY_MLUA 3864", "#define HELD_BY_MLUA 3856", "lua"),
    ("pkg/lua/native/script.c", "HANDLE_ERROR);\n    lua_rawgeti(L, LUA_REGISTRYINDEX, work);", "HANDLE_ERROR);\n    lua_pushcfunction(L, lua_tocfunction(L, -1));\n    lua_replace(L, -2);\n    lua_rawgeti(L, LUA_REGISTRYINDEX, work);\n    lua_pushcfunction(L, lua_tocfunction(L, -1));\n    lua_replace(L, -2);", "tests"),
    ("pkg/lua/values.blood", ".Nil => return .Nil\n", ".Nil => fail Error { why: \"runtime error: only the script can tell what '$key' is\" }\n", "lua"),
    ("pkg/lua/values.blood", "number < 9223372036854775808.0", "number <= 9223372036854775808.0", "lua"),
    ("pkg/lua/values.blood", "if key is .Text(text) { return table.texts.lookup(text) }", "if key is .Text(_) { return .None }", "lua"),
    ("pkg/lua/values.blood", "    table.others.lookup(plain)\n", "    if plain.kind == NUMBER { return .None }\n    table.others.lookup(plain)\n", "lua"),
    ("pkg/lua/values.blood", "for _ in 0u64..100 {", "for _ in 0u64..101 {", "lua"),
    ("pkg/lua/values.blood", "    let place = table.entries.len()\n", "    let place = table.entries.len()\n    for n in 0..place { assert table.entries[n].key.as_number() != .Some(0.1) }\n", "lua"),
    ("pkg/lua/script.blood", '3 => "memory"', '3 => "runtime"', "lua"),
]


def run(words, into=None, **more):
    words = [str(word) for word in words]
    with open(into, "wb") if into else open(os.devnull, "wb") as out:
        done = subprocess.run(words, stdout=out, stderr=subprocess.PIPE, **more)
    if done.returncode:
        sys.exit(f"{' '.join(words[:4])} ended with {done.returncode}\n{done.stderr.decode(errors='replace')[-2000:]}")


class Comparison:
    def __init__(self, options):
        self.work, self.game, self.mods = options.work.resolve(), options.game.resolve(), [mod.resolve() for mod in options.mod]
        self.work.mkdir(parents=True, exist_ok=True)
        self.tree, self.failed, self.seconds = TREE, 0, {}
        self.allowed = tomllib.loads((TREE / "parity" / "X6.toml").read_text(encoding="utf-8"))["allowed"]

    def library(self, name):
        version, edition, features = CRATES[name]
        cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
        found = [folder for folder in cargo.glob(f"registry/src/*/{name.replace('_', '-')}-{version}")] or [folder for folder in cargo.glob(f"registry/src/*/{name}-{version}")]
        if not found:
            sys.exit(f"Cargo has not fetched {name} {version}, which Cargo.lock pins")
        self.rustc(found[0] / "src" / "lib.rs", self.work / f"lib{name}.rlib", edition, ["--crate-type", "rlib", "--crate-name", name, "--cap-lints", "allow", *(word for feature in features for word in ("--cfg", f'feature="{feature}"'))])

    def rustc(self, source, out, edition="2024", more=()):
        extern = [word for name in CRATES if (library := self.work / f"lib{name}.rlib").is_file() and library != out for word in ("--extern", f"{name}={library}")]
        run(["rustc", "--edition", edition, "-O", *more, *extern, "-L", self.work, source, "-o", out])

    def rust_side(self):
        oracle, answers, game = OWN / "oracle", self.work / f"answers{EXE}", self.game / "hoi4.exe"
        lacks = lambda name, *sources: not (made := self.work / name).is_file() or any(source.stat().st_mtime > made.stat().st_mtime for source in sources)
        for name in CRATES:
            if lacks(f"lib{name}.rlib"):
                self.library(name)
        for name in ("names", "tables", "answers"):
            if lacks(f"{name}{EXE}", oracle / f"{name}.rs", oracle / "probe.rs"):
                self.rustc(oracle / f"{name}.rs", self.work / f"{name}{EXE}")
        if lacks(f"lua-answers{EXE}", oracle / "lua.rs", ROOT / "crates" / "content-reader-define-values" / "src" / "lib.rs", ROOT / "Cargo.lock"):
            run(["bash", (oracle / "lua.sh").as_posix(), (self.work / f"lua-answers{EXE}").as_posix()])
        for out, words in {"cases": ["cases"], "noise": ["noise"], "game": ["section", game], "functions": ["functions", game]}.items():
            if lacks(f"{out}.bin", answers):
                run([answers, *words, self.work / f"{out}.bin"])
        run([sys.executable, OWN / "lua_cases.py", self.work / "scripts", self.game, *self.mods], self.work / "lua.txt")

    def our_side(self, out="ours", dev=()):
        """Builds our program with the pinned compiler. False if that refuses it."""
        toolchain = blood.toolchain()
        with blood.ticket(["light" if dev else "heavy"], "build parity_x6.main"):
            built = subprocess.run([str(toolchain / blood.PARTS[0]), "build", "parity_x6.main", *dev, "-o", str(self.work / f"{out}{EXE}")],
                                   capture_output=True, env=blood.environment(toolchain, BLOOD_CPU="generic"), cwd=self.tree)
        self.said = (built.stdout + built.stderr).decode(errors="replace")
        return built.returncode == 0

    def own_tests(self, file):
        """Whether the tests of the package that holds `file` pass. Ends the comparison if they don't build."""
        toolchain = blood.toolchain()
        with blood.ticket(["light"], f"test {file}"):
            done = subprocess.run([str(toolchain / blood.PARTS[0]), "test", "/".join(file.split("/")[:2]), "--timeout", "120"], capture_output=True, env=blood.environment(toolchain), cwd=self.tree)
        said = (done.stdout + done.stderr).decode(errors="replace")
        failed = re.search(r"\bfailed=(\d+)", said)
        if not failed:
            sys.exit(f"the tests of {file} do not run\n{said[-1500:]}")
        return failed[1] == "0" and done.returncode == 0

    def words(self, part):
        files = {"cases": ["cases", "cases.bin"], "noise": ["places", "noise.bin"], "game": ["places", "game.bin"], "functions": ["walk", "game.bin", "functions.bin"]}
        if part == "facts":
            return ["facts"]
        if part == "lua":
            return ["lua", self.work / "lua.txt"]
        return ["hash", files[part][0], *(self.work / name for name in files[part][1:])]

    def answer(self, program, part, side):
        """What a program says, as text whose only free part, the address of a table, is taken out. Ours may be slower than
        Rust's on a full computer, but not by as much as a search through every entry of a large table makes it."""
        path = self.work / f"{part}.{side}"
        words = self.words(part)
        limit = None if side == "rust" else 60 + 10 * self.seconds[part]
        started = time.monotonic()
        try:
            done = subprocess.run([str(word) for word in ([program, *words[1:]] if part == "lua" and side == "rust" else [program, *words])], capture_output=True, timeout=limit)
        except subprocess.TimeoutExpired:
            return ["had not ended after ten times as long as the Rust side"]
        self.seconds.setdefault(part, time.monotonic() - started)
        said = done.stdout.decode("utf-8", "replace").replace("\r\n", "\n")
        if part == "lua":
            told = lambda found: "failed " + re.sub(r"(: )(0x)?[0-9A-Fa-f]{8,16}(?=\n|$)", r"\1ADDRESS", bytes.fromhex(found[1]).decode("utf-8", "replace")).replace("\n", "\\n")
            said = re.sub(r"failed ([0-9a-f]+)", told, said)
        path.write_text(said + (f"ended with {done.returncode}\n" if done.returncode else ""), encoding="utf-8", newline="\n")
        return path.read_text(encoding="utf-8").splitlines()

    def rust_answer(self, part):
        return self.answer(self.work / f"{'lua-answers' if part == 'lua' else 'answers'}{EXE}", part, "rust")

    def differences(self, part, theirs, ours):
        """The pairs of lines that differ, and how many more do as parity/X6.toml allows. It says how many lines each meant
        difference has; more or fewer are a difference like any other."""
        left, meant = [pair for pair in zip_longest(theirs, ours, fillvalue="nothing") if pair[0] != pair[1]], 0
        for entry in (entry for entry in self.allowed if entry["part"] == part):
            found = [pair for pair in left if entry["ours"] in pair[1]]
            left = [pair for pair in left if entry["ours"] not in pair[1]]
            meant += len(found)
            if len(found) != entry["lines"]:
                left.append((f"parity/X6.toml allows {entry['lines']} lines with: {entry['ours']}", f"{len(found)} lines, the last: {found[-1][1] if found else 'none'}"))
        return left, meant

    def compare(self, part):
        theirs, ours = self.rust_answer(part), self.answer(self.work / f"ours{EXE}", part, "ours")
        differ, meant = self.differences(part, theirs, ours)
        amount = f"{len(theirs):,} lines" if part in ("facts", "lua") else theirs[-1]
        amount += f"; {meant} more differ as parity/X6.toml allows" if meant else ""
        good = not differ and len(theirs) > 1
        self.failed += not good
        first = f"\n      rust  {differ[0][0][:300]}\n      ours  {differ[0][1][:300]}" if differ else ""
        print(f"{'PASS' if good else 'FAIL'}  {part}: {len(differ)} differ of {amount}{first}", flush=True)

    def made(self):
        for name in ("names", "tables"):
            run([self.work / f"{name}{EXE}"], self.work / f"{name}.blood")
            good = (self.work / f"{name}.blood").read_bytes().replace(b"\r\n", b"\n") == (TREE / "pkg" / "x86" / f"{name}.blood").read_bytes().replace(b"\r\n", b"\n")
            self.failed += not good
            print(f"{'PASS' if good else 'FAIL'}  made: pkg/x86/{name}.blood is what the oracle writes", flush=True)
        expected = subprocess.run([self.work / f"answers{EXE}", "test"], capture_output=True, text=True, check=True).stdout.splitlines()
        held = (TREE / "pkg" / "x86" / "x86_tests.blood").read_text(encoding="utf-8")
        good = len(expected) == 18 and all(digest in held for digest in expected)
        self.failed += not good
        print(f"{'PASS' if good else 'FAIL'}  made: pkg/x86/x86_tests.blood expects the oracle's {len(expected)} digests", flush=True)

    def tests(self):
        for package in ("pkg/x86", "pkg/lua"):
            good = self.own_tests(f"{package}/")
            self.failed += not good
            print(f"{'PASS' if good else 'FAIL'}  tests: those of {package}", flush=True)

    def wrong(self, parts):
        """The right code first, so that a difference comes from the wrong value and nothing else. WRONG holds a file, what
        stands there, what goes in its place, and the part that has to notice beside the package's own tests. The
        decoder's cases take an optimised program; the others don't, and `tests` takes none."""
        copy = self.work / "wrong"
        shutil.rmtree(copy, ignore_errors=True)
        skip = shutil.ignore_patterns(".blood", "faults", "__pycache__")
        for name in ("pkg/x86", "pkg/lua", "apps/parity/X6"):
            shutil.copytree(TREE / name, copy / name, ignore=skip)
        for name in ("workspace.blood", "blood-lint.json"):
            shutil.copy(TREE / name, copy / name)
        self.tree = copy
        rust = {part: self.rust_answer(part) for part in ("facts", "cases", "lua") if part in parts}
        unchanged = [("pkg/x86/decoder.blood", "", "", part) for part in rust]
        self.tests()
        for file, right, bad, part in [*unchanged, *(row for row in WRONG if row[3] in parts)]:
            path = copy / file
            before = path.read_text(encoding="utf-8")
            if right and before.count(right) < 1:
                sys.exit(f"{file} no longer holds: {right}")
            path.write_text(before.replace(right, bad, 1) if right else before, encoding="utf-8", newline="\n")
            if part != "tests" and not self.our_side("wrong-program", dev=() if part == "cases" else ("--dev",)):
                sys.exit(f"{file} does not build with the wrong value\n{self.said[-1500:]}")
            differs = part == "tests" or bool(self.differences(part, rust[part], self.answer(self.work / f"wrong-program{EXE}", part, "wrong"))[0])
            told = right and not self.own_tests(file)
            path.write_text(before, encoding="utf-8", newline="\n")
            good = differs and told if right else not differs
            self.failed += not good
            found = " and ".join(name for name, has_found in ((part, differs and part != "tests"), ("the package's own tests", told)) if has_found)
            print(f"{'PASS' if good else 'FAIL'}  " + (f"found by {found or 'nothing'}: {file}: {right.strip()[:70]!r}" if right else f"unchanged code agrees in {part}"), flush=True)
        shutil.rmtree(copy, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--game", type=Path, required=True)
    parser.add_argument("--mod", type=Path, action="append", default=[])
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--only", action="append", choices=PARTS)
    parser.add_argument("--wrong", action="store_true")
    options = parser.parse_args()
    parts = options.only or PARTS
    comparison = Comparison(options)
    comparison.rust_side()
    if options.wrong:
        comparison.wrong(parts)
    else:
        if not comparison.our_side():
            sys.exit(comparison.said)
        for part in parts:
            comparison.made() if part == "made" else comparison.tests() if part == "tests" else comparison.compare(part)
    print(f"{comparison.failed} failed")
    return 1 if comparison.failed else 0


if __name__ == "__main__":
    sys.exit(main())
