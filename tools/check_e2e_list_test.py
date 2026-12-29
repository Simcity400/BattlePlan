"""Tests for tools/check-e2e-list.py and the tables it reads: python tools/check_e2e_list_test.py"""

import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
import unittest.mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("check_e2e_list", os.path.join(ROOT, "tools", "check-e2e-list.py"))
cel = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(cel)
asks = cel.asks

SCHEMA = {"exitCodes": {"0": "done", "1": "failed: x", "2": "usage: x"}, "globalArgs": {"data": {"type": "string"}}, "$defs": {"Envelope": {"type": "object"}}, "commands": [
    {"name": "app click", "unstable": False, "positional": ["target"], "result": {}, "errors": [{"code": "ui.notFound", "class": "usage"}],
     "args": {"required": ["target"], "properties": {"target": {"type": "string"}, "button": {"type": "string", "enum": ["primary", "secondary"]}, "noSettle": {"type": "boolean"}}}},
    {"name": "session stop", "unstable": False, "positional": ["id"], "needsOneOf": ["id", "all"], "result": {}, "errors": [], "args": {"properties": {"id": {"type": "string"}, "all": {"type": "boolean"}}}}]}


def listed(*lines, section="a.rs"):
    return cel.read_list("What it is.\n\nshell\nmap-modes\n\n[" + section + "]\n" + "\n".join(lines) + "\n")


def written(tests, fate="path", by="shell", state="not written"):
    return [f"{name} | shell | {fate} | {by} | {state}" for name in tests]


class Lists(unittest.TestCase):

    def test_a_whole_list_passes_and_a_test_with_two_lines_does_not(self):
        self.assertEqual(cel.list_findings(*listed(*written(["one", "two"]))), [])
        self.assertEqual([line.split(": ")[1] for line in cel.list_findings(*listed(*written(["one", "two", "one"])))], ["one has a line already"])

    def test_a_section_of_a_pull_request_has_as_many_lines_as_it_says(self):
        self.assertEqual(len(cel.list_findings(*listed(*written(["one"]), section="#7] 2\n[a.rs"))), 1)

    def test_a_line_says_only_what_the_head_knows(self):
        for change in (dict(fate="lost"), dict(by="nowhere"), dict(state="done"), dict(by="shell/case"), dict(fate="dropped", state="-"), dict(fate="unit", by="A7: it holds it")):
            self.assertEqual(len(cel.list_findings(*listed(*written(["a_plain_one"], **change)))), 1, change)


class Tables(unittest.TestCase):

    def test_a_table_and_the_line_of_its_test_point_to_each_other(self):
        table = {"about": "x", "from": ["a.rs a_plain_one"], "steps": [{"check": ["True"]}]}
        state = "waits for ours"
        surfaces, sections = listed(*written(["a_plain_one"], by="shell/case", state=state))
        self.assertEqual(cel.table_findings(sections, {"shell/case": table}, SCHEMA, surfaces), [])
        self.assertEqual(len(cel.table_findings(sections, {}, SCHEMA, surfaces)), 1)
        self.assertEqual(len(cel.table_findings(sections, {"shell/case": {**table, "from": []}}, SCHEMA, surfaces)), 2)

    def test_a_table_that_no_rust_test_asks_has_a_line_of_its_own(self):
        table, line = {"about": "x", "from": [], "steps": [{"check": ["True"]}]}, "shell/case | shell | script | shell/case | passes Rust"
        surfaces, sections = listed(line, section=asks.ALONE + "] 1\n[#x")
        sections = {asks.ALONE: (1, sections["#x"][1])}
        self.assertEqual(cel.list_findings(surfaces, sections), [])
        self.assertEqual(cel.table_findings(sections, {"shell/case": table}, SCHEMA, surfaces), [])
        self.assertEqual(len(cel.table_findings({}, {"shell/case": table}, SCHEMA, surfaces)), 1)
        self.assertEqual(len(cel.table_findings(sections, {}, SCHEMA, surfaces)), 1)

    def test_a_table_that_passed_is_noted_with_every_line_of_it(self):
        text = "head\n\n[a.rs]\na | shell | path | shell/x | waits for ours\nb | shell | path | shell/x | passes ours\nc | shell | path | shell/y | waits for made\n"
        now = asks.noted(text, "shell/x", "rust")
        self.assertEqual([line.split(" | ")[4] for line in now.splitlines()[3:]], ["passes Rust", "passes both", "waits for made"])
        self.assertEqual([line.split(" | ")[4] for line in asks.noted(now, "shell/x", "blood").splitlines()[3:]], ["passes both", "passes both", "waits for made"])
        self.assertEqual([line.split(" | ")[4] for line in asks.noted(now, "shell/y", "rust").splitlines()[3:]], ["passes Rust", "passes both", "passes Rust"])

    def test_a_line_points_to_a_table_that_names_it(self):
        table = {"about": "x", "from": ["a.rs a_plain_one"], "steps": [{"check": ["True"]}]}
        surfaces, sections = listed(*written(["a_plain_one"], by="shell/case", state="waits for ours"))
        self.assertEqual(len(cel.table_findings({}, {"shell/case": table}, SCHEMA, surfaces)), 1)

    def test_words_the_command_line_would_refuse_are_found(self):
        for words in (["app", "clack", "x"], ["app", "click"], ["app", "click", "x", "--colour", "red"], ["app", "click", "x", "--button", "left"], ["app", "click", "x", "--button"], ["session", "stop"]):
            self.assertIsNotNone(asks.wrong_words(words, SCHEMA), words)
        for words in (["app", "click", "x", "--button", "secondary", "--no-settle", "--data", "d"], ["session", "stop", "one"], ["session", "stop", "--all"], ["app", "$(word)"], ["app", "click", "--help"]):
            self.assertIsNone(asks.wrong_words(words, SCHEMA), words)

    def test_a_step_nobody_knows_and_an_expression_that_cannot_be_read_are_found(self):
        for step in ({"dance": 1}, {"check": ["a =="]}, [["app", "click", "$(a b)"]], [["app", "click", "x"], "fails ui.unheardOf"], {"for": "a", "in": [1], "do": [{"check": ["("]}]}, ["app", "click", "x"]):
            self.assertEqual(len(asks.faults({"about": "x", "from": [], "steps": [step]}, SCHEMA)), 1, step)


