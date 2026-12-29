"""Every dataset through `data read`, each in a process of its own, so that nothing which another one had read hides a gap. See parity/data-read.toml.

    python compare.py RUST_APP OURS WORK --profile SETTINGS [--also NAME=PROGRAM] [--recording long8] [--only politics. --only a,b] [--rounds 3] [--side 3]

RUST_APP is battleplan.exe of the reference build, OURS parity_data_read.exe; --also names programs that are asked and timed as well and judged by nobody. SETTINGS is a BattlePlan profile that
names the test copy of the game. All rows of a dataset are asked for. The programs are asked by turns, and each reading begins in an empty home, with the settings alone: what a program has kept from before
helps neither (--warm leaves each what its own earlier readings kept). The system has read the files before.

Every place where the replies differ is told by its column, and KNOWN names those that may. It fails for any other difference, and for each dataset that costs ours more than Rust: by the clock, in
processor time or in memory, beyond what two readings of the same program differ by (MARGIN)."""

import argparse
import concurrent.futures
import json
import os
from pathlib import Path, PureWindowsPath
import queue
import shutil
import statistics
import subprocess
import sys
import time

HOURS = {"fixture8": 60759395, "long8": 60811158, "uk8": 60788120}
KNOWN = json.loads((Path(__file__).resolve().parent / "known.json").read_text(encoding="utf-8")) if (Path(__file__).resolve().parent / "known.json").exists() else []
# So much more than Rust's middle reading is no more than chance: a part of it, and at least so many milliseconds or megabytes.
MARGIN = (1.15, {"ms": 40, "cpu": 40, "MB": 8})


def native(path):
    """A path as the programs know it: under Wine on a sandbox, too."""
    return str(path) if os.name == "nt" else "Z:" + str(path)


def told(value, reasons):
    """A reply with the reasons where they are said, instead of their numbers: one reason more would shift all behind it. The rows of a table stand by their keys."""
    if isinstance(value, dict):
        return {key: reasons[own] if key in ("reason", "notRecorded", "notApplicable", "pending") and isinstance(own, int) and own < len(reasons) else told(own, reasons) for key, own in value.items() if key != "reasons"}
    if isinstance(value, list):
        rows = [told(one, reasons) for one in value]
        if rows and all(isinstance(row, list) and row and isinstance(row[0], str) for row in rows) and len({row[0] for row in rows}) == len(rows):
            return {"rows": {row[0]: row[1:] for row in rows}, "order": [row[0] for row in rows]}
        return rows
    return value


def reply(text):
    read = json.loads(text)
    return told(read, (read.get("result") or {}).get("reasons") or []) if isinstance(read.get("result"), dict) else read


def differences(ours, rust, place, found):
    """Every place where two replies differ, a number in a list as [], with the first pair of values there and how often."""
    if type(ours) is type(rust) and isinstance(ours, dict):
        if ours.keys() == {"rows", "order"} == rust.keys():
            for key in ours["rows"].keys() | rust["rows"].keys():
                mine, theirs = ours["rows"].get(key), rust["rows"].get(key)
                if mine is None or theirs is None:
                    note(found, f"{place}.{'only Rust has' if mine is None else 'only ours has'}", key, key)
                elif mine != theirs:
                    differences(mine, theirs, f"{place}.cells", found)
            both = ours["rows"].keys() & rust["rows"].keys()
            if [key for key in ours["order"] if key in both] != [key for key in rust["order"] if key in both]:
                note(found, f"{place}.order", "", "")
            return
        for key in sorted(ours.keys() | rust.keys()):
            if ours.get(key) != rust.get(key):
                differences(ours.get(key), rust.get(key), f"{place}.{key}", found)
    elif type(ours) is type(rust) and isinstance(ours, list) and len(ours) == len(rust):
        is_row = place.endswith(("cells", "values", "columns"))
        for at, (one, other) in enumerate(zip(ours, rust)):
            if one != other:
                differences(one, other, f"{place}[{at if is_row else ''}]", found)
    else:
        if isinstance(ours, list) and isinstance(rust, list):
            place, ours, rust = place + ".length", len(ours), len(rust)
        note(found, place, rust, ours)


