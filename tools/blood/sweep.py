"""Runs all parts of the end-to-end tests on this computer with its own card, side by side, and goes on where it was stopped
(Python 3.11+, Windows).

    python tools/blood/sweep.py PROGRAM --out DIR                    every part that has no answer in DIR yet for this program
    python tools/blood/sweep.py PROGRAM --out DIR --only NAME ...    a surface, a case, or NAME::LOOK
    python tools/blood/sweep.py PROGRAM --out DIR --parts FILE       those that a file names, one a line or between blanks
    python tools/blood/sweep.py PROGRAM --out DIR --again fail       those once more that did not pass
    python tools/blood/sweep.py PROGRAM --out DIR --table            only what is known: the counts, and each part that did not pass
    python tools/blood/sweep.py PROGRAM --out DIR --touch            also notes the functions that each part runs, in DIR/touched, from
                                                                     which touched.py tells the parts that a later version can reach
    python tools/blood/sweep.py RUST --out DIR --freeze              the Rust program draws the reference pictures

A part is what tools/blood/judge.py calls so, and its answer is the receipt that judge.py writes: DIR/parts/N.json. A receipt counts
as long as the program, the script, the code that judges and all inputs are the same bytes, so whoever ends this tool loses only what
was running. Each part has folders, settings and caches of its own (inputs.private) and one job, which ends it with everything
it started and holds it to its memory and its number of processes (started.py). --beside workers stay and take one part after the
other. They have a desktop of their own: nothing appears, and nobody's keys go there.

A part that did not pass beside others is asked once more when all are done, with at most two at a time. What passes then is told as
`second time`. A part that ended because its time was over or the computer was full has no verdict: it is `refused` and never `fail`.

It begins no part while memory or disk is short, while the game is played under a ticket, or while the file of --closed exists. It
stands in the line for a card ticket like everybody else, and once it has held one for TURN seconds it gives it away as soon as
somebody waits to time something. Then it lets the running ones end, for at most GRACE seconds, puts those back that did not, and goes
on by itself when the way is free. It refuses to run under a ticket that it can't give away: on 28 December 2026 one was held around
it while it held still for a file whose owner waited for that ticket.
"""
import argparse
from collections import Counter
import contextlib
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from types import SimpleNamespace

sys.path[:0] = [str(Path(__file__).resolve().parents[1]), str(Path(__file__).resolve().parent)]

import asks
import blood
import e2e
import inputs
import judge
import started
import tickets

GRACE = 60
TURN = 600
SECONDS = 300
MORE = 6
SPARE_MEMORY = 6 << 30
A_PART = 2 << 30
SPARE_DISK = 5 << 30
YOUNG = 20
SECOND_TIME = 2
LOOK_AGAIN = 0.2
NO_VERDICT = ("s elapsed", "exceeded its deadline", "requires ", "TimeoutExpired", "limit of ", "no kept pictures", "nothing is kept", "is missing", "worker ended", "had not answered after")


def verdict(row):
    """`pass`, `fail`, or `refused` for a part that nothing can be said about."""
    error = str(row["error"] or "")
    return "pass" if not error else "refused" if any(part in error for part in NO_VERDICT) else "fail"


def title(case):
    return case[0] + (f"::{case[2]}" if case[2] else "")


def chosen(plan, names):
    """The parts that these names mean: a surface, a case, one look of it, or a number."""
    found = {}
    for name in names:
        mine = {index: case for index, case in plan.items() if name in (title(case), case[0], case[0].split("/")[0], str(index))}
        if not mine:
            raise inputs.Refused(f"e2e has no part {name}")
        found |= mine
    return found


def longest_first(parts, plan, took):
    """By what each took the last time; what was never run by its steps, and before the others of its length."""
    guess = lambda index: judge.weight(judge.read(plan[index][1]), plan[index][2]) * 0.7 + 5
    return sorted(parts, key=lambda index: -took.get(title(plan[index]), guess(index)))


