"""Faults that used to pass when the two programs answered different questions."""
import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

import judge as runner


TREE = runner.blood.TREE


class Evidence(unittest.TestCase):
    def test_missing_or_stale_publication(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "allowed.csv"
            words = ["data", "export", "--out", path.name]
            reply = runner.asks.fields({"path": str(path)})
            before = runner.asks.destination(words, path.parent)
            path.with_name("diverted.csv").write_text("a,b\n1,2\n")
            with self.assertRaisesRegex(runner.asks.Wrong, "no new output"):
                runner.asks.publication(before, reply)
            path.write_text("a,b\n1,2\n")
            runner.asks.publication(before, reply)
            with self.assertRaisesRegex(runner.asks.Wrong, "no new output"):
                runner.asks.publication(runner.asks.destination(words, path.parent), reply)

    def test_headers_are_bound_to_the_cells_and_hour_in_order(self):
        def table():
            return runner.asks.fields({"semantics": [
                {"name": name, "role": role, "hour": 24, "value": value}
                for role, name, value in [("ColumnHeader", "Factories", ""), ("ColumnHeader", "Fielded Manpower", ""),
                                          ("Cell", "Factories", "15"), ("Cell", "Fielded Manpower", "1,000")]]})
        expected = runner.asks.table_cells(table())
        for change in ("headers", "cells", "hour"):
            widget = table()
            nodes = widget.semantics
            if change == "headers":
                nodes[0], nodes[1] = nodes[1], nodes[0]
            elif change == "cells":
                nodes[2]["value"] = "14"
            else:
                nodes[2]["hour"] = 23
            self.assertNotEqual(expected, runner.asks.table_cells(widget))

    def test_an_unwritten_surface_without_a_slash_is_a_gap(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "tests.txt"
            path.write_text("battle | naval-simulator | path | naval-simulator | not written\n")
            with mock.patch.object(runner.asks, "LIST", path):
                self.assertEqual(list(runner.inventory({})), [("not written", "battle", "naval-simulator")])

    def test_zero_step_table_is_refused_statically_and_non_list_do_is_not_walked(self):
        schema = {"commands": [], "globalArgs": {}, "$defs": {}}
        self.assertIn("it has no steps", runner.asks.faults({"about": "x", "from": [], "steps": []}, schema))
        self.assertEqual(list(runner.asks.inner_steps([{"do": "start"}])), [{"do": "start"}])

    def test_a_run_that_must_not_reach_a_snapshot_is_judged_by_its_absence(self):
        with tempfile.TemporaryDirectory() as folder:
            table = runner.asks.Table({"steps": []}, Path("unused"), Path(folder), {}, None, schema={"commands": [], "exitCodes": {}})
            child, seen = mock.Mock(returncode=0), Path(folder) / "seen.json"
            run = lambda **step: table.ended_run(child, {"play": [], "window": True, **step}, "end", ["seen"], Path(folder) / "end.json", b"", b"")
            with self.assertRaisesRegex(runner.asks.Wrong, "missing or empty snapshot seen"):
                run()
            run(unreached=["seen"])
            seen.write_text("{}", encoding="utf-8")
            with self.assertRaisesRegex(runner.asks.Wrong, "which it must not"):
                run(unreached=["seen"])

    def test_a_picture_of_one_colour_is_refused_unless_the_step_says_that_it_is_flat(self):
        import alike
        import numpy

        with tempfile.TemporaryDirectory() as folder:
            table = runner.asks.Table({"steps": []}, Path("unused"), Path(folder), {}, None, schema={"commands": [], "exitCodes": {}})
            child = mock.Mock(returncode=0)
            pictures = {"plain": numpy.zeros((4, 4, 3), numpy.uint8), "shows": numpy.arange(48, dtype=numpy.uint8).reshape(4, 4, 3)}
            for name, texels in pictures.items():
                (Path(folder) / f"{name}.png").write_bytes(alike.png_of(texels))
            for name, flat, wrong in (("plain", [], "blank picture"), ("plain", ["plain"], None), ("shows", ["shows"], "not one colour"), ("shows", ["plain"], None)):
                step = {"play": [], "window": True, "flat": flat, "shots": {Path(folder) / f"{name}.png": None}}
                run = lambda: table.ended_run(child, step, "end", [], Path(folder) / "end.json", b"", b"")
                with self.subTest(name=name, flat=flat):
                    if wrong:
                        with self.assertRaisesRegex(Exception, wrong):
                            run()
                    else:
                        run()

    def test_timeout_still_fails_when_the_timed_out_step_expects_a_failure(self):
        with tempfile.TemporaryDirectory() as folder:
            table = runner.asks.Table({"steps": []}, Path("unused"), Path(folder), {}, None, schema={"commands": [], "exitCodes": {}})
            self.addCleanup(table.end)
            with self.assertRaisesRegex(runner.asks.Cut, "elapsed"), table.limited(0, wall=0.05):
                table.over = "more than 0.05 s elapsed"
                # Step accepts any exit code (ends=None) and returns without raising.
                child = mock.Mock(returncode=1)
                table.ended_run(child, {"play": [], "ends": None}, "end", [], Path(folder) / "end.json", b"", b"")

    def test_t142_stop_sessions_timeout_clamped_timeout_ring_share(self):
        import subprocess
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            # 1. stop_sessions raises Wrong on TimeoutExpired even if the session folder disappears afterwards.
            (root / "agent" / "sessions" / "hung").mkdir(parents=True)
            table = runner.asks.Table({"steps": []}, Path("unused"), root, {"BATTLEPLAN_AGENT_DIR": str(root / "agent")}, None,
                                      schema={"commands": [{"name": "app click", "args": {"properties": {"timeout": {"type": "number"}}}}], "exitCodes": {}}, patience=3)
            self.addCleanup(table.programs.__exit__)
            def fake_stop(session):
                if session == "--all":
                    (root / "agent" / "sessions" / "hung").rmdir()
                    return subprocess.TimeoutExpired(["session", "stop", "--all"], 30)
                return None
            with mock.patch.object(table, "stopped", side_effect=fake_stop):
                with self.assertRaisesRegex(runner.asks.Wrong, "timed out"):
                    table.stop_sessions()

            # 2. Table.words clamps scaled --timeout to MAX_TIMEOUT (3600) on a busy machine.
            self.assertEqual(table.words(["app", "click", "Play", "--timeout", "3000"]), ["app", "click", "Play", "--timeout", "3600"])

            # 3. widgets-shares/ring-by-hand share_of handles >99% and <1% without failing.
            ring = runner.read(TREE / "e2e/widgets-shares/asks/ring-by-hand.json")
            share_line = next(line for step in ring["steps"] if isinstance(step, dict) for line in step.get("check", []) if line.startswith("share_of = "))
            table.true([share_line], "ring")
            share_of = table.names["share_of"]
            self.assertEqual(share_of("Factories >99%"), 99.0)
            self.assertEqual(share_of("Other <1%"), 1.0)

    def test_t102_t103_recorder_busy_schema_and_retired_switches(self):
        schema = {
            "exitCodes": {"0": "ok", "1": "failed", "2": "usage", "5": "busy"},
            "commands": [
                {"name": "record start", "unstable": False, "errors": [{"code": "recorder.busy", "class": "busy"}]},
                {"name": "record stop", "unstable": False, "errors": [{"code": "recorder.notRecording", "class": "unavailable"}]},
            ],
            "$defs": {},
        }
        with tempfile.TemporaryDirectory() as folder:
            table = runner.asks.Table({"steps": []}, Path("unused"), Path(folder), {}, None, schema=schema)
            self.addCleanup(table.end)
            busy_start = runner.asks.fields({"ok": False, "command": "record start", "error": {"code": "recorder.busy", "class": "busy", "message": "busy"}})
            busy_stop = runner.asks.fields({"ok": False, "command": "record stop", "error": {"code": "recorder.busy", "class": "busy", "message": "busy"}})
            # Declared recorder.busy with exit 5 passes.
            table.expect(["fails *", "error.code == 'recorder.busy' and error['class'] == 'busy' and exit == 5"], ["record", "start"], (5, busy_start, "", ""))
            # Wrong exit code (1 instead of 5) is refused.
            with self.assertRaisesRegex(runner.asks.Wrong, "its class busy is 5"):
                table.expect(["fails *"], ["record", "start"], (1, busy_start, "", ""))
            # Undeclared recorder.busy on record stop (matches answers.blood:288 gap on `record finish`) is refused by schema check.
            with self.assertRaisesRegex(runner.asks.Wrong, "which its schema doesn't list"):
                table.expect(["fails *"], ["record", "stop", "--waiting", "old"], (5, busy_stop, "", ""))
            # Retired switches checks in record-refused.json refuse --capture-mode, --compression, captureMode, compression, and tools/list errors.
            script = runner.read(TREE / "e2e/commands/asks/record-refused.json")
            table.true(script["steps"][0]["check"], "setup")
            help_check = next(step["so"][1] for step in script["steps"] if isinstance(step, dict) and "each" in step)
            schema_check = next(step[1] for step in script["steps"] if isinstance(step, list) and step[0] == ["schema", "dev", "record"])
            mcp_checks = next(step["so"] for step in script["steps"] if isinstance(step, dict) and step.get("answer") == "retired")
            table.true([help_check], "clean help", out="battleplan-cli dev record --out DIR")
            for leaked in ("--capture-mode", "--compression", "captureMode", "compression"):
                with self.assertRaises(runner.asks.Wrong):
                    table.true([help_check], "leaked help", out=f"battleplan-cli dev record --out DIR {leaked} x")
            clean_schema = runner.asks.fields({"commands": [{"name": "dev record", "args": {"properties": {"out": {"type": "string"}}}}]})
            table.true([schema_check], "clean schema", it=clean_schema)
            for prop in ("captureMode", "capture_mode", "compression"):
                bad_schema = runner.asks.fields({"commands": [{"name": "dev record", "args": {"properties": {prop: {"type": "string"}}}}]})
                with self.assertRaises(runner.asks.Wrong):
                    table.true([schema_check], f"leaked schema {prop}", it=bad_schema)
            clean_mcp = runner.asks.fields({"id": 1, "result": {"tools": [{"name": "dev_record", "description": "Record a game.", "inputSchema": {"properties": {"out": {"type": "string"}}}}]}})
            table.true(mcp_checks, "clean mcp", it=clean_mcp)
            for bad_mcp in (
                runner.asks.fields({"id": 1, "error": {"code": -32601, "message": "Method not found"}}),
                runner.asks.fields({"id": 1, "result": {"tools": []}}),
                runner.asks.fields({"id": 1, "result": {"tools": [{"name": "dev_record", "description": "Record.", "inputSchema": {"properties": {"captureMode": {"type": "string"}}}}]}}),
                runner.asks.fields({"id": 1, "result": {"tools": [{"name": "dev_record", "description": "Record with compression.", "inputSchema": {"properties": {"out": {"type": "string"}}}}]}}),
            ):
                with self.assertRaises(runner.asks.Wrong):
                    table.true(mcp_checks, "bad mcp", it=bad_mcp)


class Rest(unittest.TestCase):
    """A made-up program that says what it still has to do. A picture may only be taken when that is nothing."""

    def app(self, *reports, on_map=False):
        app = object.__new__(runner.e2e.App)
        app.here, app.known, app.on_map, app.deadline, app.clock = False, False, on_map, None, 0.0
        self.asked, left = [], list(reports)

        def debug():
            self.asked.append("state")
            work, due = left.pop(0) if len(left) > 1 else left[0]
            return {"resources": work, "nextDue": due}

        def own(words):
            self.asked.append(" ".join(words[:2]))
            return {"path": __file__}
        app.debug, app.own = debug, own
        return app

    def test_no_picture_while_work_is_under_way_or_has_arrived_unseen(self):
        for key in runner.e2e.BACKLOG:
            app = self.app(({"inFlight": 0, key: 2}, None), ({"inFlight": 0, key: 1}, None), ({"inFlight": 0}, None))
            app.look()
            self.assertEqual((self.asked.count("state"), self.asked[-1]), (4, "app shot"), key)

    def test_work_that_the_last_frame_began_is_waited_for(self):
        app = self.app(({"inFlight": 0}, None), ({"inFlight": 1}, None), ({"inFlight": 1}, None), ({"inFlight": 0}, None))
        app.look()
        self.assertEqual(self.asked.count("state"), 4)

    def test_the_first_and_later_stills_wait_for_every_stage_of_a_late_card(self):
        idle = ({"inFlight": 0}, None)
        working = ({"inFlight": 1}, None)
        arrived = ({"inFlight": 0, "arrived": 1}, None)
        for later in (False, True):
            with self.subTest(later=later):
                # The first frame can start work even after a previous look came to rest.
                # Hold the read past the old two-second timeout, then deliver a chain of 38 updates.
                stages = [working] * int(2.1 / runner.e2e.BETWEEN_LOOKS) + [working, arrived] * 38
                app = self.app(*([idle, idle] if later else []), *stages, idle, idle)
                if later:
                    app.still()
                    self.asked.clear()
                now = 0.0

                def advance(seconds):
                    nonlocal now
                    now += seconds

                with mock.patch.object(runner.e2e.time, "sleep", advance), mock.patch.object(runner.e2e.time, "monotonic", lambda: now):
                    app.still()
                self.assertGreater(now, 2.0)
                self.assertEqual(self.asked[-1], "app shot")
                self.assertGreater(self.asked.count("state"), len(stages))  # a turn past the 38th arrival

    def test_a_program_that_does_not_say_what_it_does_is_refused(self):
        with self.assertRaisesRegex(runner.inputs.Refused, "outstanding work"):
            self.app(({}, None)).look()

    def test_work_that_never_ends_fails_at_the_deadline(self):
        app = self.app(({"inFlight": 1}, None))
        app.deadline = runner.time.monotonic() + 0.2
        with self.assertRaisesRegex(runner.inputs.Refused, "deadline|still pending"):
            app.look()

    def test_map_whole_respects_the_script_deadline(self):
        app = self.app(({"inFlight": 0}, None), on_map=True)
        app.deadline = runner.time.monotonic() - 1.0
        with self.assertRaisesRegex(runner.inputs.Refused, "deadline"):
            app.map_whole()

    def test_a_page_that_fades_is_left_to_fade(self):
        still, fading = ({"inFlight": 0}, 0.4), ({"inFlight": 0}, 0.0)
        app = self.app(still)
        app.resting()
        self.assertEqual(app.clock, 1)
        app = self.app(still, fading, fading, fading, fading, still)
        app.resting()
        self.assertGreater(app.clock, 1)
        app = self.app(fading)
        app.resting()
        self.assertEqual(app.clock, runner.e2e.FADES)


class Turns(unittest.TestCase):
    def test_what_only_speaks_of_a_recorder_waits_for_no_game(self):
        said = {"steps": [[["schema"], "it.names == ['dev record']"], {"check": ["'Record Campaign' in seen"]}]}
        self.assertFalse(runner.asks.uses_recorder(said))
        for step in ([["dev", "detach", "--out", "x"]], [["dev", "record", "--out", "x"]], {"run": ["--helper"], "of": "battleplan-recorder"},
                     {"for": "a", "in": [1], "do": [[["record", "start"]]]}, {"play": [{"click": "Record Campaign"}]},
                     {"tell": "s", "message": {"params": {"name": "dev_record"}}}):
            self.assertTrue(runner.asks.uses_recorder({"steps": [step]}), step)

    def test_a_recorder_holds_the_ticket_and_the_lock_until_its_programs_are_gone(self):
        told, tickets = [], sys.modules["tickets"]

        @contextlib.contextmanager
        def noted(name):
            told.append(f"+{name}")
            yield
            told.append(f"-{name}")

        def table(*_):
            told.append("table")
            return "table", 0, None, None, 1, 1
        with mock.patch.object(runner.asks.os, "name", "nt"), mock.patch.object(runner.blood, "ticket", lambda kinds, why: noted("+".join(kinds))), \
             mock.patch.object(tickets, "game_lock", lambda: noted("lock")), mock.patch.object(runner.asks, "run_guarded", table):
            runner.asks.run_table("r", {"steps": [[["dev", "record"]]]}, None, 0)
            self.assertEqual(told, ["+light+game", "+lock", "table", "-lock", "-light+game"])
            told.clear()
            runner.asks.run_table("r", {"steps": [[["schema"]]]}, None, 0)
            self.assertEqual(told, ["table"])

    def test_parts_run_beside_each_other_while_memory_lasts_and_each_once(self):
        import threading

        running, most, lock = set(), [], threading.Lock()

        def part(name):
            with lock:
                running.add(name)
                most.append(len(running))
            runner.time.sleep(0.05)
            with lock:
                running.remove(name)
            return name
        for fits, wanted in ((lambda young: True, 3), (lambda young: False, 1)):
            most.clear()
            done = list(runner.started.beside(range(9), part, lambda: contextlib.nullcontext(), 3, fits=fits))
            self.assertEqual((sorted(done), max(most)), (list(range(9)), wanted))
        with mock.patch.object(runner.started, "promised", lambda: runner.started.SPARE + 2 * runner.started.SHARE):
            self.assertEqual([runner.started.room(young) for young in (0, 1, 2)], [True, True, False])
            for played in (True, False):
                with mock.patch.object(runner.blood, "played", lambda: played):
                    self.assertEqual(runner.e2e.alone_or_free(0), not played)


class Reports(unittest.TestCase):
    def setUp(self):
        folder = self.enterContext(tempfile.TemporaryDirectory())
        self.enterContext(mock.patch.dict(runner.os.environ, BATTLEPLAN_BLOOD_REFERENCE=folder, BATTLEPLAN_BLOOD_SCRATCH=folder))

    def test_picture_decisions_invalidate_the_verdict_but_not_the_recorded_request(self):
        with tempfile.TemporaryDirectory() as directory:
            script = Path(directory) / "window.json"
            decisions = script.with_name("pictures.toml")
            script.write_text('{"steps":[{"keep":"window"}]}')
            with mock.patch.object(runner.e2e, "DECISIONS", decisions):
                decisions.write_text("original")
                before = runner.fingerprint(script, "dark@1")
                asked = runner.asked(script, "dark@1")
                decisions.write_text("changed")
                self.assertNotEqual(before, runner.fingerprint(script, "dark@1"))
                self.assertEqual(asked, runner.asked(script, "dark@1"))

    def test_a_changed_input_of_a_command_table_invalidates_earlier_success(self):
        with tempfile.TemporaryDirectory() as directory, mock.patch.object(runner.asks, "ROOT", Path(directory)):
            folder = Path(directory) / "e2e/panel"
            folder.mkdir(parents=True)
            script = folder / "open.json"
            script.write_text("""{"steps": ["read_json(repository + '/e2e/panel/data.json')"]}""")
            data = folder / "data.json"
            data.write_text("1")
            first = runner.fingerprint(script, None)
            data.write_text("22")
            self.assertNotEqual(first, runner.fingerprint(script, None))

    def test_only_a_finished_run_with_unchanged_release_and_stack_publishes_passes(self):
        with tempfile.TemporaryDirectory() as directory, contextlib.ExitStack() as stack:
            root = Path(directory)
            program = root / "battleplan.exe"
            program.write_bytes(b"first")
            script = root / "table.json"
            script.write_text('{"stack":"test","steps":[["schema"]]}')
            case = ("commands/example", script, None)
            stack.enter_context(mock.patch.dict(runner.os.environ, BATTLEPLAN_BLOOD_REFERENCE=directory,
                                                BATTLEPLAN_JUDGE_DESKTOP="1"))
            stack.enter_context(mock.patch.object(tempfile, "tempdir", directory))
            stack.enter_context(mock.patch.object(runner, "cases", return_value=[case]))
            stack.enter_context(mock.patch.object(runner.inputs, "stack", return_value={}))
            stack.enter_context(mock.patch.object(runner.inputs, "stacks", return_value={"test": {}}))
            game = stack.enter_context(mock.patch.object(runner.inputs, "stack_bytes", return_value="original"))
            stack.enter_context(mock.patch.object(runner, "stack_bytes", runner.cache(game)))
            stack.enter_context(mock.patch.object(runner.asks, "run_table", return_value=(None, None, None, None, 1, 1, None)))
            stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
            stack.enter_context(contextlib.redirect_stderr(io.StringIO()))

            def workers(parts, run, *_args, **_kwargs):
                for index in parts:
                    yield run(index)
                    if action == "interrupt":
                        raise KeyboardInterrupt
                    if action == "swap":
                        program.write_bytes(b"second")
                    if action == "game":
                        game.return_value = "changed"

            stack.enter_context(mock.patch.object(runner.started, "beside", workers))
            for action in ("interrupt", "swap", "game", "clean"):
                with self.subTest(action=action):
                    program.write_bytes(b"first")
                    game.return_value = "original"
                    folder = root / action
                    args = [str(program), "--part", "1", "--out", str(folder)]
                    if action == "interrupt":
                        with self.assertRaises(KeyboardInterrupt):
                            runner.main(args)
                    else:
                        self.assertEqual(runner.main(args), int(action != "clean"))
                    program.write_bytes(b"first")
                    game.return_value = "original"
                    release = runner.release(program)
                    self.assertEqual(runner.collect({1: case}, {release[0]: release[1]}, [folder]), int(action != "clean"))

    def test_collector_controls_and_game_launcher_are_part_of_the_receipt(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            script = root / "table.json"
            script.write_text('{"steps":[{"collector":"game"}]}')
            standin = root / "tools/blood/collector_standin.py"
            launcher = standin.with_name("recorder_standin.c")
            for path in (standin, launcher):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("original")
            with mock.patch.object(runner, "__file__", str(standin.with_name("judge.py"))), mock.patch.object(runner.asks, "ROOT", root):
                for path in (standin, launcher):
                    with self.subTest(path=path):
                        before = runner.fingerprint(script, None)
                        path.write_text("changed")
                        self.assertNotEqual(before, runner.fingerprint(script, None))

    def test_a_changed_reference_invalidates_earlier_success(self):
        with tempfile.TemporaryDirectory() as directory:
            script = Path(directory) / "asks/table.json"
            kept = script.parent / "kept/cards.json"
            kept.parent.mkdir(parents=True)
            script.write_text('{"steps":[{"kept":"cards","is":{}}]}')
            kept.write_text('{"rating":1}')
            first = runner.fingerprint(script, None)
            kept.write_text('{"rating":2}')
            self.assertNotEqual(first, runner.fingerprint(script, None))

    def test_every_file_of_a_release_and_every_input_is_in_the_receipt(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            program = home / "build/battleplan.exe"
            made = home / "inputs/made/day.battleplan"
            for path in (program, program.with_name("battleplan-recorder.exe"), program.with_name("collector.dll"), made):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"one")
            script = home / "asks/table.json"
            script.parent.mkdir()
            script.write_text('{"recordings": {"campaign": "day"}, "steps": [1]}')
            with mock.patch.dict(runner.os.environ, BATTLEPLAN_BLOOD_REFERENCE=directory, BATTLEPLAN_BLOOD_SCRATCH=directory):
                for path in (program.with_name("battleplan-recorder.exe"), program.with_name("collector.dll")):
                    before = runner.release(program)[1]
                    path.write_bytes(b"another")
                    self.assertNotEqual(before, runner.release(program)[1])
                before = runner.fingerprint(script, None)
                made.write_bytes(b"another")
                self.assertNotEqual(before, runner.fingerprint(script, None))

    def test_the_lanes_and_their_shards_hold_every_part_once_and_leave_none_to_the_wrong_system(self):
        plan = dict(enumerate(runner.cases(), 1))
        self.assertNotIn("journey/steps", {name for name, _, _ in plan.values()})
        found = []
        for chosen in (["here"], *(["away", f"{shard}/8"] for shard in range(1, 9))):
            told = io.StringIO()
            with contextlib.redirect_stdout(told), contextlib.redirect_stderr(io.StringIO()):
                runner.main(["nowhere", "--list", "--lane", chosen[0], *(["--shard", chosen[1]] if chosen[1:] else [])])
            for line in told.getvalue().splitlines():
                found.append(int(line.split()[0]))
                self.assertNotIn("linux" if chosen == ["here"] else "windows", line.split()[-2:], line)
        self.assertEqual(sorted(found), sorted(plan))

    def test_a_partial_or_stale_set_of_results_cannot_pass(self):
        with tempfile.TemporaryDirectory() as directory, contextlib.redirect_stdout(io.StringIO()):
            folder = Path(directory)
            script = folder / "table"
            script.write_text('{"steps": [1, 2]}')
            plan = {1: ("widgets/lines", script, None)}
            row = {"case": "widgets/lines", "look": None, "sha256": runner.fingerprint(script, None), "program": "a", "system": "windows",
                   "part": 1, "passed": 2, "planned": 2, "error": None}
            collect = lambda: runner.collect(plan, {"windows": "a", "linux": "l"}, [folder])
            self.assertEqual(collect(), 1)
            receipt = folder / "1.json"
            receipt.write_text(json.dumps(row))
            self.assertEqual(collect(), 0)
            for changed in ({"passed": 1}, {"passed": 1, "planned": 1}, {"error": "cut"}):
                receipt.write_text(json.dumps({**row, **changed}))
                self.assertEqual(collect(), 1)
            for changed in ({"program": "b"}, {"sha256": "old"}):
                receipt.write_text(json.dumps({**row, **changed}))
                with self.assertRaisesRegex(runner.inputs.Refused, "wrong program"):
                    collect()
            receipt.write_text(json.dumps({**row, "system": "linux", "program": "l"}))
            self.assertEqual(collect(), 0)
            script.write_text('{"steps": [1, 2], "only": "windows"}')
            row["sha256"] = runner.fingerprint(script, None)
            receipt.write_text(json.dumps(row))
            self.assertEqual(collect(), 0)
            receipt.write_text(json.dumps({**row, "system": "linux", "program": "l"}))
            with self.assertRaisesRegex(runner.inputs.Refused, "can't judge it"):
                collect()
            receipt.write_text(json.dumps(row))
            (folder / "2.json").write_text(json.dumps(row))
            with self.assertRaisesRegex(runner.inputs.Refused, "duplicate"):
                collect()


class Surfaces(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))

    def test_appearance_checks_the_order_of_the_actual_controls(self):
        script = runner.read(TREE / "e2e/settings/asks/appearance.json")
        table = runner.asks.Table(script, Path("unused"), self.folder, {}, None, schema={"commands": [], "exitCodes": {}})
        self.addCleanup(table.end)
        checks = script["steps"][-1]["so"][:-1]
        names = ["Colour Scheme", "Theme", "Motion", "Transparency", "Chart Motion", "Smooth Number Transitions",
                 "Playback Frame Rate", "Font Size", "Interface Scale", "Word Wrapping"]
        tree = [{"role": "Button", "label": "Close Settings", "depth": 1}]
        tree.extend({"role": "Slider", "label": name, "depth": 2} for name in names)
        page = lambda: runner.asks.fields({"accessibility": tree})
        table.true(checks, "appearance", page_of_looks=page())
        tree[1], tree[2] = tree[2], tree[1]
        with self.assertRaises(runner.asks.Wrong):
            table.true(checks, "appearance", page_of_looks=page())

    def test_second_campaign_caps_are_independent_and_exact(self):
        script = runner.read(TREE / "e2e/widgets-menus/asks/second-campaign.json")
        checks = [line for step in script["steps"] if isinstance(step, dict) for line in step.get("so", []) if "cacheCap" in line]
        table = runner.asks.Table({}, Path("unused"), self.folder, {}, None, schema={"commands": [], "exitCodes": {}})
        self.addCleanup(table.end)
        memory = runner.asks.fields({"cacheCap": 12 << 20, "materialisedCap": 6 << 20,
                                     "cache": 0, "materialised": 0, "directory": 0, "lexicons": 0, "facts": 0, "marks": 0})
        table.true(checks, "memory", held=memory)
        memory["cacheCap"] -= 1
        with self.assertRaises(runner.asks.Wrong):
            table.true(checks, "memory", held=memory)


if __name__ == "__main__":
    unittest.main()
