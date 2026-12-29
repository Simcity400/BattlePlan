"""What a program needs for a recording, by its command line: wall, processor time, highest memory (Python 3.10+; Windows, or Linux with Wine).

    python measure.py OUT.jsonl ROUNDS NAME=BATTLEPLAN.EXE [NAME=EXE ..] -- RECORDING [RECORDING ..]
    python measure.py table OUT.jsonl [OUT.jsonl ..]

Each command is a process of its own, so every one opens the recording. The programs take turns, in private homes; the first round of each finds
an empty cache folder (`cold`), the others what the program itself left there. The commands, at a tenth, the half and the end of the recording:
    open        recording info
    set         one dataset at an hour: world.countries
    jump        the same at another hour (the half, then the end)
    page        nine datasets that Economy and Army ask for, at the end
    log         up to fifty battles across the recording
    chart       political power of the whole campaign, a value a month
Replies are kept beside OUT, so that two programs' answers can be compared. A command that takes longer than LIMIT seconds (280) is ended and says so."""
import json
import os
import pathlib
import shutil
import statistics
import subprocess
import sys
import time

LIMIT = float(os.environ.get("LIMIT", "280"))
PAGE = ["production.lines", "production.stockpile", "economy.fuel", "world.factories", "land.army", "land.leaders", "land.losses-months", "wars.casualty-totals", "politics.political-power"]


def spent(process, windows):
    """Wall is measured outside. Processor time in ms and highest memory in MB."""
    if not windows:
        _, status, used = os.wait4(process.pid, 0)
        process.returncode = os.waitstatus_to_exitcode(status)
        return (used.ru_utime + used.ru_stime) * 1000, used.ru_maxrss / 1024
    import ctypes as C
    from ctypes import wintypes as W

    class Memory(C.Structure):
        _fields_ = [("cb", W.DWORD), ("faults", W.DWORD), *((n, C.c_size_t) for n in ("peak_set", "set", "a", "b", "c", "d", "page", "peak_page"))]
    handle, memory, times = W.HANDLE(int(process._handle)), Memory(), [W.FILETIME() for _ in range(4)]
    memory.cb = C.sizeof(memory)
    C.windll.psapi.GetProcessMemoryInfo(handle, C.byref(memory), memory.cb)
    C.windll.kernel32.GetProcessTimes(handle, *map(C.byref, times))
    return sum(t.dwHighDateTime << 32 | t.dwLowDateTime for t in times[2:]) / 10_000, memory.peak_page / 2 ** 20


def ask(name, exe, words, home, answer):
    windows = os.name == "nt"
    own = home / "own"
    for part in ("own/BattlePlan", "library", "player", "agent", "cache"):
        (home / part).mkdir(parents=True, exist_ok=True)
    wine = lambda path: str(path) if windows else "Z:" + str(path)
    (own / "BattlePlan/folders.json").write_text(json.dumps({"version": 1, "recordings": wine(home / "library"), "user": wine(home / "player")}))
    env = {k: v for k, v in os.environ.items() if not k.startswith("BATTLEPLAN_")}
    env.update(LOCALAPPDATA=wine(own), APPDATA=wine(own), USERPROFILE=wine(own), BATTLEPLAN_CACHE=wine(home / "cache"), BATTLEPLAN_AGENT_DIR=wine(home / "agent"),
               BATTLEPLAN_CLI_SHIM="1", BATTLEPLAN_HEADLESS_NO_DRAW="1", BATTLEPLAN_RECORDER_PIPE=rf"\\.\pipe\battleplan-decades-{os.getpid()}-{name}")
    command = [str(exe), *words] if windows else ["wine", str(exe), *words]
    with open(answer, "wb") as said:
        began = time.perf_counter()
        process = subprocess.Popen(command, env=env, stdin=subprocess.DEVNULL, stdout=said, stderr=subprocess.DEVNULL)
        import threading
        timer = threading.Timer(LIMIT, process.kill)
        timer.start()
        if windows:
            process.wait()
        cpu, memory = spent(process, windows)
        timer.cancel()
        wall = (time.perf_counter() - began) * 1000
    return {"ms": round(wall), "cpu": round(cpu), "mb": round(memory), "exit": process.returncode, "bytes": answer.stat().st_size, "ended": wall >= LIMIT * 1000}


