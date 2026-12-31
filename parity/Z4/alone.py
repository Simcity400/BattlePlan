"""Two pieces of the DLL's C, each alone in a small program: side.c on Linux (side/side.c) and heap.c with Windows' own heap under Wine (heap/heap.c).

    python3 parity/Z4/alone.py DIR XWIN     on Linux, with clang, lld and Wine: XWIN holds the headers and libraries of Windows (`crt`, `sdk`). Plays both, then once more
                                                  with each mend of BROKEN taken out, where the line it names has to fail"""
from pathlib import Path
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools" / "blood"))
import own_folder

BLOOD = Path(__file__).resolve().parents[2]
BROKEN = {
    "the-writer-stays-above": ("side", "static void stand_beside(void) {\n    if (core_spool()) SetThreadPriority(core_spool(), THREAD_PRIORITY_NORMAL);\n", "static void stand_beside(void) {\n", "neither stands above the game"),
    "lowers-behind-the-end": ("side", "    if (!atomic_load(&is_over)) give_way();\n", "    give_way();\n", "behind the end nobody is lowered"),
    "leaves-him-lowered": ("side", " || (atomic_load(&lowering) && !core_is_gone());", ";", "ends while the reader lowers itself"),
    "waits-for-the-fallen": ("side", " && !core_is_gone()", "", "has fallen"),
    "lowered-under-a-lock": ("side", "return atomic_load(&game_waits) || (", "return (", "while one of the game waits for a lock"),
    "lowered-in-the-heap": ("side", " || (atomic_load(&at_the_heap) && atomic_load(&in_heap[SIDE_SPOOL - SIDE_LOW]));", ";", "wants the heap that the writer is in"),
    "awaited-for-ever": ("side", "if (is_of_the_game()) atomic_fetch_sub(&game_waits, 1);", "", "before the gate opens keeps nobody up"),
    "counts-ours": ("side", "    if (!is_of_the_game()) return;\n", "", "nor does one of ours that waits"),
    "above-behind-the-end": ("side", "reads ? THREAD_PRIORITY_HIGHEST : THREAD_PRIORITY_NORMAL", "THREAD_PRIORITY_HIGHEST", "leaves nobody above the game"),
    "lowers-the-reader-at-the-gate": ("side", "reads ? THREAD_PRIORITY_HIGHEST : THREAD_PRIORITY_NORMAL", "THREAD_PRIORITY_NORMAL", "while the gate is shut, once it is open"),
    "keeps-its-shelves": ("heap", "    empty_shelves();\n    return take_from", "    return take_from", "and who asked gets his block"),
    "keeps-them-from-pages": ("heap", "    empty_shelves();\n    return got(VirtualAllocEx", "    return got(VirtualAllocEx", "pages asked for in the other way"),
    "asks-nobody-at-the-shelves": ("heap", "    core_side_waits();\n", "", "asks for him first"),
    "finds-empty-shelves": ("heap", "    wait_for(&one_at_a_time);\n", "", "while the only block is being given back"),
}


def build(piece, to, xwin):
    tree = to / "blood"
    if piece == "side":
        return ["clang", "-std=c17", "-O2", "-D_GNU_SOURCE", "-DTHREAD_PRIORITY_LOWEST=-2", "-DYieldProcessor()=((void)0)", str(tree / "parity/Z4/side/side.c"), str(tree / "apps/collector/native/side.c"), "-lpthread", "-o", str(to / "side")]
    folders = [f for name in ("crt/include", "sdk/include/ucrt", "sdk/include/um", "sdk/include/shared") for f in ("-isystem", str(xwin / name))]
    libraries = [f"-Wl,/libpath:{xwin / name}" for name in ("crt/lib/x86_64", "sdk/lib/um/x86_64", "sdk/lib/ucrt/x86_64")]
    return ["clang", "--target=x86_64-pc-windows-msvc", "-std=c17", "-O2", "-fno-builtin", "-D_CRT_SECURE_NO_WARNINGS", *folders, str(tree / "parity/Z4/heap/heap.c"), str(tree / "parity/Z4/heap/refuses.c"), "-fuse-ld=lld", *libraries, "-lpsapi", "-o", str(to / "heap.exe")]


def play(piece, to, xwin, old="", new=""):
    for part in ("apps/collector/native", "apps/collector_linux/native", "pkg/collector/native", "parity/Z4/side", "parity/Z4/heap"):
        shutil.copytree(BLOOD / part, to / "blood" / part, copy_function=shutil.copyfile)
    shutil.copyfile(BLOOD / "parity/LX8/alone/hooks.def", to / "pkg/collector/native/hooks.def")
    file = to / "apps/collector/native" / f"{piece}.c"
    text = file.read_text(encoding="utf-8")
    if old and text.count(old) != 1:
        raise SystemExit(f"{file.name} no longer has this line once: {old!r}")
    file.write_text(text.replace(old, new) if old else text, encoding="utf-8")
    if (made := subprocess.run(build(piece, to, xwin), capture_output=True, text=True)).returncode:
        raise SystemExit(f"{piece} doesn't compile\n{made.stderr[-4000:]}")
    played = subprocess.run([str(to / "side")] if piece == "side" else ["wine", str(to / "heap.exe"), "20"], capture_output=True, text=True, timeout=120)
    return played.returncode, [line for line in played.stdout.splitlines() if line[:5] in ("PASS ", "FAIL ")]


def main(to, xwin):
    failed = 0
    for piece in ("side", "heap"):
        code, lines = play(piece, to / piece, xwin)
        print(piece, f"ended with {code}", *lines, sep="\n")
        failed += code != 0 or not lines
    for name, (piece, old, new, line) in BROKEN.items():
        lines = play(piece, to / name, xwin, old, new)[1]
        is_noticed = any(one.startswith("FAIL") and line in one for one in lines)
        print("PASS" if is_noticed else "FAIL", f"{name} is noticed: {[one for one in lines if one.startswith('FAIL')]}")
        failed += not is_noticed
    return failed != 0


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    raise SystemExit(main(own_folder.emptied(sys.argv[1], __file__), Path(sys.argv[2]).expanduser().resolve()))
