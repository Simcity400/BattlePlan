"""Shows that the reader of blood/pkg/record reads recordings as the Rust app does (Python 3.11+).

    python blood/parity/R3/prove.py PROOFS --cli EXE --r3 EXE [--spain FILE] [--work DIR] [--only PART] [--short]

EXE are `battleplan_cli.main` and `parity_r3.main`, built. PROOFS holds `recording/recordings`, `recording/expected` and
`spain/expected`: recordings, and what the real programs of 19f46a0997 and of the last nightly of format 1 said about them.
None of that may lie in the repository. FILE is the campaign that is still in format 1.

Prints PASS or FAIL for each check and leaves the answers in DIR. PART is recording or spain. --short leaves out the
three longest recordings.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
import hashlib
import os
from pathlib import Path
import random
import re
import shutil
import subprocess
import sys
import tempfile

import compare

HERE = Path(__file__).resolve().parent
TREE = HERE.parents[1]
LINUX = os.name != "nt"
AT_ONCE = 4
HEADER_BYTES = 12
SHORT = ["fixture8", "fixture6", "open8", "loads8"]
MADE = ["made/made-packed", "made/made-lz4", "made/made-zstd", "made/made-tight"]
CLOSING = b'{"command":"dev sizes","ok":true,'


def lines_of(name):
    return [line for line in (HERE / name).read_text(encoding="utf-8").splitlines() if line and not line.startswith("#")]


class Proof:
    def __init__(self, options):
        self.cli, self.r3 = options.cli.resolve(), options.r3.resolve()
        self.recordings, self.expected = options.proofs / "recording" / "recordings", options.proofs / "recording" / "expected"
        self.digests, self.spain = options.proofs / "spain" / "expected", options.spain
        self.work, self.short, self.failed, self.checks = options.work, options.short, 0, 0
        self.pool = ThreadPoolExecutor(AT_ONCE)

    def say(self, what, good, why=""):
        self.checks += 1
        self.failed += not good
        print(f"{'PASS' if good else 'FAIL'}  {what}{'' if good or not why else f': {why}'}", flush=True)

    def say_all(self, what, count, wrong):
        """One line for many small checks; none at all is a failure too."""
        self.say(f"{what} ({count - len(wrong)} of {count})", count > 0 and not wrong, ", ".join(wrong[:5]))

    def run(self, program, *arguments, **environment):
        return subprocess.run([program, *map(str, arguments)], capture_output=True, timeout=500,
                              env={"BLOOD_THREADS": "4", **os.environ, **environment})

    def recording(self, name):
        return self.recordings / f"{name}.battleplan"

    def keep(self, name, *arguments, **environment):
        """What the parity program prints, kept as a file. A program that fails leaves its message there."""
        path = self.work / f"{name}.txt"
        path.write_bytes(self.run(self.r3, *arguments, **environment).stdout)
        return path

    # What the command line answers.

    def questions(self):
        def differs(line):
            name, recording, needle, hour, branch = line.split("|")
            # The path stands in the messages, so it has to be the one the real program was given.
            answer = subprocess.run([self.cli, "dev", "inspect", f"recordings/{recording}.battleplan", "--characters", needle, "--hour", hour, "--branch", branch],
                                    capture_output=True, timeout=120, cwd=self.recordings.parent)
            same = answer.stdout == self.words(f"{name}.txt") and answer.returncode == self.code(name)
            return None if same else name

        cases = [line for line in lines_of("queries.txt") if not (self.short and "|long" in line)]
        self.say_all("dev inspect --characters equals the real program", len(cases), [name for name in self.pool.map(differs, cases) if name])

    def words(self, name):
        kept = (self.expected / name).read_bytes()
        return kept.replace(b"The system cannot find the file specified.", b"No such file or directory") if LINUX else kept

    def code(self, name):
        return int((self.expected / f"{name}.exit").read_text())

    def sizes(self):
        def differs(name):
            wrong = []
            for form, options in (("txt", []), ("json", ["--json"])):
                answer = self.run(self.cli, "dev", "sizes", self.recording(name), *options)
                if answer.stdout != self.words(f"{name}.sizes.{form}") or answer.returncode != self.code(f"{name}.sizes"):
                    wrong.append(f"{name}.{form}")
            return wrong

        names = SHORT if self.short else [*SHORT, "long7", "long6", "long8"]
        self.say_all("dev sizes, plain and as JSON, equals the real program", 2 * len(names), sum(self.pool.map(differs, names), []))
        old = ["old2", "old4", "old5"]
        self.say_all("formats 2, 4 and 5 are refused in the real program's words", 2 * len(old), sum(self.pool.map(differs, old), []))
        first = self.run(self.cli, "dev", "sizes", self.recording("old1"))
        self.say("format 1, which the Rust app refuses, opens", first.returncode == 0 and CLOSING in first.stdout, first.stdout[:200].decode())

    # Every cell, and damage.

    def cells(self):
        def differs(case):
            name, run = case
            stem = Path(name).name
            answer = self.run(self.r3, "cells", self.recording(name), *run)
            return None if answer.stdout == (self.expected / "cells" / f"{'-'.join([stem, *run])}.txt").read_bytes() else stem

        cases = [(name, []) for name in [*SHORT, "lowest6", *MADE, "made/made-extremes"]] + ([] if self.short else [("long8", ["6"])])
        self.say_all("cells at three hours of each epoch equal the app's own reader", len(cases), [name for name in self.pool.map(differs, cases) if name])
        several = rb"none damaged: [1-9]\d* packed, [1-9]\d* lz4, [1-9]\d* zstd,"
        for name, pattern in [("fixture8", several)] + ([] if self.short else [("long8", rb"none damaged: .* [1-9]\d* zstd on another")]):
            whole = self.run(self.r3, "verify", self.recording(name)).stdout
            self.say(f"{name} reads whole and uses those codecs: {whole.decode().strip()}", re.search(pattern, whole))

    def damage(self):
        cases = [line.split("|") for line in lines_of("damage.txt")]
        if self.short:
            cases = [case for case in cases if case[1] in SHORT]
        by_recording = {}
        for case in cases:
            by_recording.setdefault(case[1], []).append(case)
        with tempfile.TemporaryDirectory(dir=self.work, prefix="damage-") as scratch:
            told = sum(self.pool.map(lambda item: self.damaged(Path(scratch), *item), by_recording.items()), [])
        self.say_all("damaged and cut files answer as the real program does", len(cases), [name for name, answered, _ in told if not answered])
        hidden = [(name, named) for name, _, named in told if named is not None]
        self.say_all("a flipped byte that the answer does not call damage is named by verify", len(hidden), [name for name, named in hidden if not named])

    def damaged(self, scratch, recording, cases):
        """Damages one copy of a recording one place at a time and puts it back in order after each question."""
        path = Path(shutil.copyfile(self.recording(recording), scratch / f"{recording}.battleplan"))
        size, told = path.stat().st_size, []
        for name, _, where, hour, branch in cases:
            kind, _, length = where.partition(":")
            with open(path, "r+b") as file:
                if kind == "cut":
                    file.seek(int(length))
                    rest = file.read()
                    file.truncate(int(length))
                elif kind == "append":
                    file.seek(size)
                    file.write(random.Random(int(length)).randbytes(int(length)))
                else:
                    flip(file, int(where))
            answer = self.run(self.cli, "dev", "inspect", path, "--characters", "_", "--hour", hour, "--branch", branch)
            wanted = (self.expected / "damage" / f"{name}.txt").read_bytes().replace(b"work/damage/", json_text(f"{scratch}{os.sep}"))
            answered = answer.stdout == wanted and answer.returncode == int((self.expected / "damage" / f"{name}.exit").read_text())
            named = None
            if where.isdigit() and int(where) >= HEADER_BYTES and b"recording is damaged" not in answer.stdout:
                verified = self.run(self.r3, "verify", path)
                named = verified.returncode == 1 and verified.stdout.startswith(b"The recording is damaged: ")
            told.append((name, answered, named))
            with open(path, "r+b") as file:
                if kind == "cut":
                    file.seek(int(length))
                    file.write(rest)
                elif kind == "append":
                    file.truncate(size)
                else:
                    flip(file, int(where))
        return told

    def mutate(self):
        seed = random.randrange(1, 2 ** 31)
        names = [*SHORT, "old1"]
        for name, answer in zip(names, self.pool.map(lambda name: self.run(self.r3, "mutate", self.recording(name), seed, 4), names)):
            told = re.fullmatch(rb"(\d+) damaged sections read, (\d+) refused\n", answer.stdout)
            self.say(f"damaged sections of {name} are read or refused, never a stop: {answer.stdout.decode().strip()} (seed {seed})",
                     answer.returncode == 0 and told and 0 < int(told[2]) < int(told[1]), f"exit {answer.returncode} {answer.stderr[-200:]!r}")

    def repack(self):
        """Every section of the short recordings. Of the long ones a sample that holds sections of several MiB, whose bytes
        depend on the room the library is given."""
        cases = [(name, 1) for name in [*SHORT, "made/made-zstd", "made/made-tight"]] + ([] if self.short else [("long8", 10), ("long6", 3)])
        for (name, every), answer in zip(cases, self.pool.map(lambda case: self.run(self.r3, "repack", self.recording(case[0]), case[1]), cases)):
            told = re.search(rb"(\d+) of (\d+) zstd sections packed to the same bytes.*", answer.stdout)
            self.say(f"our zstd gives the Rust app's bytes, {name}: {told[0].decode() if told else answer.stdout[:200]}", told and told[1] == told[2] != b"0")

    # Every change of every cell.

    def equal(self, what, answer, name):
        wanted = gzip.decompress((self.digests / f"{name}.txt.gz").read_bytes())
        self.say(f"{what}: {len(wanted.splitlines())} lines equal", wanted and answer.read_bytes() == wanted, f"see {answer}")

    def every_change(self):
        names = [*SHORT, *MADE] if self.short else [*SHORT, *MADE, "long6", "long8", "long7"]
        kept = self.pool.map(lambda name: self.keep(f"digests-{Path(name).name}", "digests", self.recording(name)), names)
        for name, answer in zip(names, kept):
            self.equal(f"every change of every cell of {name}", answer, Path(name).name)
        self.equal("every cell of a short format 1 recording, as written", self.keep("old1", "digests", self.recording("old1"), "--as-written"), "old1")
        names = [*SHORT, *MADE] if self.short else [*SHORT, *MADE, "long8"]
        kept = self.pool.map(lambda name: self.keep(f"own-{Path(name).name}", "digests", self.recording(name), "--own-zstd"), names)
        self.say_all("Blood's own zstd decoder reads the same", len(names),
                     [name for name, answer in zip(names, kept) if answer.read_bytes() != (self.work / f"digests-{Path(name).name}.txt").read_bytes()])

    # The campaign in format 1.

    def campaign(self):
        jobs = {"spain-written": ["--as-written"], "spain-today": [], "run3": ["--run", 3], "spoiled1": ["--run", 3, "--spoil", 3, 151, 0, 1234],
                "spoiled2": ["--run", 3, "--spoil", 3, 151, 19, 777]}
        read = dict(zip(jobs, self.pool.map(lambda name: self.keep(name, "digests", self.spain, *jobs[name]), jobs)))
        self.equal("the campaign in format 1, as written, against the old version's reader", read["spain-written"], "spain1")
        run3 = read["run3"].read_bytes().splitlines()
        for name in ("spoiled1", "spoiled2"):
            spoiled = read[name].read_bytes().splitlines()
            changed = sum(a != b for a, b in zip(run3, spoiled))
            self.say(f"control: one wrong value in one hour changes one line ({' '.join(map(str, jobs[name][3:]))})", changed == 1 and len(run3) == len(spoiled))
        digests = {name: self.work / f"digests-{name}.txt" for name in ("long6", "long7", "long8")}
        self.agree("the campaign reads as the gate's recording (long6), but for what the copy adds as not recorded", read["spain-today"], digests["long6"], "copy")
        self.agree("the same against the tightened copy (long8)", read["spain-today"], digests["long8"], "copy")
        self.agree("the two copies hold the same", digests["long6"], digests["long8"], "same")
        old, new = self.digests / "spain1.typed.txt.gz", self.digests / "long6.typed.txt.gz"
        self.agree("the two Rust versions read the same values out of the two files (kept answers)", old, new, "copy")
        seen, holding = compare.only_in_the_copy(old, new)
        self.say(f"the {seen} columns in runs that only the copy names hold no value (kept answers)", seen and not holding)
        wrong = compare.differences(digests["long6"], digests["long7"], "same")[1]
        self.say("control: long7 is refused as a copy, because it holds no cells", "answers for no hour" in wrong)

    def agree(self, what, one, other, how):
        kinds, wrong = compare.differences(one, other, how)
        self.say(f"{what}: {', '.join(f'{kind} {count}' for kind, count in sorted(kinds.items()))}", kinds and not wrong, compare.told(wrong))

    def like_the_copies(self):
        """Whoever sits above the decoder must not notice the format: the questions get the real app's own answers."""
        cases = [line.split("|") for line in lines_of("queries.txt") if re.search(r"\|long[68]\|", line)]

        def differs(case):
            name, copy, needle, hour, branch = case
            answer = self.run(self.cli, "dev", "inspect", self.spain, "--characters", needle, "--hour", hour, "--branch", branch)
            wanted = self.words(f"{name}.txt").replace(f"recordings/{copy}.battleplan".encode(), json_text(str(self.spain)))
            return None if answer.stdout == wanted and answer.returncode == self.code(name) else name

        self.say_all("dev inspect on format 1 answers as the real app does on the copies", len(cases), [name for name in self.pool.map(differs, cases) if name])

    def the_rest(self):
        def short(path):
            return {line for line in self.run(self.r3, "incomplete", path).stdout.splitlines() if re.match(rb"[A-Z][A-Za-z]*:", line)}

        apart = short(self.spain) ^ short(self.recording("long6"))
        self.say("only the six added tables are incomplete in the copy and not in the original", len(apart) == 6, f"{len(apart)} differ")
        weights = self.run(self.r3, "weigh", self.spain).stdout
        size = self.spain.stat().st_size
        self.say("every byte of the file is accounted for", f", {size} of {size} bytes".encode() in weights, weights.decode())
        plain = self.keep("run6", "digests", self.spain, "--run", 6).read_bytes()
        for guard in ("BLOOD_RT_SCRUB", "BLOOD_RT_GUARD"):
            self.say(f"run 6 reads the same with {guard}", plain.count(b"\n") > 1000 and self.keep(guard, "digests", self.spain, "--run", 6, **{guard: "1"}).read_bytes() == plain)
        whole = self.run(self.r3, "digests", self.recording("long8"), "--run", 6, BLOOD_RT_GUARD="1")
        self.say("and a tightened run, through the C library", whole.stdout == self.run(self.r3, "digests", self.recording("long8"), "--run", 6).stdout and whole.stdout)


