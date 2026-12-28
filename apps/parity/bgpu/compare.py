"""What several tasks do to one card at once, and what becomes of them when it goes (standard library only).

    python compare.py --program PARITY_BGPU --card NAME/BACKEND [--card ..] [--quick]

Each --card is a part of the adapter's name and vulkan or dx12. Everything runs plain, with freed memory overwritten and guarded;
--quick leaves out the last two. The pictures that were recorded side by side are compared with those recorded in turn, which X1's and Z5's
comparisons hold against the Rust app. What has no picture has to end well: no crash, no hang, nothing left on the card.
Two things are not asked of wgpu-native: it writes to memory that is gone when the card goes under a piece of the ring (`yank`), and with
Direct3D 12 naga 30 makes HLSL of the end of a loop that the compiler cannot read (`loops`), which bgpu's copy of it has repaired."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

RUNS = (("mistakes",), ("side", "4", "1500", "33"), ("side", "16", "200", "33"), ("side", "32", "100", "33"), ("makers",), ("waits",), ("storm", "6", "40", "keep"),
        ("storm", "9", "25", "lose"), ("gone", "12"), ("yank", "2"), ("yank", "256"), ("frames",), ("shown",), ("loops",), ("unsent",))
FAILED = []


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--program", type=lambda text: Path(text).resolve(), required=True)
    parser.add_argument("--card", action="append", required=True)
    parser.add_argument("--quick", action="store_true")
    ask = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as home:
        homes = {name: home for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}
        for card in ask.card:
            name, _, backend = card.partition("/")
            for memory in ("",) if ask.quick else ("", "BLOOD_RT_SCRUB", "BLOOD_RT_GUARD"):
                env = {**os.environ, **homes, "WGPU_ADAPTER_NAME": name, "WGPU_BACKEND": backend, **({memory: "1"} if memory else {})}
                for words in RUNS:
                    try:
                        done = subprocess.run([str(ask.program), *words], capture_output=True, text=True, encoding="utf-8", errors="replace", env=env, timeout=600)
                        code, told = done.returncode, (done.stdout + done.stderr).splitlines()
                    except subprocess.TimeoutExpired:
                        code, told = "no end within ten minutes", []
                    if (words[0] == "yank" or (words[0], backend) == ("loops", "dx12")) and not any("bgpu" in line for line in told[:1]):
                        continue
                    passed = code == 0 and not any(line.startswith("FAIL") for line in told) and any(line.startswith(("PASS", "NOTE")) for line in told)
                    where = f"{card}{f' with {memory}' if memory else ''}: {' '.join(words)}"
                    print(f"{'PASS' if passed else 'FAIL'} {where}: exit {code}", *(f"    {line[:400]}" for line in told if not line.startswith("wgpu ")), sep="\n", flush=True)
                    if not passed:
                        FAILED.append(where)
    print(f"{len(FAILED)} FAILED: {'; '.join(FAILED)}" if FAILED else "ALL PASS")
    return bool(FAILED)


if __name__ == "__main__":
    sys.exit(main())
