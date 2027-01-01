"""Divides the files with tests among CI's machines (Python 3.11+).

Files that lie beside each other stand on the same packages, so a machine takes one stretch of the sorted files and compiles little
that another compiles too. Whoever has a file of the app compiles nearly everything, so that counts as well. test-seconds.txt names the slow tests, as the log of a run's test machines tells them: seconds on Linux,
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
FILE = 0.2
MACHINE = 45.0
PROCESSORS = 4
BUILD, BUILD_FILE, BUILD_APP = 4.0, 0.02, 16.0
APP = ("pkg/app/", "apps/")


def known(text=None):
    """The seconds of each listed test: {(file, name): {"linux": .., "windows": .., "waits": ..}}."""
    rows = (line.split(" ", 3) for line in (SECONDS.read_text(encoding="utf-8") if text is None else text).splitlines() if line.strip())
    return {(file, name): {"linux": float(linux.rstrip("w")), "windows": float(windows.rstrip("w")), "waits": linux.endswith("w")} for linux, windows, file, name in rows}


def weights(files, target, tests=None):
    """The seconds of a processor that the tests of each file take."""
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
    cuts = divided(files, weights(files, target, tests), count)
    return files[cuts[at - 1]:cuts[at]]


def divided(files, weights, count):
    """Where the files are cut so that the machine which ends last ends as soon as it can: the places of the cuts, both ends among them."""
    reached = [0.0, *accumulate(weights)]
    of_app = [0, *accumulate(file.startswith(APP) for file in files)]

    def seconds(first, end):
        return BUILD + BUILD_FILE * (end - first) + BUILD_APP * (of_app[end] > of_app[first]) + (reached[end] - reached[first]) / PROCESSORS

    def within(limit):
        cuts = [0]
        for part in range(count, 0, -1):
            first, last = cuts[-1], max(cuts[-1], len(files) - part + 1)
            end = min(first + 1, last)
            while end < last and seconds(first, end + 1) <= limit:
                end += 1
            cuts.append(end)
        return cuts

    low, high = 0.0, seconds(0, len(files))
    while high - low > 0.1:
        middle = (low + high) / 2
        cuts = within(middle)
        fits = cuts[-1] == len(files) and all(seconds(*pair) <= middle for pair in zip(cuts, cuts[1:]) if pair[0] < pair[1])
        low, high = (low, middle) if fits else (middle, high)
    return within(high)


def seconds(tests, target):
    """What each (file, name) will take, with what is known of it, and whether it only waits."""
    slow = known()
    return [(slow[test][target], slow[test]["waits"]) if test in slow else (SHORT, False) for test in tests]
