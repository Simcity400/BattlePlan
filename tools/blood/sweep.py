"""Runs all parts of the end-to-end tests on this computer with its own card, side by side, and goes on where it was stopped
(Python 3.11+, Windows).

    python tools/blood/sweep.py PROGRAM --out DIR                    every part that has no answer in DIR yet for this program
    python tools/blood/sweep.py PROGRAM --out DIR --only NAME ...    a surface, a case, or NAME::LOOK
    python tools/blood/sweep.py PROGRAM --out DIR --parts FILE       those that a file names, one a line or between blanks
    python tools/blood/sweep.py PROGRAM --out DIR --since OLD --ran DIR/touched [--from COMMIT --to COMMIT] [--ship]
                                                                     those that the step from an older program can reach (touched.py);
                                                                     with --ship also those that only what most parts run reaches
    python tools/blood/sweep.py PROGRAM --out DIR --again fail       those once more that did not pass
    python tools/blood/sweep.py PROGRAM --out DIR --table            only what is known: the counts, and each part that did not pass
    python tools/blood/sweep.py PROGRAM --out DIR --touch            also notes the functions that each part runs, in DIR/touched, from
                                                                     which touched.py tells the parts that a later version can reach
    python tools/blood/sweep.py PROGRAM --out DIR --planted          twenty parts of all kinds, each with a wrong value in what the program
                                                                     says (planted.json): every one of them has to fail
    python tools/blood/sweep.py RUST --out DIR --freeze              the Rust program draws the reference pictures

A part is what tools/blood/judge.py calls so, and its answer is the receipt that judge.py writes: DIR/parts/SURFACE.CASE.LOOK.json. Its
number follows when a script more or less moves the others. A receipt counts
as long as the program, the script, the code that judges and all inputs are the same bytes, so whoever ends this tool loses only what
was running. Each part has folders, settings and caches of its own (inputs.private) and one job, which ends it with everything
it started and holds it to its memory and its number of processes (started.py). --beside workers stay and take one part after the
other; one is made when a part needs it, and none is left while the sweep holds still. They have a desktop of their own: nothing appears, and nobody's keys go there.

A part that did not pass beside others is asked once more when all are done, with at most two at a time, unless the sweep of --before
heard the same words from it. What passes then is told as `second time`. A part that ended because its time was over or the computer was full has no verdict: it is `refused` and never `fail`.

It begins no part while memory or disk is short, while the game is played under a ticket, or while the file of --closed exists, unless
the first word in that is one of --beside-of: then the parts go on, and those that ran meanwhile say beside whom, because a part that
was too late there tells nothing. It
stands in the line for a card ticket like everybody else, and once it has held one for --turn seconds it gives it away as soon as
somebody waits to time something, and at once for those of --first. Then it lets the running ones end, for at most --grace seconds, puts those back that did not, and goes
on by itself when the way is free. It refuses to run under a ticket that it can't give away: on 28 December 2026 one was held around
it while it held still for a file whose owner waited for that ticket.
"""
import os

os.environ["OPENBLAS_NUM_THREADS"] = "1"

import argparse
from collections import Counter
import contextlib
from functools import partial
import json
from pathlib import Path
import queue
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from types import SimpleNamespace

sys.path[:0] = [str(Path(__file__).resolve().parents[1]), str(Path(__file__).resolve().parent)]

import asks
import bill
import blood
import e2e
import inputs
import judge
import started
import tickets
from build_state import hold_lock

SECONDS = 300
MORE = 6
A_PART = 2
SPARE_DISK = 5 << 30
YOUNG = 20
HEAVY = 1
NARROW = 5
WATCHED = 1.0
SPARE_THREADS = 0.5
SECOND_TIME = 2
LOOK_AGAIN = 0.2
STARTED_REALLY = ("commands",)
WORTH_A_SEED = 3
DISPLAYS = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"
NO_VERDICT = ("s elapsed", "exceeded its deadline", "requires ", "TimeoutExpired", "limit of ", "no kept pictures", "nothing is kept", "is missing", "worker ended", "had not answered after")
OOM_EXIT = re.compile(r"\b(?:exit|ended with)\s+247\b")


TOO_LATE = ("timeout", "timed out", " seconds", " ms")