class Fields(unittest.TestCase):
    """Fields that are never there are found without a run."""

    ANSWER = {"$defs": {"Time": {"type": "object", "properties": {"hour": {"type": "integer"}, "date": {"type": ["string", "null"]}}}},
              "result": {"type": "object", "properties": {"open": {"type": "boolean"}, "rows": {"type": "array", "items": {"$ref": "#/$defs/Time"}}, "at": {"anyOf": [{"$ref": "#/$defs/Time"}, {"type": "null"}]}, "free": {}, "keys": {"type": "integer"}}}}

    def strays(self, *lines, **names):
        reader = asks.shapes.Reader()
        reader.names.update({"it": asks.shapes.answered(self.ANSWER["result"], self.ANSWER["$defs"]), **names})
        found = []
        for line in lines:
            kept = asks.KEPT.match(line)
            found += reader.line(kept[2] if kept else line, kept and kept[1])
        return found

    def test_what_a_reply_has_is_followed_and_what_it_never_has_is_named(self):
        self.assertEqual(self.strays("it.rows[0].hour == 3 and it.at.date is None and it.free.anything.at_all", "[row.hour for row in it.rows if row.date]", "it.rows[-1]['hour']", "it.get('open')", "it['keys'] == 1"), [])
        for wrong in ("it.row is None", "it.at.hours == 1", "it.rows[0].hours", "[row.day for row in it.rows]", "it['shut']", "it.open.wide", "one(it.rows, hour=1).minute", "it.keys == 1"):
            self.assertEqual(len(self.strays(wrong)), 1, wrong)

    def test_a_kept_value_keeps_its_fields_and_a_functions_own_names_are_left_alone(self):
        self.assertEqual(len(self.strays("first = it.rows[0]", "first.minute")), 1)
        self.assertEqual(self.strays("later = lambda seen: seen.whatever.it_has", "later(it)"), [])

    def test_a_snapshot_is_known_by_its_own_fields(self):
        seen = {"seen": asks.shapes.SEEN}
        self.assertEqual(self.strays("seen.app.map.camera == 'Walk' and widget(seen, 1).semantics[0].name == ''", **seen), [])
        self.assertEqual(len(self.strays("seen.app.map.camera.mode == 'Walk'", **seen)), 1)
        self.assertEqual(len(self.strays("widget(seen, 1).titel is None", **seen)), 1)


