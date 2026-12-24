"""The hooks of `pkg/collector/hook` alone, in a second test host: every kind of site is called, thrown through, unwound,
published 500 times under load and made to fail in each step, and the bytes of a tap are held against those of the Rust
collector. Called by `run.py hooks`.

The guarded reads are not here any more: they belong to `pkg/sys`. A hook that must not be published while its function runs
is no longer the hook's business but that of `core/unseen.blood` (the scenarios `straggler` and `sleeper`), and which functions
of the real game can take a hook is told by `parity_z4 sites`.
"""
import concurrent.futures
import os
from pathlib import Path
import re
import shutil
import subprocess

HERE = Path(__file__).resolve().parent / "hooks"
ROOT = HERE.parents[3]
TESTS = "bytes kinds throw wide unwind registers publish failures many crash".split()
BROKEN = {
    "instructions.blood": ("bytes", "moving a return that drops arguments", "'R' => 2", "'R' => 1"),
    "relocation.blood": ("bytes", "moving a jump:", ".Jump(distance) => push_jump(mut code, m.target(end, distance)?)", ".Jump(distance) => push_jump(mut code, m.target(end, distance + 1)?)"),
    "tap.blood": ("unwind", "Windows unwinds from", "[5, 3, 6, 7, 12, 13, 14, 15]", "[3, 5, 6, 7, 12, 13, 14, 15]"),
    "hook.blood": ("kinds", "a jump tail is refused while shadow stacks are on", "if flags & 1 != 0 {", "if flags & 2 != 0 {"),
    "publication.blood": ("failures", "one unexpected byte at one site stops the whole family", "for h in hooks { if !holds(h, h.published) { return .ForeignBytes } }", "let _ = holds(hooks[0], hooks[0].published)"),
}
CLANG = ["--target=x86_64-pc-windows-msvc"]


def stage(run, to):
    run.stage("ship", to)
    native = to / "apps" / "collector" / "native"
    kept = {name: (native / name).read_bytes() for name in ("stand.c", "stand.h")}
    shutil.rmtree(to / "apps")
    shutil.copytree(HERE / "dll", to / "apps" / "hooks_proof")
    for name, text in kept.items():
        (to / "apps" / "hooks_proof" / "native" / name).write_bytes(text)
    hook = to / "pkg" / "collector" / "hook"
    shutil.move(to / "apps" / "hooks_proof" / "reveal.blood", hook)
    held = "    let found = hold_everyone(mut threads, mut round)\n"
    run.edit(hook / "publication.blood", (held, held + "    trap_if_asked(round)\n"))


def build_dll(run, work, variant):
    source, log = run.sources(f"hooks-{variant}", work), work / f"build-{variant}.log"
    log.unlink(missing_ok=True)
    stage(run, source)
    if variant == "broken":
        for file, (_, _, right, wrong) in BROKEN.items():
            run.edit(source / "pkg" / "collector" / "hook" / file, (right, wrong))
    env = {"BLOOD_CPU": "generic"} if variant == "generic" else {}
    return run.compile_dll(source, work / variant / "hooks_proof.dll", log, package="hooks_proof", **env) or run.failed(f"building the {variant} hooks", log)


def build_host(run, work):
    log, objects = work / "build-host.log", []
    log.unlink(missing_ok=True)
    (work / "host").mkdir(parents=True, exist_ok=True)
    clang = shutil.which("clang++", path=run.environment()["PATH"])
    for source in [*sorted((HERE / "host").glob("*.cpp")), HERE / "host" / "game.S", ROOT / "tools" / "tap-foreign-unwind" / "probe.cpp"]:
        out = work / "host" / f"{source.name}.obj"
        flags = ["-std=c++20", "-O2", "-fasync-exceptions", "-Wall", "-Wextra", "-Wno-missing-field-initializers", "-Wno-cast-function-type-mismatch"] if source.suffix == ".cpp" else []
        if run.run([clang, *CLANG, *flags, "-c", str(source), "-o", str(out)], log, 600):
            return run.failed(f"compiling {source.name}", log)
        objects.append(str(out))
    return run.run([clang, *CLANG, *objects, "-o", str(work / "host.exe")], log, 300) == 0 or run.failed("linking the hooks' host", log)


