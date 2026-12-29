"""The finished writer against a game of our own, and today's app as the one who has to read it.

    python parity/Z4/run.py written             builds, plays and judges
    python parity/Z4/run.py written judge DIR   only judges what lies in DIR (`runs/written` of an earlier run)
    python parity/Z4/run.py whole [again] [content]  only what is recorded when the game runs with other DLC and mods than the recorder expects; `again` builds nothing
    python parity/Z4/run.py whole               the same scenarios with the real reader in place of `dll/hours`: every unit of the collector, over a game that has only a clock and countries
    python parity/Z4/run.py written broken      spoils what was written, one thing at a time, and sees that each is noticed

The DLL is that of the other scenarios, but for two folders: `spool` is the one that ships, and `dll/hours` reads the made-up world as rows of the
recording's own tables. The game (`host/written.cpp`) is recorded three times: the recorder's program is killed and another one ends the
recording; a second recording begins while the game stands still, goes over a loaded save and into another campaign; the third is
still running when the game is killed. The first two are finished by today's app (RUST_CLI, `dev finalize`) as soon as they are over.

The game writes down what every country and fort had in every hour. Each hour is held against that three times: in our journal and in our
spool, read by our own readers, and in the recording that today's app has made. A second scenario (`written-late`) holds three hours up, and the spool and the
journal have to name them and no others; today's app doesn't know that record, so it is not asked there. In `written-doubt` an hour is read in the middle of a change: spool and journal tell it from one that is only late, and so does the recording that our own recorder makes, which today's app opens as any other. In a third (`written-trap`) the reader traps while seven hours wait
to be written, and taking what the players did traps as well from then on: each of the seven is written all the same. In `written-disk` the disk refuses one of eight hours that wait, and then everything for 40, and in `written-unread` nobody can read three hours behind a load and three at the end: each lost hour is named by its load and its clock, and no other is lost; the same in `written-cut`, where the reader stands still and the game goes on without it, once behind a load; behind two loads the last hour that couldn't be read is read at the second try, and is late and not missing. In `written-again` the disk refuses the first hour behind a restart in a paused game, and nobody reads the last two. In three more (`written-queue`, `written-said`,
`written-writer`) a trap spoils one of the values that the writer lives on: the DLL leaves the game with every file closed, what it counted as written is there, and the same game is recorded again. In four more one request for memory is refused (`refused`, `refused-asked`, `refused-slow`), or the thread that answers the recorder traps in the list of the hours that wait (`question-spoils`). Today's app runs with folders of its own, never the user's.
"""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

ROWS, FORTS, FIRST_FORT = 300, 70, 1001
CAMPAIGNS = ("21b7cc84-3028-4f65-8e0d-adf2f37ca1a6", "7a0c5f52-94c5-4a53-9a52-3a1b54fd9c10")
SESSIONS = ("session", "session-2", "session-3")
KILLED = 9


class Truth:
    """What the game had: for each hour the least and the most of every stock, and every level that a fort had in it."""

    def __init__(self, path):
        self.hours = {}
        for line in path.read_text(encoding="utf-8").splitlines():
            words = line.split(" ")
            key = int(words[0]), int(words[1]), int(words[2])
            stocks = [tuple(map(int, word.split(","))) for word in words[3:3 + ROWS]]
            forts = [set(map(int, word.split("/"))) for word in words[3 + ROWS:]]
            if key in self.hours:
                before = self.hours[key]
                stocks = [(min(a[0], b[0]), max(a[1], b[1])) for a, b in zip(before[0], stocks)]
                forts = [a | b for a, b in zip(before[1], forts)]
            self.hours[key] = stocks, forts

    def wrong(self, key, rows):
        """What is wrong with the rows of an hour, or nothing."""
        if key not in self.hours:
            return f"the game never had the hour {key}"
        stocks, forts = self.hours[key]
        if sorted(rows) != [*range(1, ROWS + 1), *range(FIRST_FORT, FIRST_FORT + FORTS)]:
            return f"{key} has {len(rows)} rows"
        for number, (power, command) in rows.items():
            if power != -command:
                return f"{key}: row {number} is torn: {power} and {command}"
            if number >= FIRST_FORT:
                if power not in forts[number - FIRST_FORT]:
                    return f"{key}: fort {number - FIRST_FORT} had {sorted(forts[number - FIRST_FORT])}, told {power}"
            elif not stocks[number - 1][0] <= power <= stocks[number - 1][1]:
                return f"{key}: country {number - 1} had {stocks[number - 1]}, told {power}"
        return None


