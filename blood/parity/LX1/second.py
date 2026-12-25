"""LXb: a second tree whose `engine` has the numbers of the native game, written from ours and built by the same way as ours.

    python blood/parity/LX1/second.py write DIR      writes DIR/blood: everything of blood/pkg, with the numbers of MOVED in `engine`
    python blood/parity/LX1/second.py ask DIR        checks it, plays E's tests of the moved classes on it, and lets one program say from
                                                     each tree where a province has its controller

A workspace can't name a package outside of its own folder (`member is not inside the checkout`), so the second tree is a copy. LX4's
tool replaces this one; what counts here is that it can be done and what it costs."""
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "Z4"))
import run

MOVED = {
    "Province": {0xb8: 0xd8, 0xc0: 0xe0, 0xd0: 0xf0, 0xe0: 0x100, 0x188: 0x1a8, 0x190: 0x1b0},
    "GameState": {0x468: 0x460, 0x4bc: 0x4b4, 0x520: 0x518, 0x688: 0x678, 0x720: 0x710, 0x728: 0x718},
}
FIELD = re.compile(r"((\w+)\.\w+: engine\.memory\.Field<.*> = engine\.memory\.Field \{ offset: )0x([0-9a-f]+)( \})")
SAYS = """/// Says where a province has its controller, by the engine it was built with.
namespace lx_second
pub fn main() -> u8 {
    provide { std.sys.Host } { std.sys.Stdio.eprintln("controller ${engine.world.Province.CONTROLLER.offset}, hour ${engine.world.GameState.CURRENT_HOUR.offset}") }
    0
}
"""


def moved(line, counted):
    found = FIELD.search(line)
    there = found and MOVED.get(found[2], {}).get(int(found[3], 16))
    if there is None:
        return line
    counted.append(found[2])
    return f"{line[:found.start()]}{found[1]}{there:#x}{found[4]}{line[found.end():]}"


def write(to, moves=True):
    began, counted = time.monotonic(), []
    tree = to / "blood"
    shutil.rmtree(tree / "pkg", ignore_errors=True)
    for name in run.PACKAGES:
        shutil.copytree(run.TREE / "pkg" / name, tree / "pkg" / name, ignore=shutil.ignore_patterns(".blood"))
    for path in (tree / "pkg" / "engine").rglob("*.blood") if moves else ():
        old = path.read_text(encoding="utf-8")
        new = "".join(moved(line, counted) for line in old.splitlines(True))
        if new != old:
            path.write_text(new, encoding="utf-8", newline="\n")
    says = tree / "apps" / "lx_second"
    says.mkdir(parents=True, exist_ok=True)
    (says / "says.blood").write_text(SAYS, encoding="utf-8", newline="\n")
    (says / "package.blood").write_text('/// LXb.\nPackage { name: "lx_second", entry: "lx_second.main", caps: [.Fs, .Scheduler, .Stdio], deps: [Dep { name: "engine", caps: [.Fs, .Scheduler], allow_ffi: true }] }\n', encoding="utf-8", newline="\n")
    for name in ("blood-lint.json", "package.lock"):
        shutil.copy(run.TREE / name, tree / name)
    (tree / "workspace.blood").write_text('/// The second tree.\nWorkspace { members: ["pkg/*", "apps/*"] }\n', encoding="utf-8", newline="\n")
    run.join.join(tree / "pkg")
    shutil.rmtree(tree / "apps" / "collector", ignore_errors=True)
    print(f"{tree}: {len(counted)} numbers moved, in {time.monotonic() - began:.1f} s")
    return tree


def ask(to):
    for side, moves in (("windows", False), ("native", True)):
        tree, log = write(to / side / f"lx-{side}", moves), to / f"{side}.log"
        log.unlink(missing_ok=True)
        program = to / f"{side}.exe"
        for words in (["check"], ["test", "pkg/engine/world"], ["build", "lx_second", "-o", str(program)]):
            began = time.monotonic()
            code = run.compiler(words, log, tree)
            print(f"{side}: {' '.join(words[:2])} answers {code}, in {time.monotonic() - began:.0f} s", flush=True)
        text = log.read_text(encoding="utf-8", errors="replace")
        print("\n".join(line for line in text.splitlines() if re.search(r"passed=|FAIL|^error", line))[-3000:])
        print(f"{side} says: {subprocess.run([str(program)], capture_output=True, text=True).stderr.strip()}", flush=True)


if __name__ == "__main__":
    {"write": write, "ask": ask}[sys.argv[1]](Path(sys.argv[2]).resolve())
