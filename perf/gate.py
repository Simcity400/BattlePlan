"""Makes the table of the speed gate with one command: the 59 rows of perf/operations.toml, for the Rust app and ours (Python 3.11+).

    python perf/gate.py --rust EXE --blood EXE --recording FILE --game DIR --user DIR --out DIR [--rows NAME ..] [--processes NAME ..]
                        [--blood-recording FILE] [--runs 3] [--starts N] [--chip NAME] [--eight-cores] [--no-old] [--pictures] [--plan] [--said]
                        [--free SNAPSHOT --free-game DIR --free-user DIR]
    python perf/gate.py --table --rust EXE --blood EXE --out DIR

EXE is the app as it is released; both are started as `EXE dev pace --recording FILE --data NEW --game DIR --user DIR --size WxH`
(pkg/gate, and the same loop on the branch blood/T4-reference of the Rust app). It has to run when nobody else times, with the card:

    python tools/blood.py ticket timing,card -- python perf/gate.py ..

What it does, all of the timing with `pace.together` and `judge`, and none by itself:
    said         before anything is timed, every input once in both apps, whose answers have to be equal (`gate.Said`: texts, values,
                 places, hour and camera). A row in which they aren't is not timed, for its runs would count for nothing. With --said
                 nothing else is done, and the exit code is 4 where answers differ. The same EXE twice shows whether an app answers
                 alike in two processes, without which no run of it counts. Each input is asked in a quick round first, as it is timed: an
                 app that calls that picture the exact one and says something else when it has all the time it wants is told so
    four cores   `--runs` runs at different times, the last of them with the processor's cache emptied before each round. These judge
    eight cores  with --eight-cores one run and no other, only told: once, when all else is made, of the ten rows with rounds of their own
                 that a user waits for longest by the baseline (lead, 25 December, 19:19)
    the chip     with --chip NAME one run more on the graphics card inside the processor, only told (WGPU_ADAPTER_NAME)
    free         with --free SNAPSHOT three runs of `chain --row --wall` on a machine of its own (alone.py), one with the cache
                 emptied, for the four with a goal in milliseconds. The app draws nothing there (`--without-card`). SNAPSHOT has
                 Python, Wine 9 and the game's two folders, whose places there are --free-game and --free-user
    old          tools/check-desktop-perf.py over each app, unchanged, three trials. Its figure stands beside ours and judges nothing.
                 It only takes the recording that its baseline was measured on
    pictures     with --pictures each input once in both apps, not timed, and how many pixels of the two pictures differ. Where an app
                 leaves the texts of its answer beside the picture, the first that differs is printed
Where operations.toml has beside_inputs, because the row is timed as wrongly as its baseline, that is timed the same way as operation
100 + the row's number, and stands in the line below the row. `--rows "NAME beside"` asks for it alone.

ROWS SHARE THEIR PROCESSES where they need no fresh one (`process` in operations.toml, for both apps alike): the recording is opened once
in a start and not once for each row, and what only proves the method, the control and the work added to Rust, is done in one pair of
four. Rows that differ only in what
is taken of the same rounds are judged on one run (`rounds_of`). `--processes NAME ..` makes the runs of some of these groups alone, on
another day or another machine: only pairs are compared, so the raw files of all of them may be put into one folder afterwards. `--plan`
prints the groups and how long each takes, worked out from the Rust app's committed baseline, and makes nothing. When a row ends a
program, the rows that shared it are made one by one. A run that counts for nothing because it is too short for what the neighbours do
is left out by hand and made again with more `--starts`.

EVERY PROCESS HAS A DATA FOLDER OF ITS OWN (`fresh_folder`). Ours is new and empty but for perf/desktop-pages.json as its saved pages: no
saved picture of the map, no pipelines of the last run, no settings, and never anything of a recording, because it keeps nothing of one.
The Rust app keeps an index of each recording on the disk. That is its ordinary state (lead, 25 December, 18:39), so its processes begin
with a copy of a folder in which it has opened this recording once, made by `rust_data`, and only the opening that asks for a first one
begins without. map_load_repeat begins in the folder that a process with map_load_cold has left.

The three drags of decision 11 have to stay below 4 ms at the 95th percentile, with the exact hour in every frame: right after an
opening (map_drag_cold_p50 beside), later (map_drag_warm_p50), and in the export preview. In all rounds, in the first turn after a
start, in the very first round.

Runs that are there already are not made again, so a pass that was broken off goes on where it was. A new program (by its SHA-256) begins
anew. DIR holds a folder for the two programs with one raw file a row and run, table.md and table.json.

Exit code: 0 when all rows asked for are met, 4 when one is not, 3 when one stays open.
"""
import argparse
from dataclasses import asdict, dataclass, field, replace
import itertools
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import pace
import pace_judge
from pace_judge import BESIDE_IT, COUNTS, FOR_NOTHING, GATE_ROWS, NOT_MET, Failed, Run, beside, judge, median, operations, put_together, row_named, spans, tell
from pace_program import Program

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
PAGES = HERE / "desktop-pages.json"
SIZE = "1920x1080"
COLUMNS = ("row", "unit", "goal ms", "Rust ms", "Blood ms", "at most", "times", "Rust 8 cores", "Blood 8 cores", "Rust chip", "Blood chip", "old Rust", "old Blood", "MiB Rust", "MiB Blood", "card Rust", "card Blood", "exact", "verdict")
"""`Rust ms`, `Blood ms`: the chain on four cores, at the row's own percentile, in the worst run. `at most`: the upper end of Blood's
interval. `times`: how many times as fast, by the end of the interval that is worse for Blood. `MiB`: the most that a program held of
its own, `card` of the card's memory. `exact`: the share of Rust's rounds that showed the hour that was asked for; Blood's have to in all.
`verdict`: met, not met or open, with the reason in the lines below the table."""
NEW_FOLDER = "{data}"
"""Stands in a command where each process gets a folder of its own."""
OPENING, AFTER_OPENING = "recording_first_open", "map_drag_cold_p50" + BESIDE_IT
FIRST_OPENING, NEXT_MAP = "opening", "next-map"
"""Processes that begin in another folder than the rest: empty for Rust too, and the one that a first map has left."""
FIRST_MAP, ANY_PAGE = "map_load_cold", "dashboard_page_switch_warm"
STARTS, LEAST = {"four": 8, "emptied": 12}, 5
SLOW = ("opening", "after-opening", "first-map", "next-map", "page-storm", "map-storm", "used-map", "first-seconds")
"""The programs are started so often in a run. An interval takes five starts at least, which are enough where a start holds minutes of a row
(SLOW) and where a run is only told. More read the added work back better: Z8 took twelve, and twenty with the cache emptied. That made a
pass of a week; `--starts` asks for them where a run turns out to count for nothing."""
A_ROW_S, LONG_MS, MANY = 1.5, 1000, 20
"""A row takes so long of a start, and four pairs or all of its inputs at least. One that takes Rust a second and more is done once by
Rust where ours does it many times."""
BESIDE_A_GOAL = {OPENING: (1, 10), AFTER_OPENING: (6, 12)}
"""Rows in which Rust opens the recording in every round: how many Rust does in its one turn of a start, and ours in each turn. They are
judged by a goal of their own and not by Rust's length."""
FORGOTTEN = ("settings.json", "campaign-notes.json")
"""What the Rust app has written about its user when it ends: where the campaign stood, among other things."""
PROOF_EVERY = 4
LONGEST = 10
"""Of so many rows the eight-core run is made."""
OPENS_S, OUTSIDE_S = 15.0, 0.15
"""For `--plan`: how long three programs take to start and to open the recording, one after the other, and how long a round of the Rust app takes
outside of its clock, the scenes that lead to it above all. Seen on 25 December 2026 on a computer so full that the clocks went eight times as
long as in the baseline: 1.2 s a round at the median of all rows, 5 s for three openings. An eighth of the first is taken here."""
FREE_RUNS = 3
A_TURN = 20


