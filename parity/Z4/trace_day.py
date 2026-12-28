"""Records one day of a plain save together with a trace of all that today's collector reads and of every hook call: what the Blood readers
are played against.

    python tools/blood.py ticket game --why "trace of a day of war" -- python parity/Z4/trace_day.py run --out OUT --runs DIR --programs BIN --game HOI4.EXE --save PLAIN.hoi4 --profiles DIR [--begin YEAR.MONTH.DAY] [--hours 25] [--speed 2]
        OUT is that of `game.py build` (the clock, and who plays). BIN holds the recorder with the trace in it (Z6: battleplan-cli.exe,
        battleplan.exe, battleplan-recorder.exe, collector.dll, trace-replay.exe). Each run makes a folder in --runs, with trace.raw,
        day.trace, pack.txt, run.json and the recording. Name a folder on a drive with room: a link to another drive is followed.

A load in the middle of the day: --other-save OTHER.hoi4 --load-after 13 loads another save over the campaign once 13 hours were traced, and plays the
rest of --hours from there; both saves have to be made with the same DLC and mods. The game has no command for it, so either --clicks FILE names
the points to click ({"load other": [[x, y], ...]}, as in game.py), or somebody at the desk loads the save when the script says so: it waits a
quarter of an hour. Mods: --stack DIR --allowed 'WHO, WHEN' lays a stack (dlc_load.json and mod/*.mod) into the user folder of the run. The save
has to be made with the same stack (new_saves.py has the same two switches). A second save needs no switch: name it with --save.

The game doesn't play the same days twice from one save, so nobody can go back to a day that a scout has found. --until peace traces day after day
from --begin on, --hours each and --days at most, and ends with the first day that holds one; that day and the one before are packed as
dayN.trace, each with the recording of its own hours in sessions/NN day N. The raw traces of the others are thrown away, so there are never more
than two on the disk. What a part needs at its beginning is an attach of its own: today's recorder reads the whole world in the first hour of each
attach, and so the player finds in it all that it asks for. The game stands still between two parts, so no hour is missing.

A raid comes about once a month and a peace a few times a year, so ask first when: the same command with --scout --hours 1000 records without a
trace at top speed (a few minutes, a few MB) and prints the date of each. --begin then plays to that day without a recorder and traces it from
there; the trace itself says what it holds.

It does what tools/trace_game.ps1 of blood/Z6-recorder does, by the rules for every run of the game: that script never types `observe`, so
somebody would play the country, and it stages the user's own settings.txt. Here the user folder is ours (`Run.stage`), without a mod and with
every DLC, the computer plays every country before the first hour, and the ticket's lock is the only one.

The trace's file belongs to whoever opens it first, so only the game is told its name (BATTLEPLAN_TRACE), never the recorder or the clock."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import re
import shutil
import sys
import time

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[1] / "tools" / "blood"), str(HERE.parents[1] / "tools" / "local")]
import game as first_runs
from game import Stop, date_of
import machine
from play_on import hour_at

GIB = 2 ** 30
NEEDS = ("battleplan-cli.exe", "battleplan.exe", "battleplan-recorder.exe", "collector.dll", "trace-replay.exe")
TELLS = {"land.battles-log": "land battles", "naval.battles-log": "sea battles", "intelligence.raid-log": "raids", "diplomacy.peace-log": "peace deals"}
"""What the day was recorded for, by the datasets of its own recording."""
UNTIL = {"peace": "diplomacy.peace-log"}


def sha_of(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


class Traces(first_runs.Run):
    def __init__(self, asked):
        super().__init__(asked)
        self.raw, self.trace = self.out / "trace.raw", self.out / "day.trace"

    def programs(self, flavour):
        return Path(self.asked.programs).resolve() if flavour == "today" else super().programs(flavour)

    def powershell(self, script, *arguments, timeout=600):
        """Only the game may open the trace, and it inherits its name when it is launched."""
        if "Launch" not in arguments or self.asked.scout:
            return super().powershell(script, *arguments, timeout=timeout)
        self.env["BATTLEPLAN_TRACE"] = str(self.raw)
        try:
            return super().powershell(script, *arguments, timeout=timeout)
        finally:
            del self.env["BATTLEPLAN_TRACE"]

    def stage(self):
        super().stage()
        if self.asked.stack:
            self.say(f"INFO with mods, allowed by {self.asked.allowed}: {', '.join(first_runs.with_stack(self.profile, self.asked.stack, self.asked.allowed))}")

    def has_room(self, least):
        free = shutil.disk_usage(self.out).free / GIB
        if free < least:
            raise Stop(f"only {free:.0f} GiB are free on {self.out.drive}, and {least} are wanted")

    def play_all(self, _):
        self.has_room(self.asked.room)
        self.doing = "starting the game"
        self.launch()
        if self.asked.begin:
            self.doing = f"playing to {self.asked.begin}"
            if (begin := hour_at(self.asked.begin)) < self.present()["hour"]:
                raise Stop(f"the save lies behind {self.asked.begin}")
            self.pause(False)
            self.wait(lambda: self.hour() >= begin, 60 * self.asked.limit, self.doing, may_hang=True)
            self.pause(True)
        if self.asked.until:
            return self.until_held()
        part = self.record("today", self.trace_over_a_load if self.asked.other_save else lambda: self.play_hours(self.asked.hours))
        self.end()
        self.note(part, seconds=part["seconds"], raw_bytes=part["raw_bytes"], recording=part["recording"], loaded=part["loaded"])
        if not self.asked.scout:
            self.pack(part["raw_bytes"], self.raw, self.trace)
        self.tell_the_day(Path(part["recording"]), part["span"])

    def note(self, part, **more):
        (self.out / "run.json").write_text(json.dumps({"save": self.asked.save, "save_sha256": sha_of(self.asked.save), "first_hour": part["first_hour"], "last_hour": part["last_hour"], **more,
                                                       "stack": self.asked.stack, "allowed": self.asked.allowed}, indent=1), encoding="utf-8")

    def record(self, name, play):
        """One attach of today's recorder: `play` plays the hours. What it holds."""
        from recordings import audit
        self.doing = f"recording {name}"
        first = self.present()["hour"]
        self.loaded = None
        self.expect(self.attach("today", name=name), "the recorder records", stop=True)
        self.keep_speed()
        self.expect(self.raw.is_file() != self.asked.scout, "the collector writes no trace, as asked" if self.asked.scout else "the collector writes the trace", stop=True)
        took = play()
        time.sleep(2)
        last = self.present()["hour"]
        ends = [first, last, *((self.loaded["left_at"], self.loaded["came_to"]) if self.loaded else ())]
        self.observe()
        self.detach("today")
        self.wait(lambda: self.recorder.poll() is not None, 900, "the recorder has made its recording", may_hang=True)
        self.expect(self.recorder.returncode == 0, f"the recorder ended well: {self.recorder.returncode}")
        made = list(self.folder.glob("*.battleplan"))
        self.expect(len(made) == 1, f"it made a recording: {[one.name for one in made]}", stop=True)
        span = json.loads(self.ask_program(self.cli("today"), "recording", "info", made[0])[1])["result"]["span"]
        histories = audit(self.made / "parity_z4.exe", made[0], self.say, self.ask_program, sample=True, seams=ends)
        self.expect(all(any(one.first <= hour <= one.last for one in histories) for hour in ends),
                    f"the recording includes all clock boundaries {ends}: {histories}")
        self.expect(span["first"]["hour"] <= min(ends) + 1 and span["last"]["hour"] >= max(ends) - 1, f"it holds {span['first']['date']} to {span['last']['date']}")
        size = 0 if self.asked.scout else self.raw.stat().st_size
        self.say(f"INFO {date_of(first)} to {date_of(last)} in {took:.0f} s; trace.raw {size / 1e9:.2f} GB; the game held {self.game.counts()['private MiB']} MiB")
        return {"first_hour": first, "last_hour": last, "seconds": took, "raw_bytes": size, "recording": str(made[0]), "loaded": self.loaded, "span": span}

    def trace_over_a_load(self):
        took = self.play_hours(self.asked.load_after)
        left = self.present()["hour"]
        self.doing = "loading another save"
        self.load("load other", f"load {Path(self.asked.other_save).name} over the campaign menu")
        self.loaded = {"save": self.asked.other_save, "save_sha256": sha_of(self.asked.other_save), "left_at": left, "came_to": self.present()["hour"]}
        self.say(f"INFO left at {date_of(left)}, loaded, and went on at {date_of(self.loaded['came_to'])}")
        self.keep_speed()
        self.doing = "recording behind the load"
        return took + self.play_hours(self.asked.hours - self.asked.load_after)

    def until_held(self):
        """Traces day after day until one holds what was asked for, and packs that one and the day before. The raw trace of a day that held none goes before the next one but one begins, so there are never more than two."""
        words, parts, held = TELLS[UNTIL[self.asked.until]], [], []
        while not held and len(parts) < self.asked.days:
            if len(parts) > 1:
                parts[-2]["raw"].unlink()
            number = len(parts) + 1
            part = self.record(f"day {number}", lambda: self.play_hours(self.asked.hours))
            part["raw"] = self.raw.rename(self.out / f"day{number}.raw")
            parts.append(part)
            _, held = self.held_by(Path(part["recording"]), part["span"], UNTIL[self.asked.until], self.out / f"day{number}.csv")
            self.say(f"INFO day {number}: {', '.join(map(date_of, held)) if held else 'no'} {words}")
        self.end()
        kept = parts[-2:]
        self.note(kept[-1], until=self.asked.until, held=held, parts=[{name: str(value) if name == "raw" else value for name, value in part.items()} for part in kept])
        if not held:
            self.misses(f"{words}: there was none in {len(parts)} days")
            return
        for part in kept:
            self.pack(part["raw_bytes"], part["raw"], part["raw"].with_suffix(".trace"))
        self.tell_the_day(Path(kept[-1]["recording"]), kept[-1]["span"])

    def keep_speed(self):
        for _ in range(12):
            if (speed := self.present()["speed"]) == self.asked.speed:
                return
            self.game.key(first_runs.PLUS if speed < self.asked.speed else first_runs.MINUS)
            time.sleep(0.3)

    def play_hours(self, hours):
        """Plays so many hours and pauses. How long it took."""
        first, looked, began = self.present()["hour"], [time.monotonic()], time.monotonic()

        def is_over():
            if time.monotonic() - looked[0] > 1:
                looked[0] = time.monotonic()
                self.has_room(self.asked.room / 4)
                if self.recorder.poll() is not None:
                    raise Stop(f"the recorder ended during the day: {self.log()[-1500:]}")
            return self.hour() >= first + hours
        self.pause(False)
        self.wait(is_over, 60 * self.asked.limit, f"{hours} hours are played", may_hang=True)
        took = time.monotonic() - began
        self.pause(True)
        return took

    def pack(self, size, raw, packed):
        """The packer has the raw trace in memory, 32 bytes for each read (a third to a half of its size, twice while the list grows), and all pages."""
        self.doing = f"packing {raw.name}"
        told = self.out / ("pack.txt" if raw == self.raw else f"pack {raw.stem}.txt")
        command = [self.programs("today") / "trace-replay.exe", "pack", self.asked.game, raw, packed]
        wanted, free = 3 * size + 2 * GIB, machine.free_memory()
        if free < wanted:
            self.misses(f"the trace is packed: that takes {wanted / GIB:.0f} GiB of memory and {free / GIB:.0f} are free. Later: {' '.join(map(str, command))} > {told.name}")
            return
        code, said, complained = self.ask_program(*command, timeout=1800)
        told.write_text(said, encoding="utf-8")
        head = said.splitlines()[:1]
        self.expect(code == 0 and "lost Some(0)" in said, f"the trace is packed and nothing of it is lost: {head} {complained.strip()[-500:]}")

    def held_by(self, recording, span, dataset, path):
        """How many events of a log a recording holds, `None` when nobody can say, and in which hours."""
        code, said, complained = self.ask_program(self.cli("today"), "data", "export", recording, dataset, "--from", span["first"]["date"], "--to", span["last"]["date"], "--out", path)
        if code:
            self.misses(f"how many {TELLS[dataset]} the day holds: {(said + complained).strip()[-300:]}")
            return None, []
        with open(path, encoding="utf-8", newline="") as rows:
            return json.loads(said)["result"]["rows"], sorted({int(row["hour"]) for row in csv.DictReader(rows) if row["record"] == "occurrence"})

    def tell_the_day(self, recording, span):
        """How much of what the day was recorded for did happen. The trace is good without that."""
        self.doing = "looking what the day holds"
        found, dates = {}, {}
        for dataset, words in TELLS.items():
            count, hours = self.held_by(recording, span, dataset, self.out / f"{dataset}.csv")
            if count is not None:
                found[words], dates[words] = count, hours
        self.say(f"INFO the day holds {', '.join(f'{count} {words}' for words, count in found.items()) or 'nobody knows what'}")
        for words, hours in dates.items():
            if self.asked.scout and hours:
                self.say(f"INFO {words}: {', '.join(map(date_of, hours if len(hours) < 60 else hours[:20] + hours[-20:]))}")
        if none := [words for words, count in found.items() if not count]:
            self.misses(f"{' and '.join(none)}: there was none on this day")


