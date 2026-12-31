"""No ticket or game. Each test writes only inside its own newly allocated directory."""
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zlib

import dated
from dated import Stop, game

SESSION = 72
LOAD = 192
SEED = 125
CAMPAIGN = "01234567-0000-0000-0000-000000000000"
HOUR = 60760848


def record(data, version=1):
    return struct.pack("<4sHII", b"H4SV", version, len(data), zlib.crc32(data)) + data


def sample(hour, tick, frame_version=1):
    witness = struct.pack("<BQQiBq", 5, SESSION, tick, hour, 1, LOAD)
    frame = struct.pack("<BQiBB", 2, 1, hour, 0, 0) + b"frame"
    return record(witness) + record(frame, frame_version)


def oracle(hour, differences, carried="", failed=""):
    rows = {"WeatherProvinces": 12, "WeatherRegions": 3, "TradeRoutes": 4,
            "DivisionStatus": 5, "UnitLeaders": 6, "CombatLogObservers": 8,
            "AirWings": 5, "AirMissionInputs": 4, "AirRegionalMissions": 4, "AirMissionCounts": 2, "AirTransferInputs": 1,
            "Raids": 2, "WargoalJustifications": 0, **dict.fromkeys(dated.RECOUNTS, 3)}
    total = len(differences)
    coverage = "incomplete" if failed else "complete"
    failures = int(bool(failed))
    lines = [
        f"Oracle: save {game.date_of(hour)} / hour {hour}, session {SESSION}, branch 1",
        "Sample boundary: after_hourly_update (frames sample the state after hour H's hourly update)",
        "Content verified under policy 1: 30 files, 4505 bytes, 21 ms",
        f"Replay format 1: comparison checks {len(rows)+1} table types",
        "Compared: 11 provinces, 5 divisions, 32 exact field comparisons",
        "Map tables: 1 uniquely matched players, 1 land combats, 1 fleets, 1 task forces, 1 ships",
        "Map tables: 1 naval combats, 2 naval combat participants, 5 air wings, 1 army orders",
        f"Differences: {total}",
        *(f"  Differences {name}: 1" for name in differences),
        f"Comparison status for recorded-format coverage: {coverage}; 0 table availability issues; "
        f"{failures} failed or skipped comparison groups; 0 groups with membership exclusions{carried}",
        *(f"Compared {name}: {count}" for name, count in rows.items() if name not in ("CombatLogObservers", "AirWings", *dated.RECOUNTS)),
        "Compared Campaign.start: 1",
        *(f"Compared recount of {name}: {rows[name]}" for name in dated.RECOUNTS),
        "Compared AirWings.name: 5",
        "Compared AirWings fuel columns: 5",
        "Compared AirLossEvents: 10",
        "Compared CombatLogObservers: 2",
        "Compared TradeRoutes market saved endpoints: 1",
        "Compared boundary counter witnesses (printed, never a difference): 13",
        "Recorded table coverage (row counts alone do not establish save comparison):",
        f"  DivisionModelInputs: hour {hour} DivisionModelInputs is not recorded in a full recording",
        *(f"  {name}: {count} rows" for name, count in rows.items()),
    ]
    if failed:
        lines.append(f"  Comparison {failed} incomplete: not sampled")
    if total:
        lines.append(f"All {total} differences, by group:")
        for name in differences:
            lines.extend([f"  {name}: 1 differences", "    field: replay 0, save 1"])
    lines.extend([
        "Boundary witness (engine allocation counters, after_hourly_update session, at the compared frame taken as settled by a refresh):",
        "  all 13 recorded counters equal the save header; this does not prove that the save matches the compared frame",
        *(f"  {name}: recorded 5, save 5, gap +0" for name in dated.COUNTERS),
        "Limitations:",
        "Oracle elapsed: 1.00 s",
    ])
    if total or failures:
        lines.append(f"refused: oracle: {total} differences; 0 unavailable, truncated or invalid tables; "
                     f"{failures} failed or skipped comparison groups; 0 groups with membership exclusions; "
                     f"comparison {'incomplete' if failures else 'completed'}")
    else:
        lines.append("done")
    return "\n".join(lines) + "\n"


