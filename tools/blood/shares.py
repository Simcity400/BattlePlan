"""Divides the files with tests among CI's machines (Python 3.11+).

Files that lie beside each other stand on the same packages, so a machine takes one stretch of the sorted files and compiles little
that another compiles too. test-seconds.txt names the slow tests, as the log of a run's test machines tells them: seconds on Linux,
seconds on Windows, the file and the test. It decides only who runs a file and which tests of a machine begin first. A test that is
missing there counts as short, and one that is gone is passed over. A `w` behind the seconds says that the test spends them waiting, for a
deadline or for another program: it needs no processor of its own and runs beside the others.
"""
from collections import defaultdict
from itertools import accumulate
import math
from pathlib import Path

SECONDS = Path(__file__).with_name("test-seconds.txt")
SHORT = 0.05
FILE = 0.3
MACHINE = 45.0


def known(text=None):
    """The seconds of each listed test: {(file, name): {"linux": .., "windows": .., "waits": ..}}."""
    rows = (line.split(" ", 3) for line in (SECONDS.read_text(encoding="utf-8") if text is None else text).splitlines() if line.strip())
    return {(file, name): {"linux": float(linux.rstrip("w")), "windows": float(windows.rstrip("w")), "waits": linux.endswith("w")} for linux, windows, file, name in rows}


def weights(files, target, tests=None):
    """What each file costs a machine: compiling it, and its slow tests."""
    slow = defaultdict(float)
    for (file, _), seconds in (known() if tests is None else tests).items():
        slow[file] += SHORT if seconds.get("waits") else seconds[target]
    return [FILE + slow[file] for file in files]


def machines(files, target, most):
    """How many of up to `most` machines these files are worth: 45 seconds of tests take one with four processors 12. Each has some
    files to itself, also when a few of them have no test for this target."""
    return max(1, min(most, math.ceil(sum(weights(files, target)) / MACHINE), len(files) // 4))


def share(files, target, at, count, tests=None):
    """The files of machine `at` of `count`, from 1. Every file is in exactly one share, and no share is empty unless there are
    fewer files than machines."""
    files = sorted(files)
    reached = [0.0, *accumulate(weights(files, target, tests))]
    cuts = [0]
    for part in range(1, count):
        nearest = min(range(len(reached)), key=lambda place: abs(reached[place] - reached[-1] * part / count))
        cuts.append(min(max(nearest, cuts[-1] + 1), max(cuts[-1], len(files) - count + part)))
    cuts.append(len(files))
    return files[cuts[at - 1]:cuts[at]]


def seconds(tests, target):
    """What each (file, name) will take, with what is known of it, and whether it only waits."""
    slow = known()
    return [(slow[test][target], slow[test]["waits"]) if test in slow else (SHORT, False) for test in tests]