def frozen(name, path, look, out):
    """The record of a look that the Rust program drew now, for the file beside its script."""
    script, (program, by) = e2e.script_of(path), e2e.rusts()
    target = inputs.home() / "pictures" / inputs.named()["pictures"]["kept"] / name / look
    return e2e.freeze(script, program, by, look, target, out, False, say=lambda line: None)


def work(program, out, stacks, freeze, touch):
    """One worker: takes a part from its input, does it, says the receipt, until the input ends."""
    say, sys.stdout = sys.stdout, sys.stderr
    plan = dict(enumerate(judge.cases(), 1))
    judge.stack_bytes = lambda name: stacks[name]["bytes"] if name in stacks else inputs.stack_bytes(name)
    if touch:
        import touched

        digest, watch = judge.release(program)[1], touched.Watch(program)
        started.WATCH = watch
    known = inputs.stack
    inputs.stack = lambda name: {part: Path(place) for part, place in stacks[name]["folders"].items()} if name in stacks else known(name)
    for line in sys.stdin:
        asked = json.loads(line)
        index, held = asked["part"], out / "running" / str(asked["part"])
        shutil.rmtree(held, ignore_errors=True)
        held.mkdir(parents=True)
        tempfile.tempdir = str(held)
        os.environ[tickets.HELD] = asked["ticket"]
        name, path, look = plan[index]
        if freeze:
            began, row = time.monotonic(), {"part": index, "case": name, "look": look, "planned": len(judge.read(path)["steps"]), "passed": 0, "error": None}
            try:
                row["record"] = frozen(name, path, look, held / "pictures")
                row["passed"] = row["planned"]
            except Exception as trouble:
                row["error"] = f"{type(trouble).__name__}: {trouble}"
            row["seconds"] = round(time.monotonic() - began, 3)
        else:
            row = judge.run(index, plan[index], program, held, SimpleNamespace(seconds=asked["seconds"]))
        if touch:
            watch.keep(out / "touched", digest, title(plan[index]), index)
            watch.clear()
        kept = out / "pictures" / str(index)
        shutil.rmtree(kept, ignore_errors=True)
        if row["error"] and (held / "pictures").is_dir():
            kept.parent.mkdir(exist_ok=True)
            shutil.move(held / "pictures", kept)
        shutil.rmtree(held, ignore_errors=True)
        row["peakGiB"] = round(max(started.PEAKS or [0]) / 2 ** 30, 2)
        started.PEAKS.clear()
        print(json.dumps(row), file=say, flush=True)


