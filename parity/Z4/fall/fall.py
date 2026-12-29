"""What becomes of the game when our own code meets a bad pointer or runs out of stack, tried on a small library: the collector's own guard.c, stubs.S, heap.c, stand.c,
crew.c and `collector.slots`, and around them the three ways in which its calls lie in each other. It builds in a minute, where the made-up game takes the place of a large build.

    python parity/Z4/run.py fall           every fault in every place, with two more threads at the same lock; then each mend taken out once; then what the ordinary way costs"""
import concurrent.futures
from pathlib import Path
import shutil
import subprocess

HERE = Path(__file__).resolve().parent
JOB, LOCKED, HOLDING, HEAP = 1, 2, 3, 4
POINTER, DEEP, DEEPER_BY = 1, 2, 3
PLACES = {(JOB, POINTER): "a bad pointer in a job that the asker does himself, who traps behind it", (JOB, DEEP): "a stack that runs over there",
          (HOLDING, POINTER): "a bad pointer while the game is held still", (HOLDING, DEEP): "a stack that runs over there",
          (LOCKED, POINTER): "a bad pointer under a hook's lock, for which two threads wait", (LOCKED, DEEP): "a stack that runs over there"}
# Where a stack runs over is chance, so it does at 33 depths. In the heap's own code it now and then leaves the heap broken or locked, so it has to be in ours.
DEPTHS = {(HEAP, DEEPER_BY + i): f"a stack that runs over inside the heap, {i * 128} bytes deeper" for i in range(33)}
TAKEN_OUT = {
    "goes-on-behind-a-job": ("apps/fall/native/small.c", "{context, answer, nothing, nothing, core_fall_on};", "{context, answer, nothing, nothing, core_gate_take};", [(JOB, POINTER), (JOB, DEEP)]),
    "goes-on-behind-a-stop": ("apps/fall/native/guard.c", "    hooks_stand_ends();\n    core_fall_on();\n", "    hooks_stand_ends();\n", [(HOLDING, POINTER)]),
    "waits-for-the-fallen": ("apps/fall/native/guard.c", "    if (!atomic_load(&core_gone) || !core_anchor) return;\n", "    if (atomic_load(&core_gone) < 9 || !core_anchor) return;\n", [(LOCKED, POINTER), (LOCKED, DEEP)]),
    "runs-over-under-a-lock": ("apps/fall/native/heap.c", "    if (stack_is_short(STACK_FOR_THE_HEAP) && core_anchor) stack_touch(STACK_FOR_THE_HEAP);\n", "", [*DEPTHS]),
}
LINK = '''Package {{
    name: "{name}"
    caps: [.Scheduler]
    ffi: Ffi {{
        symbols: [{symbols}]
        windows: Link {{ c_sources: [{sources}], c_flags: ["-std=c17", "-DWIN32_LEAN_AND_MEAN", "-DNOMINMAX", "-D_CRT_SECURE_NO_WARNINGS", "-Wall", "-Wextra", "-Werror"], libs: ["ntdll", "synchronization"] }}
    }}
    deps: [{deps}]
}}
'''