def note(found, place, rust, ours):
    rust_text, ours_text = str(rust), str(ours)
    key = (place, rust_text, ours_text)
    held = found.setdefault(key, [0, rust_text, ours_text])
    held[0] += 1


def is_known(dataset, place, count, rust, ours, known=None):
    """A KNOWN entry must match the exact dataset, field place, Rust/ours values or reasons, and count."""
    entries = KNOWN if known is None else known
    for own in entries:
        if not isinstance(own, dict):
            continue
        if not all(k in own for k in ("dataset", "place", "rust", "ours", "count")):
            continue
        if type(own["count"]) is not int or own["count"] != count:
            continue
        if (own["dataset"] == dataset
                and own["place"] == place
                and own["rust"] == str(rust)
                and own["ours"] == str(ours)):
            return True
    return False


def unmatched_differences(dataset, found, known=None):
    """Return every distinct (place, count, rust, ours) difference not explicitly matched in KNOWN."""
    extra = []
    for key, (count, rust, ours) in found.items():
        place = key[0] if isinstance(key, tuple) else key
        if not is_known(dataset, place, count, rust, ours, known):
            extra.append((place, count, rust, ours))
    return extra


def home_of(work, profile):
    """The settings, where the programs look for them. Wine sets LOCALAPPDATA itself, so there they lie in a drive C of our own that has Windows' files from the common one."""
    work.mkdir(parents=True)
    env = {key: value for key, value in os.environ.items() if not key.startswith("BATTLEPLAN_")}
    if os.name == "nt":
        local = work / "home"
        env.update(LOCALAPPDATA=str(local), APPDATA=str(local), USERPROFILE=str(local))
    else:
        common, prefix = Path(env["WINEPREFIX"]), work / "wine"
        prefix.mkdir()
        for one in common.iterdir():
            if one.name == "drive_c":
                continue
            (shutil.copytree if one.is_dir() else shutil.copy2)(one, prefix / one.name, **({"symlinks": True} if one.is_dir() else {}))
        drive = prefix / "drive_c"
        (drive / "users").mkdir(parents=True)
        for one in (common / "drive_c").iterdir():
            if one.name != "users":
                (drive / one.name).symlink_to(one.resolve())
        env["WINEPREFIX"] = str(prefix)
        local = drive / "users" / (env.get("USER") or __import__("getpass").getuser()) / "AppData/Local"
    (local / "BattlePlan").mkdir(parents=True)
    (work / "player").mkdir()
    shutil.copyfile(profile, local / "BattlePlan/settings.json")
    (local / "BattlePlan/folders.json").write_text(json.dumps({"version": 1, "recordings": native(work / "player"), "user": native(work / "player")}), encoding="utf-8")
    env.update(BATTLEPLAN_CLI_SHIM="1", BATTLEPLAN_HEADLESS_NO_DRAW="1", COMPARED_HOME=str(local / "BattlePlan"))
    return env


def windows_cost(running):
    """Processor milliseconds and the most memory that was committed, in MB, of a process that has ended."""
    import ctypes as c
    from ctypes import wintypes as w

    class Memory(c.Structure):
        _fields_ = [("cb", w.DWORD), ("faults", w.DWORD), *((name, c.c_size_t) for name in ("peak_set", "set", "a", "b", "c", "d", "page", "peak_page"))]

    memory, handle = Memory(), w.HANDLE(int(running._handle))
    memory.cb = c.sizeof(memory)
    c.windll.psapi.GetProcessMemoryInfo(handle, c.byref(memory), memory.cb)
    times = [w.FILETIME() for _ in range(4)]
    c.windll.kernel32.GetProcessTimes(handle, *(c.byref(one) for one in times))
    return sum(one.dwHighDateTime << 32 | one.dwLowDateTime for one in times[2:]) / 10_000, memory.peak_page / 2**20