def hours_of(text):
    """The lines `hour ..` of parity_z4: ((branch, hour), signal, rows)."""
    for line in text.splitlines():
        if line.startswith("hour "):
            head, *rows = line.split(" | ")
            _, _, branch, hour, signal = head.split(" ")
            yield (branch, int(hour)), int(signal), {int(n, 0): (int(p), int(c)) for n, p, c in (row.split(" ") for row in rows)}


def told(program, *words, env=None):
    done = subprocess.run([str(program), *map(str, words)], capture_output=True, text=True, encoding="utf-8", timeout=600, env=env)
    if done.returncode:
        raise SystemExit(f"parity_z4 {words[0]} {words[1]}: {done.stderr.strip()}")
    return done.stdout


class Judge:
    def __init__(self, folder, program, env=None, is_whole=False):
        """`is_whole`: no hour of this game may be missing."""
        self.is_whole = is_whole
        self.folder, self.program, self.env, self.good, self.lines = folder, program, env, True, []
        self.truth = Truth(folder / "truth.txt")
        # By campaign: what our journals hold, by branch and hour.
        self.journal = {}

    def says(self, ok, what):
        self.good &= bool(ok)
        self.lines.append(f"{'PASS' if ok else 'FAIL'} {what}")

    def place(self, name):
        """The session as we left it: today's app takes one away once it has finished it, so the game keeps a copy."""
        kept = self.folder / "kept" / name
        return kept if kept.is_dir() else self.folder / name

    def session(self, name, unread=()):
        """`unread`: campaigns of which only the clock was read. They have a place and no hour, and who asks judges their gaps."""
        for number, campaign in enumerate(CAMPAIGNS):
            place = self.place(name) / campaign
            if not place.is_dir() or number in unread:
                continue
            journal, spool = (told(self.program, verb, place, env=self.env) for verb in ("journal", "spool"))
            read = {}
            twice, wrong = 0, []
            for key, signal, rows in hours_of(journal):
                twice += key in read
                read[key] = signal, rows
                if fault := self.truth.wrong((signal, number, key[1]), rows):
                    wrong.append(fault)
            self.says(read and not wrong and not twice, f"{name}, campaign {number + 1}: {len(read)} hours of {ROWS + FORTS} rows in our journal are what the game had{'; ' + wrong[0] if wrong else ''}{f'; {twice} stand there twice' if twice else ''}")
            spooled = {key: (signal, rows) for key, signal, rows in hours_of(spool)}
            self.says(spooled == read, f"{name}, campaign {number + 1}: our spool holds the same {len(spooled)} hours")
            self.whole(name, number, read, spool)
            for source, text in (("journal", journal), ("spool", spool)):
                damage = next((line for line in text.splitlines() if line.startswith(("damage", "stopped", "unknown"))), None)
                self.says(not damage, f"{name}, campaign {number + 1}: intact {source}{': ' + damage if damage else ''}")
            held = self.journal.setdefault(campaign, {})
            again = [key for key in read if key in held]
            missing = [line for line in spool.splitlines() if line.startswith("gap ")]
            if self.is_whole:
                self.says(not missing, f"{name}, campaign {number + 1}: nothing is told as missing{': ' + missing[0] if missing else ''}")
            self.says(not again, f"{name}, campaign {number + 1}: no hour that an earlier recording has is written again{': ' + str(again[:3]) if again else ''}")
            held.update(read)

    def whole(self, name, number, read, spool):
        """Between the first and the last hour of a load each hour is there, or the spool says that it is missing."""
        gaps = {(words[2], hour) for words in (line.split(" ") for line in spool.splitlines() if line.startswith("gap ")) for hour in range(int(words[3]), int(words[4]) + 1)}
        silent, branches, loads = [], {}, {branch: signal for (branch, _), (signal, _) in read.items()}
        # An hour that is missing on one branch and there on another of the same load, and a branch that nothing was recorded on.
        there = {(signal, hour) for (_, hour), (signal, _) in read.items()}
        both, empty = sorted(gap for gap in gaps if (loads.get(gap[0]), gap[1]) in there), sorted({branch for branch, _ in gaps} - set(loads))
        self.says(not both and not empty, f"{name}, campaign {number + 1}: no hour is both missing and there, and no branch has only missing ones{f': {both[:3]}, branches {empty}' if both or empty else ''}")
        for (branch, hour), (signal, _) in read.items():
            branches.setdefault(signal, {}).setdefault(branch, []).append(hour)
        for signal, found in branches.items():
            for branch, hours in found.items():
                silent += [hour for hour in range(min(hours), max(hours) + 1) if hour not in hours and (branch, hour) not in gaps]
        self.says(not silent and all(len(found) == 1 for found in branches.values()), f"{name}, campaign {number + 1}: {len(branches)} loads are {len(branches)} branches, and no hour is missing in silence ({len(gaps)} are told as missing){': ' + str(silent[:5]) if silent else ''}")

    def recordings(self, finished=True):
        """Every journal hour given to today's app must appear in its recordings."""
        made = {}
        for path in sorted((self.folder / "replays").glob("*.battleplan")):
            text = told(self.program, "recording", path, env=self.env)
            hours = {key: (signal, rows) for key, signal, rows in hours_of(text)}
            owners = [campaign for campaign, held in self.journal.items() if hours and hours.keys() <= held.keys() and all(held[key] == value for key, value in hours.items())]
            self.says(len(owners) == 1, f"{path.name}: {len(hours)} hours that today's app read from our journals have the values that we wrote")
            for campaign in owners:
                made.setdefault(campaign, set()).update(hours)
        self.says(bool(made), "today's app published a recording with journal hours")
        for campaign, held in self.journal.items():
            missing = sorted(held.keys() - made.get(campaign, set()))
            wanted = missing if finished else [key for key in missing if not self.is_of_the_killed(campaign, key)]
            count = len(held) - len(missing) + len(wanted)
            self.says(not wanted, f"campaign {CAMPAIGNS.index(campaign) + 1}: every one of the {count} hours is in the recording{': not ' + str(wanted[:3]) if wanted else ''}")
        return made

    def everything(self, finished):
        for name in SESSIONS:
            if self.place(name).is_dir():
                self.session(name)
        self.recordings(finished)
        return self.good

    def is_of_the_killed(self, campaign, key):
        if not hasattr(self, "last"):
            self.last = {(name, found) for name in CAMPAIGNS if (self.place(SESSIONS[2]) / name).is_dir() for found, _, _ in hours_of(told(self.program, "journal", self.place(SESSIONS[2]) / name, env=self.env))}
        return (campaign, key) in self.last