def verdict(row):
    """`pass`, `fail`, or `refused` for a part that nothing can be said about."""
    error = str(row["error"] or "")
    no_verdict = NO_VERDICT + TOO_LATE if row.get("besideOf") else NO_VERDICT
    return "pass" if not error else "refused" if any(part in error for part in no_verdict) or OOM_EXIT.search(error) else "fail"


def planted():
    return json.loads(Path(__file__).with_name("planted.json").read_text(encoding="utf-8"))


def without_numbers(error):
    """What an error says, for one of another run: its numbers, times and folders are others there."""
    return re.sub(r"\d+|asks-\w+|[A-Za-z]:[^\s'\"`]+", "#", str(error or ""))[:160]


def title(case):
    return case[0] + (f"::{case[2]}" if case[2] else "")


def file_of(case):
    return ".".join(filter(None, (*case[0].split("/"), case[2])))


def chosen(plan, names):
    """The parts that these names mean: a surface, a case, one look of it, or a number."""
    found = {}
    for name in names:
        mine = {index: case for index, case in plan.items() if name in (title(case), case[0], case[0].split("/")[0], str(index))}
        if not mine:
            raise inputs.Refused(f"e2e has no part {name}")
        found |= mine
    return found


def since(args, plan, program):
    """The titles of the parts that the step from args.since to this program can reach."""
    import touched

    if not args.ran or bool(args.before) != bool(args.after):
        raise inputs.Refused("--since needs --ran, the folder of what each part runs, and both --from and --to or neither")
    asked = {title(case): judge.asked(*case[1:]) for case in plan.values() if judge.system_of(judge.read(case[1]), case[2]) in (None, judge.HERE)}
    why, found = touched.reached(args.since.resolve(), program, args.ran, asked, (args.before, args.after) if args.before else None, inputs.ROOT)
    first, others = touched.choose(why)
    print(f"{len(found)} functions changed since {args.since}: {len(first)} parts to play, {len(others)} more only through what most parts run{'' if args.ship else ', left for --ship'}", flush=True)
    return first + others if args.ship else first


def longest_first(parts, plan, took):
    """By what each took the last time; what was never run by its steps, and before the others of its length."""
    guess = lambda index: judge.weight(judge.read(plan[index][1]), plan[index][2]) * 0.7 + 5
    return sorted(parts, key=lambda index: -took.get(title(plan[index]), guess(index)))


def drivers():
    """The files that name the Vulkan drivers of this computer's graphics cards, by the names of the cards, as Windows lists them."""
    import winreg

    found = {}
    with contextlib.suppress(OSError), winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, DISPLAYS) as listed:
        for number in range(winreg.QueryInfoKey(listed)[0]):
            with contextlib.suppress(OSError), winreg.OpenKey(listed, winreg.EnumKey(listed, number)) as own:
                file = winreg.QueryValueEx(own, "VulkanDriverName")[0]
                found[winreg.QueryValueEx(own, "DriverDesc")[0]] = file if isinstance(file, str) else file[0]
    return found


def is_rusts(program):
    """Whether this is a program of the reference: what we decided otherwise is not its answer."""
    return program.resolve().is_relative_to((inputs.home() / "programs").resolve())


def frozen(name, path, look, out):
    """The record of a look that the Rust program drew now, for the file beside its script."""
    script, (program, by) = e2e.script_of(path), e2e.rusts()
    target = inputs.home() / "pictures" / inputs.named()["pictures"]["kept"] / name / look
    return e2e.freeze(script, program, by, look, target, out, False, say=lambda line: None)


@contextlib.contextmanager
def private_folder(root):
    """A folder under `root`, removed on exit without TemporaryDirectory's recursive retry on locked files."""
    held = Path(tempfile.mkdtemp(dir=root))
    try:
        yield held
    finally:
        shutil.rmtree(held, ignore_errors=True)


def left_over(held, target, whole):
    """Keeps what a part made: all of it, or of one that failed what its steps held and drew."""
    shutil.rmtree(target, ignore_errors=True)
    for folder in held.glob("asks-*"):
        for path in folder.iterdir():
            if whole and path.name != "private" or path.is_file() and path.suffix in (".json", ".png", ".gif", ".txt"):
                target.mkdir(parents=True, exist_ok=True)
                shutil.move(path, target / path.name)


