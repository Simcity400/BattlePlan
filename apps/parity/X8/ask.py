"""Asks a program of unit X8's comparison a list of cases and says for every single one what came back. Used by compare.py and wrong.py.

A program that ends early is started again behind the case that ended it, so one trap hides no other difference. X8_PARTS is how many
programs may run at once (2).
"""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import time

import numpy as np

from build import started

PARTS = int(os.environ.get("X8_PARTS", 2))
MOST_SECONDS_FOR_ONE_CASE = 120
MOST_ENDS_IN_A_ROW = 20
MOST_STANDSTILLS = 2


def is_opaque(path):
    """Whether every pixel of every picture of a film is opaque. How it is laid out: film.blood."""
    data = path.read_bytes()
    width, height, count = struct.unpack_from("<3I", data)
    alphas, at = np.zeros((height, width), np.uint8), 16
    for _ in range(count):
        patches, at = struct.unpack_from("<I", data, at + 4)[0], at + 8
        for _ in range(patches):
            x, y, across, down, one_colour = struct.unpack_from("<5I", data, at)
            taken = 4 if one_colour else across * down * 4
            pixels = np.frombuffer(data, np.uint8, taken, at + 20)
            alphas[y:y + down, x:x + across] = pixels[3] if one_colour else pixels[3::4].reshape(down, across)
            at += 20 + taken
        if (alphas != 255).any():
            return False
    return True


class NoSuchMode(Exception):
    """The program does not know what it was asked (exit code 2)."""


class Wrong(Exception):
    """What a program wrote are no answers to these cases, so nothing can be said about them."""


def run(command, folder, out, env):
    """The exit code and the last words of a program that must write to `out` again and again. One that stands still is ended."""
    with tempfile.TemporaryFile() as errors:
        process = subprocess.Popen(command, cwd=folder, stdout=errors, stderr=errors, env=env)
        size, since = -1, time.monotonic()
        while process.poll() is None:
            time.sleep(0.05)
            now = out.stat().st_size if out.exists() else 0
            if now != size:
                size, since = now, time.monotonic()
            elif time.monotonic() - since > MOST_SECONDS_FOR_ONE_CASE:
                process.kill()
                process.wait()
                return "nothing", f"no answer for {MOST_SECONDS_FOR_ONE_CASE} seconds"
        errors.seek(0)
        return process.returncode, errors.read().decode("utf-8", "replace").strip()[-300:].replace("\n", " ")


def answers_in(out, count):
    """The whole lines of an answer file, without their numbers, which must be 0, 1, 2 and so on."""
    text = out.read_text(encoding="utf-8", errors="replace") if out.exists() else ""
    lines = text.split("\n")[:-1]
    if len(lines) > count:
        raise Wrong(f"{len(lines)} answers to {count} cases")
    for number, line in enumerate(lines):
        if line.partition("\t")[0] != str(number) or "\t" not in line:
            raise Wrong(f"answer {number} is to another case: {line[:80]}")
    return [line.partition("\t")[2] for line in lines]


def in_order(program, mode, folder, room, lines, words, env):
    said, faults, ends, standstills = [], [], 0, 0
    cases, out = room / "cases", room / "answers"
    while len(said) < len(lines):
        rest = lines[len(said):]
        cases.write_text("".join(line + "\n" for line in rest), encoding="utf-8", newline="\n")
        out.unlink(missing_ok=True)
        places = [path.relative_to(folder).as_posix() for path in (cases, out)]
        code, error = run([*started(program), mode, *places, *words], folder, out, env)
        got = answers_in(out, len(rest))
        if code == 2 and not got:
            raise NoSuchMode(f"{program} does not know `{mode}`")
        said += got
        if code == 0 and len(got) == len(rest):
            break
        ends = 1 if got else ends + 1
        standstills += code == "nothing"
        faults.append(f"{Path(program).name} {mode} ended with {code} after {len(got)} of {len(rest)} cases: {error}")
        if len(said) < len(lines):
            said.append(f"no answer: the program ended with {code}: {error}")
        if ends == MOST_ENDS_IN_A_ROW or standstills == MOST_STANDSTILLS:
            said += ["not asked: the program ended or stood still too often before"] * (len(lines) - len(said))
    return said, faults


def ask(program, mode, folder, lines, *words, env=None):
    """An answer to each case, and what went wrong with the program itself. The parts take the cases by turns, which spreads the large
    pictures. Each call has a folder of its own, so that two comparisons of the same cases can't read each other's answers."""
    program, folder = Path(program).resolve(), Path(folder).resolve()
    with tempfile.TemporaryDirectory(dir=folder, prefix="asked-") as held, ThreadPoolExecutor(PARTS) as pool:
        def part(number):
            room = Path(held) / str(number)
            room.mkdir()
            return in_order(program, mode, folder, room, lines[number::PARTS], words, env)

        parts = list(pool.map(part, range(PARTS)))
    whole = [None] * len(lines)
    for number, (said, _) in enumerate(parts):
        whole[number::PARTS] = said
    return whole, [fault for _, faults in parts for fault in faults]


def fingerprint(program, folder, lines):
    """Of the program, the cases and every film: answers are only kept for exactly these."""
    held = hashlib.sha256(Path(program).read_bytes())
    held.update("\n".join(lines).encode())
    for name in sorted({line.split("\t")[2] for line in lines}):
        held.update(name.encode() + hashlib.sha256((folder / name).read_bytes()).digest())
    return held.hexdigest()


def right_answers(reference, folder, lines):
    """The answers of the C library, asked once for the same program, cases and films, then kept in FOLDER/reference.out."""
    kept, key = folder / "reference.out", fingerprint(reference, folder, lines)
    if kept.exists():
        first, _, rest = kept.read_text(encoding="utf-8").partition("\n")
        said = rest.split("\n")[:-1]
        if first == key and len(said) == len(lines):
            return said
    said, faults = ask(reference, "answers", folder, lines)
    if faults:
        raise Wrong("the C side did not answer everything:\n" + "\n".join(faults))
    kept.write_text("".join(line + "\n" for line in (key, *said)), encoding="utf-8", newline="\n")
    return said