@dataclass(frozen=True)
class Planned:
    """A run on this computer: of which rows, in which processes they share, and what for (`four`, `emptied`, `eight`, `chip`), the
    how manieth of its kind."""
    process: str
    purpose: str
    at: int
    rows: tuple[str, ...]


@dataclass
class Line:
    """A row of the table. What was not measured is None and is printed as a dash, never as 0."""
    row: str
    unit: str
    figures: dict[str, float | None] = field(default_factory=dict)
    verdict: str = "open"
    reasons: list[str] = field(default_factory=list)


def within_the_app(path, exe):
    """A path as the app has to be told it: a Windows program under Wine sees the machine's own files on drive Z."""
    said = Path(path).as_posix() if os.name == "nt" else str(path)
    return f"Z:{said}" if os.name != "nt" and str(exe).lower().endswith(".exe") and said.startswith("/") else said


def command_of(exe, recording, game, user, *more):
    """How an app is started, as pace.py takes commands. The recording is named as it lies here, because pace.py hashes it."""
    words = [Path(exe).as_posix(), "dev", "pace", "--recording", Path(recording).as_posix(), "--data", NEW_FOLDER, "--game", within_the_app(game, exe), "--user", within_the_app(user, exe), "--size", SIZE, *more]
    return " ".join(f'"{word}"' for word in words)


def app_command(options, side, *more):
    recording = options.blood_recording if side == "blood" and options.blood_recording else options.recording
    return command_of(getattr(options, side), recording, options.game, options.user, *more)


def own_folder(folder, exe):
    """Where an app keeps its files below its data folder."""
    return folder / ("BattlePlan" if os.name == "nt" or str(exe).lower().endswith(".exe") else "battleplan")


def fresh_folder(within, exe, pages=PAGES, left_by=None):
    """A new data folder for one process, with the gate's pages as its saved ones, where both apps look for them. `left_by`: the folder of
    a process that has ended, of which it is a copy. Deleted again when the process has ended."""
    folder = Path(tempfile.mkdtemp(prefix="data-", dir=within))
    if left_by:
        shutil.copytree(left_by, folder, dirs_exist_ok=True)
        return folder
    app = own_folder(folder, exe)
    app.mkdir()
    shutil.copy2(pages, app / "pages.json")
    return folder


class Fresh(Program):
    """A program with a data folder of its own, which goes with it. `process` is what it is started for, `kept` the folder that an app
    begins with a copy of, by its program: an app that is not in it begins with an empty one."""
    left = {}
    """The folder that a process with the first map has left, by the command that it was started with."""

    def __init__(self, command, threads, within, process="", kept=None):
        self.within, self.process_name, self.kept, self.folder = within, process, kept or {}, None
        super().__init__(command, threads)

    def start(self, words, threads):
        exe = words[words[0] == "wine"]
        begins = self.left_by(words, threads) if self.process_name == NEXT_MAP else None if self.process_name == FIRST_OPENING else self.kept.get(exe)
        self.folder = fresh_folder(self.within, exe, left_by=begins)
        super().start([word.replace(NEW_FOLDER, within_the_app(self.folder, exe)) for word in words], threads)

    def left_by(self, words, threads):
        key = tuple(words)
        if key not in self.left:
            self.left[key] = left_behind(Fresh(words, threads, self.within, "first-map", self.kept), FIRST_MAP)
        return self.left[key]

    def leave(self):
        """Ends it and lets its folder be."""
        super().end()

    def end(self):
        super().end()
        shutil.rmtree(self.folder, ignore_errors=True)