class Runs(unittest.TestCase):
    """The runner's own rules, on answers made up here."""

    def table(self, folder):
        return asks.Table({"steps": []}, Path("nothing"), Path(folder), {}, None, SCHEMA)

    def test_names_are_kept_filled_in_and_missing_fields_are_none(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            table.true(["rows = it.rows", "rows[0].name == 'a'", "it.gone is None and rows[0]['value'] is None"], "x", it=asks.fields({"rows": [{"name": "a"}, {"name": "b"}]}))
            self.assertEqual(table.filled(["$(len(rows))", "n$(len(rows))", "$*([row.name for row in rows])"]), [2, "n2", "a", "b"])
            for wrong in ("rows[0].name == 'b'", "rows[7]", "nobody"):
                with self.assertRaises(asks.Wrong):
                    table.true([wrong], "x")

    def test_a_place_ends_at_its_own_bracket_however_deep_it_goes(self):
        self.assertEqual([expression for *_, expression in asks.places("a $(f(g(h(1)))) b $('(' + x)")], ["f(g(h(1)))", "'(' + x"])
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            table.true(["far = 3"], "x")
            self.assertEqual(table.filled(["$(max(max(max(far, 1), 2), 3))", "to $(')' + str(far)) and on"]), [3, "to )3 and on"])
        self.assertEqual(len(asks.faults({"about": "x", "from": [], "steps": [[["app", "click", "$(len('a')"]]]}, SCHEMA)), 1)

    def test_a_run_is_judged_by_what_it_wrote_and_not_by_the_one_before(self):
        with tempfile.TemporaryDirectory() as folder:
            table, ended, last = self.table(folder), unittest.mock.Mock(returncode=0), Path(folder) / "end.json"
            last.write_text('{"a": 1}', encoding="utf-8")
            table.ended_run(ended, {"so": ["it.a == 1"]}, "end", [], last, b"", b"")
            last.unlink()
            table.ended_run(ended, {"so": ["it is None and end is None"]}, "end", [], last, b"", b"")

    def test_a_refusal_needs_its_code_and_the_exit_status_of_its_class(self):
        answer = lambda status, code: (status, asks.fields({"ok": False, "command": "app click", "error": {"code": code, "class": "usage"}}), "{}", "")
        with tempfile.TemporaryDirectory() as folder:
            table, words = self.table(folder), ["app", "click", "x"]
            table.expect(["fails ui.notFound"], words, answer(2, "ui.notFound"))
            table.expect(["fails *"], words, answer(2, "ui.notFound"))
            for lines, given in ((["fails ui.notFound"], answer(1, "ui.notFound")), (["fails ui.stale"], answer(2, "ui.notFound")), ([], answer(2, "ui.notFound")), (["fails *"], answer(2, "ui.unlisted"))):
                with self.assertRaises(asks.Wrong):
                    table.expect(lines, words, given)

    def test_a_reply_has_every_field_of_its_schema_and_no_other(self):
        schema = {"type": "object", "properties": {"n": {"type": "integer"}, "at": {"anyOf": [{"type": "null"}, {"$ref": "#/$defs/At"}]}}, "required": ["n"]}
        defs = {"At": {"type": "array", "items": {"type": "number"}}}
        asks.check_reply({"n": 1, "at": [1, 2.5]}, schema, defs)
        for wrong in ({}, {"n": 1.5}, {"n": 1, "more": 2}, {"n": 1, "at": ["x"]}, {"n": True}):
            with self.assertRaises(asks.Wrong):
                asks.check_reply(wrong, schema, defs)

    def test_a_data_read_cannot_repeat_a_key_in_the_same_reading_or_a_log_position(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            self.addCleanup(table.end)
            table.schema = {**SCHEMA, "commands": [{"name": "data read", "unstable": False, "result": {}}]}

            def read(**result):
                reply = asks.fields({"command": "data read", "ok": True, "result": result})
                table.expect([], ["data", "read", "file", "score"], (0, reply, "{}", ""))

            read(readings=[{"rows": [["GER", 1]]}, {"rows": [["GER", 2]]}])
            with self.assertRaisesRegex(asks.Wrong, "GER"):
                read(readings=[{"rows": [["GER", 2], ["GER", 1]]}])
            with self.assertRaisesRegex(asks.Wrong, "position"):
                read(occurrences=[{"position": 3}, {"position": 3}])

    def test_a_repeated_field_in_an_export_or_report_cannot_hide_a_wrong_answer(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            self.addCleanup(table.end)
            record = Path(folder) / "data.json"
            record.write_text('{"row": 5, "row": 3}')
            for expression in ("parsed(text(path))", "read_json(path)"):
                with self.subTest(expression=expression), self.assertRaisesRegex(ValueError, "duplicate field"):
                    table.value(expression, path=str(record))
            with self.assertRaises(asks.Wrong):
                table.run([{"check": []}])

    def test_a_reply_must_answer_the_asked_command_once(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            words = ["app", "click", "it"]
            for text in ('{"ok":true,"result":null}', '{"ok":true,"result":{}}',
                         '{"ok":true,"command":"session stop","result":{"x":1}}',
                         '{"ok":true,"command":"app click","result":{"x":0,"x":1}}'):
                with self.subTest(text=text), self.assertRaises(asks.Wrong):
                    table.expect([], words, table.answer(words, 0, text.encode(), b""))
            table.end()


    def test_the_steps_of_a_run_are_written_out_and_their_snapshots_named(self):
        taken = []
        steps = asks.played([3, {"seek": 5}, {"key": "ctrl+shift+Z"}, [{"click": [1, 2]}, "settle"], {"snapshot": "there"}, {"shot": "picture"}, {"snapshot": "C:/a/b.json"}], Path("run"), taken)
        self.assertEqual(steps[:5], [{"frames": {"count": 3, "dt": 1 / 60}}, {"app": {"Playback": {"Seek": 5}}}, {"key": {"name": "Z", "ctrl": True, "shift": True}}, {"click": {"x": 1, "y": 2}}, "settle"])
        self.assertEqual([steps[5]["snapshot"], steps[6]["shot"], steps[7]["snapshot"]], [str(Path("run/there.json")), str(Path("run/picture.png")), "C:/a/b.json"])
        self.assertEqual(taken, ["there"])
        self.assertEqual(asks.played([{"opened": "a"}], Path("run"), [])[0], {"app": {"Load": "a"}})

    def test_a_page_is_made_of_what_a_view_starts_with_and_what_is_different(self):
        start = {"view": {"kind": "a", "view": "b"}, "options": {"top": {"Count": 3}, "gone": {"Toggle": True}}, "zoom": 100}
        made = asks.document({"one": ["a/b", {"view": "a/b", "id": 9, "cell": ["0", 4, "1/2", 5], "options": {"top": {"Count": 5}, "gone": None}, "zoom": 125}], "two": []}, None, {"placements": {"a/b": start}, "layouts": {"defaults_version": 24}})
        first, second = made["pages"][0]["layouts"][0]["placements"]
        self.assertEqual((first["id"], first["cell"], first["options"]), (1, {"x": "0", "y": 0, "w": "1/3", "h": 8}, start["options"]))
        self.assertEqual((second["id"], second["cell"], second["options"], second["zoom"]), (9, {"x": "0", "y": 4, "w": "1/2", "h": 5}, {"top": {"Count": 5}}, 125))
        self.assertEqual((made["shown"], made["pages"][1]["label"], made["defaults_version"]), ("one", "Two", 24))

    def test_a_name_that_nothing_gives_is_found(self):
        self.assertEqual(asks.free_names("[part.name for part in it.parts if wanted(part)] + (lambda one: one + other)(1)"), {"it", "wanted", "other"})
        table = lambda *lines: {"about": "x", "from": [], "steps": [{"play": ["settle", {"snapshot": "seen"}], "so": list(lines)}]}
        self.assertEqual(asks.faults(table("kept = seen.app", "kept is end.app"), SCHEMA), [])
        self.assertEqual(len(asks.faults(table("seem.app is None"), SCHEMA)), 1)
        self.assertEqual(len(asks.faults({"about": "x", "from": [], "steps": [{"play": ["setle"]}]}, SCHEMA)), 1)

    def test_a_snapshot_never_takes_the_place_of_a_file_that_the_table_writes(self):
        table = lambda name: {"about": "x", "from": [], "steps": [{"write": "$(run)/big.json", "text": ""}, {"play": ["settle", {"snapshot": name}]}]}
        self.assertEqual(asks.faults(table("seen"), SCHEMA), [])
        self.assertEqual(len(asks.faults(table("big"), SCHEMA)), 1)

    def test_what_is_not_so_says_what_its_sides_are(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            table.true(["rows = it.rows"], "x", it=asks.fields({"rows": [{"n": 1}, {"n": 2}]}))
            self.assertEqual(list(table.parts("len(rows) == 3 and rows[0].n > 1")), ["len(rows) is 2", "rows[0].n is 1"])
            self.assertEqual(list(table.parts("all(row.n > 1 for row in rows)")), ['rows is [{"n": 1}, {"n": 2}]'])
            with self.assertRaisesRegex(asks.Wrong, "rows\\[1\\].n is 2"):
                table.true(["rows[1].n == 3"], "x")

    def test_tables_run_beside_each_other_and_each_says_how_it_ended(self):
        import contextlib
        import threading

        both = threading.Barrier(2, timeout=20)
        available = asks.started.SPARE + 2 * asks.started.SHARE
        with unittest.mock.patch.object(asks.started, "promised", return_value=available):
            answers = asks.started.beside(["a", "b"], lambda name: (both.wait() >= 0, name), contextlib.nullcontext, 2)
            self.assertEqual(sorted(answers), [(True, "a"), (True, "b")])

    @unittest.skipUnless(os.name == "nt", "the work of a job is known on Windows only")
    def test_a_table_whose_programs_work_too_long_is_cut_and_one_that_waits_is_not(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            with self.assertRaises(asks.Cut), table.limited(1):
                table.start([sys.executable, "-c", "while True: pass"]).wait()
                raise asks.Wrong("it gave no answer")
            for again in (table.start, table.call):
                with self.assertRaises(asks.Cut):
                    again([sys.executable, "-c", ""])
            table.end()
            table = self.table(folder)
            with table.limited(1):
                self.assertEqual(table.programs.run([sys.executable, "-c", "import time; time.sleep(2.5)"], 60).returncode, 0)
            with self.assertRaises(asks.Wrong), table.limited(1):
                raise asks.Wrong("it is not so")
            table.end()

    def test_a_card_is_read_when_it_has_arrived_and_rests(self):
        with tempfile.TemporaryDirectory() as folder, unittest.mock.patch.object(asks, "LOOKS_APART", 0):
            table = self.table(folder)

            def card(*shows):
                shows = iter(shows)
                return table.card_at(lambda name, **_: asks.fields({"tooltip": next(shows) if name == "app_hover" else None}), "at:1,2")

            self.assertEqual(card("before", "before", "mine", "mine"), "mine")
            self.assertEqual(card(None, None, "mine", "mine"), "mine")
            self.assertIsNone(card("before", None, None))
            late = iter([None, None, None, "card", "card"])
            answer = lambda name, **_: asks.fields({"tooltip": next(late) if name == "app_hover" else None})
            self.assertEqual(table.card_at(answer, "at:1,2", required=True), "card")
            table.within = 0
            with unittest.mock.patch.object(asks.time, "monotonic", side_effect=range(100)), self.assertRaisesRegex(asks.Wrong, "does not come to rest"):
                table.card_at(lambda name, **_: asks.fields({"tooltip": object() if name == "app_hover" else None}), "at:1,2")
            table.end()

    def test_expiry_overrules_an_expected_failure_and_a_late_success(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            with self.assertRaises(asks.Cut), table.limited(1):
                table.over = "expired while working"
                table.ended_run(unittest.mock.Mock(returncode=1), {"ends": 1}, "end", [], Path(folder) / "end.json", b"", b"")
            table.over = None
            with unittest.mock.patch.object(table.programs, "worked", return_value=2):
                with self.assertRaises(asks.Cut), table.limited(1):
                    pass
            table.within = 1
            table.call = lambda words, checks: (0, asks.fields({"ok": True, "result": {"n": 1}}), "{}", "")
            with unittest.mock.patch.object(asks.time, "monotonic", side_effect=[10, 12]), self.assertRaises(asks.Wrong):
                table.do_until({"until": ["app", "ui"], "so": ["it.n == 1"]})
            table.end()

    def test_expired_cleanup_fails_even_if_the_job_has_gone(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            path = Path(folder) / "agent" / "sessions" / "lost"
            path.mkdir(parents=True)

            def expires(*args, **kwargs):
                path.rmdir()
                raise subprocess.TimeoutExpired("stop", 30)

            with unittest.mock.patch.object(table.programs, "run", expires), self.assertRaisesRegex(asks.Wrong, "timed out"):
                table.end()

    def test_the_plan_and_all_its_outputs_must_exist(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            for steps in ([], [{"for": "x", "in": [], "do": [{"check": ["True"]}]}], [{"each": [], "so": ["True"]}]):
                with self.subTest(steps=steps), self.assertRaises(asks.Wrong):
                    table.run(steps)
            with self.assertRaisesRegex(asks.Wrong, "first"):
                table.ended_run(unittest.mock.Mock(returncode=0), {}, "end", ["first"], Path(folder) / "end.json", b"", b"")
            table.end()

    def test_a_conditional_loop_only_needs_rows_when_the_case_applies(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            self.addCleanup(table.end)
            step = {"for": "placed", "when": "$(sheet.size == 'normal')", "in": "$(sheet.widgets)", "do": [{"check": ["placed == 1"]}]}
            table.names["sheet"] = asks.fields({"size": "least", "widgets": []})
            table.run([step])
            table.names["sheet"]["size"] = "normal"
            with self.assertRaisesRegex(asks.Wrong, "no values"):
                table.run([step])
            table.names["sheet"]["widgets"] = [1]
            table.run([step])
            self.assertEqual(table.names["placed"], 1)
            with self.assertRaisesRegex(asks.Wrong, "boolean"):
                table.run([{**step, "when": "$(sheet.missing)"}])

    def test_failed_tables_lose_only_the_pass_for_the_program_that_failed(self):
        text = "test | where | path | x/y | passes both\n"
        self.assertTrue(asks.noted(text, "x/y", "rust", passed=False).endswith("passes ours\n"))
        ours = asks.noted(text, "x/y", "blood", passed=False)
        self.assertTrue(ours.endswith("passes Rust\n"))
        self.assertTrue(asks.noted(ours, "x/y", "rust", passed=False).endswith("waits for ours\n"))

    def test_the_places_of_a_grid(self):
        self.assertEqual(asks.grid([0, 10, 25, 20], 10), [[5, 15], [15, 15]])

    def test_a_full_computer_gets_more_time(self):
        with tempfile.TemporaryDirectory() as folder:
            table = asks.Table({"steps": []}, Path("nothing"), Path(folder), {}, None, SCHEMA, patience=3)
            self.assertEqual(table.words(["app", "click", "x", "--timeout", "20"]), ["app", "click", "x", "--timeout", "60"])
            self.assertEqual(table.words(["app", "click", "x", "--timeout", "1800"]), ["app", "click", "x", "--timeout", "3600"])
            self.assertEqual(table.words(["app", "click", "x", "--timeout", "3600"]), ["app", "click", "x", "--timeout", "3600"])
            for patience in (1, 3):
                table.patience = patience
                self.assertEqual(table.words(["app", "click", "x", "--timeout", "4000"])[-1], "4000", "a refusal is asked with it")

    def test_until_stops_at_whichever_comes_first_deadline_or_attempts(self):
        ok = (0, asks.fields({"ok": True, "command": "app click", "result": {"clicked": True}}), "{}", "")
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            table.within = 1
            calls = []
            table.call = lambda words, checks: (calls.append(words), ok)[1]
            with unittest.mock.patch.object(asks.time, "monotonic", side_effect=[100.0, 100.5, 101.5]):
                with self.assertRaises(asks.Wrong):
                    table.do_until({"until": ["app", "click", "x"], "so": ["False"]})
            self.assertEqual(len(calls), 2)
            table.within = 60
            calls.clear()
            with unittest.mock.patch.object(asks, "TRIES", 3), unittest.mock.patch.object(asks.time, "monotonic", return_value=100.0):
                with self.assertRaises(asks.Wrong):
                    table.do_until({"until": ["app", "click", "x"], "so": ["False"]})
            self.assertEqual(len(calls), 3)

    def test_until_stops_when_what_it_does_in_between_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            table = self.table(folder)
            refused = (2, asks.fields({"ok": False, "command": "app click", "error": {"code": "ui.notFound", "class": "usage"}}), "{}", "")
            ok = (0, asks.fields({"ok": True, "result": {"nodes": []}}), "{}", "")
            calls = []
            table.call = lambda words, checks: (calls.append(words), refused if words[1] == "click" else ok)[1]
            with self.assertRaisesRegex(asks.Wrong, "click y.*ui.notFound"):
                table.do_until({"until": ["app", "ui"], "between": ["app", "click", "y"], "so": ["False"]})
            self.assertEqual(len(calls), 2)

    def test_a_session_that_stays_fails_the_table_and_the_rest_is_let_go_all_the_same(self):
        with tempfile.TemporaryDirectory() as folder:
            agent, done = Path(folder) / "agent", lambda status: subprocess.CompletedProcess([], status, b'{"ok": %s}' % (b"true" if status == 0 else b"false"), b"no")

            def ended(refuses, folders=("a", "b"), at=agent):
                """What the table asked for at its end, and what it says went wrong. `refuses` gives the outcome of a stop."""
                for name in folders:
                    (at / "sessions" / name).mkdir(parents=True, exist_ok=True)
                    (at / "sessions" / f".{name}.lock").touch()
                table, asked = asks.Table({"steps": []}, Path("nothing"), Path(folder), {"BATTLEPLAN_AGENT_DIR": str(at)}, None, SCHEMA), []

                def run(command, seconds, **_):
                    asked.append(command[-1])
                    outcome = refuses(command[-1])
                    if isinstance(outcome, Exception):
                        raise outcome
                    if outcome == 0:
                        for name in folders if command[-1] == "--all" else [command[-1]]:
                            shutil.rmtree(at / "sessions" / name, ignore_errors=True)
                    return done(outcome)

                leave = table.programs.__exit__
                table.holds["x"] = lambda: asked.append("released")
                with unittest.mock.patch.object(table.programs, "run", run), unittest.mock.patch.object(asks.started.Programs, "__exit__", lambda *_: asked.append("ended")):
                    try:
                        table.end()
                        said = None
                    except asks.Wrong as wrong:
                        said = str(wrong)
                leave()
                return asked, said

            self.assertEqual(ended(lambda which: 0), (["released", "--all", "ended"], None))
            self.assertEqual(ended(lambda which: 1 if which == "--all" else 0), (["released", "--all", "a", "b", "ended"], None))
            for trouble in (1, subprocess.TimeoutExpired("x", 30), OSError("gone")):
                asked, said = ended(lambda which: trouble if which in ("--all", "b") else 0)
                self.assertEqual(asked, ["released", "--all", "a", "b", "ended"])
                self.assertRegex(said, "the sessions b don't stop")
            shutil.rmtree(agent)
            self.assertEqual(ended(lambda which: 0, folders=()), (["released", "ended"], None))
            with tempfile.TemporaryDirectory() as elsewhere:
                asked, said = ended(lambda which: 0, at=Path(elsewhere))
                self.assertEqual(asked, ["released", "ended"])
                self.assertRegex(said, "not this run's own: a, b")
                self.assertTrue((Path(elsewhere) / "sessions" / "a").is_dir())

    def test_private_environment_keeps_shader_cache_and_stub_folders_inside_run(self):
        with tempfile.TemporaryDirectory() as folder:
            run_dir = Path(folder)
            env = asks.private_environment(run_dir, run_dir / "bin" / "battleplan")
            shader_cache = Path(env["BATTLEPLAN_TEST_SHADER_CACHE"])
            self.assertIn(run_dir, shader_cache.parents)
            content = json.loads((run_dir / "private" / "roaming" / asks.APP / "content.json").read_text(encoding="utf-8"))
            game_dir, user_dir = Path(content["game_dir"]), Path(content["user_dir"])
            self.assertEqual(game_dir.parent.parent, run_dir)
            self.assertEqual(user_dir.parent.parent, run_dir)
            self.assertTrue((game_dir / "hoi4.exe").is_file() and (game_dir / "hoi4").is_file() and user_dir.is_dir())

    def test_the_folder_of_a_table_goes_when_nobody_wants_to_look_into_it(self):
        for wanted in (True, False):
            with asks.a_folder(lambda: wanted) as folder:
                (folder / "file").write_text("x", encoding="utf-8")
                os.chmod(folder / "file", 0o444)
            self.assertEqual(folder.exists(), wanted)
            if wanted:
                os.chmod(folder / "file", 0o777)
                shutil.rmtree(folder)

    def test_a_name_is_read_as_it_is_when_a_function_is_called(self):
        with tempfile.TemporaryDirectory() as folder:
            table = asks.Table({"steps": []}, Path("nothing"), Path(folder), {}, None, SCHEMA)
            table.true(["more = lambda: it.count + added", "added = 1", "more() == 3"], "a test", it=asks.fields({"count": 2}))
            table.true(["added = 5", "more() == 15"], "a test", it=asks.fields({"count": 10}))
            table.do_check({"check": ["it.count == 10 and more() == 15"]})
        self.assertEqual(len(asks.faults({"about": "x", "from": [], "steps": [{"check": ["size = 1"]}]}, SCHEMA)), 1)

    def test_what_has_changed_since_it_was_kept_is_named(self):
        with tempfile.TemporaryDirectory() as folder, unittest.mock.patch.object(asks, "SCRIPTS", Path(folder)):
            (Path(folder) / "shell" / "asks").mkdir(parents=True)
            keeping = asks.Table({"steps": []}, Path("nothing"), Path(folder), {}, None, SCHEMA, place="shell", freezing=True)
            keeping.do_kept({"kept": "x", "is": {"a": 1, "b": f"{folder}/c"}})
            now = asks.Table({"steps": []}, Path("nothing"), Path(folder), {}, None, SCHEMA, place="shell")
            now.do_kept({"kept": "x", "is": {"a": 1, "b": f"{folder}/c"}})
            with self.assertRaisesRegex(asks.Wrong, "1 of 2 are not what they were, first a"):
                now.do_kept({"kept": "x", "is": {"a": 2, "b": f"{folder}/c"}})
            keeping.do_kept({"kept": "x", "is": {"a": 1, "b": None}})
            for wrong in ({"a": 1}, {"a": 1, "b": None, "c": None}, {"a": True, "b": None}):
                with self.subTest(wrong=wrong), self.assertRaises(asks.Wrong):
                    now.do_kept({"kept": "x", "is": wrong})
            with self.assertRaises(asks.Wrong):
                keeping.do_kept({"kept": "x", "is": {}})

    def test_the_games_words_are_kept_as_a_digest_and_its_numbers_as_they_are(self):
        with tempfile.TemporaryDirectory() as folder, unittest.mock.patch.object(asks, "SCRIPTS", Path(folder)):
            (Path(folder) / "shell" / "asks").mkdir(parents=True)
            table = lambda **more: asks.Table({"steps": []}, Path("nothing"), Path(folder), {}, None, SCHEMA, place="shell", **more)
            card = lambda *lines: {"kept": "x", "digest": "words", "is": {"1,2": {"title": "A fort, Level 5", "lines": list(lines)}}}
            table(freezing=True).do_kept(card("It holds 0/1000 men", "3    4", "Growth: -0.5%"))
            kept = (Path(folder) / "shell" / "asks" / "kept" / "x.json").read_text(encoding="utf-8")
            self.assertEqual([part[13:] for part in json.loads(kept)["1,2"]["lines"]], ["0 1000", "", "-0.5%"])
            self.assertIn('"3    4"', kept)
            self.assertFalse([word for word in ("fort", "Level", "holds", "men", "Growth") if word in kept])
            table().do_kept(card("It holds 0/1000 men", "3    4", "Growth: -0.5%"))
            for wrong in (("It holds 0/1001 men", "3    4", "Growth: -0.5%"), ("It has 0/1000 men", "3    4", "Growth: -0.5%"), ("It holds 0/1000 men", "3    5", "Growth: -0.5%"), ("It holds 0/1000 men", "3    4", "Growth: 0.5%"), ("It holds 0/1000 men", "3    4")):
                with self.assertRaisesRegex(asks.Wrong, "it says .*A fort, Level 5"):
                    table().do_kept(card(*wrong))
        self.assertEqual(len(asks.faults({"about": "x", "from": [], "steps": [{"kept": "x", "is": {}, "digest": "word"}]}, SCHEMA)), 1)


class Around(unittest.TestCase):
    """What stands around a program."""

    def test_the_text_of_a_screen_is_read_without_what_moves_the_cursor(self):
        import standin

        self.assertEqual(standin.plain("\x1b[2J\x1b[1;1H<<begin 0>>\r\nbattle\x1b[3Cplan: unknown\x1b]0;title\x07 argument\x1b[?25h"), "<<begin0>>battleplan:unknownargument")

    def test_a_recorder_that_refuses_is_heard(self):
        import standin

        class Asked:
            def __init__(self):
                self.said = b""

            def taken(self, last):
                import io

                held = json.dumps({"command": "record stop"}).encode()
                stream = io.BytesIO(len(held).to_bytes(4, "little") + held)
                stream.write = lambda bytes_: setattr(self, "said", bytes_)
                return stream, lambda: None

        recorder = object.__new__(standin.Recorder)
        recorder.pipe, recorder.version, recorder.answers, recorder.asked = Asked(), 3, {"record stop": {"refused": {"code": "recorder.notRecording"}}}, []
        recorder.serve(1)
        self.assertEqual(json.loads(recorder.pipe.said[4:]), {"schemaVersion": 3, "command": "record stop", "ok": False, "error": {"code": "recorder.notRecording"}})


    def test_a_recorder_that_nobody_asked_can_be_closed_and_a_program_is_ended(self):
        import standin

        with tempfile.TemporaryDirectory() as folder:
            recorder = standin.Recorder(rf"\\.\pipe\battleplan-asks-test-{os.getpid()}" if os.name == "nt" else f"{folder}/recorder", 3, {}, 2)
            recorder.close()
            self.assertFalse(recorder.thread.is_alive())
        with subprocess.Popen([sys.executable, "-c", "input()"], stdin=subprocess.PIPE) as child:
            standin.end(child.pid)
            self.assertEqual(child.wait(10), 1 if os.name == "nt" else -9)


class Shown(unittest.TestCase):
    """What is read out of a snapshot and a picture."""

    SEEN = asks.fields({"accessibility": [{"role": "Label", "value": "Close", "bounds": None}, {"role": "Button", "label": "Close", "bounds": [0, 0, 10, 4]}],
                        "app": {"page": {"widgets": [{"placement": 2, "cell": {"x": "1/3", "y": 8, "w": "2/3", "h": 8}}]}, "settings": {"map": {"interface_scale": 100}}}})

    def test_a_control_is_found_by_its_label_or_value_and_its_role(self):
        self.assertEqual(asks.shown.node(self.SEEN, "Close").role, "Label")
        self.assertEqual(asks.shown.box(self.SEEN, "Close", "Button"), [0, 0, 10, 4])
        with self.assertRaises(LookupError):
            asks.shown.box(self.SEEN, "Open")
        self.assertEqual(asks.shown.scaled(self.SEEN, [0, 0, 10, 4]), [0, 0, 9, 3.6])
        self.assertEqual(asks.shown.cell(self.SEEN, 2).x + asks.shown.cell(self.SEEN, 2).w, 1)

    def test_a_copy_is_changed_and_the_original_is_not(self):
        value = asks.fields({"a": [{"b": 1, "c": 2}]})
        self.assertEqual((asks.shown.changed(value, "a.0.b", 5).a[0].b, asks.shown.without(value, "a.0.b"), asks.shown.bare(value, "c"), value.a[0].b), (5, {"a": [{"c": 2}]}, {"a": [{"b": 1}]}, 1))

    def test_a_gif_is_read_picture_by_picture_with_what_shines_through(self):
        def codes(places):
            held = bits = 0
            for code in [step for place in places for step in (4, place)] + [5]:
                held |= code << bits
                bits += 3
            return held.to_bytes((bits + 7) // 8, "little")

        picture = lambda wait, clear, places: bytes([0x21, 0xF9, 4, 5 if clear is not None else 4, wait, 0, clear or 0, 0, 0x2C, 0, 0, 0, 0, 2, 0, 1, 0, 0, 2, len(codes(places))]) + codes(places) + bytes([0])
        whole = b"GIF89a" + bytes([2, 0, 1, 0, 0x81, 0, 0]) + bytes([255, 0, 0, 0, 255, 0, 0, 0, 255, 9, 9, 9]) + picture(10, None, [0, 1]) + picture(5, 3, [3, 2]) + b";"
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "a.gif").write_bytes(whole)
            frames = asks.shown.film(Path(folder) / "a.gif")
        self.assertEqual([(end, texels[0, :, :3].tolist()) for end, texels in frames], [(100, [[255, 0, 0], [0, 255, 0]]), (150, [[255, 0, 0], [0, 0, 255]])])


class Written(unittest.TestCase):

    def test_every_recording_a_table_names_is_an_input_or_made_by_the_tests(self):
        made, inputs = set(json.loads(asks.MADE.read_text(encoding="utf-8"))), set(asks.inputs.named()["recording"])
        for name, path in asks.tables([]).items():
            table = json.loads(path.read_text(encoding="utf-8"))
            for kind in asks.KINDS:
                self.assertLessEqual(set((table.get(kind) or {}).values()), made | inputs if kind == "recordings" else made, name)


if __name__ == "__main__":
    unittest.main()