def work(program, out, stacks, freeze, touch):
    """One worker: takes a part from its input, does it, says the receipt, until the input ends."""
    say, sys.stdout = sys.stdout, sys.stderr
    plan = {title(case): case for case in judge.cases()}
    judge.stack_bytes = lambda name: stacks[name]["bytes"] if name in stacks else inputs.stack_bytes(name)
    if touch:
        import touched

        digest, watch = judge.release(program)[1], touched.Watch(program)
        started.WATCH = watch
    asks.OURS_DECIDES = not is_rusts(program)
    asks.run_table, folder_of = partial(asks.run_table, keep=True), asks.a_folder
    known = inputs.stack
    schema, warm = asks.fields(json.loads((out / "schema.json").read_text(encoding="utf-8"))), json.loads((out / "warm.json").read_text(encoding="utf-8"))
    inputs.stack = lambda name: {part: Path(place) for part, place in stacks[name]["folders"].items()} if name in stacks else known(name)
    for line in sys.stdin:
        asked = json.loads(line)
        index, held = asked["part"], out / "running" / str(asked["part"])
        shutil.rmtree(held, ignore_errors=True)
        held.mkdir(parents=True)
        tempfile.tempdir = str(held)
        os.environ[tickets.HELD] = asked["ticket"]
        asks.a_folder = (lambda stays: folder_of(lambda: True)) if asked["keep"] else folder_of
        name, path, look = case = plan[asked["title"]]
        asks.PLANTED = asked.get("planted")
        if freeze:
            began, row = time.monotonic(), {"part": index, "case": name, "look": look, "planned": len(judge.read(path)["steps"]), "passed": 0, "error": None}
            try:
                row["record"] = frozen(name, path, look, held / "pictures")
                row["passed"] = row["planned"]
            except Exception as trouble:
                row["error"] = f"{type(trouble).__name__}: {trouble}"
            row["seconds"] = round(time.monotonic() - began, 3)
        else:
            spent = bill.Bill()
            row = judge.run(index, case, program, held, SimpleNamespace(seconds=asked["seconds"], seed=asked["seed"], patience=asks.FULL, schema=schema, one_server=name.split("/")[0] not in STARTED_REALLY, warm=warm["card" if look or asks.looks_at_pictures(judge.read(path)) else "other"]), spent)
        if touch:
            watch.keep(out / "touched", digest, title(case), file_of(case), judge.asked(path, look))
            watch.clear()
        kept = out / "pictures" / file_of(case)
        shutil.rmtree(kept, ignore_errors=True)
        if row["error"] and (held / "pictures").is_dir():
            kept.parent.mkdir(exist_ok=True)
            shutil.move(held / "pictures", kept)
        if asked["keep"] or row["error"]:
            left_over(held, out / "kept" / file_of(case), asked["keep"])
        if not freeze:
            with spent.spent("clear"):
                shutil.rmtree(held, ignore_errors=True)
            (out / "bill").mkdir(exist_ok=True)
            (out / "bill" / f"{file_of(case)}.json").write_text(json.dumps(spent.rows, separators=(",", ":")), encoding="utf-8")
        shutil.rmtree(held, ignore_errors=True)
        row["peakGiB"] = round(max(started.PEAKS or [0]) / 2 ** 30, 2)
        started.PEAKS.clear()
        print(json.dumps(row), file=say, flush=True)