def left_behind(program, row):
    """The folder of a program that has done this row once and has ended."""
    try:
        program.ready()
        program.turn(row_named(row)["number"], 0, 0, 1)
    except Failed:
        program.end()
        raise
    program.leave()
    return program.folder


def rust_data(options):
    """The folder that Rust's processes begin with a copy of, by its program: it has opened this recording once, until nothing was left to
    work out, so its index is there, and has shown a page and no map. Made once for a program; the first opening takes 85 s."""
    kept, exe = held_at(options) / "rust-data", Path(options.rust).as_posix()
    meta = held_at(options) / "rust-data.meta.json"
    sig = input_signature(options)
    rust_sig = {k: sig[k] for k in ("rust", "recording", "pages", "game", "user", "size")} if sig is not None else None
    stale = kept.is_dir() and rust_sig is not None and (not meta.is_file() or json.loads(meta.read_text(encoding="utf-8")) != rust_sig)
    if stale:
        shutil.rmtree(kept, ignore_errors=True)
    if not kept.is_dir():
        print("\n=== Rust opens the recording for the first time, for all of its processes", flush=True)
        with tempfile.TemporaryDirectory(prefix="battleplan-gate-", ignore_cleanup_errors=True) as within:
            left = left_behind(Fresh(app_command(options, "rust"), 0, within, FIRST_OPENING), ANY_PAGE)
            for name in FORGOTTEN:
                (own_folder(left, exe) / name).unlink(missing_ok=True)
            shutil.copy2(PAGES, own_folder(left, exe) / "pages.json")
            half = kept.with_name("rust-data.half")
            shutil.rmtree(half, ignore_errors=True)
            shutil.copytree(left, half)
            half.rename(kept)
            if rust_sig is not None:
                meta.write_text(json.dumps(rust_sig, sort_keys=True) + "\n", encoding="utf-8")
    return {exe: kept}


def begin_fresh(within, process, kept=None):
    """What `pace.main(words, begin)` and `pace.together` take to start a program."""
    return lambda command, threads=0: Fresh(command, threads, within, process, kept)


def rows_asked(options):
    """The rows in the order of the table, each followed by what stands beside it."""
    rows = [row_named(name) for name in options.rows or ()] or [one for row in operations()[0] for one in ((row, beside(row)) if "beside_inputs" in row else (row,))]
    if unknown := set(options.processes or ()) - {row["process"] for row in rows}:
        raise Failed(f"none of these rows has the process {', '.join(sorted(unknown))}: there are {', '.join(dict.fromkeys(row['process'] for row in rows))}")
    return [row for row in rows if not options.processes or row["process"] in options.processes]


def with_rounds(rows):
    """The rows that have to be done for these: each itself, or those whose rounds it is judged on."""
    return [row_named(name) for name in dict.fromkeys(name for row in rows for name in row.get("rounds_of", [row["name"]]))]


def held_at(options):
    """Where the runs of these two programs lie."""
    return Path(options.out) / "-".join(pace.identity([str(Path(exe).resolve())]) for exe in (options.rust, options.blood))


def file_tag(path):
    if not path:
        return ""
    p = Path(path)
    return pace.digest_of(p) if p.is_file() else str(path)


def path_tag(path):
    if not path:
        return ""
    p = Path(path)
    return str(p.resolve()) if p.exists() else str(path)


def input_signature(options):
    """Fingerprint of the programs, recording(s), pages and folders so kept results count only for the exact inputs they were made with."""
    if not getattr(options, "recording", None):
        return None
    rust, blood = getattr(options, "rust", None), getattr(options, "blood", None)
    return {
        "rust": pace.identity([str(Path(rust).resolve())]) if rust and Path(rust).is_file() else str(rust or ""),
        "blood": pace.identity([str(Path(blood).resolve())]) if blood and Path(blood).is_file() else str(blood or ""),
        "recording": file_tag(options.recording),
        "blood_recording": file_tag(getattr(options, "blood_recording", None) or options.recording),
        "pages": file_tag(PAGES),
        "game": path_tag(getattr(options, "game", None)),
        "user": path_tag(getattr(options, "user", None)),
        "size": SIZE,
    }


def timing_signature(options, row, purpose):
    sig = input_signature(options)
    if sig is None:
        return None
    base = {
        **sig,
        "row": row["name"],
        "operation": row["number"],
        "inputs": row["inputs"],
        "at": row.get("at", 0),
        "purpose": purpose,
        "turns": list(turns_of(row)),
    }
    if purpose == "free":
        base["free_game"] = getattr(options, "free_game", None) or ""
        base["free_user"] = getattr(options, "free_user", None) or ""
    else:
        base["starts"] = starts_of(options, Planned(row["process"], purpose, 0, (row["name"],)))
        if purpose == "chip":
            base["chip"] = getattr(options, "chip", None) or ""
    return base


def write_timing_meta(options, row, purpose, raw):
    sig = timing_signature(options, row, purpose)
    if sig is not None and raw.is_file():
        raw.with_name(f"{raw.stem}.meta.json").write_text(json.dumps(sig, sort_keys=True) + "\n", encoding="utf-8")


