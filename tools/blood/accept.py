"""Does the pinned compiler do what toolchain/faults expects of it?

usage: python tools/blood.py accept [--write] [NAME ...]

Each folder there is a small package that knows its own right answers. In one with a want.txt every case is a function:
those the compiler refuses are noted and taken out, and a program that prints the others beside what is wanted is
written around them. Every package is built in debug and, for an old processor, in release, and run plain, with
BLOOD_RT_SCRUB=1 and with BLOOD_RT_GUARD=1, once for each line of its runs.txt.

What comes out must equal its expected.txt. A line there that begins with WRONG is a fault this compiler has; a patch
turns it into `refused` or `ok`. --write takes today's answers as the expected ones, for a new pin: read the difference.
"""
import argparse
import difflib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

sys.path.append(str(Path(__file__).resolve().parents[1]))

import blood

FAULTS = blood.TREE / "toolchain" / "faults"
REFUSAL = re.compile(r"^(\w+)\tblood/pkg/[^/]+/src/([\w.-]+\.blood):(\d+):\d+\t", re.M)
REASONS = {"syntax": "syntax_error"}
CASE = re.compile(r"^pub fn (\w+)\(\) -> ([^{]+?) (?:needs \{ (\w+) \} )?\{", re.M)
VARYING = re.compile(r"\d+(?= MiB)|(?<=resident )\d+")
SHOWN = {"str": "{}", "(Four, u64)": '{{ let r = {}; "${{r.0.x}} ${{r.1}}" }}'}
PROGRAM = """namespace {name}.run

priv fn row(mut out: str, name: str, got: str, want: str) {{
    out.push(if got == want {{ "ok    " }} else {{ "WRONG " }})
    out.push("$name got $got want $want\\n")
}}
pub fn main() -> u8 needs {{ std.sys.Stdio }} {{
    let out = ""
{rows}
    try {{ std.sys.Stdio.write_out(out)? }} catch {{ std.sys.IoError {{ .. }} => return 2 }}
    0
}}
"""


def compiler(work, command, *arguments, **environment):
    kit = blood.toolchain()
    workspace = work.parent.parent
    package = work.relative_to(workspace).as_posix()
    done = subprocess.run([*blood.driver(kit), command, package, "--target", "linux", *arguments],
                          cwd=workspace, env=blood.environment(kit, **environment),
                          capture_output=True, encoding="utf-8", errors="replace")
    return done.returncode, (done.stdout + done.stderr).replace("\r", "")


def functions(lines):
    """The first line, the line after the last and the name of each function, last one first."""
    found, at = [], 0
    while at < len(lines):
        if name := re.match(r"(?:pub |priv )?fn ([\w.]+)", lines[at]):
            end = at
            if lines[at].rstrip().endswith("{"):
                while not lines[end].startswith("}"):
                    end += 1
            found.append((at, end + 1, name[1]))
            at = end
        at += 1
    return found[::-1]


def without_refused(work):
    """Takes out the functions the compiler refuses, until it accepts the rest, and says which and why."""
    refused = []
    while True:
        code, said = compiler(work, "check")
        if code == 0:
            return sorted(refused)
        if code != 1:
            raise SystemExit(f"{work.name}: check failed with exit {code}:\n{said}")
        found, before = set(REFUSAL.findall(said)), len(refused)
        for file in {file for _, file, _ in found}:
            path = work / "src" / file
            lines = path.read_text(encoding="utf-8").split("\n")
            for first, after, name in functions(lines):
                if reasons := {REASONS.get(reason, reason) for reason, where, line in found if where == file and first < int(line) <= after}:
                    refused.append(f"refused {name}: {', '.join(sorted(reasons))}")
                    del lines[first:after]
            path.write_text("\n".join(lines), encoding="utf-8", newline="\n")
        if len(refused) == before:
            raise SystemExit(f"{work.name}: the compiler refuses something that is no case:\n{said[-3000:]}")


