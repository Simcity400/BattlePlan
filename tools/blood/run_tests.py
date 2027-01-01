"""Runs a test program that was built elsewhere (Python 3.11+).

    python tools/blood/run_tests.py STAGE

It travels to CI's machines with the program, so it stands on nothing else in the repository. STAGE holds the program, its libraries,
tests.json, the inventory, and files.tar when the tests are to run without a checkout: what they read of the repository. In CI every slow test has a process of its own and the others go in batches, and
each process has to pass exactly the tests that it was given.
"""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import contextlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import time

FILES = "files.tar"
SLOW = 1.0
WAITING = 8
SAID = "build/said"
MOST = 60


@contextlib.contextmanager
def files_in_memory(target):
    """Where the tests write on a machine of CI: a file system of Linux' usual kind, ext4, that lies in memory. The recorder's tests bring each
    write to the disk, and no test sees more of that than that it was asked: half of their time was a disk that confirmed it."""
    if target != "linux" or os.environ.get("GITHUB_ACTIONS") != "true":
        yield {}
        return
    with tempfile.TemporaryDirectory(dir="/dev/shm") as held, tempfile.TemporaryDirectory() as place:
        disk = Path(held) / "disk"
        with disk.open("wb") as file:
            file.truncate(4 << 30)
        subprocess.run(["mkfs.ext4", "-q", "-F", disk], check=True)
        subprocess.run(["sudo", "mount", "-o", "loop", disk, place], check=True)
        try:
            subprocess.run(["sudo", "chmod", "1777", place], check=True)
            yield {"TMPDIR": place}
        finally:
            subprocess.run(["sudo", "umount", place], check=True)


def run_part(command, target, folder, places):
    """What the program said, and the seconds that each of its tests took."""
    with tempfile.TemporaryDirectory() as runtime, tempfile.TemporaryFile() as errors:
        env = {**os.environ, **places}
        if target == "linux":
            env.update(LD_LIBRARY_PATH=str(command[0].parent), XDG_RUNTIME_DIR=runtime)
        with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=errors, encoding="utf-8", errors="replace", env=env, cwd=folder) as job:
            lines, seconds, last = [], [], time.monotonic()
            for line in job.stdout:
                lines.append(line)
                if "\tblood/" in line:
                    now = time.monotonic()
                    seconds.append((now - last, line.partition("\t")[2].strip()))
                    last = now
        errors.seek(0)
        return subprocess.CompletedProcess(command, job.returncode, "".join(lines), errors.read().decode("utf-8", "replace")), seconds


def report_part(done, count, summary):
    passed = Counter()
    lines = done.stdout.splitlines()
    for line in lines:
        if line.startswith("ok\t"):
            place, _, name = line[3:].partition(" ")
            passed[place.rsplit(":", 2)[0], name] += 1
        elif "\tblood/" in line:
            summary.append((sys.stdout, line))
        elif not line.startswith("tests to "):
            print(line)
    complete = lines and re.fullmatch(rf"tests to \d+: passed {count}, failed 0, trapped 0, crashed 0", lines[-1])
    if done.returncode or not complete or passed.total() != count:
        if lines and lines[-1].startswith("tests to "):
            summary.append((sys.stdout, lines[-1]))
        if not complete or passed.total() != count:
            print(f"Missing or inconsistent final result for {count} tests", file=sys.stderr)
        started = {"== " + line[3:] for line in lines if line.startswith("ok\t")}
        failed_case = False
        for line in done.stderr.splitlines():
            if line.startswith("== blood/"):
                failed_case = line not in started
                if not failed_case:
                    continue
            if failed_case:
                summary.append((sys.stderr, line))
            else:
                print(line, file=sys.stderr)
        return passed, False
    return passed, True


def notes(folder):
    """What tests have written down for whoever looks at a failure: an assert tells no values, and one that ends the program tells nothing. Each takes its note away when all is well."""
    found = sorted(Path(folder or ".", SAID).glob("*.txt"))
    return [line for note in found for line in (f"== {SAID}/{note.name}", note.read_text(encoding="utf-8", errors="replace").rstrip())]


def batches(seconds, waits):
    """The tests that go into a process together, by their places in the list, those that take longest first. A slow test is alone,
    so that no other waits behind it, and so is one that only waits."""
    found, short, whole = [], [], 0.0
    for at, one in enumerate(seconds):
        if one >= SLOW or waits[at]:
            found.append((one, [at]))
            continue
        short.append(at)
        whole += one
        if whole >= SLOW or len(short) == MOST:
            found.append((whole, short))
            short, whole = [], 0.0
    if short:
        found.append((whole, short))
    return [each for _, each in sorted(found, key=lambda one: -one[0])]


def runs(program, plan, tests):
    """The commands, each with the tests that it has to pass and whether it only waits."""
    if plan["key"]:
        matches = re.compile(re.escape(plan["key"]), re.IGNORECASE)
        return [([program, "0/1", *sorted({matches.search(name)[0] for _, name in tests})], tests, False)]
    if os.environ.get("GITHUB_ACTIONS") != "true":
        return [([program], tests, False)]
    return [([program, "0/1", *(f"{plan['places'][at]} " for at in batch)], [tests[at] for at in batch], plan["waits"][batch[0]]) for batch in batches(plan["seconds"], plan["waits"])]


def run_tests(stage):
    plan = json.loads((stage / "tests.json").read_text(encoding="utf-8"))
    target = "windows" if sys.platform == "win32" else "linux"
    if plan["target"] != target or not plan["tests"]:
        raise SystemExit(f"No test plan for {target}")
    tests = [tuple(one) for one in plan["tests"]]
    commands = runs(stage / ("tests.exe" if target == "windows" else "tests"), plan, tests)
    began, count, times, summary, wrong = time.monotonic(), 0, [], [], []
    with files_in_memory(target) as places, tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder, ThreadPoolExecutor(max_workers=os.cpu_count() or 1) as pool, ThreadPoolExecutor(WAITING) as beside:
        if (stage / FILES).is_file():
            commands[0][0][0].chmod(0o755)
            with tarfile.open(stage / FILES) as files:
                files.extractall(folder, filter="data")
        else:
            folder = None
        results = [(beside if waits else pool).submit(run_part, command, target, folder, places) for command, _, waits in commands]
        for result, (_, own, _) in zip(results, commands):
            done, seconds = result.result()
            passed, complete = report_part(done, len(own), summary)
            times += seconds
            count += passed.total()
            expected = Counter(own)
            if passed != expected or not complete:
                differ = [("Not passed", expected - passed), ("Unexpected", passed - expected)]
                wrong += [(label, *case) for label, cases in differ for case in cases.items()] or [("Incomplete", own[0], len(own))]
        if wrong:
            summary += [(sys.stderr, line) for line in notes(folder)]
    sys.stdout.flush()
    for stream, line in summary:
        print(line, file=stream, flush=True)
    for label, (file, name), times_seen in wrong:
        print(f"{label} ({times_seen}): {file} {name}", file=sys.stderr)
    slow = sorted((one for one in times if one[0] >= SLOW), reverse=True)
    print(f"{sum(one for one, _ in times):.0f} s of tests in {time.monotonic() - began:.0f} s; {len(slow)} took {SLOW:.0f} s or more:")
    for seconds, name in slow:
        print(f"  {seconds:5.1f} s  {name}")
    if wrong:
        return 1
    print(f"Executed and passed all {count} tests on {target}.")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("stage", type=Path)
    return run_tests(parser.parse_args().stage.resolve())


if __name__ == "__main__":
    sys.exit(main())