def matches_options(lines, raw, options=None, row=None, purpose=None):
    """Whether a finished timing file matches the requested program, recording and settings."""
    if options is None:
        return True
    meta = raw.with_name(f"{raw.stem}.meta.json")
    want = timing_signature(options, row, purpose) if (row is not None and purpose is not None) else input_signature(options)
    if meta.is_file() and want is not None:
        try:
            held_meta = json.loads(meta.read_text(encoding="utf-8"))
        except ValueError:
            return False
        if held_meta != want:
            return False
    note = lines[0]
    if note.get("form") != pace_judge.FORM:
        return False
    if row is not None:
        if note.get("operation") != row["number"] or note.get("inputs") != row["inputs"]:
            return False
        if note.get("kind") == "pairs" and note.get("at") != row.get("at", 0):
            return False
    if purpose in ("four", "emptied") and note.get("kind") == "pairs":
        if bool(note.get("emptied")) != (purpose == "emptied") or note.get("cores") != pace_judge.CORES:
            return False
    if purpose == "eight" and note.get("kind") == "pairs" and note.get("cores") != 8:
        return False
    if getattr(options, "starts", None) is not None and note.get("kind") == "pairs":
        if sum(1 for one in lines if "rates" in one) != options.starts:
            return False
    rec = getattr(options, "recording", None)
    if rec:
        rec_path = Path(rec)
        brec = getattr(options, "blood_recording", None)
        brec_path = Path(brec) if brec else rec_path
        want_rust = pace.digest_of(rec_path) if rec_path.is_file() else (rec if len(rec) == 64 and all(c in "0123456789abcdef" for c in rec) else None)
        want_blood = pace.digest_of(brec_path) if brec_path.is_file() else (brec if brec and len(brec) == 64 and all(c in "0123456789abcdef" for c in brec) else want_rust)
        recs = note.get("recordings") or {}
        if note.get("kind") == "pairs":
            if want_rust is not None and recs.get("rust") != want_rust:
                return False
            if want_blood is not None and recs.get("blood") != want_blood:
                return False
        elif note.get("kind") == "free":
            if want_blood is not None and recs.get("blood") != want_blood:
                return False
    commands = note.get("commands")
    if isinstance(commands, dict):
        progs = note.get("programs") or {}
        for side in ("rust", "blood"):
            exe = getattr(options, side, None)
            if exe and Path(exe).is_file() and side in progs and progs[side] != pace.identity([str(Path(exe).resolve())]):
                return False
            if side in commands and getattr(options, "game", None) and getattr(options, "user", None):
                if app_command(options, side) != commands[side]:
                    return False
    return True


def is_whole(raw, options=None, row=None, purpose=None):
    """Whether a run was brought to its end and matches the current program, recording and settings."""
    if not raw.is_file():
        return False
    text = raw.read_text(encoding="utf-8").splitlines()
    if not text:
        return False
    try:
        parsed = [json.loads(line) for line in text]
    except ValueError:
        return False
    return "ended" in parsed[-1] and matches_options(parsed, raw, options, row, purpose)


def raw_of(options, row, purpose, at=0):
    return held_at(options) / f"{row['name'].replace(' ', '-')}.{purpose.replace(' ', '-')}{at}.jsonl"


def lines_of_run(options, row, purpose, at=0):
    """The lines of a row's run, put together of others' where it has no rounds of its own, or none where it wasn't made or is stale."""
    sources = [row_named(name) for name in row.get("rounds_of", [row["name"]])]
    files = [(source, raw_of(options, source, purpose, at)) for source in sources]
    if not all(is_whole(raw, options, source, purpose) for source, raw in files):
        return None
    held = [[json.loads(line) for line in raw.read_text(encoding="utf-8").splitlines()] for _, raw in files]
    return put_together(row, held) if "rounds_of" in row else held[0]


def longest():
    """The names of the rows that a user waits for longest, by the Rust app's baseline, of all that have rounds of their own: the same ones
    whichever rows are asked for, so that a pass in parts makes them once."""
    return {row["name"] for row in sorted((row for row in operations()[0] if "rounds_of" not in row), key=lambda row: -row["baseline_ms"])[:LONGEST]}


def plan(options, rows):
    """The runs that the rows need, in the order in which they are made: each row's runs lie as far apart as the pass allows, because
    three runs in one hour tell of that hour alone. Those that are there already are left out."""
    shared, purposes = {}, [("four", at) for at in range(options.runs - 1)] + [("chip", 0)] * bool(options.chip) + [("emptied", 0)]
    if options.eight_cores:
        names, purposes = longest(), [("eight", 0)]
        rows = [row for row in rows if row["name"] in names]
    for row in with_rounds(rows):
        shared.setdefault(row["process"], []).append(row)
    planned = [Planned(process, purpose, at, tuple(row["name"] for row in held if not is_whole(raw_of(options, row, purpose, at), options, row, purpose))) for purpose, at in purposes for process, held in shared.items()]
    return [one for one in planned if one.rows]


def starts_of(options, planned):
    return options.starts or (LEAST if planned.process in SLOW else STARTS.get(planned.purpose, LEAST))


def turns_of(row):
    """How many rounds and pairs a row has in a start, as `pace.py run` takes them."""
    if row["name"] in BESIDE_A_GOAL:
        theirs, ours = BESIDE_A_GOAL[row["name"]]
        return ("--rust-beside", "--rust-count", str(theirs), "--count", str(ours), "--pairs", "1")
    inputs = row["inputs"]
    if row["baseline_ms"] >= LONG_MS:
        return ("--rust-count", str(inputs), "--count", str(inputs * math.ceil(MANY / inputs)), "--pairs", "1")
    return ("--seconds", str(A_ROW_S), *(["--count", str(inputs)] if row.get("slowest") else []))


