"""Plays scenarios of Z4's made-up game on a Linux computer, through whatever runs Windows programs there. Needs nothing but Python, so it
is sent along with the programs.

    python3 play.py [--wine PROGRAM] [--jobs N] [--lane I/N] [--patience S] [--times N] [--out NAME] HOST.exe DLL SCENARIO..

Each line of a game is kept in NAME; printed are the failures, the notes and the sum. The exit code is 0 when none failed."""
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time


def windows(path):
    return "Z:" + str(Path(path).resolve()).replace("/", "\\")


def ended(program, seconds):
    try:
        return program.wait(seconds)
    except subprocess.TimeoutExpired:
        program.kill()
        program.wait()
        return 124


SIGSYS_CODES = (-31, 159)
STARTUP_RETRIES = 3


def start(asked, folder, scenario, name):
    before = set(folder.iterdir())
    notes = []
    for attempt in range(STARTUP_RETRIES):
        with open(folder.with_name(name + ".log"), "wb") as out:
            more = {**os.environ, "WITHOUT_HEAP_SUMMARY": "1"}
            program = subprocess.Popen([asked.wine, str(Path(asked.host).resolve()), windows(asked.dll), windows(folder), scenario, str(asked.patience)], stdout=out, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL, env=more)
            code = ended(program, asked.patience + 60)
        text = folder.with_name(name + ".log").read_bytes().decode("utf-8", "replace").replace("\r", "")
        folder.with_name(name + ".log").unlink()
        lines = text.splitlines()
        if code in SIGSYS_CODES and not lines and set(folder.iterdir()) == before and attempt + 1 < STARTUP_RETRIES:
            notes.append(f"NOTE startup died with {code} before DLL load; retrying ({attempt + 1}/{STARTUP_RETRIES - 1})")
            continue
        return notes + lines, code


def judged(asked, scenario, turn):
    """The rules of Z4's run.py (`judged`)."""
    began = time.monotonic()
    folder = Path("runs").resolve() / f"{Path(asked.dll).stem}-{scenario}-{turn}"
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    lines, code = start(asked, folder, scenario, folder.name)
    if scenario == "quit":
        lines.append("PASS the game quits with the hooks in place, with its own exit code" if code == 7 else f"FAIL the game quit with {code}")
        more, code = start(asked, folder, "after-quit", folder.name)
        lines += more
    if scenario == "quit-reading" and code == 0 and not any("a late call" in line for line in lines):
        lines += ["NOT RUN a call behind the end of all other threads: nobody runs the program's own destructors there", "END"]
    if not any(line.startswith("END") for line in lines):
        lines.append(f"FAIL it died with {code} before its end")
    elif code and not any(line.startswith("FAIL") for line in lines):
        lines.append(f"FAIL it ended with {code}")
    kept = {}
    if any(line.startswith("FAIL") for line in lines):
        for path in folder.rglob("*"):
            if path.name in ("progress", "status.json", "collector.error.txt", "collector.resident.txt"):
                kept[str(path.relative_to(folder))] = path.read_bytes().decode("utf-8", "replace")
    shutil.rmtree(folder, ignore_errors=True)
    return {"scenario": scenario, "turn": turn, "seconds": round(time.monotonic() - began, 1), "lines": [line for line in lines if not line.startswith("END")], "kept": kept}


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("--wine", default="wine")
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--lane", default="0/1")
    parser.add_argument("--patience", type=int, default=200)
    parser.add_argument("--times", type=int, default=1)
    parser.add_argument("--out", default="played.jsonl")
    parser.add_argument("host")
    parser.add_argument("dll")
    parser.add_argument("scenarios", nargs="+")
    asked = parser.parse_args()
    lane, lanes = map(int, asked.lane.split("/"))
    jobs = [(name, turn) for turn in range(asked.times) for name in asked.scenarios][lane::lanes]
    counted = {"PASS": 0, "FAIL": 0, "NOT RUN": 0}
    with open(asked.out, "w", encoding="utf-8") as out, concurrent.futures.ThreadPoolExecutor(asked.jobs) as pool:
        for one in pool.map(lambda job: judged(asked, *job), jobs):
            out.write(json.dumps(one) + "\n")
            out.flush()
            bad = [line for line in one["lines"] if line.startswith(("FAIL", "INFO", "NOTE"))]
            for word in counted:
                counted[word] += sum(line.startswith(word) for line in one["lines"])
            if bad:
                print(f"-- {one['scenario']} ({one['seconds']} s)\n" + "\n".join(bad), flush=True)
    print(f"{asked.dll}: {len(jobs)} runs, {counted['PASS']} PASS, {counted['FAIL']} FAIL, {counted['NOT RUN']} NOT RUN", flush=True)
    return 1 if counted["FAIL"] else 0


if __name__ == "__main__":
    os.environ.setdefault("WINEDEBUG", "-all")
    sys.exit(main())