def build_oracle(run, work):
    """The Rust collector's own maker of taps, cut out of its file and built once. Without rustc there is none, and that is
    said."""
    log, rustc, made = work / "build-oracle.log", shutil.which("rustc"), work / "oracle.dll"
    tap = ROOT / "crates" / "collector-hooks" / "src" / "hook" / "tap.rs"
    if made.is_file() and made.stat().st_mtime > max(tap.stat().st_mtime, (HERE / "oracle.rs").stat().st_mtime):
        return True
    log.unlink(missing_ok=True)
    made.unlink(missing_ok=True)
    if not rustc:
        return True
    text = tap.read_text(encoding="utf-8")
    jump = re.search(r"^fn has_jump_tail.*?^}\n", text, re.M | re.S)[0]
    rest = text[text.index("pub fn instruction_span"):].split("#[cfg(test)]")[0]
    cut = work / "tap_functions.rs"
    cut.write_text(jump + rest, encoding="utf-8")
    command = [rustc, "--edition", "2024", "-O", "--crate-type", "cdylib", "-o", str(work / "oracle.dll"), str(HERE / "oracle.rs")]
    return run.run(command, log, 900, TAP_FUNCTIONS=str(cut)) == 0 or run.failed("building the Rust taps", log)


def play(run, work, variant, test):
    more = {"bytes": [str(work / "oracle.dll") if (work / "oracle.dll").is_file() else "", os.environ.get("HOI4_EXE", "")], "registers": [variant]}.get(test, [])
    log = work / f"{variant}-{test}.log"
    with open(log, "wb") as out:
        started = subprocess.Popen([str(work / "host.exe"), str(work / variant / "hooks_proof.dll"), test, *more], stdout=out, stderr=subprocess.STDOUT, env=run.environment())
        try:
            code = started.wait(900)
        except subprocess.TimeoutExpired:
            started.kill()
            code = 124
    lines = log.read_text(encoding="utf-8", errors="replace").replace("\r", "").splitlines()
    if test == "crash":
        died = code not in (0, 124) and lines and lines[-1] == "throwing"
        lines.append(f"{'PASS' if died else 'FAIL'} control: a throw through a bridge without unwind data ends the process ({code})")
    elif code and not any(line.startswith("FAIL") for line in lines):
        lines.append(f"FAIL it ended with {code}")
    return f"{variant} / {test}", lines


def everything(run, variants=("normal", "generic"), tests=TESTS):
    """`run` is run.py, which has the builds and the environment."""
    work = run.WORK / "hooks"
    work.mkdir(parents=True, exist_ok=True)
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        built = [*pool.map(lambda variant: build_dll(run, work, variant), variants), pool.submit(build_host, run, work).result(), pool.submit(build_oracle, run, work).result()]
    if not all(built):
        return False
    counted = {"PASS": 0, "FAIL": 0, "NOT RUN": 0}
    with concurrent.futures.ThreadPoolExecutor(run.SIDE_BY_SIDE) as pool:
        for name, lines in pool.map(lambda job: play(run, work, *job), [(variant, test) for test in tests for variant in variants]):
            for word in counted:
                counted[word] += sum(line.startswith(word) for line in lines)
            for line in lines:
                if line.startswith("TIME"):
                    print(f"hooks, {name}: {line}", flush=True)
            if wrong := [line for line in lines if line.startswith(("FAIL", "NOT RUN"))]:
                print(f"-- hooks, {name}\n" + "\n".join(wrong[:20]), flush=True)
    print(f"hooks: {counted['PASS']} PASS, {counted['FAIL']} FAIL, {counted['NOT RUN']} NOT RUN", flush=True)
    return counted["FAIL"] == 0 and broken(run, work)


def broken(run, work):
    """One build with a mistake in each file of the package: the check that knows of it must fail."""
    if not build_dll(run, work, "broken"):
        return False
    failed = {test: [line for line in play(run, work, "broken", test)[1] if line.startswith("FAIL")] for test in {test for test, *_ in BROKEN.values()}}
    noticed = [run.says(any(words in line for line in failed[test]), f"control hooks {file}: `{words}` fails in {test}") for file, (test, words, *_) in BROKEN.items()]
    return all(noticed)