def words_of(options, planned, name):
    """What `pace.py run` is told of one row of a run."""
    row = row_named(name)
    more = {"eight": ("--cores", "8"), "emptied": ("--empty-cache", "--added-share")}.get(planned.purpose, ())
    return ["run", "--row", name, "--rust", app_command(options, "rust"), "--blood", app_command(options, "blood"), "--out", str(raw_of(options, row, planned.purpose, planned.at)),
            "--starts", str(starts_of(options, planned)), "--proof-every", str(PROOF_EVERY), *turns_of(row), *more]


def seconds_of(options, planned):
    """How long a run takes, by the Rust app's committed baseline, by a Blood that just meets its goals, and by the two figures at the head."""
    a_start = OPENS_S
    for name in planned.rows:
        row = row_named(name)
        a_round, inputs = OUTSIDE_S + row["baseline_ms"] / 1000, row["inputs"]
        if name in BESIDE_A_GOAL:
            # Rust's one turn, and three of ours with an opening of a second in each round. Rust's later openings are guessed as well.
            theirs, ours = BESIDE_A_GOAL[name]
            a_start += theirs * (row["baseline_ms"] / 1000 if name == OPENING else OPENS_S / 3) + 3 * ours
        elif row["baseline_ms"] >= LONG_MS:
            a_start += 6 * inputs * a_round
        else:
            # The first turns of Rust and its control, then pairs, in one of four three turns of Rust more. Ours do a third of that outside of the clock.
            count = inputs if row.get("slowest") else min(20, inputs * math.ceil(5 / inputs))
            pairs = max(4 if inputs <= count else 1, math.ceil(inputs / count))
            a_start += max(A_ROW_S, count * ((2 + pairs + 3 * math.ceil(pairs / PROOF_EVERY)) * a_round + (1 + 2 * pairs) * OUTSIDE_S / 3))
    return starts_of(options, planned) * a_start


def tell_plan(options, planned):
    """The runs that are still to be made, by process, and how long each takes. Of processes that are asked for on other days or machines
    each prints its own."""
    told, whole = {}, 0
    for one in planned:
        told.setdefault(one.process, []).append(one)
    for process, held in told.items():
        minutes = sum(seconds_of(options, one) for one in held) / 60
        whole += minutes
        print(f"{process}: {len(held)} runs, about {minutes:.0f} min: {', '.join(dict.fromkeys(name for one in held for name in one.rows))}")
    print(f"about {whole / 60:.1f} h in all, worked out and not measured")


def make(options, planned, kept):
    """Makes a run. What pace.py says of it stays on the screen; the table is made of the raw files. A row that ends a program takes those
    with it that share the process, so they are made one by one then."""
    print(f"\n=== {planned.process}, {planned.purpose}: {', '.join(planned.rows)}", flush=True)
    held_at(options).mkdir(parents=True, exist_ok=True)
    named = os.environ.pop("WGPU_ADAPTER_NAME", None)
    if planned.purpose == "chip":
        os.environ["WGPU_ADAPTER_NAME"] = options.chip
    try:
        with tempfile.TemporaryDirectory(prefix="battleplan-gate-", ignore_cleanup_errors=True) as within:
            Fresh.left = {}
            pace.together([pace.read_words(words_of(options, planned, name)) for name in planned.rows], begin_fresh(within, planned.process, kept))
        for name in planned.rows:
            row = row_named(name)
            raw = raw_of(options, row, planned.purpose, planned.at)
            if is_whole(raw):
                write_timing_meta(options, row, planned.purpose, raw)
    except Failed as failed:
        print(f"  {failed}", flush=True)
        for name in planned.rows if len(planned.rows) > 1 else ():
            make(options, replace(planned, rows=(name,)), kept)
    finally:
        os.environ.pop("WGPU_ADAPTER_NAME", None)
        if named is not None:
            os.environ["WGPU_ADAPTER_NAME"] = named


def free_runs(options, rows):
    """The runs on a machine that does nothing else, all of them on one, for the rows with a goal in milliseconds."""
    wanted = [(row, at, raw_of(options, row, "free", at)) for at in range(FREE_RUNS) for row in rows if "goal_ms" in row]
    wanted = [one for one in wanted if not is_whole(one[2], options, one[0], "free")]
    if not wanted:
        return
    recording = Path(options.blood_recording or options.recording)
    with tempfile.TemporaryDirectory(prefix="battleplan-alone-") as stage:
        stage = Path(stage)
        shutil.copytree(HERE, stage / "perf", ignore=shutil.ignore_patterns("__pycache__", "scenarios"))
        # The rows lie there as here, below another folder after the switch than before it.
        rows_file = GATE_ROWS.relative_to(ROOT)
        (stage / rows_file).parent.mkdir(parents=True)
        shutil.copy2(GATE_ROWS, stage / rows_file)
        (stage / "app").mkdir()
        exe = Path(options.blood)
        for part in (exe, *exe.parent.glob("*.dll")):
            shutil.copy2(part, stage / "app" / part.name)
        commands = []
        for row, at, raw in wanted:
            words = ["python3", "perf/gate.py", "--alone", raw.name, "--rows", row["name"], "--blood", f"app/{exe.name}", "--recording", recording.name, "--game", options.free_game, "--user", options.free_user, "--out", "."]
            commands.append(" ".join(f"'{word}'" for word in [*words, *(["--emptied"] if at == 1 else [])]))
        raw_folder = held_at(options)
        raw_folder.mkdir(parents=True, exist_ok=True)
        subprocess.run([sys.executable, str(HERE / "alone.py"), "--from", options.free, "--minutes", "60", "--send", str(stage / "perf"), str(stage / rows_file.parts[0]), str(stage / "app"), str(recording),
                        "--fetch", *(raw.name for *_, raw in wanted), "--to", str(raw_folder), "--", *commands], check=False)
        for row, _, raw in wanted:
            if is_whole(raw):
                write_timing_meta(options, row, "free", raw)