class Trial(dated.Dated):
    """Replace the live game, recorder and readers. Use real files, QPC, save watcher and judge."""
    def __init__(self, folder, source, fault):
        self.made = self.out = folder
        self.out.mkdir()
        game.identity.save(folder, False, ["ship", "today"])
        self.folder = folder / "sessions" / "01 dated"
        self.folder.mkdir(parents=True)
        self.profile = None
        self.asked = SimpleNamespace(save=source, other_save=None, profiles=folder / "profiles",
                                     era="1936", month_end=False,
                                     game=folder / "game" / "hoi4.exe", patience=5,
                                     dll_hash="abcdef", oracle="ours")
        self.plan = dated.schedule(source)
        self.source_save_sha256 = dated.sha256_of(source)
        self.report = dict(source_save_sha256=self.source_save_sha256)
        self.result = folder / "result.txt"
        self.fault = fault
        self.bad = 0
        self.hour = self.plan.first
        self.refreshes = []
        self.queries = []
        self.code = {}
        self.recorder = SimpleNamespace(poll=lambda: 0, returncode=0)
        self.game = SimpleNamespace(modules=lambda: [("collector.dll",)] if self.attached else [], code=lambda: {})

    def say(self, line):
        with self.result.open("a", encoding="utf-8") as log:
            log.write(line + "\n")

    def launch(self):
        self.stage()
        settings = (self.profile / "settings.txt").read_text()
        assert 'save_date="1936.3.4"' in settings and "save_as_binary=no" in settings

    def attach(self, *args, **kwargs):
        self.attached = True
        return True

    def look_at_game(self, *args):
        pass

    def present(self):
        return dict(hour=self.hour, play_session_started_at=LOAD, seed=SEED, paused=self.fault != "missing-pause",
                    speed=1, viewport=[0, 0, 1280, 720])

    def advance(self, hour):
        self.hour = hour
        if hour == HOUR - 1:
            self.previous = dated.qpc()
        if hour == HOUR:
            self.saved.write_bytes((f'HOI4txt\ndate="{game.date_of(hour)}"\ngame_unique_seed={SEED}\n'
                                    f'game_unique_id="{CAMPAIGN}"\nwing={{\n\ttransfer_progress=1.2\n}}\n').encode() + b" " * 12000)
            until = time.monotonic() + 5
            while not (self.out / "first-closed.hoi4").exists():
                if time.monotonic() > until:
                    raise AssertionError("save was not observed")
                time.sleep(0.001)
            tick = self.previous if self.fault == "unordered" else dated.qpc()
            spool = sample(hour - 1, self.previous) + sample(hour, tick)
            (self.folder / "spool.0000.h4s").write_bytes(spool)
        if hour == HOUR + 1 and self.fault == "unrelated":
            self.saved.write_bytes(self.saved.read_bytes().replace(CAMPAIGN.encode(), b"unrelated"))
        if hour == HOUR + 1 and self.fault == "rewrite":
            self.saved.write_bytes(self.saved.read_bytes().rstrip() + b"session=192\n" + b" " * 11000)

    def status(self):
        hours = self.hour - self.plan.first
        return dict(session=SESSION, campaign=CAMPAIGN, first_hour=self.plan.first, last_hour=self.hour,
                    hours=hours, state="recording" if self.attached else "detached",
                    sample_boundary="after_hourly_update", drain_complete=not self.attached,
                    error=None, worker_panic=None, truncated_hours=0, dropped_frames=0, write_errors=0,
                    capture=dict(held=0, beside=hours+1, placement="beside the game", batch_publication="proven",
                                 hours_late=0, hours_waiting=0, hours_lost_to_load=0, hours_half_done=0, worlds_unread=0))

    def fresh_status(self, *args):
        return self.status()

    def ask_program(self, program, *args, timeout=30):
        if program == sys.executable:
            done = subprocess.run([program, *args], capture_output=True, text=True, timeout=timeout)
            return done.returncode, done.stdout, done.stderr
        if "refresh" in args:
            self.refreshes.append(self.hour)
            return 0, "", ""
        if "detach" in args:
            self.attached = False
            status = self.status()
            if self.fault == "drops":
                status["dropped_frames"] = 1
            (self.folder / "status.json").write_text(json.dumps(status))
            final = dict(detached=True, drain_complete=True, partial=False, issues=[], warnings=[],
                         omitted=[], capture_failed=False, waiting=[])
            (self.folder / "completed.json").write_text(json.dumps(final))
            (self.folder / "replay.battleplan").write_bytes(b"BPRECORD" + struct.pack("<I", 8))
            return 0, "", ""
        if "inspect" in args:
            return 0, "content_verified=true sessions=1 branches=1 runs=1\ncollector_sha256=abcdef\n", ""
        hour = args[args.index("--hour") + 1]
        name = args[args.index("--hour") - 1].name
        if name == "no-progress.hoi4":
            assert b"transfer_progress" not in (self.out / name).read_bytes()
            out = oracle(hour, ["AirTransferInputs"]).replace("field: replay 0, save 1", 'Air transfer 44 progress: replay 120000, save "absent"')
            if self.fault == "unadmitted":
                return 0, oracle(hour, []), ""
            if self.fault == "short-control":
                return 1, out.partition("Boundary witness")[0], ""
            return 1, out, ""
        self.queries.append((hour, name))
        groups = ["WeatherProvinces"] if hour < HOUR else []
        if hour == HOUR and self.fault in ("old-date", "other-date") and program != "ours":
            date = 919791264 if self.fault == "old-date" else 43791240
            out = oracle(hour, ["war-goal inventories"]).replace(
                "field: replay 0, save 1", f"WargoalJustifications AAA[0].start: replay Some({date}), save None")
            return 1, out, ""
        if hour == HOUR and program == "ours" and self.fault in ("wrong-count", "missing-mission", "shifted"):
            groups = ["AirMissionInputs"]
            detail = {
                "wrong-count": "effective_planes_count: replay Some(5), save Some(4)",
                "shifted": "effective_planes_count: replay Some(8), save Some(4)",
                "missing-mission": 'registration: replay "absent", save "present"',
            }[self.fault]
            return 1, oracle(hour, groups).replace("field: replay 0, save 1", f"air mission 116 {detail}"), ""
        out = oracle(hour, groups)
        if self.fault == "mismatch" and program == "ours":
            out = out.replace("replay 0", "replay 2")
        return (9 if self.fault == "exit" else int(bool(groups))), out, ""

    def end(self):
        if self.fault == "late-write":
            self.saved.write_bytes(self.saved.read_bytes() + b"changed")