def own_folders(run):
    """Today's app takes its folders from here: `run.apart` names this place for every program of the test."""
    user, data = run.WORK / "user", run.WORK / "user" / "BattlePlan"
    paradox = user / "paradox"
    for folder in (data, paradox / "mod"):
        folder.mkdir(parents=True, exist_ok=True)
    (data / "folders.json").write_text(json.dumps({"version": 1, "user": str(paradox), "recordings": str(user / "recordings")}), encoding="utf-8")


def build(run, flavour):
    work = run.WORK / flavour
    work.mkdir(parents=True, exist_ok=True)
    source, log = run.sources(flavour), run.WORK / f"build-{flavour}.log"
    log.unlink(missing_ok=True)
    run.stage(flavour, source)
    if not run.compile_dll(source, work / "collector.dll", log):
        return run.failed("building the DLL with the finished writer", log)
    return run.build_host() and program_of(run)


def program_of(run):
    """The reader of both sides."""
    program, log = run.WORK / "parity_z4.exe", run.WORK / "build-parity.log"
    log.unlink(missing_ok=True)
    run.join.join(run.TREE / "pkg")
    if run.compiler(["build", "parity_z4.main", "--dev", "-o", str(program)], log, run.TREE):
        return run.failed("building parity_z4", log)
    return True


