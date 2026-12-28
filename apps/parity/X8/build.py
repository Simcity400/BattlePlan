"""Builds the programs of unit X8's comparison: the C library from the source of libwebp 1.5.0 that `tools/blood.py setup` lays into
native/libwebp, and encoders of ours with changed text.

usage: python build.py OUT PROGRAM...

    reference   the library as pkg/codec/webp and the Rust crate webp-animation 0.10.0 call it
    watched     the same from a copy of the source that tells its passes, scores and tokens on the way
    covered     the same, counting which lines ran (cover.py)
    rival       the library packing the pictures of a film side by side on X8_THREADS threads (native/rival.c)
    lowered     two encoders, lowered.exe of C and X8-lowered.exe of Blood, whose rare limits are lowered alike (lowered.toml). For the
                second, files of this checkout are changed as long as the build runs; their originals lie beside it meanwhile

The C programs answer like this; native/reference.c is their main file:

    answers CASES OUT                  one line a case: size and SHA-256 of the file, or the words of the refusal
    planes CASES OUT                   one line a case: of each picture that is encoded its size and the SHA-256 of Y, U, V and A
    files CASES FOLDER                 the files themselves, as FOLDER/NUMBER.webp
    blocks VP8-DATA OUT                what a `VP8 ` chunk holds: headers, probabilities, modes and levels of every macroblock
    trace CASE OUT PICTURE [X Y]       only `watched`: every pass and macroblock of one encoded picture with its scores, and of
                                       macroblock X Y also what each mode costs, its levels and its tokens

They end with 2 when they don't know what they are asked, and with 1 when something is missing. The files of the library, the
flags and the choice between SSE2 and SSE4.1 at run time are those of the Blood package that links it.
"""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tomllib

HERE = Path(__file__).resolve().parent
BLOOD = HERE.parents[2]
NATIVE = HERE / "native"
LIBRARY = NATIVE / "libwebp"
PARTS = ("src/dec", "src/enc", "src/mux", "src/utils", "src/dsp", "sharpyuv")
OTHER_PROCESSORS = ("_neon", "_msa", "_mips32", "_mips_dsp_r2", "_avx2")
FLAGS = ["-O2", "-w", "-std=c17", "-march=x86-64", "-D_CRT_SECURE_NO_WARNINGS"]
OWN_FILES = {"reference": [], "covered": [], "lowered": [], "watched": ["trace.c"], "rival": ["rival.c", "clock.c"]}
OWN_FLAGS = {"reference": [], "lowered": [], "watched": ["-DWATCH"], "rival": ["-DRIVAL"], "covered": ["-fprofile-instr-generate", "-fcoverage-mapping"]}
WATCHES = """#include "src/enc/vp8i_enc.h"
void X8Pass(const VP8Encoder*, float, int);
void X8PassEnd(double, uint64_t, uint64_t);
void X8Refresh(const VP8EncProba*);
void X8Try16(const VP8EncIterator*, const VP8ModeScore*);
void X8Try4(const VP8EncIterator*, int, const VP8ModeScore*);
void X8Best4(const VP8EncIterator*, int, const VP8ModeScore*);
void X8TryUv(const VP8EncIterator*, int, const VP8ModeScore*);
void X8Block(const VP8EncIterator*, const VP8ModeScore*);
void X8Token(uint32_t, uint32_t, int);
"""
WATCHED = [
    ("src/enc/quant_enc.c", "    // Since we always examine Intra16 first, we can overwrite *rd directly.\n    SetRDScore(lambda, rd_cur);\n",
     "    SetRDScore(lambda, rd_cur);\n    X8Try16(it, rd_cur);\n"),
    ("src/enc/quant_enc.c", "      // early-out check\n", "      X8Try4(it, mode, &rd_tmp);\n"),
    ("src/enc/quant_enc.c", "    SetRDScore(dqm->lambda_mode_, &rd_i4);\n", "    X8Best4(it, best_mode, &rd_i4);\n    SetRDScore(dqm->lambda_mode_, &rd_i4);\n"),
    ("src/enc/quant_enc.c", "    SetRDScore(lambda, &rd_uv);\n", "    SetRDScore(lambda, &rd_uv);\n    X8TryUv(it, mode, &rd_uv);\n"),
    ("src/enc/frame_enc.c", "      VP8Decimate(&it, &info, rd_opt);\n", "      VP8Decimate(&it, &info, rd_opt);\n      X8Block(&it, &info);\n"),
    ("src/enc/frame_enc.c", "        FinalizeTokenProbas(proba);\n        VP8CalculateLevelCosts(proba);  // refresh cost tables for rd-opt\n",
     "        FinalizeTokenProbas(proba);\n        X8Refresh(proba);\n        VP8CalculateLevelCosts(proba);\n"),
    ("src/enc/frame_enc.c", "    SetLoopParams(enc, stats.q);\n    if (is_last_pass) {\n",
     "    SetLoopParams(enc, stats.q);\n    X8Pass(enc, stats.q, is_last_pass);\n    if (is_last_pass) {\n"),
    ("src/enc/frame_enc.c", "      stats.value = GetPSNR(distortion, pixel_count);\n    }\n\n#if (DEBUG_SEARCH > 0)\n    printf(\"#%2d",
     "      stats.value = GetPSNR(distortion, pixel_count);\n    }\n    X8PassEnd(stats.do_size_search ? stats.value : 0., size_p0, distortion);\n\n"
     "#if (DEBUG_SEARCH > 0)\n    printf(\"#%2d"),
    ("src/enc/token_enc.c", "  VP8RecordStats(bit, stats);\n", "  X8Token(bit, proba_idx, 0);\n  VP8RecordStats(bit, stats);\n"),
    ("src/enc/token_enc.c", "                                         uint32_t bit, uint32_t proba) {\n",
     "                                         uint32_t bit, uint32_t proba) {\n  X8Token(bit, proba, 1);\n"),
]