def ask(program, env, words, patience=240, is_cold=False):
    """What it says with its exit code, and what that cost."""
    if is_cold:
        shutil.rmtree(Path(env["BATTLEPLAN_CACHE"].removeprefix("Z:")), ignore_errors=True)
        Path(env["BATTLEPLAN_CACHE"].removeprefix("Z:")).mkdir(parents=True, exist_ok=True)
        # The Rust app keeps what it found in a recording beside its settings, too.
        for one in Path(env["COMPARED_HOME"]).iterdir():
            if one.name not in ("settings.json", "folders.json"):
                shutil.rmtree(one, ignore_errors=True) if one.is_dir() else one.unlink()
    began = time.perf_counter()
    running = subprocess.Popen([*([] if os.name == "nt" else ["wine"]), program, *words], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    import threading

    timed_out = False

    def kill_slow():
        nonlocal timed_out
        timed_out = True
        running.kill()

    over = threading.Timer(patience, kill_slow)
    over.start()
    said = running.stdout.read()
    if os.name == "nt":
        running.wait()
        cpu, most = windows_cost(running)
    else:
        _, code, use = os.wait4(running.pid, 0)
        running.returncode = os.waitstatus_to_exitcode(code)
        cpu, most = (use.ru_utime + use.ru_stime) * 1000, use.ru_maxrss / 1024
    over.cancel()
    return (-1 if timed_out else running.returncode, said), {"ms": (time.perf_counter() - began) * 1000, "cpu": cpu, "MB": most}


def shown(costs):
    return " ".join(f"{unit} {statistics.median(one[unit] for one in costs):.0f} ({min(one[unit] for one in costs):.0f}-{max(one[unit] for one in costs):.0f})" for unit in ("ms", "cpu", "MB"))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("rust", "ours"):
        # On a sandbox L: is there for the programs alone.
        parser.add_argument(name, type=lambda text: text if PureWindowsPath(text).is_absolute() else str(Path(text).resolve()))
    parser.add_argument("work", type=lambda text: Path(text).resolve())
    parser.add_argument("--also", action="append", default=[])
    parser.add_argument("--inputs", default=os.environ.get("BATTLEPLAN_PARITY_DATA", ".") + "/reference/inputs", help="their folder, as the programs know it")
    parser.add_argument("--profile", type=Path, required=True)
    parser.add_argument("--recording", action="append", choices=HOURS)
    parser.add_argument("--only", action="append", default=[], help="datasets, by a part of the name or whole names with commas between")
    parser.add_argument("--part", default="0/1", help="2/4: the third quarter of them")
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--warm", action="store_true", help="each program keeps its cache folder")
    parser.add_argument("--side", type=int, default=3, help="so many datasets side by side")
    parser.add_argument("--keep", type=Path, help="a folder for the replies that differ")
    parser.add_argument("--no-cost", action="store_true", help="tell what it costs and judge the replies alone")
    options = parser.parse_args()
    programs = [("rust", options.rust), ("ours", options.ours), *(word.split("=", 1) for word in options.also)]
    lanes = queue.Queue()
    for lane in range(options.side):
        env = home_of(options.work / str(lane), options.profile)
        lanes.put({name: dict(env, BATTLEPLAN_CACHE=native(options.work / str(lane) / ("cache-" + name))) for name, _ in programs})
    first = lanes.get()
    listed = json.loads(ask(options.rust, first["rust"], ["data", "datasets"])[0][1])["result"]["datasets"]
    lanes.put(first)
    recordings = options.recording or ["fixture8", "long8"]
    for _ in range(options.side if options.warm else 0):
        envs = lanes.get()
        for recording in recordings:
            for name, program in programs:
                for _ in range(2):
                    ask(program, envs[name], ["data", "read", f"{options.inputs}/{recording}.battleplan", "production.designs", "--hour", str(HOURS[recording])])
        lanes.put(envs)

    def one(job):
        recording, dataset = job
        envs = lanes.get()
        try:
            words = ["data", "read", f"{options.inputs}/{recording}.battleplan", dataset, "--hour", str(HOURS[recording]), "--limit", "0"]
            said, costs = {}, {name: [] for name, _ in programs}
            # What the first one of a dataset brings into the system's memory serves all of them, so nobody is timed for it.
            for turn in range(options.rounds + (options.rounds > 1)):
                for name, program in programs if turn % 2 else programs[::-1]:
                    said[name], cost = ask(program, envs[name], words, is_cold=not options.warm)
                    if turn or options.rounds == 1:
                        costs[name].append(cost)
            return job, said, costs
        finally:
            lanes.put(envs)

    part, parts = map(int, options.part.split("/"))
    wanted = [word for words in options.only for word in words.split(",")]
    exact = {row["name"] for row in listed} & set(wanted)
    names = [row["name"] for row in listed if not wanted or row["name"] in exact or any(word in row["name"] for word in wanted if word not in exact)]
    jobs = [(recording, name) for recording in recordings for name in names][part::parts]
    wrong, dearer, silent = [], [], []
    total = {name: {"ms": 0, "cpu": 0} for name, _ in programs}
    with concurrent.futures.ThreadPoolExecutor(options.side) as pool:
        for (recording, dataset), said, costs in pool.map(one, jobs):
            print(recording, dataset, len(said["ours"][1]), *(f"| {name} {shown(costs[name])}" for name, _ in programs), flush=True)
            for name, _ in programs:
                for unit in total[name]:
                    total[name][unit] += statistics.median(cost[unit] for cost in costs[name])
            # A timed-out or empty Rust reference cannot pass comparison: record it as incomplete and fail the run.
            if said["rust"][0] < 0 or not said["rust"][1].strip():
                silent.append(f"{recording} {dataset}")
                continue
            for unit, least in MARGIN[1].items():
                rust, ours = (statistics.median(cost[unit] for cost in costs[name]) for name in ("rust", "ours"))
                if ours > rust * MARGIN[0] and ours > rust + least:
                    dearer.append(f"{recording} {dataset} {unit}: Rust {rust:.0f}, ours {ours:.0f}")
            if said["rust"] == said["ours"]:
                continue
            found = {}
            if said["rust"][0] != said["ours"][0]:
                note(found, "exit", said["rust"][0], said["ours"][0])
            else:
                try:
                    differences(reply(said["ours"][1]), reply(said["rust"][1]), "$", found)
                except ValueError:
                    note(found, "the text", said["rust"][1][-120:], said["ours"][1][-120:])
            if not found:
                note(found, "the text alone", len(said["rust"][1]), len(said["ours"][1]))
            for key, (count, rust, ours) in found.items():
                place = key[0] if isinstance(key, tuple) else key
                known = is_known(dataset, place, count, rust, ours)
                print("   ", "known" if known else "DIFFERS", f"{count} times at {place}: Rust {rust[:160]!r}, ours {ours[:160]!r}", flush=True)
                if not known:
                    wrong.append(f"{recording} {dataset} {place}")
            if options.keep:
                options.keep.mkdir(parents=True, exist_ok=True)
                for name in said:
                    (options.keep / f"{recording}-{dataset}-{name}.json").write_bytes(said[name][1])
    print(len(jobs), "datasets,", len(wrong), "places differ:", *wrong, sep="\n  ")
    print(len(dearer), "times dearer than Rust:", *dearer, sep="\n  ")
    print(len(silent), "that Rust doesn't answer:", *silent)
    print("all together:", *(f"{name} {own['ms']:.0f} ms, processors {own['cpu']:.0f};" for name, own in total.items()))
    return int(bool(wrong) or bool(silent) or (bool(dearer) and not options.no_cost))


if __name__ == "__main__":
    sys.exit(main())