def play(run, flavour):
    folder = run.WORK / "runs" / flavour
    own_folders(run)
    lines, code = run.play(run.WORK / flavour / "collector.dll", folder, flavour, 900)
    print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
    good = not any(line.startswith("FAIL") for line in lines) and any(line.startswith("PASS") for line in lines)
    return run.says(good and code == KILLED, f"the game was played to the moment at which it was killed ({code})")


def late(run, flavour):
    """The hours that a writer on another thread held up, and no others, are named in front of themselves."""
    folder = run.WORK / "runs" / f"{flavour}-late"
    lines, code = run.play(run.WORK / flavour / "collector.dll", folder, f"{flavour}-late", 300)
    print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
    good = run.says(code == 0 and not any(line.startswith("FAIL") for line in lines) and (folder / "held.txt").is_file(), f"three hours were held up ({code})")
    if not good:
        return False
    held = [int(line) for line in (folder / "held.txt").read_text().split()]
    judged = Judge(folder, run.WORK / "parity_z4.exe", run.apart())
    judged.session(SESSIONS[0])
    for verb in ("spool", "journal"):
        named = [int(line.split(" ")[3]) for line in told(run.WORK / "parity_z4.exe", verb, folder / SESSIONS[0] / CAMPAIGNS[0], env=run.apart()).splitlines() if line.startswith("late ")]
        judged.says(len(held) == 3 and named == held, f"our {verb} names the {len(held)} hours that were read late, and no others: {named}")
    print("\n".join(judged.lines), flush=True)
    return judged.good


def doubt(run, flavour):
    """An hour that is read in the middle of a change is told apart from one that is only late. Then our own recorder makes the recording: it says the same, and today's app opens it."""
    folder = run.WORK / "runs" / f"{flavour}-doubt"
    lines, code = run.play(run.WORK / flavour / "collector.dll", folder, f"{flavour}-doubt", 300)
    print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
    if not run.says(code == 0 and not any(line.startswith("FAIL") for line in lines) and (folder / "half.txt").is_file(), f"an hour ended in the middle of a change ({code})"):
        return False
    half, place = int((folder / "half.txt").read_text()), folder / SESSIONS[0] / CAMPAIGNS[0]
    judged, named = Judge(folder, run.WORK / "parity_z4.exe", run.apart()), {}
    for verb in ("spool", "journal"):
        named[verb] = [line.split(" ")[3:] for line in told(run.WORK / "parity_z4.exe", verb, place, env=run.apart()).splitlines() if line.startswith("late ")]
        judged.says([word for word in named[verb] if word[1] == "half"] == [[str(half), "half"]], f"our {verb} says of hour {half}, and of no other, that it was read in the middle of a change: {named[verb]}")
    made, program = folder / "ours.battleplan", run.WORK / "parity_q5.exe"
    if run.compiler(["build", "parity_q5.main", "--dev", "-o", str(program)], run.WORK / "build-q5.log", run.TREE):
        return run.failed("building parity_q5", run.WORK / "build-q5.log")
    done = subprocess.run([str(program), "encode", str(place), "0", str(made), "bare"], capture_output=True, text=True, encoding="utf-8", timeout=120, env=run.apart())
    said = told(program, "inspect", made, env=run.apart()) if made.is_file() else done.stdout + done.stderr
    found = {kind: {hour for first, last in re.findall(rf"^{kind} branch=\d+ hours=(-?\d+)\.\.=(-?\d+): ", said, re.M) for hour in range(int(first), int(last) + 1)} for kind in ("late", "half_done")}
    wanted = {kind: {int(hour) for hour, word in named["journal"] if word == own} for kind, own in (("late", "newer"), ("half_done", "half"))}
    judged.says(found == wanted, f"`inspect` reads the same hours out of the finished recording: {found}")
    if cli := os.environ.get("RUST_CLI"):
        done = subprocess.run([cli, "dev", "inspect", str(made)], capture_output=True, text=True, encoding="utf-8", timeout=120, env=run.apart())
        judged.says(done.returncode == 0 and "Unreadable" not in done.stdout + done.stderr and re.search(r"^hours=\d+ ", done.stdout, re.M), f"today's app opens it as any other ({done.returncode})")
    else:
        print("NOT RUN today's app opens our recording: RUST_CLI names no command line", flush=True)
    print("\n".join(judged.lines), flush=True)
    return judged.good