def play(asked):
    import tickets
    if "game" not in tickets.held():
        raise SystemExit("Only under the game's ticket: python tools/blood.py ticket game --why ... -- python parity/Z4/trace_day.py run ...")
    if "-" in str(Path(asked.profiles).resolve()):
        raise SystemExit("The game splits its arguments at hyphens: name a folder without one for --profiles.")
    if bool(asked.other_save) != (asked.load_after is not None) or asked.other_save and not 0 < asked.load_after < asked.hours:
        raise SystemExit("--other-save and --load-after belong together, and the load comes before --hours are over.")
    if asked.until and (asked.scout or asked.other_save):
        raise SystemExit("--until traces day after day: it goes with neither --scout nor --other-save.")
    if asked.stack and not (asked.allowed or "").strip():
        raise SystemExit("--stack needs --allowed 'WHO, WHEN': the user allows game tests with plain saves only.")
    if asked.other_save:
        asked.other_save = str(Path(asked.other_save).resolve())
    if gone := [name for name in NEEDS if not (Path(asked.programs) / name).is_file()]:
        raise SystemExit(f"{asked.programs} has no {', '.join(gone)}")
    run = Traces(asked)
    try:
        run.play_all(None)
    except (Exception, KeyboardInterrupt) as why:
        run.bad += 1
        run.say(f"STOP {f'after {asked.limit} minutes everything we started was ended' if run.late else why if isinstance(why, Stop) else repr(why)} (in: {run.doing})")
    finally:
        run.watchdog.cancel()
        run.over.set()
        run.end()
    shown = f" NOT SHOWN: {'; '.join(run.not_shown)}." if run.not_shown else ""
    run.say(f"{'FAILED' if run.bad else 'DONE'}: {run.bad} not as they must be.{shown} {run.out}")
    return not run.bad


