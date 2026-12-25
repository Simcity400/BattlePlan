"""Our Windows collector under Proton and Wine, and the experiments that decide how the recorder for the native Linux game is built. Everything
is played with Z4's made-up game (../Z4); nothing here starts the real one.

    python blood/parity/LX1/run.py programs DIR      builds probe.exe and unload.exe, with clang
    python blood/parity/LX1/run.py preload DIR       builds liblx.so of experiment LXa, for Linux, where tools/blood.py builds everything else
    python3 play.py --wine PROGRAM HOST.exe DLL ..   plays Z4's scenarios on a Linux computer; proton.py is a PROGRAM for a copy of Proton
    python blood/parity/LX1/second.py ask DIR        experiment LXb

probe.cpp    What Windows answers to each question of the collector, a line for each: `ASK name: answer`. Played on Windows, Wine and Proton, the
             lines that differ are the ones that need another way. It asks nothing about who answers. Whether a flush of the write buffers
             reaches a processor is seen by a thread there that reads its clock and finds a gap; then comes the gate's own order: he writes
             that he is inside and reads the gate, we shut the gate, flush, and look whether he is inside. Before that he writes to memory
             that no cache holds, as a game does, and what comes after waits behind it. Calling a function that Wine only names ends the
             program, so `probe.exe sets` asks that one question in a process of its own.
unload.cpp   Whether a library may leave a program whose threads throw exceptions: four threads throw all the time, and a library that has
             nothing to do with them comes and goes. No collector is in it. `unload.exe LIBRARY TIMES PAUSE_US`
preload/     LXa. A Blood library loaded into a C program before its `main`: calls from foreign threads, a trap, ends of threads and of the
             process, and whether it takes a signal. game.c is the program; it knows nothing of the library, and has threads, handlers, faults
             and children of its own. `cc -O2 -std=c17 game.c -o game -lpthread -ldl; LX_LIBRARY=$PWD/liblx.so LD_PRELOAD=$PWD/liblx.so ./game`
             ends with 7 when all went well.
reads.c      LXc. What a value of the game costs to read by a plain load with a fault handler of ours, and by process_vm_readv, and whether a
             fault of the program's own still reaches its own handler. The handler knows the one instruction that may fault and where a
             refused read goes on. `cc -O2 -std=c17 -D_GNU_SOURCE reads.c -o reads -lpthread; ./reads`

play.py says WITHOUT_HEAP_SUMMARY to the game, for Wine only names HeapSummary. In still.cpp a thread that is meant to answer too late is silent for four
seconds where nobody tells who sleeps: a hundred threads take half a second there on a busy computer, and a stop may take twice that."""
from pathlib import Path
import shutil
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "Z4"))
import run


def programs(to):
    to.mkdir(parents=True, exist_ok=True)
    clang, log = shutil.which("clang++", path=run.environment()["PATH"]), to / "programs.log"
    log.unlink(missing_ok=True)
    flags = ["--target=x86_64-pc-windows-msvc", "-std=c++20", "-O2", "-fexceptions", "-Wall", "-Wextra", "-D_CRT_SECURE_NO_WARNINGS"]
    ok = [run.run([clang, *flags, str(HERE / f"{name}.cpp"), "-lsynchronization", "-lntdll", "-o", str(to / f"{name}.exe")], log, 600) == 0 or run.failed(f"building {name}", log) for name in ("probe", "unload")]
    return all(ok)


def preload(to):
    source, log = to / "preload" / "lx-preload" / "blood", to / "preload.log"
    to.mkdir(parents=True, exist_ok=True)
    log.unlink(missing_ok=True)
    run.stage("ship", source)
    shutil.rmtree(source / "apps")
    shutil.copytree(HERE / "preload", source / "apps" / "preload", ignore=shutil.ignore_patterns("game.c"))
    slots = source / "pkg" / "collector" / "slots"
    (slots / "slots.txt").write_text((slots / "slots.txt").read_text(encoding="utf-8") + "LxState what experiment LXa keeps\n", encoding="utf-8", newline="\n")
    (slots / "names.blood").unlink(missing_ok=True)
    run.join.join(source / "pkg")
    shutil.rmtree(source / "apps" / "collector", ignore_errors=True)
    return run.compiler(["build", "lx_preload", "--emit", "cdylib", "--target", "x86_64-unknown-linux-gnu", "-o", str(to / "liblx.so")], log, source) == 0 or run.failed("building the library", log)


if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] not in ("programs", "preload"):
        sys.exit(__doc__)
    sys.exit(0 if {"programs": programs, "preload": preload}[sys.argv[1]](Path(sys.argv[2]).resolve()) else 1)