def alone(options):
    """One run on the machine of its own, for `free_runs`."""
    (row,) = options.rows
    more = ("--starts", "6", "--pairs", "3", "--count", "20") if row == OPENING else ()
    command = command_of(options.blood, options.recording, options.game, options.user, "--without-card")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as within:
        return pace.main(["chain", "--row", row, "--wall", "--program", command, "--out", options.alone, *more, *(["--empty-cache"] if options.emptied else [])], begin_fresh(within, row_named(row)["process"]))


def old_way(options, side):
    """What tools/check-desktop-perf.py reads of one app: its operations and its memory, a (median, spread) each over three trials. Empty
    where it could not run; it says why itself."""
    kept = held_at(options) / f"old-{side}.json"
    meta = held_at(options) / f"old-{side}.meta.json"
    sig = input_signature(options)
    stale = kept.is_file() and sig is not None and (not meta.is_file() or json.loads(meta.read_text(encoding="utf-8")) != sig)
    if stale and not options.table:
        kept.unlink(missing_ok=True)
        meta.unlink(missing_ok=True)
    if not kept.is_file() and not options.table:
        print(f"\n=== the old way over {side}", flush=True)
        kept.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run([sys.executable, str(ROOT / "tools" / "check-desktop-perf.py"), *(word for name, path in (("exe", getattr(options, side)), ("recording", options.recording), ("game", options.game), ("user", options.user), ("json", kept)) for word in (f"--{name}", str(Path(path).resolve())))],
                       cwd=ROOT, check=False)
        if kept.is_file() and sig is not None:
            meta.write_text(json.dumps(sig, sort_keys=True) + "\n", encoding="utf-8")
    if not kept.is_file() or stale:
        return {}, {}
    said = json.loads(kept.read_text(encoding="utf-8"))
    return tuple({name: (one["median"], one["spread"]) for name, one in said[what].items()} for what in ("operations", "memory"))


def once(options, side, rows, kept, *more):
    """What one app says to every input of these rows, each done once and not timed, with all the time it wants for the exact hour:
    {row: [answer, ..]}. One process does them all, so the recording is opened once; where it ends, the next row gets another. No answer
    where the app called the picture of a quick round the exact one though it was not: such a round would be held against the right ones."""
    said, program = {}, None
    with tempfile.TemporaryDirectory(prefix="battleplan-gate-", ignore_cleanup_errors=True) as within:
        try:
            for row in rows:
                print(f"  {side}: {row['name']}", flush=True)
                answers = said[row["name"]] = []
                try:
                    program = program or Fresh(app_command(options, side, *more), 0, within, kept=kept).ready()
                    for at in range(0, row["inputs"], A_TURN):
                        count = min(A_TURN, row["inputs"] - at)
                        # Before the others, which leave everything read. Pictures are only of the last ones.
                        quick = program.turn(row["number"], at, 0, count)[0] if "--pictures" not in more else []
                        rounds, _ = program.turn(row["number"], at, 0, count, settled=True)
                        empty = [place for place, whole in enumerate(rounds) if whole["answer"] is None]
                        false = [place for place, (one, whole) in enumerate(zip(quick, rounds)) if whole["answer"] is not None and not one["behind"] and one["answer"] != whole["answer"]]
                        if empty:
                            print(f"  {side}: {row['name']} gave no answer when settled, at {spans([at + place for place in empty])}", flush=True)
                        if false:
                            print(f"  {side}: {row['name']} calls a picture exact that is not, at {spans([at + place for place in false])}", flush=True)
                        answers += [None if place in false else one["answer"] for place, one in enumerate(rounds)]
                except Failed as failed:
                    print(f"  {side}: {failed}", flush=True)
                    if program:
                        program.end()
                    program = None
                answers += [None] * (row["inputs"] - len(answers))
        finally:
            if program:
                program.end()
    return said


def kept_of(options, row, what):
    """What an earlier pass has written of a row for these two programs, a list of inputs or one that begins with the input: a file for each
    row, so that passes on several machines can be put into one folder. Of a row without rounds of its own what was found in those it is
    judged on, counted on. None where nothing was written or the program, recording or settings changed since it was written."""
    found, before = [], 0
    want = input_signature(options)
    pics_root = held_at(options) / "pictures"
    for name in row.get("rounds_of", [row["name"]]):
        source = row_named(name)
        file = held_at(options) / f"{name.replace(' ', '-')}.{what}.json"
        if not file.is_file():
            return None
        if want is not None:
            meta = file.with_name(f"{file.stem}.meta.json")
            if not meta.is_file() or json.loads(meta.read_text(encoding="utf-8")) != want:
                return None
        items = json.loads(file.read_text(encoding="utf-8"))
        for one in items:
            if isinstance(one, int):
                found.append(one + before)
            else:
                at, pixels, most = one[0], one[1], one[2]
                if what == "pictures" and pixels is not None:
                    both = [pics_root / side / f"{source['number']}-{at}.png" for side in ("rust", "blood")]
                    if not all(p.is_file() for p in both):
                        pixels, most = None, None
                found.append([at + before, pixels, most])
        before += source["inputs"]
    return found


def keep(options, row, what, found):
    held_at(options).mkdir(parents=True, exist_ok=True)
    file = held_at(options) / f"{row['name'].replace(' ', '-')}.{what}.json"
    file.write_text(json.dumps(found) + "\n", encoding="utf-8")
    if (sig := input_signature(options)) is not None:
        file.with_name(f"{file.stem}.meta.json").write_text(json.dumps(sig, sort_keys=True) + "\n", encoding="utf-8")


