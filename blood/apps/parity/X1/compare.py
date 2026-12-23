"""X1's comparison: what pkg/wgpu makes of a card against what the wgpu crate and the app's own rules make of it.

    python compare.py --program X1 --oracle X1-ORACLE --out DIR [--card NAME/BACKEND ...] [--quick]

Each --card is a part of the adapter's name and vulkan, dx12 or gl; without one the card the app itself would take. Both
programs run there with the same environment. --quick leaves out the runs with freed memory overwritten and guarded.
The cases come from cases.py, which knows nothing of either side.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
PACKAGE = HERE.parents[2] / "pkg" / "wgpu"
KINDS = ["buffer", "texture", "texture view", "sampler", "shader module", "bind group layout", "pipeline layout", "bind group", "compute pipeline"]
FAILED = []


def say(passed, what):
    print(f"{'PASS' if passed else 'FAIL'} {what}", flush=True)
    if not passed:
        FAILED.append(what)


def run(program, *words, **more):
    done = subprocess.run([str(program), *map(str, words)], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=1200, env={**os.environ, **more})
    if done.returncode not in (0, 1) or done.stderr.strip():
        print(f"  {program.stem} {' '.join(map(str, words))}: exit {done.returncode} {done.stderr.strip()[:600]}")
    return done


def reason(told):
    """A refusal without the name of the function that said it, which is C's here and Rust's there."""
    return [line.strip() for line in json.loads(told).splitlines() if line.strip() and not line.strip().startswith("In ")]


def answers(folder):
    """Each case's outcome: its bytes, or why there are none."""
    data, start, found = (folder / "answers.bin").read_bytes(), 0, {}
    for line in (folder / "answers.txt").read_text(encoding="utf-8").splitlines():
        name, how, rest = line.split(" ", 2)
        if how == "drew":
            found[name] = data[start:start + int(rest)]
            start += int(rest)
        else:
            found[name] = reason(rest)
    assert start == len(data)
    return found


def compare_cases(theirs, ours, where):
    names, bytes_compared, refusals, parted = list(theirs), 0, 0, []
    for name in names:
        mine, its = ours.get(name), theirs[name]
        if isinstance(its, bytes):
            bytes_compared += len(its)
        else:
            refusals += 1
        if mine == its:
            continue
        if isinstance(mine, bytes) and isinstance(its, bytes):
            places = [at for at in range(min(len(mine), len(its))) if mine[at] != its[at]]
            parted.append(f"{name}: {len(places)} of {len(its)} bytes, first at {places[0] if places else 'the end'}")
        else:
            parted.append(f"{name}: ours {mine if not isinstance(mine, bytes) else 'drew'}, theirs {its if not isinstance(its, bytes) else 'drew'}")
    for line in parted[:40]:
        print(f"  {line}")
    say(not parted and names == list(ours) and bytes_compared > 0, f"{where}: {len(parted)} of {len(names)} cases differ ({bytes_compared} bytes and {refusals} refusals compared)")


def same_lines(where, theirs, ours, keep=lambda line: True):
    its, mine = ([line for line in done.stdout.splitlines() if keep(line)] for done in (theirs, ours))
    for a, b in zip(its, mine):
        if a != b:
            print(f"  theirs {a}\n  ours   {b}")
    say(bool(its) and its == mine, f"{where}: {len(its)} lines")
    return its


def checks(where, done, wanted=0):
    print(done.stdout, end="")
    lines = done.stdout.splitlines()
    say(done.returncode == wanted and any(line.startswith("PASS") for line in lines) and not any(line.startswith("FAIL") for line in lines) and "blood trap" not in done.stderr, f"{where}: exit {done.returncode}")


