"""run.py --game GAME --user USER --work WORK --dxc DXC [--rounds 3] PROGRAM[@MODE] ..: starts the programs by turns (`@behind`: with the pipelines behind the last part, see main.blood), each first with an empty cache and then ROUNDS times with the one that it has filled.

Tells for each start when the basis, the first picture's parts, its pipelines and the last part stood, the processor's time, and how often the program asked the disk for something other than bytes (is it there, open, close), which does not
depend on what else runs. Ends with 1 when a program ends badly, a part is refused that no other program refuses, or a part reads outside a load's layers (UNSETTLED)."""
import argparse, ctypes, os, pathlib, re, shutil, subprocess, sys, time

class Counters(ctypes.Structure): _fields_ = [(name, ctypes.c_ulonglong) for name in ("reads", "writes", "others", "read", "written", "other")]

def start(program, given, cache):
    began = time.perf_counter()
    file, _, mode = program.partition("@")
    run = subprocess.Popen([file, given.game, given.user, str(cache), given.dxc] + ([mode] if mode else []), stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    text = run.stdout.read().decode("utf-8", "replace"); code = run.wait(); took = time.perf_counter() - began
    kernel, there = ctypes.WinDLL("kernel32"), Counters()
    handle = ctypes.c_void_p(int(run._handle)); kernel.GetProcessIoCounters(handle, ctypes.byref(there))
    times = [ctypes.c_ulonglong() for _ in range(4)]; kernel.GetProcessTimes(handle, *map(ctypes.byref, times))
    at = lambda word: int(found.group(1)) if (found := re.search(rf"^{word} (\d+) ms", text, re.M)) else None
    return {"code": code, "whole": took, "basis": at("basis"), "first": at("first"), "open": at("open"), "parts": at("parts"), "processor": (times[2].value + times[3].value) / 1e7, "asked": there.others, "reads": there.reads,
            "unsettled": re.findall(r"^UNSETTLED (.*)$", text, re.M), "refused": sorted(re.findall(r"^part \d+ ms (.*?): .*REFUSED", text, re.M)), "text": text}

def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0]); [parser.add_argument(f"--{name}", required=True) for name in ("game", "user", "work", "dxc")]
    parser.add_argument("--rounds", type=int, default=3); parser.add_argument("programs", nargs="+"); given = parser.parse_args()
    work, seen, bad = pathlib.Path(given.work), {program: [] for program in given.programs}, []
    for turn in range(given.rounds + 1):
        for program in given.programs:
            name = program.partition("@")[2] or pathlib.Path(program).stem; cache = work / f"cache-{name}"
            if turn == 0: shutil.rmtree(cache, ignore_errors=True); (cache / "pieces").mkdir(parents=True); (cache / "shaders").mkdir()
            one = start(program, given, cache); seen[program].append(one); (work / f"{name}-{turn}.txt").write_text(one["text"], encoding="utf-8")
            print(f"{name:10} {'empty' if turn == 0 else 'warm ':5} basis {one['basis']} ms, first parts {one['first']} ms, open {one['open']} ms, parts {one['parts']} ms, processor {one['processor']:.1f} s, asked the disk {one['asked']:,} times, read {one['reads']:,}, ended {one['code']}", flush=True)
            if one["code"]: bad.append(f"{name} ended with {one['code']}: {one['text'][-400:]}")
            if one["unsettled"]: bad.append(f"{name}: {len(one['unsettled'])} parts read outside a load's layers, as {one['unsettled'][0]}")
    refused = {program: runs[-1]["refused"] for program, runs in seen.items()}
    if len({tuple(names) for names in refused.values()}) > 1: bad.append(f"not the same parts are refused: {refused}")
    print("refused by all:", next(iter(refused.values())) or "none"); print("\n".join(bad) or "ok"); return 1 if bad else 0

if __name__ == "__main__": sys.exit(main())