def clang():
    """Clang on PATH or where its installer puts it, as tools/blood.py finds it. Its LLVM tools lie beside it."""
    usual = Path(os.environ.get("ProgramFiles", "")) / "LLVM" / "bin" / "clang.exe"
    return Path(shutil.which("clang") or usual)


def started(program):
    """How to start a program: one of Windows as it is, on Linux through Wine, and a script by this Python."""
    if str(program).endswith(".py"):
        return [sys.executable, str(program)]
    return [str(program)] if os.name == "nt" or not str(program).endswith(".exe") else ["wine", str(program)]


def library_files(folder):
    return [file for part in PARTS for file in sorted((folder / part).glob("*.c")) if not file.stem.endswith(OTHER_PROCESSORS)]


def changed(texts, edits):
    """Puts `new` where `old` stands in the texts, which are {name: text}. `old` must be there exactly once."""
    for name, old, new in edits:
        if texts[name].count(old) != 1:
            sys.exit(f"{name} holds {texts[name].count(old)} times: {old}")
        texts[name] = texts[name].replace(old, new)
    return texts


def copy_with(target, edits, head):
    """A copy of the library with some text replaced, and `head` at the top of each file that this changes."""
    shutil.copytree(LIBRARY, target, dirs_exist_ok=True)
    names = {name for name, _, _ in edits}
    for name, text in changed({name: (LIBRARY / name).read_text(encoding="utf-8") for name in names}, edits).items():
        (target / name).write_text(head + text, encoding="utf-8", newline="\n")
    return target


def lowered(side):
    """The edits of lowered.toml for one side, "c" or "blood"."""
    return [tuple(edit) for limit in tomllib.loads((HERE / "lowered.toml").read_text(encoding="utf-8"))["limit"] for edit in limit[side]]


def blood_with(edits, program):
    """Builds this package with some text of blood/ replaced. The originals are put back also when the build fails."""
    kept = program.with_name(f"{program.stem}-originals")
    if kept.exists():
        sys.exit(f"an earlier build was broken off: put the files of {kept} back into {BLOOD}, then delete it")
    right = {name: (BLOOD / name).read_bytes() for name in {name for name, _, _ in edits}}
    texts = changed({name: text.decode() for name, text in right.items()}, edits)
    for name, text in right.items():
        (kept / name).parent.mkdir(parents=True, exist_ok=True)
        (kept / name).write_bytes(text)
    try:
        for name, text in texts.items():
            (BLOOD / name).write_bytes(text.encode())
        subprocess.run([sys.executable, BLOOD.parent / "tools" / "blood.py", "build", "parity_x8.main", "-o", program], cwd=BLOOD.parent, check=True)
    finally:
        for name, text in right.items():
            (BLOOD / name).write_bytes(text)
        shutil.rmtree(kept)


def compile_all(files, include, out, flags, always=False):
    """Objects are kept as long as their file is older; own files are compiled each time, because their headers may be newer."""
    out.mkdir(parents=True, exist_ok=True)

    def one(file):
        made = out / f"{file.stem}.obj"
        if always or not made.exists() or made.stat().st_mtime < file.stat().st_mtime:
            sse41 = ["-msse4.1"] if file.stem.endswith("_sse41") else []
            subprocess.run([clang(), *FLAGS, *flags, *sse41, f"-I{include}", "-c", file, "-o", made], check=True)
        return made

    with ThreadPoolExecutor(4) as pool:
        return list(pool.map(one, files))


def link(objects, out, flags=()):
    subprocess.run([clang(), *flags, "-fuse-ld=lld", "-o", out, *objects], check=True)
    print(out)


def build(out, program):
    flags, source = OWN_FLAGS[program], LIBRARY
    if program == "watched":
        source = copy_with(out / "watched-source", WATCHED, WATCHES)
    if program == "lowered":
        source = copy_with(out / "lowered-source", lowered("c"), "")
        blood_with(lowered("blood"), out / "X8-lowered.exe")
    objects = compile_all(library_files(source), source, out / (program if program in ("covered", "watched", "lowered") else "plain"), flags)
    own = [NATIVE / name for name in ("reference.c", "blocks.c", *OWN_FILES[program])]
    objects += compile_all(own, source, out / f"{program}-main", flags, always=True)
    link(objects, out / f"{program}.exe", ["-fprofile-instr-generate"] if program == "covered" else [])


def main(words):
    if len(words) < 2 or set(words[1:]) - set(OWN_FILES):
        sys.exit(__doc__)
    if not (LIBRARY / "src").is_dir():
        sys.exit(f"{LIBRARY} is missing: python tools/blood.py setup")
    for program in words[1:]:
        build(Path(words[0]).resolve(), program)


if __name__ == "__main__":
    main(sys.argv[1:])