def on_card(ask, card, plans):
    name, _, backend = card.partition("/")
    env = {key: value for key, value in (("WGPU_ADAPTER_NAME", name), ("WGPU_BACKEND", backend)) if value}
    where, out = card or "the app's own choice", ask.out / (card.replace("/", "-").replace(" ", "-") or "own")
    for side, program in (("theirs", ask.oracle), ("ours", ask.program)):
        (out / side).mkdir(parents=True, exist_ok=True)
        done = run(program, "cases", plans, out / side, **env)
        print(done.stdout, end="")
        say(done.returncode == 0 and "FAIL" not in done.stdout, f"{where}: {side} ran every case and left nothing on the card")
    compare_cases(answers(out / "theirs"), answers(out / "ours"), where)
    for line in same_lines(f"{where}: the card's own words", run(ask.oracle, "card", **env), run(ask.program, "card", **env)):
        print(f"  {line}")
    print("  " + "\n  ".join(same_lines(f"{where}: memory", run(ask.oracle, "memory", **env), run(ask.program, "memory", **env))))
    its = run(ask.oracle, "cache", plans, out / "theirs" / "cache.bin", **env)
    print("  " + "\n  ".join(same_lines(f"{where}: the store of pipelines", its, run(ask.program, "cache", plans, out / "ours" / "cache.bin", **env))))
    if "cache none" not in its.stdout:
        told = run(ask.program, "kept", plans, out / "theirs" / "cache.bin", **env).stdout.split()
        size = (out / "theirs" / "cache.bin").stat().st_size
        say(size > 1000 and told[1:2] + told[4:5] + told[-1:] == [str(size), f"{size},", str(size)], f"{where}: the {size} bytes that Rust saved are taken again and hold our pipelines: {' '.join(told)}")
    window = run(ask.program, "window", **env)
    if "NOTE" not in window.stdout:
        if os.name == "nt":
            same_lines(f"{where}: what a window offers", run(ask.oracle, "window", **env), window, lambda line: line.startswith(("name", "window")))
        checks(f"{where}: pictures in a window", window)
    checks(f"{where}: work that is still running", run(ask.program, "wait", **env))
    checks(f"{where}: words that name nothing", run(ask.program, "asks", **env))
    if not ask.quick:
        for memory in ("BLOOD_RT_SCRUB", "BLOOD_RT_GUARD"):
            (out / memory).mkdir(exist_ok=True)
            done = run(ask.program, "cases", plans, out / memory, **env, **{memory: "1"})
            say(done.returncode == 0, f"{where} with {memory}: exit {done.returncode}")
            compare_cases(answers(out / "theirs"), answers(out / memory), f"{where} with {memory}")
            for mode in ("asks", "window", "wait"):
                done = run(ask.program, mode, **env, **{memory: "1"})
                say(done.returncode == 0 or "NOTE" in done.stdout, f"{where}, {mode} with {memory}: exit {done.returncode}")


def choice(ask, plans):
    """The rules by which the app takes a card, on made cards and on this computer's own."""
    same_lines("which card is taken", run(ask.oracle, "choose", plans), run(ask.program, "choose", plans))
    for env in ({}, {"WGPU_ADAPTER_NAME": " "}, {"WGPU_ADAPTER_NAME": "Nobody's Card"}, {"WGPU_POWER_PREF": "LOW"}, {"WGPU_POWER_PREF": "none"}, {"WGPU_POWER_PREF": "most"},
                {"WGPU_BACKEND": "D3D12, vk"}, {"WGPU_BACKEND": "metal"}, {"WGPU_BACKEND": "nothing"}, {"WGPU_BACKEND": "gl"}):
        same_lines(f"the card taken with {env}", run(ask.oracle, "card", **env), run(ask.program, "card", **env))


def main():
    parser = argparse.ArgumentParser()
    for name in ("program", "oracle", "out"):
        parser.add_argument(f"--{name}", type=lambda text: Path(text).resolve(), required=True)
    parser.add_argument("--card", action="append")
    parser.add_argument("--quick", action="store_true")
    ask = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    ask.out.mkdir(parents=True, exist_ok=True)
    for library in (PACKAGE / "lib").glob("*wgpu_native.*"):
        if library.suffix in (".dll", ".so"):
            shutil.copy2(library, ask.program.parent)
    for script, what in ((HERE.parent / "Z5" / "numbers.py", "the word lists stand in the header's order"), (HERE / "abi.py", "every record lies as the header says")):
        say(subprocess.run([sys.executable, str(script), str(PACKAGE)]).returncode == 0, what)
    plans = ask.out / "plans.json"
    subprocess.run([sys.executable, str(HERE / "cases.py"), str(plans)], check=True)
    choice(ask, plans)
    for kind in KINDS:
        done = run(ask.program, "stale", kind)
        say(done.returncode not in (0, 1, 2) and f"a {kind} was used after its release" in done.stderr, f"a released {kind} ends the program and is named")
    for card in ask.card or [""]:
        on_card(ask, card, plans)
    print(f"{len(FAILED)} FAILED: {'; '.join(FAILED)}" if FAILED else "ALL PASS")
    return bool(FAILED)


if __name__ == "__main__":
    sys.exit(main())
