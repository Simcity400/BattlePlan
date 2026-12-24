"""Puts wrong values into an encoder and counts the cases that find each: whoever finds none of them can't judge the encoder either.

usage: python wrong.py build LIST PROGRAM
       python wrong.py run LIST PROGRAM REFERENCE FOLDER [NUMBER...] [--kinds KIND...] [--planes]

LIST is a TOML file: `side` is "c" or "blood", and each [[wrong]] says `what` is wrong, in which `file`, the text `old` that stands there
exactly once, and `new`, in which WRONG stands where the wrong value is chosen: 1 or 0 in C, true or false in Blood. wrong-c.toml is for
the C library (paths below native/libwebp), wrong-blood.toml for the encoder (paths below blood/).

`build` makes one program that holds all of them, switched off. Each stands behind a number of eight bytes of its own, which `run` looks up
in the finished program and changes in a copy of it to switch one on. A number that isn't there says that the wrong value never became part
of the program: nobody calls the place, or it is worked out while compiling. For Blood the files are changed in this checkout as long as the
build runs. Their originals lie beside PROGRAM meanwhile, and are put back also when the build fails.

`run` first asks the program with nothing switched on, which must find no difference, then with each wrong value: the files, and if they are
all right, the planes. It ends with 0 only if every wrong value was found. --planes leaves the files out, for an encoder that makes the
planes but can't pack them yet.
"""
import argparse
from collections import Counter
import hashlib
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib

from ask import NoSuchMode, ask, right_answers
from build import NATIVE, changed, compile_all, copy_with, library_files, link

BLOOD = Path(__file__).resolve().parents[3]


def listed(path):
    held = tomllib.loads(path.read_text(encoding="utf-8"))
    return held["side"], dict(enumerate(held["wrong"], 1))


def switch(number, on=False):
    """The eight bytes a wrong value stands behind. They are even while it is off."""
    return int.from_bytes(hashlib.sha256(f"wrong value {number}".encode()).digest()[:8], "little") & ~1 | on


def build_c(wrong, program):
    edits = [(one["file"], one["old"], one["new"].replace("WRONG", f"((int)(x8_wrong_{number} & 1))")) for number, one in wrong.items()]
    switches = "".join(f"static const volatile unsigned long long x8_wrong_{number} = {switch(number):#x}ull;\n" for number in wrong)
    switches = f"#ifndef X8_WRONG\n#define X8_WRONG\n{switches}#endif\n"
    source = copy_with(program.with_name("wrong-source"), edits, switches)
    objects = compile_all(library_files(source), source, program.with_name("wrong"), [])
    objects += compile_all([NATIVE / "reference.c", NATIVE / "blocks.c"], source, program.with_name("wrong-main"), [], always=True)
    link(objects, program)


def build_blood(wrong, program):
    kept = program.with_name(f"{program.stem}-originals")
    if kept.exists():
        sys.exit(f"an earlier build was broken off: put the files of {kept} back into {BLOOD}, then delete it")
    edits = [(one["file"], one["old"], one["new"].replace("WRONG", f"({switch(number):#x}u64.black_box() & 1 == 1)")) for number, one in wrong.items()]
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


def differences(program, mode, folder, lines, want):
    said, _ = ask(program, mode, folder, lines, *(["1"] if mode == "answers" and program.name.startswith("blood") else []))
    return Counter(line.split("\t")[0] for line, right, answer in zip(lines, want, said, strict=True) if answer != right)


def told(found, count, where):
    kinds = ", ".join(f"{kind} {many}" for kind, many in found.most_common(4))
    return f"{found.total()} of {count} cases differ in their {where}{f' ({kinds})' if found else ''}"


def run(side, wrong, given):
    folder = given.folder.resolve()
    every = (folder / "cases.tsv").read_text(encoding="utf-8").splitlines()
    pairs = [(line, right) for line, right in zip(every, right_answers(given.reference.resolve(), folder, every), strict=True)
             if not given.kinds or line.split("\t")[0] in given.kinds]
    lines, want = map(list, zip(*pairs))
    films = [line for line, right in pairs if not right.startswith("refused")]
    code, missed, planes = given.program.read_bytes(), [], None
    with tempfile.TemporaryDirectory(prefix="wrong-") as room:
        for number in [0, *(given.numbers or wrong)]:
            what = f"{wrong[number]['file'].split('/')[-1]}: {wrong[number]['what']}" if number else "nothing is switched on"
            off, on = (switch(number, state).to_bytes(8, "little") for state in (False, True))
            if number and off not in code:
                print(f"{number:3}  {what}: NOT IN THE PROGRAM", flush=True)
                missed.append(number)
                continue
            program = Path(room) / f"{side}-{number}.exe"
            program.write_bytes(code.replace(off, on) if number else code)
            found, where = Counter() if given.planes else differences(program, "answers", folder, lines, want), "files"
            if not found:
                try:
                    planes = planes or ask(given.reference, "planes", folder, films)[0]
                    found, where = differences(program, "planes", folder, films, planes), "files or planes"
                except NoSuchMode:
                    pass
            print(f"{number:3}  {what}: {told(found, len(lines), where)}", flush=True)
            program.unlink()
            if not number and found:
                sys.exit("the program is wrong already, so nothing can be learned from it")
            if number and not found:
                missed.append(number)
    print(f"{len(given.numbers or wrong)} wrong values, {len(missed)} missed {missed or ''}")
    return bool(missed)


def main(words):
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("action", choices=["build", "run"])
    parser.add_argument("list", type=Path)
    parser.add_argument("program", type=Path)
    parser.add_argument("reference", type=Path, nargs="?")
    parser.add_argument("folder", type=Path, nargs="?")
    parser.add_argument("numbers", type=int, nargs="*")
    parser.add_argument("--kinds", nargs="+")
    parser.add_argument("--planes", action="store_true")
    given = parser.parse_args(words)
    given.program = given.program.resolve()
    side, wrong = listed(given.list)
    if given.action == "run":
        return run(side, wrong, given)
    given.program.parent.mkdir(parents=True, exist_ok=True)
    return (build_c if side == "c" else build_blood)(wrong, given.program)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