def reread(run, twice):
    """The reader after each half done hour must take everything, before the writer can ask for a refresh."""
    scenario = "whole-doubt-disk" if twice else "whole-doubt"
    folder = run.WORK / "runs" / scenario
    lines, code = run.play(run.WORK / "whole" / "collector.dll", folder, scenario, 300)
    print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
    if not run.says(code == 0 and not any(line.startswith("FAIL") for line in lines), f"{scenario} finished ({code})"):
        return False
    before, after = (json.loads((folder / name).read_text(encoding="utf-8")) for name in ("before.json", "after.json"))
    expected = 2 if twice else 1
    count = after["capture"]["hours_half_done"]
    good = run.says(count == expected, f"{count} of {expected} hours caught in the middle of a change")
    prior, now = (status["reading"]["whole"] for status in (before, after))
    read, why = run.whole_game.refresh_judged(prior, now)
    good &= run.says(read and now["hours"] - prior["hours"] == expected, why)
    place = folder / SESSIONS[0] / CAMPAIGNS[0]
    kept = int((folder / "half.txt").read_text()) + int(twice)
    for verb in ("spool", "journal"):
        lines = told(run.WORK / "parity_z4.exe", verb, place, env=run.apart()).splitlines()
        found = [int(line.split()[3]) for line in lines if line.startswith("late ") and line.endswith(" half")]
        good &= run.says(found == [kept], f"{verb} marks just the surviving hour {kept}: {found}")
    return good


CONTENTS = {"": "verified", "-told": "partial", "-order": "partial", "-other": "unverified", "-gone": "unverified"}


def contents(run):
    """The game runs with other DLC and mods than the recorder expects, in another order, or nobody can read with which: every hour is recorded, and the finished recording says so."""
    program, good = run.WORK / "parity_q5.exe", True
    if run.compiler(["build", "parity_q5.main", "--dev", "-o", str(program)], run.WORK / "build-q5.log", run.TREE):
        return run.failed("building parity_q5", run.WORK / "build-q5.log")
    for what, state in CONTENTS.items():
        folder = run.WORK / "runs" / f"whole-content{what}"
        lines, code = run.play(run.WORK / "whole" / "collector.dll", folder, f"whole-content{what}", 300)
        print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
        if not run.says(code == 0 and not any(line.startswith("FAIL") for line in lines), f"content{what}: it is recorded ({code})"):
            good = False
            continue
        judged = Judge(folder, run.WORK / "parity_z4.exe", run.apart(), True)
        judged.session(SESSIONS[0])
        made = folder / "ours.battleplan"
        done = subprocess.run([str(program), "encode", str(folder / SESSIONS[0] / CAMPAIGNS[0]), "0", str(made), "bare"], capture_output=True, text=True, encoding="utf-8", timeout=120, env=run.apart())
        said = told(program, "inspect", made, env=run.apart()) if made.is_file() else done.stdout + done.stderr
        found = re.findall(r"verification=(\w+)", said)
        judged.says(found and set(found) == {state}, f"content{what}: the recording says {state}: {found or said[-300:]}")
        if cli := os.environ.get("RUST_CLI"):
            done = subprocess.run([cli, "dev", "inspect", str(made)], capture_output=True, text=True, encoding="utf-8", timeout=120, env=run.apart())
            judged.says(done.returncode == 0 and re.search(r"^hours=\d+ ", done.stdout, re.M), f"content{what}: today's app opens it ({done.returncode})")
        print("\n".join(judged.lines), flush=True)
        good &= judged.good
    return good