def flip(file, offset):
    file.seek(offset)
    byte = file.read(1)[0]
    file.seek(offset)
    file.write(bytes([byte ^ 0x20]))


def json_text(path):
    """A path as it stands inside a JSON string."""
    return path.replace("\\", "\\\\").encode()


def generated(proof):
    """The generated tables are the ones their sources give."""
    made = subprocess.run([sys.executable, HERE / "tables.py", "--check"], capture_output=True, text=True)
    proof.say("the generated tables are the ones their sources give", made.returncode == 0, made.stdout + made.stderr)


def main():
    parser = argparse.ArgumentParser(prog="python blood/parity/R3/prove.py")
    parser.add_argument("proofs", type=Path)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--r3", type=Path, required=True)
    parser.add_argument("--spain", type=Path)
    parser.add_argument("--work", type=Path)
    parser.add_argument("--only", choices=["recording", "spain"])
    parser.add_argument("--short", action="store_true")
    options = parser.parse_args()
    if options.short and options.spain:
        parser.error("the campaign is compared with its long copies, which --short leaves out")
    options.work = options.work or Path(tempfile.mkdtemp(prefix="parity-r3-"))
    options.work.mkdir(parents=True, exist_ok=True)
    options.work, options.proofs = options.work.resolve(), options.proofs.resolve()
    proof = Proof(options)
    generated(proof)
    if options.only != "spain":
        for part in (proof.questions, proof.sizes, proof.cells, proof.damage, proof.mutate, proof.repack):
            part()
    if options.only != "recording":
        proof.every_change()
        if options.spain:
            kept = (options.spain.parent / f"{options.spain.stem}.sha256").read_text().split()[0]
            with open(options.spain, "rb") as file:
                proof.say("the campaign is the one the user has", hashlib.file_digest(file, "sha256").hexdigest() == kept)
            for part in (proof.campaign, proof.like_the_copies, proof.the_rest):
                part()
        else:
            print("NOT RUN  the campaign in format 1: name it with --spain")
    print(f"{proof.checks - proof.failed} of {proof.checks} checks pass; the answers are in {options.work}")
    return 1 if proof.failed else 0


if __name__ == "__main__":
    sys.exit(main())