def unlike(options, rows, kept):
    """Finds the inputs of each row to which the two apps say something else, or one of them nothing, from 0 on. A run of such a row counts
    for nothing, however long it takes, so this is asked before anything is timed, once for two programs."""
    new = [row for row in rows if kept_of(options, row, "said") is None]
    if not new:
        return
    print("\n=== what both apps say, before anything is timed", flush=True)
    rust, blood = (once(options, side, new, kept) for side in ("rust", "blood"))
    for row in new:
        keep(options, row, "said", [at for at, (theirs, ours) in enumerate(zip(rust[row["name"]], blood[row["name"]], strict=True)) if theirs is None or theirs != ours])


def pictures(options, rows, kept):
    """For each input of each row how many pixels differ between the two apps, and by how much at most, both without a clock:
    [(input, pixels, most)]; pixels is None where one of them has no picture."""
    sys.path.insert(0, str(ROOT / "tools" / "blood"))
    from agree import pixels
    print("\n=== pictures", flush=True)
    folders = {side: held_at(options) / "pictures" / side for side in ("rust", "blood")}
    for side, folder in folders.items():
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir(parents=True)
        once(options, side, rows, kept, "--pictures", folder.resolve().as_posix())
    for row in rows:
        told = []
        for at in range(row["inputs"]):
            both = [folder / f"{row['number']}-{at}.png" for folder in folders.values()]
            if apart := first_apart(*(one.with_suffix(".txt") for one in both)):
                print(f"  {row['name']}, input {at}: Rust says {apart[0]}, Blood {apart[1]}", flush=True)
            if not all(one.is_file() for one in both):
                told.append((at, None, None))
                continue
            rust, blood = (pixels(one.read_bytes()).astype("int16") for one in both)
            if rust.shape != blood.shape:
                told.append((at, max(rust.shape[0] * rust.shape[1], blood.shape[0] * blood.shape[1]), 255))
                continue
            apart = abs(rust - blood).max(axis=2)
            told.append((at, int((apart > 0).sum()), int(apart.max())))
        keep(options, row, "pictures", told)


def first_apart(rust, blood):
    """The first line in which the texts of two answers differ, of both apps, or nothing where they are alike or one app wrote none."""
    if not (rust.is_file() and blood.is_file()):
        return None
    both = (one.read_text(encoding="utf-8").splitlines() for one in (rust, blood))
    return next((pair for pair in itertools.zip_longest(*both, fillvalue="nothing more") if pair[0] != pair[1]), None)


def tell_unlike(options, rows):
    """Of each row to how many inputs the two apps say something else. Whether there is any."""
    told = {row["name"]: kept_of(options, row, "said") for row in rows}
    for row in rows:
        apart, inputs = told[row["name"]], row["inputs"]
        print(f"{row['name']}: " + (f"something else to {len(apart)} of {inputs} inputs ({spans(apart)})" if apart else f"the same to all {inputs}"))
    return NOT_MET if any(told.values()) else COUNTS


def quiet(*_):
    pass


def read_run(options, row, purpose, at=0):
    """A run of a row, its lines and what it says, or why it says nothing; no reason where it wasn't made."""
    try:
        lines = lines_of_run(options, row, purpose, at)
        if lines is None:
            return None, None, None, ""
        run = Run(lines)
        return lines, run, tell(run, quiet), ""
    except (Failed, ValueError, KeyError, IndexError) as failed:
        return None, None, None, f"{row['name']}, {purpose} {at}: {failed or type(failed).__name__}"


def lines(options, rows):
    """The table: `judge` of the raw files that are there, and what else was read. Makes no run."""
    old = {side: ({}, {}) if options.no_old else old_way(options, side) for side in ("rust", "blood")}
    return [line_of(options, row, old, kept_of(options, row, "said"), kept_of(options, row, "pictures")) for row in rows]


def line_of(options, row, old, apart_at, seen):
    line = Line(row["name"], row["unit"])
    if apart_at:
        line.reasons.append(f"the two apps say something else to {len(apart_at)} of {row['inputs']} inputs ({spans(apart_at)}), so nothing is timed: compare their pictures")
    line.figures["goal ms"] = pace.goal_ms(row)
    for side in ("rust", "blood"):
        line.figures[f"old {side.capitalize()}"] = old[side][0].get(row["name"], (None, None))[0]
    judged, told = [], []
    for purpose in ("four", "emptied"):
        for at in range(options.runs):
            held, run, one, why = read_run(options, row, purpose, at)
            line.reasons += [why] if why else []
            if run:
                judged.append(held)
                told.append((run, one))
    free = [[json.loads(one) for one in raw.read_text(encoding="utf-8").splitlines()] for raw in (raw_of(options, row, "free", at) for at in range(FREE_RUNS)) if is_whole(raw, options, row, "free")]
    paired = [(run, one) for run, one in told if "length_blood" in one]
    if paired:
        run, worst = max(paired, key=lambda pair: pair[1]["length_blood"][2] if "goal_ms" in row else pair[1]["high"])
        line.figures |= {"Rust ms": worst["length_rust"][0] / 1e6, "Blood ms": worst["length_blood"][0] / 1e6, "at most": worst["length_blood"][2] / 1e6, "times": 1 / worst["high"], "exact": worst["exact_rust"]}
        for side in ("rust", "blood"):
            line.figures[f"MiB {side.capitalize()}"] = max(value for each, _ in paired for value in each.held(side, "peak_private"))
            line.figures[f"card {side.capitalize()}"] = max((value for each, _ in paired for value in each.held(side, "card")), default=0) or None
    for purpose, heading in (("eight", "8 cores"), ("chip", "chip")):
        _, _, one, why = read_run(options, row, purpose)
        if one and "length_blood" in one:
            line.figures |= {f"Rust {heading}": one["length_rust"][0] / 1e6, f"Blood {heading}": one["length_blood"][0] / 1e6}
        if why:
            line.reasons.append(why)
    if judged:
        said = []
        try:
            code = judge([*judged, *free], said.append)
        except Failed as failed:
            code, said = FOR_NOTHING, [str(failed)]
        line.verdict = {COUNTS: "met", NOT_MET: "NOT met", FOR_NOTHING: "open"}[code]
        line.reasons += [part.strip() for one in said for part in one.splitlines()]
    else:
        line.reasons.append("no run yet")
    if apart_at:
        line.verdict = "NOT met"
    if seen is not None:
        apart = [(pixels, most) for _, pixels, most in seen if pixels]
        missing = sum(pixels is None for _, pixels, _ in seen) + max(0, row["inputs"] - len(seen))
        line.reasons.append(f"pictures: {len(apart)} of {row['inputs']} inputs differ" + (f", in {max(apart)[0]:,} pixels at most, by {max(most for _, most in apart)} of 255 at most" if apart else "") + (f"; {missing} are missing" if missing else ""))
        if missing:
            line.verdict = "NOT met"
    return line


