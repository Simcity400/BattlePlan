"""Runs commands on a Boat machine of its own that does nothing else, for the times that must pass on free cores (Python 3.11+).

    python perf/alone.py --from SNAPSHOT [--type large] [--send PATH ..] [--fetch NAME ..] [--to FOLDER] -- "COMMAND" ["COMMAND" ..]

It starts a new machine, sends the files into one folder, runs the commands one after the other in a Linux shell there,
brings NAMEs back to FOLDER and deletes the machine, also when something fails. No other tool gives work to it, because it has
a name of its own. SNAPSHOT needs Wine and Python. The first lines say what the machine is: the processor, how many of its
threads share a core, by timing them against each other, and how busy it is before anything runs.

Exit code: that of the first command that failed, 75 when Boat gives no machine.
"""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import boat

NAME, PLACE = "battleplan-alone", "/home/user/alone"
LOOK = r'''
import os, subprocess, sys, time
LOOP = "import time\nn=0\nend=time.perf_counter()+1.5\nwhile time.perf_counter()<end:\n    for i in range(20000): n+=i&3\n    n+=1<<40\nprint(n>>40)"
def speed(cores):
    ran = [subprocess.Popen(["taskset", "-c", str(core), sys.executable, "-c", LOOP], stdout=subprocess.PIPE, text=True) for core in cores]
    return sum(int(one.communicate()[0]) for one in ran)
count = os.cpu_count()
model = next(line.split(":")[1].strip() for line in open("/proc/cpuinfo") if line.startswith("model name"))
def busy():
    words = [int(word) for word in open("/proc/stat").readline().split()[1:9]]
    return sum(words) - words[3] - words[4], sum(words)
a = busy(); time.sleep(3); b = busy()
one = speed([0])
print(f"{model}, {count} threads, {(b[0] - a[0]) / max(1, b[1] - a[1]):.1%} busy before anything runs")
print("two threads together, against one: " + ", ".join(f"0+{other} {speed([0, other]) / one:.2f}" for other in range(1, count)))
print(f"all {count} together, against one: {speed(range(count)) / one:.2f}", flush=True)
'''


def call(vm, line, seconds):
    process = subprocess.Popen([boat.boat_exe(), "--json", "exec", vm, "--timeout", str(seconds), "--", "bash", "-c", line], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                               text=True, encoding="utf-8", errors="replace", creationflags=boat.NO_CONSOLE)
    code = None
    for text in process.stdout:
        for event in boat.parse_events(text):
            if event.get("type") in ("stdout", "stderr"):
                print(event.get("data", ""), end="", flush=True)
            elif "exitCode" in event:
                code = event["exitCode"]
                print(event.get("stdout", "") + event.get("stderr", ""), end="", flush=True)
    process.wait()
    return boat.UNAVAILABLE if code is None else code


def work(vm, options, commands):
    boat.wait_ready(vm)
    boat.boat("exec", vm, "--timeout", "60", "--", "mkdir", "-p", PLACE)
    with tempfile.TemporaryDirectory() as folder:
        bundle = Path(folder) / "sent.tar"
        with tarfile.open(bundle, "w") as files:
            for path in options.send:
                files.add(path, Path(path).name)
        boat.boat("files", "put", vm, str(bundle), f"{PLACE}/sent.tar", idempotent=True)
    failed = call(vm, f"cd {PLACE} && tar xf sent.tar && rm sent.tar && python3 -c '{LOOK}'", 300)
    for command in commands:
        print(f"=== {command}", flush=True)
        failed = failed or call(vm, f"cd {PLACE} && {command}", 60 * options.minutes)
    Path(options.to).mkdir(parents=True, exist_ok=True)
    for name in options.fetch:
        boat.boat("files", "get", vm, f"{PLACE}/{name}", str(Path(options.to) / Path(name).name), idempotent=True)
    return failed


def main():
    if "--" not in sys.argv:
        sys.exit(__doc__)
    split = sys.argv.index("--")
    parser = argparse.ArgumentParser(prog="python perf/alone.py")
    parser.add_argument("--from", dest="snapshot", required=True)
    parser.add_argument("--type", default="large")
    parser.add_argument("--send", nargs="+", default=[])
    parser.add_argument("--fetch", nargs="+", default=[])
    parser.add_argument("--to", default=".")
    parser.add_argument("--minutes", type=int, default=20)
    options, commands = parser.parse_args(sys.argv[1:split]), sys.argv[split + 1:]
    os.environ["BOAT_NO_UPDATE"] = "1"
    vm, began = None, time.monotonic()
    try:
        boat.check_start()
        _, events = boat.boat("new", "--from", options.snapshot, "--name", NAME, "--type", options.type, "--no-env", "--no-snapshots", "--ttl", str(boat.LEASE_SECONDS))
        vm = next(event["id"] for event in events if event.get("event") == "created")
        lease = boat.Lease(vm)
        try:
            return work(vm, options, commands)
        finally:
            lease.stopped.set()
            lease.thread.join()
    except (boat.Failure, OSError, StopIteration) as failure:
        print(f"Boat unavailable: {failure}", file=sys.stderr)
        return boat.UNAVAILABLE
    finally:
        if vm:
            boat.boat("delete", vm, "--yes")
            print(f"{vm} is deleted after {time.monotonic() - began:.0f} s", file=sys.stderr)


if __name__ == "__main__":
    sys.exit(main())