class Worker:
    """One process that plays parts, and what it plays now."""

    def __init__(self, job, words, bell):
        self.bell = bell
        self.child = job.start(words, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", env={**os.environ, "PYTHONIOENCODING": "utf-8:replace"})
        self.part, self.began, self.until = None, 0, 0
        self.said = queue.Queue()
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        for line in self.child.stdout:
            self.said.put(line)
            self.bell.set()
        self.said.put(None)
        self.bell.set()

    def give(self, part, name, seconds, ticket, keep, planted=None, seed=None):
        self.part, self.began, self.until, self.beside = part, time.monotonic(), time.monotonic() + seconds + 60, None
        self.child.stdin.write(json.dumps({"part": part, "title": name, "seconds": seconds, "ticket": ticket, "keep": keep, "planted": planted, "seed": seed}) + "\n")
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
        self.stacks, self.workers, self.rows, self.shaky, self.recorders = {}, [], {}, [], set()
        self.before = {(row["case"], row["look"]): row for row in (json.loads(path.read_text(encoding="utf-8")) for path in (args.known / "parts").glob("*.json"))} if args.known else {}
        self.bell, self.load = threading.Event(), []
        self.seeds, self.sown, self.sowing, self.is_prepared = self.out.parent / "seeds" / self.digest[:16], {}, set(), False
        self.receipts = self.out / ("frozen" if args.freeze else "planted" if args.planted else "parts")
        self.planted = planted() if args.planted else {}
        self.earlier = {}
        for path in sorted(self.receipts.glob("*.json"), key=lambda path: path.stat().st_mtime):
            row = json.loads(path.read_text(encoding="utf-8"))
            self.earlier[row["case"], row["look"]] = row
        self.ledger = self.out.parent / "seconds.json"
        self.took = json.loads(self.ledger.read_text(encoding="utf-8")) if self.ledger.is_file() else {}

    def receipt(self, index):
        return self.receipts / f"{file_of(self.plan[index])}.json"

    def number(self):
        """Gives every receipt of an earlier run its name and the number that its part has now, as judge.py asks for them."""
        parts = {(case[0], case[2]): index for index, case in self.plan.items()}
        for path in list(self.receipts.glob("*.json")):
            row = json.loads(path.read_text(encoding="utf-8"))
            index = parts.get((row["case"], row["look"]))
            if index is None or path != self.receipt(index):
                path.unlink()
            if index is not None and (path != self.receipt(index) or row["part"] != index):
                self.write(index, {**self.earlier[row["case"], row["look"]], "part": index})

    def write(self, index, row):
        self.earlier[row["case"], row["look"]] = row
        target = self.receipt(index)
        target.parent.mkdir(parents=True, exist_ok=True)
        pending = target.with_suffix(".pending")
        pending.write_text(json.dumps(row, indent=2) + "\n", encoding="utf-8")
        pending.replace(target)

    def known(self, index):
        """The receipt of an earlier run, if everything that decides the part is as it was."""
        name, path, look = self.plan[index]
        if (row := self.earlier.get((name, look))) is None or row["program"] != self.digest:
            return None
        script = e2e.made_from(e2e.script_of(path), look) if self.args.freeze else judge.fingerprint(path, look)
        return {**row, "part": index} if row["sha256"] == script else None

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
        self.write(index, whole)
        self.rows[index] = whole
        if verdict(whole) == "pass":
            self.took[title(self.plan[index])] = round(whole["seconds"], 1)
        return whole

    def closed(self):
        """What the file of --closed says, or None."""
        with contextlib.suppress(FileNotFoundError, TypeError):
            return Path(self.args.closed).read_text(encoding="utf-8", errors="replace").strip() or "nobody"
        return None

    def beside_of(self):
        """Who has the computer closed and lets this go on beside them, or None."""
        who = (self.closed() or "").split(maxsplit=1)[:1]
        return who[0] if who and who[0] in self.args.beside_of else None

    def in_the_way(self, held=0):
        """Why no part may begin and the running ones have to end, or None. `held`: for how long this has its ticket."""
        if (said := self.closed()) and not self.beside_of():
            return f"{self.args.closed.name}: {said[:100]}"
        if held > self.args.turn or self.args.first:
            folder = blood.shared() / "tickets"
            with tickets.gate(folder):
                there = tickets.requests(folder).values()
            if waits := [one for one in there if one["who"] in self.args.first or held > self.args.turn and "timing" in one["kinds"]]:
                return tickets.described(waits[0])
        if held and blood.quiet_file().exists():
            return f"{blood.quiet_file()} exists"
        return "the game is played" if blood.played() and not self.playing else None

    def takes(self, index):
        """The GiB that a part took the last time, or what is set aside for one that nobody knows."""
        name, _, look = self.plan[index]
        return max(0.5, (self.earlier.get((name, look)) or {}).get("peakGiB") or A_PART)

    def full(self, running, part):
        """Why this part doesn't fit beside the others, or None. A part begun a moment ago hasn't taken its memory yet."""
        needs = self.takes(part)
        young = sum(self.takes(worker.part) for worker in running if time.monotonic() - worker.began < YOUNG)
        if started.promised() / 2 ** 30 < self.args.leave + needs + young or sum(self.takes(worker.part) for worker in running) + needs > self.args.memory:
            return "memory"
        return "disk" if shutil.disk_usage(self.out).free < SPARE_DISK else None

    def has_a_processor(self, running):
        """Whether one more part finds a processor. With all of them taken, by this or by others, parts of a few seconds took a hundred and ran into
        their limits (28 December 2026, 20 beside each other beside other jobs); so then no more than NARROW run."""
        now, seen = time.monotonic(), started.idle()
        self.load.append((now, *seen))
        while len(self.load) > 2 and now - self.load[1][0] >= WATCHED:
            self.load.pop(0)
        _, idle, whole = self.load[0]
        return len(running) < NARROW or now - self.load[0][0] < WATCHED or (seen[0] - idle) * (os.cpu_count() or 1) > (seen[1] - whole) * SPARE_THREADS

    def next_of(self, waiting, running):
        """The part to begin now, or None: the first that may, in the order of `waiting`. Of those with a recorder one runs at a time. While a heavy
        one waits for memory only light ones go before it, and no more of them than leave it room once the heavy ones that run have ended."""
        light, kept = sum(took for worker in running if (took := self.takes(worker.part)) < HEAVY), 0
        room = min(self.args.memory, started.promised() / 2 ** 30 - self.args.leave + sum(self.takes(worker.part) for worker in running))
        has_recorder = any(worker.part in self.recorders for worker in running)
        for part in waiting:
            if part in self.recorders and has_recorder or part in self.sown and self.sown[part] in self.sowing:
                continue
            if not running:
                return part
            why = self.full(running, part)
            needs = self.takes(part)
            if not why and (not kept or needs < HEAVY and light + needs + kept <= room):
                return part
            if why == "disk":
                return None
            kept = kept or needs
        return None

    def seconds(self, index):
        if self.args.freeze:
            return self.args.seconds * 6
        last = self.took.get(title(self.plan[index]))
        return self.args.seconds if last is None else max(self.args.seconds, round(MORE * last))

    def play(self, parts, beside, ticket=None):
        """Plays these parts and keeps their receipts. Those that had to give way are played when the way is free."""
        waiting, self.playing = list(parts), ticket is not None
        ticket = ticket or (lambda: blood.ticket(["card"], f"sweep {len(waiting)} parts"))
        while waiting:
            while reason := self.in_the_way():
                print(f"{time.strftime('%H:%M:%S')} holding still: {reason}", flush=True)
                until = time.monotonic() + 60
                while self.in_the_way() and time.monotonic() < until:
                    time.sleep(2)
            with ticket():
                try:
                    self.prepare(parts)
                    self.turn(waiting, beside)
                finally:
                    for worker in self.workers:
                        worker.end()
                    self.workers.clear()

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
            beside_of = self.beside_of()
            for worker in running:
                worker.beside = worker.beside or beside_of
                if (row := worker.answer()) is not None:
                    index, worker.part = worker.part, None
                    if "part" not in row:
                        self.replace(worker)
                    self.told(self.keep(index, {"seconds": round(now - worker.began, 1), **row, **({"besideOf": worker.beside} if worker.beside else {})}))
                elif stop and now - stop > self.args.grace:
                    waiting.insert(0, worker.part)
                    self.replace(worker)
            running = [worker for worker in self.workers if worker.part is not None]
            free = [worker for worker in self.workers if worker.part is None]
            while not stop and len(running) < beside and self.has_a_processor(running) and (part := self.next_of(waiting, running)) is not None:
                if not free:
                    self.workers.append(Worker(self.job, self.words, self.bell))
                worker = free.pop() if free else self.workers[-1]
                waiting.remove(part)
                worker.give(part, title(self.plan[part]), self.seconds(part), held, any(name in (title(self.plan[part]), self.plan[part][0]) for name in self.args.keep), self.planted.get(self.plan[part][0]), self.seed_of(part))
                running.append(worker)
            self.bell.wait(LOOK_AGAIN)
            self.bell.clear()

    @contextlib.contextmanager
    def recorders_turn(self, parts):
        """One ticket and one lock of the game for the whole: the parts with a recorder run beside all others, one after the other."""
        with blood.ticket(["card", "game"], f"sweep {len(parts)} parts", plays_game=False), tickets.game_lock():
            yield

    def may_be_late(self, index):
        """Whether a part that did not pass may pass with less beside it: not where something is missing, nor where it said the same in the sweep of
        --before, which had asked it twice."""
        name, _, look = self.plan[index]
        error = str(self.rows[index]["error"])
        if self.planted:
            return False
        if any(part in error for part in ("requires ", "no kept pictures", "nothing is kept", "is missing")):
            return False
        return without_numbers(error) != without_numbers((self.before.get((name, look)) or {}).get("error"))

    def replace(self, worker):
        """Ends a worker that is of no use any more. The next part gets a new one."""
        worker.end()
        self.workers.remove(worker)

    def told(self, row):
        self.done += 1
        print(f"{time.strftime('%H:%M:%S')} {self.done}/{self.asked} {verdict(row):7} {row['part']} {title(self.plan[row['part']])} {row['passed']}/{row['planned']} {row['seconds']:.1f} s"
              + (f" {row.get('peakGiB', 0):.1f} GiB" if row.get("peakGiB") else "") + (f" {str(row['error'])[:300]}" if row["error"] else ""), flush=True)

    def run(self, parts):
        import machine

        for stack in sorted({script["stack"] for index in parts if (script := judge.read(self.plan[index][1])).get("stack")}):
            with contextlib.suppress(inputs.Refused):
                self.stacks[stack] = {"folders": {part: str(place) for part, place in inputs.stack(stack).items()}, "bytes": inputs.stack_bytes(stack)}
        self.number()
        scratch = self.out / "scratch"
        scratch.mkdir(parents=True, exist_ok=True)
        os.environ["BATTLEPLAN_BLOOD_SCRATCH"] = str(scratch)
        (self.out / "stacks.json").write_text(json.dumps(self.stacks), encoding="utf-8")
        self.words = [sys.executable, "-B", __file__, str(self.program), "--out", str(self.out), "--worker", *(["--freeze"] if self.args.freeze else []), *(["--touch"] if self.args.touch else [])]
        self.job, self.done, self.asked = machine.OwnedJob(), 0, len(parts)
        self.job.configure(affinity=0, priority=started.NORMAL, kill_on_close=True, processes=started.PROCESSES * (1 + self.args.beside))
        self.recorders = {index for index in parts if not self.plan[index][2] and "game" in asks.ticket_kinds(judge.read(self.plan[index][1]))}
        others = longest_first(parts, self.plan, self.took)
        turn = (lambda: self.recorders_turn(others)) if self.recorders else None
        beside, before = min(self.args.beside, max(1, len(parts))), started.idle()
        try:
            self.play(others, beside, turn)
            if beside > 1:
                again = [index for index in others if verdict(self.rows[index]) != "pass" and self.may_be_late(index)]
                first = {index: self.rows[index]["error"] for index in again}
                if again:
                    print(f"{time.strftime('%H:%M:%S')} once more, two at a time: {len(again)}", flush=True)
                    self.asked += len(again)
                    self.play(again, SECOND_TIME, turn if self.recorders & set(again) else None)
                for index in again:
                    if verdict(self.rows[index]) == "pass":
                        self.shaky.append(index)
                        self.keep(index, {**self.rows[index], "first": first[index]})
        finally:
            self.spent(before)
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

    def spent(self, before):
        """Says who had the processors: the programs of the parts and our Python, which lie in one job, everybody else with Windows' own part, or nobody."""
        idle, whole = (now - was for now, was in zip(started.idle(), before))
        if whole and self.job:
            bills = bill.by_kind(bill.read(self.out)) if (self.out / "bill").is_dir() else {}
            ours, programs, to_seconds = self.job.usage()[0], sum(row[2] for row in bills.values()), 1e-7
            print(f"processor seconds: {whole * to_seconds:.0f} there were, {ours:.0f} for the parts ({programs:.0f} of all bills here for their programs), "
                  f"{(whole - idle) * to_seconds - ours:.0f} for everybody else and Windows, {idle * to_seconds:.0f} for nobody", flush=True)

    def prepare(self, parts):
        """Asks the program once what every part would ask it, and begins with the seeds. Under the ticket: until then no program is started."""
        if self.is_prepared:
            return
        self.is_prepared = True
        (self.out / "schema.json").write_text(json.dumps(self.schema()), encoding="utf-8")
        (self.out / "warm.json").write_text(json.dumps(self.warm()), encoding="utf-8")
        scripts = {index: judge.read(self.plan[index][1]) for index in parts}
        for stack in self.stacks:
            mine = [index for index in parts if scripts[index].get("stack") == stack]
            if len(mine) < WORTH_A_SEED:
                continue
            self.sown.update(dict.fromkeys(sorted(mine, key=lambda index: title(self.plan[index]))[1:], stack))
            if not (self.seeds / stack).is_dir():
                self.sowing.add(stack)
                recordings = Counter(name for index in mine for name in {scripts[index].get("recording"), *(scripts[index].get("recordings") or {}).values()} - {None})
                threading.Thread(target=self.sow, args=(stack, recordings.most_common(1)[0][0]), daemon=True).start()

    def seed_of(self, part):
        folder = self.seeds / self.sown[part] if part in self.sown else None
        return str(folder) if folder and folder.is_dir() else None

    def sow(self, stack, recording):
        """Lets the program make once what it keeps of a stack's content, so that not each of its parts makes it again: hashes of the installed game
        and what readers make of its files take 30 s of a processor. Where that fails the parts begin with nothing and say what is wrong."""
        try:
            with private_folder(self.out) as held:
                folders, data = self.stacks[stack]["folders"], held / "profile"
                inputs.profile(data, {part: Path(place) for part, place in folders.items()})
                copy = held / "seed.battleplan"
                shutil.copyfile(asks.recording(recording), copy)
                self.said("session start seed --idle 5 --from-profile --data".split() + [str(data)], ["app", "open", str(copy), "--timeout", "120", "--session", "seed"],
                          "app show map --timeout 120 --session seed", "app wait --pictured --timeout 120 --session seed", "session stop seed", folder=held)
                self.seeds.mkdir(parents=True, exist_ok=True)
                with contextlib.suppress(OSError):
                    (held / "agent" / "cache").rename(self.seeds / stack)
        except (inputs.Refused, OSError, subprocess.SubprocessError, ValueError, RuntimeError) as trouble:
            print(f"no seed for {stack}: {str(trouble)[:300]}", flush=True)
        finally:
            self.sowing.discard(stack)
            self.bell.set()

    def said(self, *lines, folder=None):
        """What the program answers to these commands, one after the other in one private place."""
        with contextlib.nullcontext(folder) if folder else private_folder(self.out) as held:
            environment = {**asks.private_environment(Path(held), self.program), "BATTLEPLAN_CLI_SHIM": "1"}
            with started.Programs() as programs:
                done = [programs.run([str(self.program), *(line.split() if isinstance(line, str) else line)], self.args.seconds, env=environment, cwd=held) for line in lines]
        if wrong := [each for each in done if each.returncode]:
            raise inputs.Refused(f"{' '.join(wrong[0].args)} ended with {wrong[0].returncode}: {(wrong[0].stderr or wrong[0].stdout)[-500:].decode('utf-8', 'replace')}")
        return [json.loads(each.stdout)["result"] for each in done]

    def schema(self):
        """What `schema` says of this program: every table asks it once, and it is the same for all."""
        return self.said("schema")[0]

    def warm(self):
        """The first start in a new folder loads every graphics driver of the computer to find out which one its card needs, and each later one
        only that one (pkg/app/start/graphics.blood). All parts begin in new folders, so they are told here what one start found out.
        `other`: for the tables that look at no picture, another card of this computer if it has one. To open the real card takes 0.5 s of a
        processor, and while 16 programs do it 2 s of each; the small one in the processor takes a third of both."""
        try:
            card, there = self.said("session start warm --idle 1", "session stop warm")[0].get("gpu") or {}, drivers()
        except (inputs.Refused, OSError, subprocess.SubprocessError, ValueError, RuntimeError) as trouble:
            print(f"no warm: {str(trouble)[:300]}", flush=True)
            return {"card": {}, "other": {}}
        named = lambda driver: {"VK_DRIVER_FILES": driver, "VK_LOADER_LAYERS_DISABLE": "~implicit~"} if driver else {}
        own = there.get(card.get("adapter")) if card.get("backend") == "vulkan" else None
        other = next((driver for name, driver in there.items() if name != card.get("adapter")), None) if own else None
        return {"card": named(own), "other": named(other or own)}

    def told_of_planted(self, parts):
        """Says which of the planted faults nobody saw. One without a verdict was not seen either, but beside whom it was seen makes no difference."""
        unseen = [title(self.plan[index]) for index in parts if verdict({**self.rows[index], "besideOf": None}) != "fail"]
        for index in parts:
            print(f"{title(self.plan[index])}: {str(self.rows[index]['error'])[:300]}")
        print(f"{len(parts) - len(unseen)} of {len(parts)} planted faults fall" + (f"; not {', '.join(unseen)}" if unseen else ""))
        return int(bool(unseen))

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
    parser.add_argument("--since", type=Path)
    parser.add_argument("--ran", type=Path)
    parser.add_argument("--from", dest="before")
    parser.add_argument("--to", dest="after")
    parser.add_argument("--ship", action="store_true")
    parser.add_argument("--beside", type=int, default=(os.cpu_count() or 4) + 4, help="so many parts beside each other while memory lasts; some always wait for something")
    parser.add_argument("--seconds", type=int, default=SECONDS, help="the wall time that a part has at least, and six times what it took if that is more")
    parser.add_argument("--closed", type=Path, help="as long as this file exists no part runs")
    parser.add_argument("--turn", type=int, default=600, help="how long it keeps the card although somebody waits to time something")
    parser.add_argument("--first", nargs="+", default=[], help="those for whom it gives the card away at once, by the names that `ticket` tells")
    parser.add_argument("--grace", type=int, default=60, help="how long the parts that run may go on when it gives way")
    parser.add_argument("--beside-of", nargs="+", default=[], metavar="WHO", help="whose --closed doesn't hold it")
    parser.add_argument("--memory", type=float, default=float("inf"), help="the GiB that its parts may take together, if not all that is free but for --leave")
    parser.add_argument("--leave", type=float, default=6, help="the GiB that stay free for everybody else")
    parser.add_argument("--before", dest="known", type=Path, metavar="DIR", help="the sweep of an earlier version: what failed there in the same words is not asked a second time")
    parser.add_argument("--keep", nargs="+", default=[], metavar="NAME", help="parts of which everything they made stays, in DIR/kept")
    parser.add_argument("--again", choices=("fail", "all"))
    parser.add_argument("--table", action="store_true")
    parser.add_argument("--freeze", action="store_true")
    parser.add_argument("--planted", action="store_true")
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
        launcher = asks.ROOT / "apps/parity/X7/apart.py"
        import machine

        own = machine.OwnedJob()
        own.configure(affinity=0, priority=started.NORMAL, kill_on_close=True)
        return own.start([sys.executable, "-B", launcher, sys.executable, "-B", __file__, *argv], env={**os.environ, "BATTLEPLAN_JUDGE_DESKTOP": "1", "PYTHONIOENCODING": "utf-8:replace"}).wait()
    plan = dict(enumerate(judge.cases(), 1))
    names = [*args.only, *(args.parts.read_text(encoding="utf-8").split() if args.parts else [])]
    if args.planted:
        names, args.again = list(planted()), "all"
    if args.since:
        names += since(args, plan, program)
    parts = chosen(plan, names) if names or args.parts or args.since else plan
    parts = [index for index, (_, path, look) in parts.items() if judge.system_of(judge.read(path), look) in (None, judge.HERE) and (look or not args.freeze)]
    sweep = Sweep(args, plan, program)
    if not args.table:
        known = {index: sweep.known(index) for index in parts} if args.again != "all" else {}
        left = [index for index in parts if not (row := known.get(index)) or args.again == "fail" and verdict(row) != "pass"]
        print(f"{program}, release {sweep.digest[:16]}: {len(left)} of {len(parts)} parts to run, {len(parts) - len(left)} known, {args.beside} beside each other, into {sweep.out}", flush=True)
        if left:
            began = time.monotonic()
            sweep.out.mkdir(parents=True, exist_ok=True)
            if (lock := hold_lock(sweep.out / "lock")) is None:
                raise inputs.Refused(f"another sweep writes into {sweep.out}")
            with lock:
                sweep.run(left)
            print(f"{(time.monotonic() - began) / 60:.1f} min", flush=True)
    if args.planted:
        return sweep.told_of_planted(parts)
    return sweep.table(parts)


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (inputs.Refused, ValueError) as refusal:
        sys.exit(f"sweep: {refusal}")