def trapped(run):
    """What was read before a trap is written, whatever else traps."""
    folder = run.WORK / "runs" / "written-trap"
    lines, code = run.play(run.WORK / "written" / "collector.dll", folder, "written-trap", 300)
    print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
    if not run.says(code == 0 and not any(line.startswith("FAIL") for line in lines) and (folder / "read.txt").is_file(), f"the reader trapped while hours waited to be written ({code})"):
        return False
    last = int((folder / "read.txt").read_text())
    judged = Judge(folder, run.WORK / "parity_z4.exe", run.apart())
    judged.session(SESSIONS[0])
    hours = sorted(hour for held in judged.journal.values() for _, hour in held)
    judged.says(len(hours) >= 10 and hours == [*range(last - len(hours) + 1, last + 1)], f"all {len(hours)} hours that were read are written, up to {last}: {hours[-3:]}")
    print("\n".join(judged.lines), flush=True)
    return judged.good


def lossy(run):
    """What a disk refused, and what nobody could read behind a load and at the end: those hours are missing by their clocks, and no others."""
    good = True
    refused, unread = "spool write failed", "collector queue overflow"
    for what, at, reasons in (("disk", 0, {refused}), ("unread", 0, {unread}), ("cut", 0, {unread}), ("again", 1, {refused, unread})):
        folder = run.WORK / "runs" / f"written-{what}"
        own_folders(run)
        lines, code = run.play(run.WORK / "written" / "collector.dll", folder, f"written-{what}", 300)
        print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
        if not run.says(code == 0 and not any(line.startswith("FAIL") for line in lines) and (folder / "lost.txt").is_file(), f"hours were lost, {what} ({code})"):
            good = False
            continue
        lost, late = (sorted(tuple(map(int, line.split())) for line in path.read_text().splitlines()) if (path := folder / f"{name}.txt").is_file() else [] for name in ("lost", "late"))
        judged = Judge(folder, run.WORK / "parity_z4.exe", run.apart())
        for name in SESSIONS[:at + 1]:
            judged.session(name)
        if what != "unread":
            judged.recordings()
        spool = told(run.WORK / "parity_z4.exe", "spool", judged.place(SESSIONS[at]) / CAMPAIGNS[0], env=run.apart())
        loads = {branch: signal for (branch, _), signal, _ in hours_of(spool)}
        gaps = [line.split(" ", 5) for line in spool.splitlines() if line.startswith("gap ")]
        named = sorted((loads.get(gap[2], -1), hour) for gap in gaps for hour in range(int(gap[3]), int(gap[4]) + 1))
        judged.says(named == lost and {gap[5] for gap in gaps} == reasons, f"the {len(lost)} lost hours are missing by their loads and clocks, and no others: {named[:3]} .. {named[-3:]}")
        if what in ("unread", "cut"):
            held = sorted((loads.get(words[2], -1), int(words[3])) for words in (line.split(" ") for line in spool.splitlines() if line.startswith("late ")))
            judged.says(len(late) == {"unread": 2, "cut": 3}[what] and held == late, f"the {len(late)} hours that were read at the second try are there and late, and no others: {held}")
        print("\n".join(judged.lines), flush=True)
        good &= judged.good
    return good