def main(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    played = parser.add_subparsers(dest="verb", required=True).add_parser("run")
    for name in ("--out", "--runs", "--programs", "--game", "--save", "--profiles"):
        played.add_argument(name, required=True)
    played.add_argument("--hours", type=int, default=25, help="hours to play: 25 hold each hour of a day and the midnight between")
    played.add_argument("--speed", type=int, default=2, choices=range(5), help="the game's speed, 0 to 4; the first trace had 2")
    played.add_argument("--limit", type=float, default=60, help="minutes after which everything is ended")
    played.add_argument("--room", type=float, default=40, help="GiB of disk that must be free where the trace goes")
    played.add_argument("--begin", help="the day to begin with; without it the hour of the save")
    played.add_argument("--scout", action="store_true", help="no trace, only when what happened: give it --speed 4 and many hours")
    played.add_argument("--until", choices=sorted(UNTIL), help="trace day after day until one holds this, and keep that day and the one before")
    played.add_argument("--days", type=int, default=40, help="with --until: so many days at most")
    played.add_argument("--other-save", help="another save, loaded over the campaign while the recorder traces")
    played.add_argument("--load-after", type=int, help="so many hours are traced before that load; the rest of --hours comes behind it")
    played.add_argument("--clicks", help="a file with the points to click for the load, as in game.py; without it somebody at the desk loads the save")
    played.add_argument("--stack", help="a folder with dlc_load.json and mod/*.mod, laid into the user folder of the run")
    played.add_argument("--allowed", help="who allowed a run with mods, and when")
    return 0 if play(parser.parse_args(words)) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