class Worker:
    """One process that plays parts, and what it plays now."""

    def __init__(self, job, words):
        self.child = job.start(words, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", env={**os.environ, "PYTHONIOENCODING": "utf-8:replace"})
        self.part, self.began, self.until = None, 0, 0
        self.said = queue.Queue()
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        for line in self.child.stdout:
            self.said.put(line)
        self.said.put(None)

    def give(self, part, seconds, ticket):
        self.part, self.began, self.until = part, time.monotonic(), time.monotonic() + seconds + 60
        self.child.stdin.write(json.dumps({"part": part, "seconds": seconds, "ticket": ticket}) + "\n")
        self.child.stdin.flush()

    def answer(self):
        """The receipt if it is there, a row that says what became of the worker if there will be none, or None."""
        with contextlib.suppress(queue.Empty):
            line = self.said.get_nowait()
            return json.loads(line) if line else {"error": f"the worker ended with {self.child.wait()}"}
        return {"error": f"more than {self.until - self.began:.0f} s elapsed"} if time.monotonic() > self.until else None

    def end(self):
        self.child.kill()
        self.child.wait()


class Sweep:
    """Everything one run knows."""

    def __init__(self, args, plan, program):
        self.args, self.plan, self.program, self.out = args, plan, program, args.out.resolve()
        self.system, self.digest, self.files = judge.release(program)
        self.stacks, self.workers, self.rows, self.shaky = {}, [], {}, []
        self.ledger = self.out.parent / "seconds.json"
        self.took = json.loads(self.ledger.read_text(encoding="utf-8")) if self.ledger.is_file() else {}

    def receipt(self, index):
        return self.out / ("frozen" if self.args.freeze else "parts") / f"{index}.json"

    def known(self, index):
        """The receipt of an earlier run, if everything that decides the part is as it was."""
        with contextlib.suppress(FileNotFoundError, json.JSONDecodeError):
            row = json.loads(self.receipt(index).read_text(encoding="utf-8"))
            name, path, look = self.plan[index]
            script = e2e.made_from(e2e.script_of(path), look) if self.args.freeze else judge.fingerprint(path, look)
            if (row["program"], row["case"], row["look"], row["sha256"]) == (self.digest, name, look, script):
                return row
        return None

    def keep(self, index, row):
        name, path, look = self.plan[index]
        whole = {"part": index, "case": name, "look": look, "sha256": None, "passed": 0, "planned": None, "seconds": 0, **row, "system": self.system, "program": self.digest, "collection": judge.collection_info()}
        if self.args.freeze:
            whole["sha256"] = e2e.made_from(e2e.script_of(path), look)
            if record := whole.pop("record", None):
                file = path.with_name(f"{path.stem}.kept.json")
                kept = json.loads(file.read_text(encoding="utf-8")) if file.is_file() else {}
                kept.setdefault("looks", {})[look] = record
                file.write_text(json.dumps(kept, indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
        target = self.receipt(index)
        target.parent.mkdir(parents=True, exist_ok=True)
        pending = target.with_suffix(".pending")
        pending.write_text(json.dumps(whole, indent=2) + "\n", encoding="utf-8")
        pending.replace(target)
        self.rows[index] = whole
        if verdict(whole) == "pass":
            self.took[title(self.plan[index])] = round(whole["seconds"], 1)
        return whole

    def in_the_way(self, held=0):
        """Why no part may begin and the running ones have to end, or None. `held`: for how long this has its ticket."""
        if self.args.closed and self.args.closed.exists():
            return f"{self.args.closed.name}: {self.args.closed.read_text(encoding='utf-8', errors='replace').strip()[:100]}"
        if held > TURN:
            folder = blood.shared() / "tickets"
            with tickets.gate(folder):
                if waits := [one for one in tickets.requests(folder).values() if "timing" in one["kinds"]]:
                    return tickets.described(waits[0])
        if held and blood.quiet_file().exists():
            return f"{blood.quiet_file()} exists"
        return "the game is played" if blood.played() and not self.playing else None

    def full(self, running):
        """Why one more part doesn't fit beside the others, or None. A part begun a moment ago hasn't taken its memory yet."""
        young = sum(time.monotonic() - worker.began < YOUNG for worker in running)
        if started.promised() < SPARE_MEMORY + A_PART * (1 + young):
            return "memory"
        return "disk" if shutil.disk_usage(self.out).free < SPARE_DISK else None

    def seconds(self, index):
        if self.args.freeze:
            return self.args.seconds * 6
        last = self.took.get(title(self.plan[index]))
        return self.args.seconds if last is None else max(self.args.seconds // 3, round(MORE * last))

    def play(self, parts, beside, ticket=None):
        """Plays these parts and keeps their receipts. Those that had to give way are played when the way is free."""
        waiting, self.playing = list(parts), ticket is not None
        while waiting:
            while reason := self.in_the_way():
                print(f"{time.strftime('%H:%M:%S')} holding still: {reason}", flush=True)
                until = time.monotonic() + 60
                while self.in_the_way() and time.monotonic() < until:
                    time.sleep(2)
            with (ticket or (lambda: blood.ticket(["card"], f"sweep {len(waiting)} parts")))():
                self.turn(waiting, beside)

    def turn(self, waiting, beside):
        """Plays from `waiting` until it is empty or somebody else needs the computer."""
        stop, looked, held, since = None, 0, os.environ[tickets.HELD], time.monotonic()
        while True:
            running = [worker for worker in self.workers if worker.part is not None]
            now = time.monotonic()
            if not stop and now - looked > 2:
                looked = now
                if reason := self.in_the_way(max(1, now - since)):
                    stop = now
                    print(f"{time.strftime('%H:%M:%S')} giving way: {reason}", flush=True)
            if not running and (stop or not waiting):
                return
            for worker in running:
                if (row := worker.answer()) is not None:
                    index, worker.part = worker.part, None
                    if "part" not in row:
                        self.replace(worker)
                    self.told(self.keep(index, {"seconds": round(now - worker.began, 1), **row}))
                elif stop and now - stop > GRACE:
                    waiting.insert(0, worker.part)
                    self.replace(worker)
            free = [worker for worker in self.workers if worker.part is None]
            while waiting and not stop and free and len(running) < beside and (not running or not self.full(running)):
                worker = free.pop()
                part = waiting.pop(0)
                worker.give(part, self.seconds(part), held)
                running.append(worker)
            time.sleep(LOOK_AGAIN)

    def replace(self, worker):
        worker.end()
        self.workers[self.workers.index(worker)] = Worker(self.job, self.words)

    def told(self, row):
        self.done += 1
        print(f"{time.strftime('%H:%M:%S')} {self.done}/{self.asked} {verdict(row):7} {row['part']} {title(self.plan[row['part']])} {row['passed']}/{row['planned']} {row['seconds']:.1f} s"
              + (f" {row.get('peakGiB', 0):.1f} GiB" if row.get("peakGiB") else "") + (f" {str(row['error'])[:300]}" if row["error"] else ""), flush=True)

    def run(self, parts):
        import machine

        for stack in sorted({script["stack"] for index in parts if (script := judge.read(self.plan[index][1])).get("stack")}):
            with contextlib.suppress(inputs.Refused):
                self.stacks[stack] = {"folders": {part: str(place) for part, place in inputs.stack(stack).items()}, "bytes": inputs.stack_bytes(stack)}
        scratch = self.out / "scratch"
        scratch.mkdir(parents=True, exist_ok=True)
        os.environ["BATTLEPLAN_BLOOD_SCRATCH"] = str(scratch)
        (self.out / "stacks.json").write_text(json.dumps(self.stacks), encoding="utf-8")
        self.words = [sys.executable, "-B", __file__, str(self.program), "--out", str(self.out), "--worker", *(["--freeze"] if self.args.freeze else []), *(["--touch"] if self.args.touch else [])]
        self.job, self.done, self.asked = machine.OwnedJob(), 0, len(parts)
        self.job.configure(affinity=0, priority=started.NORMAL, kill_on_close=True, processes=started.PROCESSES * (1 + self.args.beside))
        recorders = [index for index in parts if not self.plan[index][2] and "game" in asks.ticket_kinds(judge.read(self.plan[index][1]))]
        others = longest_first([index for index in parts if index not in recorders], self.plan, self.took)
        beside = min(self.args.beside, max(1, len(parts)))
        try:
            self.workers = [Worker(self.job, self.words) for _ in range(beside)]
            self.play(others, beside)
            for index in recorders:
                name, path, _ = self.plan[index]
                self.play([index], 1, lambda: asks.recorder_turn(name, judge.read(path)))
            if beside > 1:
                again = [index for index in others if verdict(self.rows[index]) != "pass" and "requires" not in self.rows[index]["error"] and not any(part in self.rows[index]["error"] for part in ("no kept pictures", "nothing is kept"))]
                first = {index: self.rows[index]["error"] for index in again}
                if again:
                    print(f"{time.strftime('%H:%M:%S')} once more, two at a time: {len(again)}", flush=True)
                    self.asked += len(again)
                    self.play(again, SECOND_TIME)
                for index in again:
                    if verdict(self.rows[index]) == "pass":
                        self.shaky.append(index)
                        self.keep(index, {**self.rows[index], "first": first[index]})
        finally:
            self.job.terminate()
            self.job.wait_empty(30)
            self.job.close()
            self.ledger.write_text(json.dumps(dict(sorted(self.took.items())), indent=0), encoding="utf-8")
            shutil.rmtree(self.out / "running", ignore_errors=True)
        changed = [name for name, was in self.stacks.items() if inputs.stack_bytes(name) != was["bytes"]]
        if changed or judge.release(self.program)[1] != self.digest:
            for index in self.rows:
                self.receipt(index).unlink(missing_ok=True)
            raise inputs.Refused(f"{', '.join(changed) or 'the release'} changed while the parts ran: none of them counts")

    def table(self, parts):
        rows = {index: self.rows.get(index) or self.known(index) for index in parts}
        count = Counter(verdict(row) if row else "never run" for row in rows.values())
        for index, row in rows.items():
            if row and verdict(row) != "pass":
                print(f"{verdict(row):7} {index} {title(self.plan[index])} {row['passed']}/{row['planned']} {row['seconds']} s: {str(row['error'])[:400]}")
        if left := [index for index, row in rows.items() if not row]:
            print("never run:", " ".join(title(self.plan[index]) for index in left))
        if again := [title(self.plan[index]) for index, row in rows.items() if row and row.get("first")]:
            print("passed the second time:", " ".join(again))
        print(f"{len(parts)} parts: " + ", ".join(f"{count[kind]} {kind}" for kind in ("pass", "fail", "refused", "never run")))
        return int(count["pass"] != len(parts))


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("program", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--only", nargs="+", default=[])
    parser.add_argument("--parts", type=Path)
    parser.add_argument("--beside", type=int, default=4)
    parser.add_argument("--seconds", type=int, default=SECONDS, help="the wall time of a part that was never run; else six times what it took")
    parser.add_argument("--closed", type=Path, help="as long as this file exists no part runs")
    parser.add_argument("--again", choices=("fail", "all"))
    parser.add_argument("--table", action="store_true")
    parser.add_argument("--freeze", action="store_true")
    parser.add_argument("--touch", action="store_true")
    parser.add_argument("--worker", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    program = args.program.resolve()
    if args.worker:
        return work(program, args.out, json.loads((args.out / "stacks.json").read_text(encoding="utf-8")), args.freeze, args.touch)
    if not program.is_file() or args.beside < 1:
        parser.error(f"{program} is missing" if args.beside > 0 else "at least one part at a time")
    if not args.table and tickets.held():
        raise inputs.Refused("it takes its ticket itself and gives it away while it holds still: start it without `ticket`")
    if not args.table and not os.environ.get("BATTLEPLAN_JUDGE_DESKTOP"):
        return judge.apart(__file__, argv)
    plan = dict(enumerate(judge.cases(), 1))
    names = [*args.only, *(args.parts.read_text(encoding="utf-8").split() if args.parts else [])]
    parts = chosen(plan, names) if names or args.parts else plan
    parts = [index for index, (_, path, look) in parts.items() if judge.system_of(judge.read(path), look) in (None, judge.HERE) and (look or not args.freeze)]
    sweep = Sweep(args, plan, program)
    if not args.table:
        known = {index: sweep.known(index) for index in parts} if args.again != "all" else {}
        left = [index for index in parts if not (row := known.get(index)) or args.again == "fail" and verdict(row) != "pass"]
        print(f"{program}, release {sweep.digest[:16]}: {len(left)} of {len(parts)} parts to run, {len(parts) - len(left)} known, {args.beside} beside each other, into {sweep.out}", flush=True)
        if left:
            began = time.monotonic()
            sweep.run(left)
            print(f"{(time.monotonic() - began) / 60:.1f} min", flush=True)
    return sweep.table(parts)


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (inputs.Refused, ValueError) as refusal:
        sys.exit(f"sweep: {refusal}")