def left_unread(run):
    """With the real reader: an hour of which only the clock was read is missing by its clock, in the campaign whose clock it was, and the hour behind it is whole. Tables that the writer refuses cost that hour of theirs and no more."""
    good = True
    for what in ("unread", "world", "refused", "pressure", "allocation", "cut", "trap", "trap-told", "trap-errand", "trap-daily"):
        folder = run.WORK / "runs" / f"whole-{what}"
        own_folders(run)
        lines, code = run.play(run.WORK / "whole" / "collector.dll", folder, f"whole-{what}", 300)
        print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
        if not run.says(code == 0 and not any(line.startswith("FAIL") for line in lines) and (folder / "lost.txt").is_file(), f"the reader or the writer had something wrong, {what} ({code})"):
            good = False
            continue
        lost = [int(line.split()[1]) for line in (folder / "lost.txt").read_text().splitlines()]
        judged = Judge(folder, run.WORK / "parity_z4.exe", run.apart())
        judged.session(SESSIONS[0], unread=(1,) if what == "world" else ())
        if what in ("pressure", "allocation"):
            hours = sorted(hour for _, hour in judged.journal.get(CAMPAIGNS[0], {}))
            judged.says(len(lost) == 1 and hours[-682:] == list(range(lost[0] + 1, lost[0] + 683)), "the next 682 hours are all there")
        missing = {}
        for number, campaign in enumerate(CAMPAIGNS):
            if (place := judged.place(SESSIONS[0]) / campaign).is_dir():
                gaps = [line.split(" ", 5) for line in told(run.WORK / "parity_z4.exe", "spool", place, env=run.apart()).splitlines() if line.startswith("gap ")]
                missing[number] = [hour for gap in gaps for hour in range(int(gap[3]), int(gap[4]) + 1)]
        wanted = {0: [], 1: lost} if what == "world" else {0: lost}
        judged.says(missing == wanted, f"the {len(lost)} lost hours stand in the campaign whose clock was read, and nowhere else: {missing}")
        print("\n".join(judged.lines), flush=True)
        good &= judged.good
    # The game itself holds these against the status: they end by a trap, or are many recordings.
    for what in ("errand-again", "daily-again", "trap-inner"):
        own_folders(run)
        lines, code = run.play(run.WORK / "whole" / "collector.dll", run.WORK / "runs" / f"whole-{what}", f"whole-{what}", 300)
        print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
        good &= run.says(code == 0 and not any(line.startswith("FAIL") for line in lines), f"a trap costs its hour, and one at every hour ends the recording, {what} ({code})")
    return good


def poisoned(run):
    """A trap in what the writer lives on costs the hours behind it, by count, and nothing else."""
    good = True
    for what in ("queue", "said", "writer"):
        folder = run.WORK / "runs" / f"written-{what}"
        own_folders(run)
        lines, code = run.play(run.WORK / "written" / "collector.dll", folder, f"written-{what}", 300)
        print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
        if not run.says(code == 0 and not any(line.startswith("FAIL") for line in lines) and (folder / "count.txt").is_file(), f"a trap spoilt the writer's {what} ({code})"):
            good = False
            continue
        judged = Judge(folder, run.WORK / "parity_z4.exe", run.apart())
        judged.session(SESSIONS[0])
        written, counted = sum(map(len, judged.journal.values())), int((folder / "count.txt").read_text())
        judged.says(written == counted + 1, f"{written} hours are in the journal: the one at which the game stood, and the {counted} that the status had counted")
        judged.session(SESSIONS[1])
        judged.recordings()
        print("\n".join(judged.lines), flush=True)
        good &= judged.good
    return good


def refused(run):
    """With the finished writer: one request for memory is refused in a paused game, also just when the recorder asks something."""
    good = True
    for what in ("refused", "refused-asked", "refused-slow", "question-spoils", "look-loans"):
        own_folders(run)
        lines, code = run.play(run.WORK / "written" / "collector.dll", run.WORK / "runs" / f"written-{what}", what, 300)
        print("\n".join(line for line in lines if not line.startswith("END")), flush=True)
        good &= run.says(code == 0 and not any(line.startswith("FAIL") for line in lines), f"no trap passes in silence, {what} ({code})")
    return good