def shown(heading, value):
    if value is None:
        return "-"
    if heading == "exact":
        return f"{value:.0%}"
    if heading.startswith(("MiB", "card")):
        return f"{value:.0f}"
    return f"{value:.4g}"


def write_table(options, made):
    """table.md for people, table.json for programs. A row that lies outside of `--rows` is not in it."""
    text = [f"| {' | '.join(COLUMNS)} |", f"|{'---|' * len(COLUMNS)}"]
    for line in made:
        cells = {"row": line.row, "unit": line.unit, "verdict": line.verdict}
        text.append(f"| {' | '.join(cells[name] if name in cells else shown(name, line.figures.get(name)) for name in COLUMNS)} |")
    met = sum(line.verdict == "met" for line in made)
    text += ["", f"{met} of {len(made)} are met, {sum(line.verdict == 'NOT met' for line in made)} are not, {sum(line.verdict == 'open' for line in made)} stay open.", ""]
    for line in made:
        text += [f"**{line.row}**", *(f"- {reason}" for reason in line.reasons), ""]
    folder = held_at(options)
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "table.md").write_text("\n".join(text), encoding="utf-8")
    (folder / "table.json").write_text(json.dumps([asdict(line) for line in made], indent=1) + "\n", encoding="utf-8")
    print("\n".join(text))
    print(f"{folder / 'table.md'}")


def main(words=None):
    parser = argparse.ArgumentParser(prog="python perf/gate.py", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust")
    parser.add_argument("--blood", required=True)
    parser.add_argument("--recording", help="one of [recording.files] in operations.toml, for both or for Rust alone")
    parser.add_argument("--blood-recording", help="the same campaign in the form that our recorder writes")
    parser.add_argument("--game")
    parser.add_argument("--user")
    parser.add_argument("--out", required=True)
    parser.add_argument("--rows", nargs="+", help="only these; all 59 and what stands beside them if left out")
    parser.add_argument("--processes", nargs="+", metavar="NAME", help="only the rows that share these processes, for a pass that is made on several days or machines")
    parser.add_argument("--plan", action="store_true", help="print the runs that are still to be made and how long they take, and make none")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--starts", type=int, help="of the programs in each run; if left out, as many as the kind of run needs")
    parser.add_argument("--chip", help="part of the name of the graphics card inside the processor")
    parser.add_argument("--eight-cores", action="store_true", help=f"only the run on eight cores, of the {LONGEST} rows that a user waits for longest: once, when all else is made")
    parser.add_argument("--free", metavar="SNAPSHOT", help="of a Boat machine with Python, Wine 9 and the game's folders")
    parser.add_argument("--free-game", help="the game's folder on that machine")
    parser.add_argument("--free-user", help="the Paradox user folder on that machine")
    parser.add_argument("--no-old", action="store_true")
    parser.add_argument("--pictures", action="store_true")
    parser.add_argument("--said", action="store_true", help="only find out whether both programs say the same to every input")
    parser.add_argument("--table", action="store_true", help="only print what the runs in --out say")
    parser.add_argument("--alone", metavar="RAW", help=argparse.SUPPRESS)
    parser.add_argument("--emptied", action="store_true", help=argparse.SUPPRESS)
    options = parser.parse_args(words)
    if options.alone:
        return alone(options)
    lacking = [name for name in ("rust", *(() if options.table or options.plan else ("recording", "game", "user")), *(("free_game", "free_user") if options.free else ())) if not getattr(options, name)]
    if lacking:
        parser.error(f"{', '.join('--' + name.replace('_', '-') for name in lacking)} is missing")
    os.environ.setdefault("WGPU_BACKEND", "vulkan")
    try:
        rows = rows_asked(options)
        if options.plan:
            tell_plan(options, plan(options, rows))
            return 0
        if not options.table:
            kept, done = rust_data(options), with_rounds(rows)
            if options.pictures:
                pictures(options, done, kept)
            unlike(options, done, kept)
            if options.said:
                return tell_unlike(options, rows)
            alike = [row for row in rows if not kept_of(options, row, "said")]
            for planned in plan(options, alike):
                make(options, planned, kept)
            if options.free:
                free_runs(options, alike)
        made = lines(options, rows)
    except Failed as failed:
        print(failed, file=sys.stderr)
        return 1
    write_table(options, made)
    verdicts = {line.verdict for line in made}
    return NOT_MET if "NOT met" in verdicts else FOR_NOTHING if "open" in verdicts else COUNTS


if __name__ == "__main__":
    sys.exit(main())
