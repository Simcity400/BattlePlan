"""How the sweep plays its parts, with workers that only say what they were told to (python tools/blood/sweep_test.py)."""
import contextlib
import io
import json
import os
from pathlib import Path
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest import mock

import inputs
import judge
import sweep
import tickets

REAL_PLAYED = sweep.blood.played
REAL_WARM = sweep.Sweep.warm

PLAN = {index: case for index, case in enumerate(judge.cases(), 1) if not case[2] and "stack" not in judge.read(case[1])}
PARTS = list(PLAN)[:6]
RIGHT = {"passed": 1, "planned": 1, "error": None, "seconds": 1.0}


class Said:
    """A worker that takes no time. `script` gives what becomes of a part: a receipt, a list of them in turn, or None for one that never answers."""
    script, begun, ended, seeds = {}, [], [], {}

    def __init__(self, *_):
        self.part, self.began, self.until = None, 0, 0

    def give(self, part, name, seconds, ticket, keep, planted=None, seed=None):
        Said.seeds[part] = seed
        self.part, self.began, self.beside = part, time.monotonic(), None
        Said.begun.append(part)

    def answer(self):
        row = Said.script.get(self.part, RIGHT)
        row = row.pop(0) if isinstance(row, list) else row
        return row and {"part": self.part, "sha256": "now", **row}

    def end(self):
        Said.ended.append(self.part)


@contextlib.contextmanager
def a_ticket(kinds, why, **more):
    with mock.patch.dict(os.environ, {tickets.HELD: ",".join(kinds)}):
        yield


