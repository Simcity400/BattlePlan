"""Lists of commands that are kept and sent again, against the same commands recorded anew each time (standard library only).

    python compare.py --program PARITY_KEPT --card NAME/vulkan [--card ..] [--seeds 8] [--pictures 200] [--quick]
        [--z5 Z5 --frames FOLDER .. --lists 7 --shown 60]

Each --card is a part of the adapter's name and vulkan. With --z5 the frames that the viewer captured are drawn as well, so many
pictures in a row while their numbers change. Everything runs on our own library: wgpu-native keeps nothing. --quick leaves out the runs
with freed memory overwritten and guarded. Exit code 1 if a byte differs or a program ends badly."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

FAILED = []


def run(program, words, env, where):
    try:
        done = subprocess.run([str(program), *map(str, words)], capture_output=True, text=True, encoding="utf-8", errors="replace", env=env, timeout=1800)
        code, told = done.returncode, (done.stdout + done.stderr).splitlines()
    except subprocess.TimeoutExpired:
        code, told = "no end within half an hour", []
    passed = code == 0 and not any(line.startswith("FAIL") for line in told) and any(line.startswith("PASS") for line in told) and "bgpu" in "".join(told[:1])
    print(f"{'PASS' if passed else 'FAIL'} {where}: exit {code}", *(f"    {line[:400]}" for line in told if not line.startswith("wgpu ")), sep="\n", flush=True)
    if not passed:
        FAILED.append(where)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--program", type=lambda text: Path(text).resolve(), required=True)
    parser.add_argument("--card", action="append", required=True)
    parser.add_argument("--seeds", type=int, default=8)
    parser.add_argument("--pictures", type=int, default=200)
    parser.add_argument("--quick", action="store_true")
    parser.add_argument("--z5", type=lambda text: Path(text).resolve())
    parser.add_argument("--frames", type=Path, nargs="*", default=[])
    parser.add_argument("--lists", type=int, default=7)
    parser.add_argument("--shown", type=int, default=60)
    ask = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as home:
        homes = {name: home for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}
        for card in ask.card:
            name, _, backend = card.partition("/")
            if backend != "vulkan":
                parser.error("choose a card as NAME/vulkan")
            for memory in ("",) if ask.quick else ("", "BLOOD_RT_SCRUB", "BLOOD_RT_GUARD"):
                env = {**os.environ, **homes, "WGPU_ADAPTER_NAME": name, "WGPU_BACKEND": backend, **({memory: "1"} if memory else {})}
                where = f"{card}{f' with {memory}' if memory else ''}"
                run(ask.program, ["cases"], env, f"{where}: cases")
                run(ask.program, ["stale", 60, 2, 0, 1, 15], env, f"{where}: stale")
                for seed in range(1, (2 if memory else ask.seeds) + 1):
                    run(ask.program, ["storm", ask.pictures, seed], env, f"{where}: storm {seed}")
                for frame in ask.frames if ask.z5 and not memory else []:
                    run(ask.z5, ["again", ask.shown, ask.lists, frame], env, f"{where}: {frame.name}")
    print(f"{len(FAILED)} FAILED: {'; '.join(FAILED)}" if FAILED else "ALL PASS")
    return bool(FAILED)


if __name__ == "__main__":
    sys.exit(main())