def lay(z4, to):
    shutil.rmtree(to, ignore_errors=True)
    app, package = to / "apps" / "fall", to / "pkg" / "collector"
    for folder in (app / "native", package / "native", package / "slots"):
        folder.mkdir(parents=True)
    for name in ("guard.c", "stubs.S", "heap.c", "stand.c", "stand.h", "numbers.h"):
        shutil.copy(z4.TREE / "apps" / "collector" / "native" / name, app / "native")
    for name in ("crew.c", "crew.h", "sync.h", "depth.h", "slots.c"):
        shutil.copy(z4.TREE / "pkg" / "collector" / "native" / name, package / "native")
    for name in ("root.blood", "slots.blood"):
        shutil.copy(z4.TREE / "pkg" / "collector" / "slots" / name, package / "slots")
    shutil.copy(HERE / "small.c", app / "native")
    shutil.copy(HERE / "doors.blood", app)
    for name in ("blood-lint.json", "package.lock"):
        shutil.copy(z4.TREE / name, to)
    kinds = "FAMILY MARKS HOOK CALL CALL_SEEN INDIRECT COUNTED COUNTED_CALL PUSH_FRAME TAP NOTE PASS".split()
    texts = {
        to / "workspace.blood": '/// A library that falls.\nWorkspace { members: ["pkg/*", "apps/*"] }\n',
        app / "native" / "lines.h": "".join(f"#undef {kind}\n" for kind in kinds),
        app / "package.blood": "/// The calls that lie in each other.\n" + LINK.format(name="fall_dll", symbols='"core_*", "hooks_*"', sources=", ".join(f'"native/{name}"' for name in ("stubs.S", "guard.c", "stand.c", "heap.c", "small.c")), deps='Dep { name: "collector", caps: [.Scheduler], allow_ffi: true }'),
        package / "package.blood": "/// The collector's locks and its crew.\n" + LINK.format(name="collector", symbols='"slots_*", "crew_*"', sources='"native/slots.c", "native/crew.c"', deps=""),
        package / "slots" / "names.blood": "/// The two numbers that this needs.\nnamespace collector.slots\n\n@derive(Copy, Eq, std.arena.Ordinal)\npub enum Slot { TestNumber, TestNames }\n@derive(Copy, Eq, std.arena.Ordinal)\npub enum Local { TestLocal, TestUntouched }\n",
    }
    for path, text in texts.items():
        path.write_text(text, encoding="utf-8", newline="\n")


def everything(z4):
    work = z4.WORK / "fall"
    work.mkdir(parents=True, exist_ok=True)
    host = work / "host.exe"
    if z4.run([shutil.which("clang", path=z4.environment()["PATH"]), "--target=x86_64-pc-windows-msvc", "-std=c17", "-O2", "-Wall", "-Wextra", "-Werror", str(HERE / "host.c"), "-o", str(host)], work / "host.log", 300):
        return z4.failed("building the program that loads it", work / "host.log")

    def built(name):
        source, log, dll = z4.sources(f"fall-{name}"), work / f"{name}.log", work / f"{name}.dll"
        log.unlink(missing_ok=True)
        lay(z4, source)
        if name in TAKEN_OUT:
            file, old, new, _ = TAKEN_OUT[name]
            z4.edit(source / file, (old, new))
        return dll if z4.compile_dll(source, dll, log, package="fall_dll") else z4.failed(f"building {name}", log)

    def fell(dll, place):
        done = subprocess.run([str(host), str(dll), *map(str, place)], capture_output=True, text=True, timeout=60)
        said = [line for line in done.stdout.splitlines() if line.startswith("FAIL")]
        return "" if done.returncode == 0 else said[0][5:] if said else f"the program ends with {done.returncode & 0xffffffff:#x}"

    names = ["whole", *TAKEN_OUT]
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        dlls = dict(zip(names, pool.map(built, names)))
    if not all(dlls.values()):
        return False
    ok = True
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for (place, words), wrong in zip(PLACES.items(), pool.map(lambda place: fell(dlls["whole"], place), PLACES)):
            ok &= z4.says(not wrong, f"fall: {words}: {wrong or 'the other threads go on'}")
        wrong = [one for one in pool.map(lambda place: fell(dlls["whole"], place), DEPTHS) if one]
        ok &= z4.says(not wrong, f"fall: a stack that runs over inside the heap at {len(DEPTHS)} depths: {wrong or 'the other threads go on'}")
        for name, (*_, places) in TAKEN_OUT.items():
            wrong = [one for one in pool.map(lambda place: fell(dlls[name], place), places) if one]
            ok &= z4.says(bool(wrong), f"control {name}: {len(wrong)} of {len(places)} fail: {wrong[:2]}")
    print(subprocess.run([str(host), str(dlls["whole"])], capture_output=True, text=True, timeout=120).stdout, end="", flush=True)
    return ok
