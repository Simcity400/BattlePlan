"""Makes the table of the speed gate with one command: the 59 rows of perf/operations.toml, for the Rust app and ours (Python 3.11+).

    python perf/gate.py --rust EXE --blood EXE --recording FILE --game DIR --user DIR --out DIR [--rows NAME ..]
                        [--blood-recording FILE] [--runs 3] [--chip NAME] [--free SNAPSHOT] [--no-old] [--pictures]
    python perf/gate.py --table --out DIR

NOT WRITTEN YET: this is what the command will be (T4). Everything it needs of the two apps stands under [provides] in
operations.toml; `python perf/pace.py table` prints which unit answers for each row and what measures it.

EXE is the app as it is released; both are started as `EXE dev pace --recording FILE --data NEW --game DIR --user DIR --size WxH`
(blood/pkg/gate, and the same loop on a branch of the Rust app). It has to run when nobody else times, with the card:

    python tools/blood.py ticket timing,card -- python perf/gate.py ..

What it does for a row, all of it with `pace.py run --row` and `judge`, and nothing by itself:
    four cores   `--runs` runs at different times, the last of them with the processor's cache emptied before each round. These judge
    eight cores  one run, only told
    the chip     with --chip NAME one run more on the graphics card inside the processor, only told (WGPU_ADAPTER_NAME)
    free         with --free SNAPSHOT three runs of `chain --row --wall` on a machine of its own (alone.py), one with the cache
                 emptied, for the four rows with a goal in milliseconds. The app draws nothing there (`--without-card`)
    old          tools/check-desktop-perf.py over each app, unchanged, three trials. Its figure stands beside ours and judges nothing
    pictures     with --pictures each input once in both apps, not timed, and how many pixels of the two pictures differ
Where operations.toml has something `beside` a row, because the row is timed wrongly in the baseline, that is timed the same way as
operation 100 + the row's number, and stands in the line below the row.

EVERY PROCESS HAS A DATA FOLDER OF ITS OWN, new and empty but for perf/desktop-pages.json as its saved pages (`fresh_folder`): no
saved picture of the map, no pipelines of the last run, no settings. So the first round of a start is what a user meets after an
installation. One row is about the opposite: map_load_repeat begins in the folder that a process with map_load_cold has left.

The three drags of decision 11 (map_drag_cold_p50, map_drag_warm_p50, export_preview_drag_frame_p50) have to stay below 4 ms at the
95th percentile, with the exact hour in every frame: in all rounds, in the first turn after a start, in the very first round.

Runs that are there already are not made again, so a pass that was broken off goes on where it was. A new program (by its SHA-256) begins
anew. DIR holds one raw file a run, table.md and table.json.

Exit code: 0 when all rows asked for are met, 4 when one is not, 3 when one stays open.
"""
import argparse
from dataclasses import dataclass, field
from pathlib import Path
import sys

BESIDE = 100
"""What stands `beside` a row has the row's number and this."""
COLUMNS = ("row", "unit", "goal ms", "Rust ms", "Blood ms", "at most", "times", "Rust 8 cores", "Blood 8 cores", "old Rust", "old Blood", "MiB Rust", "MiB Blood", "card Rust", "card Blood", "exact", "verdict")
"""`Rust ms`, `Blood ms`: the chain on four cores, at the row's own percentile, in the worst run. `at most`: the upper end of Blood's
interval. `times`: how many times as fast, by the end of the interval that is worse for Blood. `exact`: how many of Rust's rounds showed
the hour that was asked for; Blood's have to in all. `verdict`: met, not met or open, with the reason in the lines below the table."""


@dataclass(frozen=True)
class Planned:
    """One run of a row: what it is for (`four`, `emptied`, `eight`, `chip`, `free`, `free emptied`), its file, and the words behind
    `pace.py`. `operation`: the row's number, or BESIDE more."""
    row: str
    purpose: str
    raw: Path
    words: tuple[str, ...]
    operation: int


@dataclass
class Line:
    """A row of the table. What was not measured is None and is printed as a dash, never as 0."""
    row: str
    unit: str
    figures: dict[str, float | None] = field(default_factory=dict)
    verdict: str = "open"
    reasons: list[str] = field(default_factory=list)


def missing():
    raise NotImplementedError("perf/gate.py is not written yet (T4): the app without a window comes first (blood/app-joined)")


def fresh_folder(within, pages, left_by=None):
    """A new data folder for one process, with the gate's pages as its saved ones, where both apps look for them. `left_by`: the folder of
    a process that has ended, of which it is a copy. Deleted again when the process has ended."""
    missing()


def begin_fresh(options, row):
    """What `pace.main(words, begin)` takes to start a program: `pace_program.Program`, each with a folder of its own behind `--data`.

        pace.main([*planned.words], begin_fresh(options, row))
    """
    missing()


def plan(options, rows):
    """The runs that the rows need, in the order in which they are made: each row's runs lie as far apart as the pass allows, because
    three runs in one hour tell of that hour alone. Those whose raw file is there and is of the same two programs are left out."""
    missing()


def old_way(options, side):
    """What tools/check-desktop-perf.py reads of one app: its operations and its memory, a (median, spread) each over three trials."""
    missing()


def pictures(options, rows):
    """For each input of each row how many pixels differ between the two apps, and by how much at most, both without a clock. Rust is
    given all the time it wants for the exact hour."""
    missing()


def lines(options, rows):
    """The table: `judge` of the raw files that are there, and what else was read. Makes no run."""
    missing()


def main(words=None):
    parser = argparse.ArgumentParser(prog="python perf/gate.py", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust")
    parser.add_argument("--blood")
    parser.add_argument("--recording", help="one of [recording.files] in operations.toml, for both or for Rust alone")
    parser.add_argument("--blood-recording", help="the same campaign in the form that our recorder writes")
    parser.add_argument("--game")
    parser.add_argument("--user")
    parser.add_argument("--out", required=True)
    parser.add_argument("--rows", nargs="+", help="only these; all 59 if left out")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--chip", help="part of the name of the graphics card inside the processor")
    parser.add_argument("--free", metavar="SNAPSHOT", help="of a Boat machine with Python and Wine 9")
    parser.add_argument("--no-old", action="store_true")
    parser.add_argument("--pictures", action="store_true")
    parser.add_argument("--table", action="store_true", help="only print what the runs in --out say")
    parser.parse_args(words)
    missing()


if __name__ == "__main__":
    sys.exit(main())