class Sweeps(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.enterContext(mock.patch.dict(os.environ, {tickets.HELD: "", "BATTLEPLAN_BLOOD_REFERENCE": str(self.folder)}))
        (self.folder / "battleplan.exe").write_bytes(b"one")
        Said.script, Said.begun, Said.ended = {}, [], []
        for target, name, value in ((sweep, "Worker", Said), (sweep, "LOOK_AGAIN", 0), (sweep.Sweep, "schema", lambda self: {"commands": []}), (sweep.Sweep, "warm", lambda self: {"card": {}, "other": {}}), (sweep.blood, "ticket", a_ticket), (sweep.blood, "played", lambda: False), (sweep.blood, "quiet_file", lambda: self.folder / "QUIET"),
                                    (judge, "fingerprint", lambda path, look: "now"), (sweep.started, "promised", lambda: 1 << 40), (sweep.shutil, "disk_usage", lambda path: SimpleNamespace(free=1 << 40))):
            patch = mock.patch.object(target, name, value)
            patch.start()
            self.addCleanup(patch.stop)

    def sweep(self, **more):
        args = SimpleNamespace(**{"out": self.folder / "out", "freeze": False, "touch": False, "closed": self.folder / "closed", "beside": 3, "seconds": 9, "turn": 600, "first": [], "beside_of": [], "memory": 16, "leave": 6, "keep": [], "grace": 60, "known": None, "planted": False, **more})
        return sweep.Sweep(args, PLAN, self.folder / "battleplan.exe")

    def test_every_part_is_played_once_and_known_the_next_time(self):
        one = self.sweep()
        one.run(PARTS)
        self.assertEqual(sorted(Said.begun), sorted(PARTS))
        self.assertTrue(all(self.sweep().known(index) for index in PARTS))
        (self.folder / "battleplan.exe").write_bytes(b"two")
        self.assertFalse(any(self.sweep().known(index) for index in PARTS))

    def test_a_script_more_moves_the_numbers_and_costs_no_answer(self):
        self.sweep().run(PARTS)
        (first, case), *_ = PLAN.items()
        plan = {first: ("a/new-one", case[1], None), **{index + 1: held for index, held in PLAN.items()}}
        with mock.patch.dict(globals(), {"PLAN": plan}):
            moved = self.sweep()
            self.assertTrue(all(moved.known(index + 1) for index in PARTS))
            moved.run([first])
            rows = [json.loads(path.read_text(encoding="utf-8")) for path in (self.folder / "out/parts").glob("*.json")]
        self.assertEqual({row["case"]: row["part"] for row in rows}, {"a/new-one": first, **{PLAN[index][0]: index + 1 for index in PARTS}})

    def test_what_fails_beside_others_is_asked_once_more_and_says_so(self):
        wrong = {**RIGHT, "error": "step 3. not so"}
        Said.script = {PARTS[0]: [wrong, RIGHT], PARTS[1]: [wrong, wrong]}
        one = self.sweep()
        one.run(PARTS)
        self.assertEqual((one.shaky, one.known(PARTS[0])["first"]), ([PARTS[0]], "step 3. not so"))
        self.assertEqual(sweep.verdict(one.known(PARTS[1])), "fail")

    def test_it_gives_way_and_plays_later_what_did_not_end(self):
        closed = self.folder / "closed"
        Said.script = {PARTS[2]: [None] * 40 + [RIGHT] * 9}
        looks = []

        def in_the_way(self, held=0):
            looks.append(held)
            return "closed" if len(Said.begun) >= 3 and not Said.ended else None

        with mock.patch.object(sweep.Sweep, "in_the_way", in_the_way), mock.patch.object(sweep.time, "sleep", lambda seconds: None):
            clock = iter(range(0, 10 ** 6, 3))
            with mock.patch.object(sweep.time, "monotonic", lambda: next(clock)):
                one = self.sweep(closed=closed, grace=-1)
                Said.script = {PARTS[2]: [None] * 40 + [RIGHT] * 9}
                one.run(PARTS)
        self.assertTrue(Said.ended)
        self.assertEqual({index: sweep.verdict(row) for index, row in one.rows.items()}, dict.fromkeys(PARTS, "pass"))

    def test_whoever_holds_still_has_no_worker_and_makes_no_more_than_there_are_parts(self):
        closed, one = self.folder / "closed", self.sweep(beside=9)
        closed.write_text("a build")
        there = []

        def sleep(seconds):
            there.append(len(one.workers))
            closed.unlink(missing_ok=True)

        made = []
        with mock.patch.object(sweep.time, "sleep", sleep), mock.patch.object(sweep, "Worker", lambda *_: made.append(Said()) or made[-1]):
            one.run(PARTS[:2])
        self.assertEqual((there, len(made), one.workers), ([0], 2, []))

    def test_the_closed_file_holds_it_still(self):
        one = self.sweep()
        one.playing = False
        self.assertIsNone(one.in_the_way())
        (self.folder / "closed").write_text("a flight")
        self.assertIn("a flight", one.in_the_way())

    def test_it_takes_no_ticket_while_it_holds_still(self):
        closed, asked = self.folder / "closed", []
        closed.write_text("a flight")

        @contextlib.contextmanager
        def ticket(kinds, why, **more):
            asked.append(closed.exists())
            with a_ticket(kinds, why):
                yield

        with mock.patch.object(sweep.blood, "ticket", ticket), mock.patch.object(sweep.time, "sleep", lambda seconds: closed.unlink(missing_ok=True)):
            self.sweep(closed=closed).run(PARTS)
        self.assertEqual(asked, [False])

    def test_whoever_waits_to_time_something_gets_the_computer_after_a_turn(self):
        waits = {7: {"who": "a flight", "kinds": ["timing"], "why": "three pairs", "pid": 1, "state": "waits", "since": 0}}
        with mock.patch.object(sweep.blood, "shared", lambda: self.folder), mock.patch.object(sweep.tickets, "gate", lambda folder: contextlib.nullcontext()), mock.patch.object(sweep.tickets, "requests", lambda folder: waits):
            one, other = self.sweep(), self.sweep(first=["a flight"])
            one.playing = other.playing = False
            self.assertIsNone(one.in_the_way())
            self.assertIsNone(one.in_the_way(599))
            self.assertIn("three pairs", one.in_the_way(601))
            self.assertIn("three pairs", other.in_the_way(1))
            waits[7]["kinds"] = ["card"]
            self.assertIsNone(one.in_the_way(601))
            self.assertIn("three pairs", other.in_the_way())

    def test_it_goes_on_beside_those_that_it_may_and_says_so(self):
        (self.folder / "closed").write_text("ship-5 builds the release")
        Said.script = {PARTS[0]: {**RIGHT, "error": "step 2. `app wait` was refused: wait.timeout"}}
        one = self.sweep(beside_of=["ship-5"])
        one.run(PARTS)
        self.assertEqual({row["besideOf"] for row in one.rows.values()}, {"ship-5"})
        self.assertEqual((sweep.verdict(one.rows[PARTS[0]]), sweep.verdict(one.rows[PARTS[1]])), ("refused", "pass"))
        self.assertEqual(sweep.verdict({"error": one.rows[PARTS[0]]["error"]}), "fail")
        (self.folder / "closed").write_text("lead flies, ship-5 waits")
        self.assertIn("lead flies", one.in_the_way())

    def test_parts_together_stay_within_the_memory_that_is_theirs(self):
        one = self.sweep(memory=5)
        one.earlier[PLAN[PARTS[0]][0], None] = {"peakGiB": 2.6}
        running = [SimpleNamespace(part=PARTS[0], began=0)]
        self.assertIsNone(one.full(running, PARTS[1]))
        self.assertEqual(one.full([*running, SimpleNamespace(part=PARTS[1], began=0)], PARTS[2]), "memory")
        with mock.patch.object(sweep.started, "promised", lambda: 7 << 30):
            self.assertEqual(one.full(running, PARTS[1]), "memory")

    def test_a_part_that_waits_for_memory_begins_when_another_ends(self):
        Said.script = {PARTS[0]: [None, None, RIGHT]}
        one = self.sweep(memory=4)
        one.run(PARTS)
        self.assertEqual(len(one.rows), len(PARTS))

    def test_parts_with_a_recorder_stand_in_the_line_once(self):
        asked = []

        @contextlib.contextmanager
        def ticket(kinds, why, **more):
            asked.append(kinds)
            with a_ticket(kinds, why):
                yield

        kinds = lambda script, picture=False: ["light", "game"] if script["about"] in recorders else ["card"]
        recorders = [judge.read(PLAN[index][1])["about"] for index in PARTS[:3]]
        with mock.patch.object(sweep.blood, "ticket", ticket), mock.patch.object(sweep.asks, "ticket_kinds", kinds), mock.patch.object(sweep.tickets, "game_lock", contextlib.nullcontext):
            self.sweep().run(PARTS)
        self.assertEqual(asked, [["card", "game"]])
        self.assertEqual(sorted(Said.begun), sorted(PARTS))

    def test_another_sweeps_recorder_ticket_does_not_read_as_the_game_being_played(self):
        folder = self.folder / "tickets"
        folder.mkdir()
        one, other = self.sweep(), self.sweep()
        other.playing = False
        with mock.patch.object(sweep.blood, "shared", lambda: self.folder), mock.patch.object(sweep.blood, "played", REAL_PLAYED), \
                mock.patch.object(sweep.blood, "ticket", lambda kinds, why, **more: tickets.ticket(folder, kinds, "other", why, {"card": 2, "game": 1}, self.folder / "QUIET", **more)), \
                mock.patch.object(sweep.tickets, "game_lock", contextlib.nullcontext):
            with one.recorders_turn(PARTS):
                self.assertIsNone(other.in_the_way())
            with tickets.ticket(folder, ["game"], "player", "play hoi4", {"card": 2, "game": 1}, self.folder / "QUIET"):
                self.assertEqual(other.in_the_way(), "the game is played")

    def runs(self, *parts):
        return [SimpleNamespace(part=part, began=0) for part in parts]

    def test_no_more_parts_begin_while_the_processors_are_all_taken(self):
        one, clock, idle = self.sweep(), [0.0], [0]
        running = self.runs(*PARTS[:5])
        with mock.patch.object(sweep.time, "monotonic", lambda: clock[0]), mock.patch.object(sweep.started, "idle", lambda: (idle[0], clock[0] * 100)), mock.patch.object(sweep.os, "cpu_count", lambda: 16):
            self.assertTrue(one.has_a_processor(running))
            clock[0] = 2.0
            self.assertFalse(one.has_a_processor(running))
            self.assertTrue(one.has_a_processor(running[:4]))
            clock[0], idle[0] = 4.0, 20
            self.assertTrue(one.has_a_processor(running))

    def test_of_the_parts_with_a_recorder_one_runs_at_a_time(self):
        one = self.sweep()
        one.recorders = set(PARTS[:3])
        self.assertEqual(one.next_of(PARTS, []), PARTS[0])
        self.assertEqual(one.next_of(PARTS[1:], self.runs(PARTS[0])), PARTS[3])
        self.assertIsNone(one.next_of(PARTS[1:3], self.runs(PARTS[0])))

    def test_light_parts_fill_the_memory_that_a_heavy_one_can_t_use_yet(self):
        one = self.sweep(memory=5)
        for part, takes in zip(PARTS, (2.6, 2.6, 0.5, 2.0, 0.5, 0.5)):
            one.earlier[PLAN[part][0], None] = {"peakGiB": takes}
        self.assertEqual(one.next_of(PARTS[1:], self.runs(PARTS[0])), PARTS[2])
        self.assertIsNone(one.next_of([PARTS[1], PARTS[3]], self.runs(PARTS[0])))
        one.args.memory = 3.4
        self.assertEqual(one.next_of([PARTS[1], PARTS[4]], self.runs(PARTS[0])), PARTS[4])
        self.assertIsNone(one.next_of([PARTS[1], PARTS[5]], self.runs(PARTS[0], PARTS[4])))

    def test_the_parts_of_a_stack_wait_for_its_seed_but_for_one_that_begins_with_nothing(self):
        one = self.sweep()
        one.out.mkdir()
        one.job, one.words, one.done, one.asked = None, None, 0, len(PARTS)
        one.stacks = {"war": {"folders": {}}, "rare": {"folders": {}}}
        stacks = dict(zip([PLAN[part][1] for part in PARTS], ("war", "war", "war", "rare", None, None)))
        when = []

        def sow(stack, recording):
            time.sleep(0.05)
            when.append((stack, recording, list(Said.begun)))
            (one.seeds / stack).mkdir(parents=True)
            one.sowing.discard(stack)

        real = judge.read
        with mock.patch.object(judge, "read", lambda path: {**real(path), "stack": stacks.get(path), "recordings": {"a": "long"}}), mock.patch.object(one, "sow", sow):
            one.play(PARTS, 6)
        first, *others = sorted(PARTS[:3], key=lambda part: PLAN[part][0])
        self.assertEqual([(stack, recording) for stack, recording, _ in when], [("war", "long")])
        self.assertEqual(sorted(when[0][2]), sorted({first, *PARTS[3:]}))
        self.assertEqual({part: bool(Said.seeds[part]) for part in PARTS}, {part: part in others for part in PARTS})

    def test_every_planted_fault_is_a_part_and_one_that_passes_is_told(self):
        there = {case[0] for case in PLAN.values()} | {case[0] for case in judge.cases()}
        self.assertEqual([name for name in sweep.planted() if name not in there], [])
        with mock.patch.object(sweep, "planted", lambda: {PLAN[part][0]: ["a", "b"] for part in PARTS[:2]}):
            one = self.sweep(planted=True)
        Said.script = {PARTS[0]: {**RIGHT, "error": "step 1. b is not a"}}
        one.run(PARTS[:2])
        with contextlib.redirect_stdout(io.StringIO()) as told:
            self.assertEqual(one.told_of_planted(PARTS[:2]), 1)
        self.assertIn(f"1 of 2 planted faults fall; not {PLAN[PARTS[1]][0]}", told.getvalue())
        self.assertFalse((self.folder / "out/parts").exists())

    def test_a_fault_that_an_earlier_version_had_too_is_not_asked_twice(self):
        known = self.folder / "known/parts"
        known.mkdir(parents=True)
        for part in PARTS[:2]:
            (known / f"{part}.json").write_text(json.dumps({"case": PLAN[part][0], "look": None, "error": r"step 3. C:\\run\\asks-ab1\\x.battleplan is 14, not 15"}))
        Said.script = {PARTS[0]: {**RIGHT, "error": r"step 3. C:\\other\\asks-zz9\\x.battleplan is 13, not 15"}, PARTS[1]: {**RIGHT, "error": "step 4. it hangs"}}
        self.sweep(known=known.parent).run(PARTS)
        self.assertEqual((Said.begun.count(PARTS[0]), Said.begun.count(PARTS[1])), (1, 2))

    def test_a_program_of_the_reference_is_not_held_to_what_we_decided(self):
        with mock.patch.object(sweep.inputs, "home", lambda: self.folder):
            self.assertTrue(sweep.is_rusts(self.folder / "programs/5cab099c3a/battleplan.exe"))
            self.assertFalse(sweep.is_rusts(self.folder / "battleplan.exe"))

    def test_what_a_failed_part_drew_and_held_stays(self):
        held = self.folder / "held"
        for name in ("asks-1/names.json", "asks-1/sea.png", "asks-1/private/cache/x.bin", "asks-1/film.bin"):
            (held / name).parent.mkdir(parents=True, exist_ok=True)
            (held / name).write_bytes(b"x")
        sweep.left_over(held, self.folder / "kept", False)
        self.assertEqual({path.name for path in (self.folder / "kept").iterdir()}, {"names.json", "sea.png"})

    def test_it_refuses_a_ticket_that_it_cannot_give_away(self):
        with mock.patch.dict(os.environ, {tickets.HELD: "card"}), self.assertRaisesRegex(inputs.Refused, "without `ticket`"):
            sweep.main([str(self.folder / "battleplan.exe"), "--out", str(self.folder / "out")])

    def test_a_second_sweep_into_the_same_folder_is_refused(self):
        out = self.folder / "out"
        out.mkdir()
        with sweep.hold_lock(out / "lock"), mock.patch.dict(os.environ, {"BATTLEPLAN_JUDGE_DESKTOP": "1"}), self.assertRaisesRegex(inputs.Refused, "another sweep"):
            sweep.main([str(self.folder / "battleplan.exe"), "--out", str(out), "--only", PLAN[PARTS[0]][0]])

    def test_a_part_without_a_verdict_is_no_failure(self):
        for error, wanted in (
            (None, "pass"),
            ("step 2. not so", "fail"),
            ("step 2. not so: len(rows) == 247", "fail"),
            ("more than 90 s elapsed", "refused"),
            ("Refused: requires linux", "refused"),
            ("MemoryError: Windows job hit its limit of 8 GiB memory", "refused"),
            ("step 1. `app open` gave no JSON (exit 247): ", "refused"),
            ("step 1. `app open` was refused (exit 247): null", "refused"),
            ("step 1. `app open` ended with 247: ", "refused"),
            ("step 1. play end: the run ended with 247, not 0: ", "refused"),
            ("Refused: `app state` gave no reply (exit 247): ", "refused"),
        ):
            self.assertEqual(sweep.verdict({"error": error}), wanted, error)

    def test_warm_failure_continues_without_warm(self):
        one = self.sweep()
        one.out.mkdir()
        for trouble in (inputs.Refused("Session warm didn't stop in time"), sweep.subprocess.TimeoutExpired("warm", 9)):
            with mock.patch.object(sweep.Sweep, "warm", REAL_WARM), mock.patch.object(one, "said", side_effect=trouble):
                self.assertEqual(one.warm(), {"card": {}, "other": {}})
        with mock.patch.object(sweep.Sweep, "warm", REAL_WARM), mock.patch.object(sweep.Sweep, "said", side_effect=inputs.Refused("Session warm didn't stop in time")):
            self.sweep().run(PARTS[:2])
        self.assertEqual(json.loads((self.folder / "out/warm.json").read_text(encoding="utf-8")), {"card": {}, "other": {}})

    def test_names_mean_parts_and_an_unknown_one_is_refused(self):
        case = PLAN[PARTS[0]]
        self.assertEqual(set(sweep.chosen(PLAN, [case[0]])), {PARTS[0]})
        with self.assertRaises(inputs.Refused):
            sweep.chosen(PLAN, ["nobody/here"])


if __name__ == "__main__":
    unittest.main()