def write_program(work):
    """Writes the program that prints every case left beside what is wanted."""
    want = dict(line.split(" ", 1) for line in (work / "want.txt").read_text(encoding="utf-8").splitlines())
    rows = []
    for path in sorted((work / "src").glob("*.blood")):
        for name, kind, service in CASE.findall(path.read_text(encoding="utf-8")):
            shown = SHOWN.get(kind, '"${{{}}}"').format(f"{work.name}.{name}()")
            row = f'row(mut out, "{name}", {shown}, "{want.get(name, "?")}")'
            rows.append(f"    provide {{ {work.name}.{service} }} {{ {row} }}" if service else f"    {row}")
    (work / "main.blood").write_text(PROGRAM.format(name=work.name, rows="\n".join(rows)), encoding="utf-8", newline="\n")


def ran(work, program, **environment):
    """What a program prints and how it ends, for each line of runs.txt, each time in an empty folder."""
    runs = work / "runs.txt"
    out, place = [], work / "run"
    for line in runs.read_text(encoding="utf-8").splitlines() if runs.is_file() else [""]:
        shutil.rmtree(place, ignore_errors=True)
        place.mkdir()
        done = subprocess.run([str(program), *line.partition("#")[0].split()], cwd=place, env={**os.environ, **environment}, capture_output=True,
                              encoding="utf-8", errors="replace", timeout=600)
        out += [f"run {line}"] if line else []
        out += [*VARYING.sub("some", done.stdout).splitlines(), f"exit {done.returncode if done.returncode < 256 else hex(done.returncode)}"]
    return out


def answers(folder, workspace):
    work = workspace / "pkg" / folder.name
    shutil.copytree(folder, work)
    (workspace / "workspace.blood").write_text('Workspace { members: ["pkg/*"] }\n', encoding="utf-8")
    out = []
    if (work / "want.txt").is_file():
        out += without_refused(work)
        write_program(work)
    else:
        (work / "src/main.blood").rename(work / "main.blood")
    first = None
    for built, cpu in (("dev", {}), ("release", {"BLOOD_CPU": "generic"})):
        program = workspace / built
        code, said = compiler(work, "build", "--opt", "0" if built == "dev" else "2", "-o", str(program), **cpu)
        if code:
            raise SystemExit(f"{folder.name}: the {built} build failed:\n{said[-3000:]}")
        for memory in ({}, {"BLOOD_RT_SCRUB": "1"}, {"BLOOD_RT_GUARD": "1"}):
            said = ran(work, program, **memory)
            if first is None:
                first = said
                out += said
            elif said != first:
                out += [f"{' '.join([built, *memory])} differs:", *(f"  {line}" for line in difflib.unified_diff(first, said, n=0, lineterm="") if line[:3] not in ("---", "+++"))]
    return "\n".join(out) + "\n"


def main():
    parser = argparse.ArgumentParser(prog="python tools/blood.py accept", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="*", metavar="NAME")
    parser.add_argument("--write", action="store_true", help="take today's answers as the expected ones")
    asked = parser.parse_args()
    failed = []
    for folder in [FAULTS / name for name in asked.names] or sorted(FAULTS.iterdir()):
        with blood.ticket(["heavy"], f"accept {folder.name}"), tempfile.TemporaryDirectory(prefix="blood-accept-", ignore_cleanup_errors=True) as place:
            said = answers(folder, Path(place))
        kept = folder / "expected.txt"
        expected = kept.read_text(encoding="utf-8") if kept.is_file() else ""
        if asked.write:
            kept.write_text(said, encoding="utf-8", newline="\n")
        elif said != expected:
            failed.append(folder.name)
            print(*difflib.unified_diff(expected.splitlines(), said.splitlines(), f"{folder.name}/expected.txt", "this compiler", n=0, lineterm=""), sep="\n")
        counts = ", ".join(f"{len(re.findall(rf'^{word}', said, re.M))} {word}" for word in ("refused", "WRONG"))
        print(f"{folder.name}: {len(said.splitlines())} lines{', NOT AS EXPECTED' if folder.name in failed else ''}; {counts}", flush=True)
    if not failed and not asked.names:
        blood.accepted().parent.mkdir(parents=True, exist_ok=True)
        blood.accepted().touch()
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