class Check(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parent)
        self.addCleanup(temporary.cleanup)
        self.work = Path(temporary.name)
        self.input = self.work / "input.hoi4"
        self.input.write_bytes(b"HOI4binJ(\x01\x00\x0c\x00" + struct.pack("<i", HOUR - 71) + CAMPAIGN.encode())

    def test_clock_gap_after_attach(self):
        driver = dated.Dated.__new__(dated.Dated)
        driver.look_at_game = lambda what: None
        driver.game = SimpleNamespace(hangs=lambda: False)
        driver.recorder = None
        driver.clock = SimpleNamespace(poll=lambda: None)
        driver.say = lambda message: None
        driver.picture_of_trouble = lambda name: None
        driver.load, driver.seed = LOAD, SEED
        current = dict(hour=HOUR, paused=True, play_session_started_at=LOAD, seed=SEED)
        with patch.object(driver, "now", side_effect=[None, None, current]):
            self.assertEqual(driver.clock_at(HOUR), current)
        with patch.object(driver, "now", side_effect=[None, dict(current, play_session_started_at=LOAD + 1)]):
            with self.assertRaisesRegex(Stop, "Unexpected load"):
                driver.clock_at(HOUR)
        with patch.object(driver, "now", return_value=None), patch.object(time, "monotonic", side_effect=[0, 61]):
            with self.assertRaisesRegex(Stop, "60 seconds"):
                driver.present()
        driver.clock = SimpleNamespace(poll=lambda: 1)
        with patch.object(driver, "now", return_value=None):
            with self.assertRaisesRegex(Stop, "clock reader exited"):
                driver.present()

    @patch.object(dated, "nobody_plays", lambda: None)
    def test_private_full_run(self):
        for fault, diagnostic in [("clean", ""), ("rewrite", ""), ("old-date", ""), ("late-write", "changed after the next frame"),
                                  ("other-date", "FAIL 60760848 judge exit"),
                                  ("unordered", "Unordered frame or save"),
                                  ("drops", "Lost or truncated"), ("exit", "FAIL 60760847 oracle exits"),
                                  ("mismatch", "FAIL 60760847 judge exit"),
                                  ("unadmitted", "transfer progress"), ("short-control", "transfer progress")]:
            with self.subTest(fault=fault):
                trial = Trial(self.work / fault, self.input, fault)
                earlier = trial.asked.profiles / "run01" / "save games"
                earlier.mkdir(parents=True)
                old = earlier / "keep.hoi4"
                old.write_bytes(b"old")
                if diagnostic:
                    with self.assertRaises(Stop) as error:
                        trial.execute()
                    self.assertIn(diagnostic, str(error.exception) + trial.result.read_text())
                else:
                    trial.execute()
                    self.assertTrue(trial.report["passed"])
                    self.assertEqual((trial.out / "dated.hoi4").read_bytes(), trial.saved.read_bytes())
                    self.assertEqual(trial.report["first_closed_sha256"] != trial.report["save_sha256"], fault == "rewrite")
                    self.assertEqual(trial.queries, [(HOUR-1, "before.hoi4")] * 2 + [(HOUR, "dated.hoi4")] * 2)
                self.assertEqual(old.read_bytes(), b"old")
                self.assertEqual(trial.refreshes, [HOUR-2, HOUR-1])

    @patch.object(dated, "nobody_plays", lambda: None)
    def test_failure_names_the_original_step(self):
        for fault, reason, step in [
            ("missing-pause", "Expected pause at 60760777", "loading the isolated profile"),
            ("unrelated", "Wrong saved campaign", "inspect and compare"),
        ]:
            with self.subTest(fault=fault):
                trial = Trial(self.work / fault, self.input, fault)
                with self.assertRaisesRegex(Stop, reason):
                    trial.execute()
                self.assertEqual(trial.doing, step)
                self.assertEqual(trial.queries, [])

        trial = Trial(self.work / "observe", self.input, "clean")
        with patch.object(dated, "observe_save", side_effect=Stop("save watch failed")), \
                patch.object(trial, "advance", side_effect=lambda hour: setattr(trial, "hour", hour)):
            with self.assertRaisesRegex(Stop, "save watch failed"):
                trial.execute()
        self.assertEqual(trial.doing, "observing the dated save and its capture")
        self.assertEqual(trial.queries, [])

    @patch.object(dated.tickets, "held", lambda: {"game"})
    @patch.object(dated.Dated, "watch_for_others", lambda self: None)
    @patch.object(dated.Dated, "tell_recorders", lambda *args: None)
    def test_uses_the_supplied_shipping_recorder_and_runtime(self):
        inputs = self.work / "inputs"
        z4 = self.work / "z4"
        ship = z4 / "bin_ship"
        reference = inputs / "reference/programs/19f46a0997"
        save = inputs / "captures/saves" / dated.INPUTS["1936"]
        work = self.work / "output"
        for folder in (inputs / "game", save.parent, ship, reference, work):
            folder.mkdir(parents=True)
        (inputs / "game/hoi4.exe").touch()
        save.write_bytes(self.input.read_bytes())
        (z4 / "parity_z4.exe").touch()
        (work / "parity_saves_joined.exe").touch()
        for name in game.PROGRAMS:
            (reference / name).write_bytes(b"reference")
        for name in ("collector.dll", "battleplan-cli.exe", "SDL3.dll"):
            (ship / name).write_bytes(b"ship")
        (ship / game.RECORDER).write_bytes(game.OF_BLOOD)
        if hasattr(game, "identity"):
            import shutil
            shutil.copytree(reference, z4 / "bin_today")
            game.identity.save(z4, False, ["ship", "today"])
        options = SimpleNamespace(era="1936", plan=False, month_end=False, inputs=inputs, z4=z4,
                                  work=work, profiles=self.work / "profile", finished=None)

        def check(driver):
            self.assertEqual(driver.cli("ship").name, game.RECORDER)
            self.assertEqual(driver.cli("today").name, "battleplan-cli.exe")
            self.assertEqual(driver.cli("today").read_bytes(), b"reference")
            for file in ship.iterdir():
                self.assertEqual((driver.programs("ship") / file.name).read_bytes(), file.read_bytes())

        with patch.object(dated.Dated, "execute", check), patch.object(dated, "destinations", lambda args: None):
            self.assertEqual(dated.run_one(options), 0)
        if hasattr(game, "identity"):
            (ship / "collector.dll").write_bytes(b"another build")
            with self.assertRaisesRegex(Stop, "differs from the Z4 build"):
                dated.stage_programs(z4, reference, self.work / "changed")

    @patch.object(dated, "nobody_plays", lambda: None)
    def test_finished_rechecks_the_recording_and_never_writes_to_the_play(self):
        played = Trial(self.work / "played", self.input, "rewrite")
        played.execute()
        files = {path: path.read_bytes() for path in played.out.rglob("*") if path.is_file()}
        for fault in ("clean", "wrong-count", "missing-mission", "shifted"):
            trial = Trial(self.work / fault, self.input, fault)
            if fault == "clean":
                trial.judge_finished(played.out, played.report)
                self.assertTrue(trial.report["passed"])
            else:
                with self.assertRaisesRegex(Stop, "Two-hour save comparison failed"):
                    trial.judge_finished(played.out, played.report)
                self.assertEqual(trial.report["open"], [f"{HOUR}: AirMissionInputs: 1 differences"])
                self.assertEqual(trial.bad, 0, "The shared checks must still agree")
            self.assertEqual(trial.refreshes, [])
        with self.assertRaisesRegex(Stop, "Expected a paused initial clock"):
            trial.judge_finished(played.out, dict(played.report, initial_clock=dict(played.report["initial_clock"], paused=False)))
        with self.assertRaisesRegex(Stop, "Settled save has changed"):
            trial.judge_finished(played.out, dict(played.report, save_sha256="wrong"))
        self.assertEqual(files, {path: path.read_bytes() for path in played.out.rglob("*") if path.is_file()})

    def test_schedule(self):
        self.assertEqual(dated.schedule(self.input).target, HOUR)
        end = dated.schedule(self.input, month_end=True)
        self.assertEqual(game.date_of(end.target - 1), "1936.3.31.24")
        self.assertEqual(end.name, "autosave_date_1936_04_01_01.hoi4")
        first = 60815880
        self.input.write_bytes(b"HOI4binJ(\x01\x00\x0c\x00" + struct.pack("<i", first) + CAMPAIGN.encode())
        war = dated.schedule(self.input)
        self.assertGreater(war.target - 48, first)
        self.assertEqual(game.date_of(war.target), "1942.6.18.1")
        self.assertEqual(game.date_of(dated.schedule(self.input, True).target), "1942.7.1.1")
        self.input.write_bytes(b"HOI4bin")
        with self.assertRaisesRegex(Stop, "Unknown input header"):
            dated.schedule(self.input)

    def test_only_header_date_changes(self):
        save = self.work / "dated.hoi4"
        header = (f'HOI4txt\r\ndate="1936.3.4.1"\r\ngame_unique_seed={SEED}\r\n'
                  f'game_unique_id="{CAMPAIGN}"\r\n').encode()
        body = b'block={\r\n\tdate="1936.3.4.1"\r\n}\r\n\xff'
        save.write_bytes(header + body)
        copy = self.work / "before.hoi4"
        dated.previous_save(save, copy, dated.schedule(self.input), SEED)
        self.assertEqual(copy.read_bytes(), header.replace(b"3.4.1", b"3.3.24") + body)
        self.assertEqual(save.read_bytes(), header + body)
        for broken in [header.replace(b"3.4.1", b"3.4.2"), header + b'date="1936.3.4.1"\n',
                       header.replace(b"125", b"126"), header.replace(b"0123", b"0124")]:
            save.write_bytes(broken)
            with self.assertRaises(Stop):
                dated.previous_save(save, self.work / "bad.hoi4", dated.schedule(self.input), SEED)

    def test_binary_copy_uses_text_save(self):
        trial = Trial(self.work / "binary", self.input, "")
        trial.asked.keywords = self.work / "keywords.tsv"
        trial.asked.keywords.write_bytes(b"801\tdate\n802\tgame_unique_seed\n803\tgame_unique_id\n")
        data = (b"HOI4bin" + struct.pack("<HHHi", 801, 1, 12, HOUR)
                + struct.pack("<HHHi", 802, 1, 12, SEED)
                + struct.pack("<HHHH", 803, 1, 15, len(CAMPAIGN)) + CAMPAIGN.encode())
        saved = self.work / "binary.hoi4"
        saved.write_bytes(data)
        text = trial.text_save(saved)
        dated.previous_save(text, self.work / "copy.hoi4", trial.plan, SEED)
        self.assertIn(b'date="1936.3.3.24"', (self.work / "copy.hoi4").read_bytes())
        self.assertEqual(saved.read_bytes(), data)

    def test_pair_of_witnesses(self):
        before, at = sample(HOUR - 1, 10), sample(HOUR, 20)
        path = self.work / "spool.0000.h4s"
        path.write_bytes(before + at)
        self.assertEqual(dated.witnesses(self.work, SESSION, LOAD, HOUR), (10, 20))
        path.write_bytes(sample(HOUR - 1, 10, 2) + sample(HOUR, 20, 2))
        self.assertEqual(dated.witnesses(self.work, SESSION, LOAD, HOUR), (10, 20))
        for damaged in [before + sample(HOUR, 20, 3), before[:4] + b"\x02" + before[5:] + at,
                        at, at + before, before + before + at, before + at[:-1],
                        before + at[:-1] + b"X", before + at[:44] + at]:
            path.write_bytes(damaged)
            with self.assertRaises(Stop):
                dated.witnesses(self.work, SESSION, LOAD, HOUR)

    def test_only_the_dated_frame_can_supply_equality(self):
        for group in ("WeatherProvinces", "WeatherRegions", "projects Raids", "AirTransferInputs", "AirMissionInputs",
                      "air wings", "war-goal inventories", "DivisionStatus", "UnitLeaderTraitExperience",
                      "construction resources map", "CombatLogObservers"):
            with self.subTest(group=group):
                self.assertTrue(dated.problems(oracle(HOUR - 1, []), oracle(HOUR, [group]), HOUR, SESSION))
                self.assertEqual(dated.problems(oracle(HOUR - 1, [group]), oracle(HOUR, []), HOUR, SESSION), [])

    def test_recount_of_the_control_must_match_its_own_rows(self):
        before = oracle(HOUR - 1, ["WeatherProvinces", "recount of ArmyTotals"]).replace(
            "    field: replay 0, save 1\nBoundary", "    ArmyTotals 4.owner_divisions: recorded 38, counted 30\nBoundary")
        at = oracle(HOUR, [])
        self.assertEqual(dated.problems(before, at, HOUR, SESSION),
                         [f"{HOUR-1}: recount of ArmyTotals: 1 differences"])
        clean = oracle(HOUR - 1, ["WeatherProvinces"])
        self.assertEqual(dated.problems(clean, at, HOUR, SESSION), [])
        self.assertEqual(dated.problems(clean, oracle(HOUR, ["recount of ArmyTotals"]), HOUR, SESSION),
                         [f"{HOUR}: recount of ArmyTotals: 1 differences"])
        for missing in ("", "Compared recount of ArmyTotals: 2"):
            bad = clean.replace("Compared recount of ArmyTotals: 3", missing)
            self.assertEqual(dated.problems(bad, at, HOUR, SESSION), [f"{HOUR-1}: ArmyTotals was not counted again"])

    def test_boundary_must_match_the_dated_frame(self):
        before = oracle(HOUR - 1, ["UnitLeaders"], failed="boundary")
        before = before.replace("unit: recorded 5, save 5, gap +0", "unit: recorded 4, save 5, gap +1")
        at = oracle(HOUR, [])
        self.assertEqual(dated.problems(before, at, HOUR, SESSION), [])
        self.assertTrue(dated.problems(before, at.replace("unit: recorded 5, save 5, gap +0",
                                                        "unit: recorded 6, save 5, gap -1"), HOUR, SESSION))

    def test_matching_reports_can_both_be_bad(self):
        before, at = oracle(HOUR - 1, []), oracle(HOUR, [])
        for bad in [oracle(HOUR, [], carried="; 1 comparison groups or sliced scopes carried, not compared"),
                    oracle(HOUR, [], failed="WeatherRegions"),
                    at.replace("Compared WeatherProvinces: 12", "Compared WeatherProvinces: 0"),
                    at.replace("Compared Raids: 2", "Compared Raids: 0"),
                    at.replace("Compared AirTransferInputs: 1", ""),
                    at.replace("Compared AirRegionalMissions: 4", "Compared AirRegionalMissions: 3"),
                    at.replace("Compared AirMissionCounts: 2", ""),
                    at.replace("Compared AirWings fuel columns: 5", ""),
                    at.replace("Compared Campaign.start: 1", ""),
                    at.replace("Compared recount of TagHolders: 3", ""),
                    at.replace("Compared recount of ArmyTotals: 3", ""),
                    at.replace("Compared recount of ResearchInputs: 3", "Compared recount of ResearchInputs: 2"),
                    at.replace("Limitations:", "Limitations:\n  recounts that could not be made: 1 entries\n    ArmyMix: x").replace("Compared recount of ArmyMix: 3", ""),
                    at.replace("Compared AirLossEvents: 10", ""),
                    at.replace("DivisionModelInputs", "OtherTable"),
                    at.replace("Limitations:", "Limitations:\n    WeatherProvinces.temperature: 12 rows not recorded"),
                    at.replace("5 air wings", "4 air wings"),
                    at.replace("Differences: 0", "Differences: 0\nAll 1 differences, by group:"),
                    at.replace("  TradeRoutes: 4 rows", "  TradeRoutes: missing"),
                    at.replace("session 72", "session 73"), at.replace("Differences: 0", "Differences: 1"),
                    at.replace("unit: recorded 5", "unit: recorded unavailable"),
                    at.replace("done", ""), at.replace("32 exact", "0 exact")]:
            self.assertTrue(dated.problems(before, bad, HOUR, SESSION))
        self.assertTrue(dated.problems(before.replace("Limitations:", "Limitations:\n    DivisionStatus.experience: 5 rows without a fresh save comparison"), at, HOUR, SESSION))
        self.assertTrue(dated.problems(before, at.replace("unit: recorded 5, save 5, gap +0", "unit: recorded 4, save 5, gap +1"), HOUR, SESSION))


if __name__ == "__main__":
    unittest.main()