def measure(out, rounds, programs, recordings):
    out = pathlib.Path(out).resolve()
    room = out.parent / (out.stem + "-room")
    for recording in recordings:
        path, short = str(recording), pathlib.PurePosixPath(recording.replace("\\", "/")).stem
        homes = {name: room / name for name, _ in programs}
        for home in homes.values():
            home.mkdir(parents=True, exist_ok=True)
        name, exe = programs[0]
        ask(name, exe, ["recording", "info", path], homes[name], homes[name] / "span.json")
        span = json.loads((homes[name] / "span.json").read_text(encoding="utf-8"))["result"]["span"]
        first, last = span["first"]["hour"], span["last"]["hour"]
        early, half = first + (last - first) // 10, (first + last) // 2
        read = ["data", "read", path]
        commands = {
            "open": ["recording", "info", path], "set early": [*read, "world.countries", "--hour", str(early)], "jump half": [*read, "world.countries", "--hour", str(half)],
            "jump end": [*read, "world.countries", "--hour", str(last)], **{f"page {one}": [*read, one, "--hour", str(last)] for one in PAGE},
            "log": [*read, "land.battles-log", "--from", str(first), "--to", str(last), "--limit", "50"],
            "chart": [*read, "politics.political-power", "--from", str(first), "--to", str(last), "--every", "720", "--limit", "0"],
        }
        for what, words in commands.items():
            for turn in range(rounds):
                for name, exe in programs if turn % 2 == 0 else programs[::-1]:
                    if turn == 0 and what == "open":
                        shutil.rmtree(homes[name] / "cache", ignore_errors=True)
                    answer = homes[name] / f"{short}-{what.replace(' ', '-')}.json"
                    told = ask(name, exe, words, homes[name], answer)
                    if what == "log" and told["exit"] == 0:
                        log = json.loads(answer.read_text(encoding="utf-8"))["result"]
                        if log["count"] <= 0 or not log["occurrences"]:
                            raise ValueError(f"{name} returned an empty battle log for {short}")
                    told |= {"recording": short, "hours": last - first + 1, "what": what, "program": name, "turn": turn}
                    with open(out, "a", encoding="utf-8") as file:
                        file.write(json.dumps(told) + "\n")


def table(files):
    held = {}
    for path in files:
        for line in pathlib.Path(path).read_text(encoding="utf-8").splitlines():
            one = json.loads(line)
            held.setdefault((one["what"], one["recording"], one["hours"]), {}).setdefault(one["program"], []).append(one)
    print("| command | recording | hours | " + "program: ms (least to most), ms of processors, MB |")
    for (what, recording, hours), programs in held.items():
        said = []
        for name, turns in programs.items():
            warm = turns[1:] or turns
            middle = lambda key: round(statistics.median(one[key] for one in warm))
            walls = [one["ms"] for one in warm]
            wrong = f" EXIT {turns[-1]['exit']}" if turns[-1]["exit"] else ""
            said.append(f"{name} {'over ' if warm[-1]['ended'] else ''}{middle('ms')} ({min(walls)} to {max(walls)}), {middle('cpu')}, {middle('mb')}{wrong}; first {turns[0]['ms']}")
        print(f"| {what} | {recording} | {hours} | {' | '.join(said)} |")


if __name__ == "__main__":
    words = sys.argv[1:]
    if words[:1] == ["table"]:
        table(words[1:])
    elif "--" in words and len(words) > 4:
        at = words.index("--")
        programs = [(name, pathlib.Path(exe)) for name, exe in (word.split("=", 1) for word in words[2:at])]
        measure(words[0], int(words[1]), programs, words[at + 1:])
    else:
        raise SystemExit(__doc__)