def judge(run, folder, finished=False):
    judged = Judge(folder, run.WORK / "parity_z4.exe", run.apart(), True)
    good = judged.everything(finished)
    print("\n".join(judged.lines), flush=True)
    return good


def swap(path, at, by):
    data = bytearray(path.read_bytes())
    data[at] ^= by
    path.write_bytes(data)


def broken(run):
    """Each copy of the run has one thing wrong, and the judge has to say so."""
    whole, work = run.WORK / "runs" / "written", run.WORK / "written" / "broken"

    def a_value(folder):
        text = (folder / "truth.txt").read_text(encoding="utf-8").splitlines()
        words = text[20].split(" ")
        least, most = words[10].split(",")
        words[10] = f"{int(most) + 1},{int(most) + 1}"
        (folder / "truth.txt").write_text("\n".join([*text[:20], " ".join(words), *text[21:]]) + "\n", encoding="utf-8")

    def another_hour(folder):
        text = (folder / "truth.txt").read_text(encoding="utf-8").splitlines()
        del text[15]
        (folder / "truth.txt").write_text("\n".join(text) + "\n", encoding="utf-8")

    def a_journal(folder):
        path = sorted((folder / "kept" / SESSIONS[1] / CAMPAIGNS[0]).glob("columnar.*.h4j"))[0]
        swap(path, path.stat().st_size // 2, 4)

    def a_spool(folder):
        path = sorted((folder / "kept" / SESSIONS[0] / CAMPAIGNS[0]).glob("spool.*.h4s"))[0]
        swap(path, path.stat().st_size // 2, 4)

    def a_recording(folder):
        for path in (folder / "replays").glob("*.battleplan"):
            path.unlink()

    def one_campaign_missing(folder):
        next((folder / "replays").glob("*.battleplan")).unlink()

    if not judge(run, whole):
        return run.says(False, "the unmodified recording failed")
    if len(list((whole / "replays").glob("*.battleplan"))) < 2:
        return run.says(False, "the partial publication control needs both campaigns")
    controls = (
        (a_value, "country 7 had"),
        (another_hour, "the game never had the hour"),
        (a_journal, "session-2, campaign 1: intact journal: damage"),
        (a_spool, "session, campaign 1: intact spool: damage"),
        (a_recording, "today's app published a recording with journal hours"),
        (one_campaign_missing, "hours is in the recording: not"),
    )
    good = True
    for spoil, expected in controls:
        shutil.rmtree(work, ignore_errors=True)
        shutil.copytree(whole, work)
        spoil(work)
        judged = Judge(work, run.WORK / "parity_z4.exe", run.apart())
        if spoil is one_campaign_missing:
            # The disk and cut scenarios ask about just the finalized sessions.
            for name in SESSIONS[:2]:
                judged.session(name)
            judged.recordings()
        else:
            judged.everything(False)
        failures = [line[5:] for line in judged.lines if line.startswith("FAIL ")]
        noticed = next((line for line in failures if expected in line), None)
        detail = noticed or f"expected {expected!r}, got {failures[:1]}"
        good &= run.says(noticed is not None, f"control {spoil.__name__}: {detail}")
    shutil.rmtree(work, ignore_errors=True)
    return good


def main(run, words, flavour="written"):
    if words[:1] == ["judge"]:
        return judge(run, Path(words[1]) if len(words) > 1 else run.WORK / "runs" / flavour, "finished" in words)
    if words[:1] == ["broken"]:
        return broken(run)
    if words[:1] != ["again"] and not build(run, flavour):
        return False
    if words[-1:] == ["content"]:
        return contents(run)
    good = play(run, flavour) & judge(run, run.WORK / "runs" / flavour) & late(run, flavour)
    if flavour == "whole":
        return good & left_unread(run) & contents(run) & reread(run, False) & reread(run, True)
    return good & doubt(run, flavour) & trapped(run) & lossy(run) & poisoned(run) & refused(run)
