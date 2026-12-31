"""Harness regressions for tools/blood/asks.py (python tools/blood/asks_test.py)."""
import json
from pathlib import Path
import random
import tempfile
import unittest
from unittest import mock

import numpy

import asks


SCHEMA = json.loads((asks.ROOT / "pkg/agent/schema-v4.json").read_text(encoding="utf-8"))


class TableTests(unittest.TestCase):
    def test_release_smoke_reads_a_snapshot_without_the_picture_dependencies(self):
        with tempfile.TemporaryDirectory() as held, mock.patch.dict("sys.modules", alike=None):
            folder = Path(held)
            table = asks.Table({}, folder / "battleplan.exe", folder, {}, lambda *_: None, defer_schema=True)
            snapshot = folder / "end.json"
            snapshot.write_text('{"ready": true}', encoding="utf-8")
            try:
                table.ended_run(mock.Mock(returncode=0), {"play": [1], "so": ["it.ready"]}, "end", [], snapshot, b"", b"")
            finally:
                table.end()

    def test_numpy_reductions_work_in_table_value(self):
        with tempfile.TemporaryDirectory() as held:
            folder = Path(held)
            env = asks.private_environment(folder, folder / "battleplan.exe")
            table = asks.Table({"steps": []}, folder / "battleplan.exe", folder, env, lambda *_: None, defer_schema=True)
            table.names["a"] = numpy.full((4, 4, 3), 200, numpy.uint8)
            self.assertEqual(table.value("int((a[:, :, 0] > 180).sum())"), 16)

    def test_private_environment_keeps_shader_cache_under_private(self):
        with tempfile.TemporaryDirectory() as held:
            folder = Path(held)
            env = asks.private_environment(folder, folder / "battleplan.exe")
            cache = Path(env["BATTLEPLAN_TEST_SHADER_CACHE"])
            self.assertEqual(cache.parent, folder / "private")

    def kept(self, said, decided=None, ours=True):
        """What a table with these answers says beside Rust's {"one": 1, "two": 2} and what was decided otherwise."""
        with tempfile.TemporaryDirectory() as held:
            folder = Path(held)
            env = asks.private_environment(folder, folder / "battleplan.exe")
            table = asks.Table({"steps": []}, folder / "battleplan.exe", folder, env, lambda *_: None, defer_schema=True)
            table.place, table.names["said"] = "surface", {title: value.replace("RUN", str(folder)) if isinstance(value, str) else value for title, value in said.items()}
            kept = folder / "surface" / "asks" / "kept"
            kept.mkdir(parents=True)
            (kept / "all.json").write_text('{"one": 1, "two": 2}', encoding="utf-8")
            if decided:
                (kept / "all.decided.json").write_text(json.dumps(decided), encoding="utf-8")
            (folder / "surface.toml").write_text('[[allowed]]\nwhere = "two, behind a load"\napproved = true\n[[allowed]]\nwhere = "asked"\napproved = false\n', encoding="utf-8")
            with mock.patch.object(asks, "SCRIPTS", folder), mock.patch.object(asks, "PARITY", folder), mock.patch.object(asks, "OURS_DECIDES", ours):
                table.do_kept({"kept": "all", "is": "$(said)"})

    def test_what_is_wrong_is_known_by_name(self):
        """The error tells the first alone, and as many others can be wrong the next time."""
        script = {"steps": [{"kept": "all", "is": {"one": 1, "two": 3, "three": 4}}]}
        with tempfile.TemporaryDirectory() as held:
            kept = Path(held) / "surface/asks/kept"
            kept.mkdir(parents=True)
            (kept / "all.json").write_text('{"one": 1, "two": 2}', encoding="utf-8")
            with mock.patch.object(asks, "SCRIPTS", Path(held)), mock.patch.object(asks, "PARITY", Path(held)), mock.patch.object(asks.Table, "read_schema", lambda table, known=None: None):
                *_, trouble, _, passed, planned, wrong = asks.run_guarded("surface/one", script, Path(held) / "battleplan.exe", 0, 0, False, False)
                again = asks.run_guarded("surface/one", {"steps": [{"kept": "all", "is": {"one": 1, "two": 2}}]}, Path(held) / "battleplan.exe", 0, 0, False, False)
                other = asks.run_guarded("surface/one", {"steps": [{"check": ["1 == 2"]}]}, Path(held) / "battleplan.exe", 0, 0, False, False)
        self.assertIn("not so: 1 == 2", str(other[2]))
        self.assertEqual(other[-1], None)
        self.assertIn("2 of 3 are not what they were, first three", trouble)
        self.assertEqual((passed, planned, sorted(wrong), len(set(wrong.values()))), (0, 1, ["three", "two"], 2))
        self.assertEqual(again[-1], None, again)

    def test_an_answer_decided_otherwise_is_asked_for_and_nothing_else(self):
        decided = {"two": {"is": 3, "allowed": "surface.toml: two"}}
        self.kept({"one": 1, "two": 3}, decided)
        for said in ({"one": 1, "two": 2}, {"one": 1, "two": 4}, {"one": 0, "two": 3}):
            with self.assertRaisesRegex(asks.Wrong, "1 of 2 are not what they were"):
                self.kept(said, decided)

    def test_a_path_below_the_run_is_one_answer_on_both_systems(self):
        decided = {"two": {"is": "<run>/a/b.battleplan", "allowed": "surface.toml: two"}}
        for said in ("RUN/a/b.battleplan", "RUN\\a\\b.battleplan"):
            self.kept({"one": 1, "two": said}, decided)
        with self.assertRaises(asks.Wrong):
            self.kept({"one": 1, "two": "RUN\\a\\c.battleplan"}, decided)

    def test_rust_is_held_to_its_own_answer(self):
        self.kept({"one": 1, "two": 2}, {"two": {"is": 3, "allowed": "surface.toml: two"}}, ours=False)

    def test_a_path_of_this_run_is_the_same_on_both_systems(self):
        with tempfile.TemporaryDirectory() as held:
            folder = Path(held)
            table = self.table(folder, {})
            table.place, table.names["said"] = "surface", {"one": {"path": f"{folder}\\deep er\\a.battleplan", "other": "a\\b"}}
            kept = folder / "surface" / "asks" / "kept"
            kept.mkdir(parents=True)
            (kept / "all.json").write_text(json.dumps({"one": {"path": "<run>/deep er/a.battleplan", "other": "a\\b"}}), encoding="utf-8")
            with mock.patch.object(asks, "SCRIPTS", folder):
                table.do_kept({"kept": "all", "is": "$(said)"})

    def test_a_digest_taken_early_is_the_one_that_is_kept(self):
        with tempfile.TemporaryDirectory() as held:
            folder = Path(held)
            table = self.table(folder, {})
            table.place = "surface"
            value = {"path": f"{folder}\\deep\\a.battleplan", "rows": [[1, 2.5, "\u00e4"]]}
            kept = folder / "surface" / "asks" / "kept"
            with mock.patch.object(asks, "SCRIPTS", folder):
                table.freezing, table.names["said"] = True, {"one": value}
                kept.parent.mkdir(parents=True)
                table.do_kept({"kept": "all", "is": "$(said)", "digest": True})
                table.freezing, table.names["said"] = False, {"one": table.digest_of(value)}
                table.do_kept({"kept": "all", "is": "$(said)", "digest": True})
                table.names["said"] = {"one": table.digest_of({**value, "rows": []})}
                with self.assertRaisesRegex(asks.Wrong, "1 of 1 are not what they were(.|\\n)*it says .*<run>/deep/a.battleplan"):
                    table.do_kept({"kept": "all", "is": "$(said)", "digest": True})
                with self.assertRaisesRegex(asks.Wrong, "keeps more than a digest"):
                    table.do_kept({"kept": "all", "is": "$(said)"})

    def test_what_a_failed_table_held_is_no_longer_than_somebody_reads(self):
        self.assertEqual(json.loads(asks.written_down({"a": [1]})), {"a": [1]})
        self.assertEqual(json.loads(asks.written_down({(5, True): 1})), "{(5, True): 1}")
        with mock.patch.object(asks, "TOO_LONG", 50):
            self.assertEqual(json.loads(asks.written_down("x" * 90)), {"characters": 92, "begins": '"xxxx'})

    def test_a_planted_fault_is_in_everything_that_is_read(self):
        with mock.patch.object(asks, "PLANTED", ['"a": *1', '"a":2']):
            self.assertEqual((asks.read_fields('{"a": 1}').a, asks.read_fields(b'{"b": {"a":1}}').b.a), (2, 2))

    def test_planted_fault_kinds_cover_inputs_steps_widgets_pictures_and_profiles(self):
        with tempfile.TemporaryDirectory() as held:
            folder = Path(held)
            with mock.patch.object(asks, "PLANTED", {"noop": ["app", "click"]}):
                table = self.table(folder, {})
                status, reply, _, _ = table.call(["app", "click", "Pop Out Map"], [])
                self.assertEqual((status, reply.ok, reply.command), (0, True, "app click"))
                table.declared(reply)
            with mock.patch.object(asks, "PLANTED", {"noop": ["app", "key"]}):
                table = self.table(folder, {})
                status, reply, _, _ = table.call(["app", "key", "F12"], [])
                self.assertEqual((status, reply.ok, reply.command), (0, True, "app key"))
                table.declared(reply)
            with mock.patch.object(asks, "PLANTED", {"skip_step": "press"}):
                steps = asks.played([{"press": "Add Page"}, 2, {"snapshot": "empty"}], folder, [])
                self.assertFalse(any(isinstance(step, dict) and "press" in step for step in steps))
            with mock.patch.object(asks, "PLANTED", {"drop_widget": 0}):
                parsed = asks.read_fields('{"app": {"page": {"widgets": [{"id": 1}, {"id": 2}]}}}')
                self.assertEqual(len(parsed.app.page.widgets), 1)
            with mock.patch.object(asks, "PLANTED", {"foreign_pages": True}):
                table = self.table(folder, {})
                pages_file = Path(table.names["config"]) / "pages.json"
                self.assertTrue(pages_file.is_file())
                self.assertEqual(json.loads(pages_file.read_text(encoding="utf-8"))["document"]["shown"], "foreign")
            png = folder / "sample.png"
            for mode in ("flat", "resize"):
                png.write_bytes(asks.make_png(8, 8, flat=False))
                with mock.patch.object(asks, "PLANTED", {"picture": mode}):
                    asks.spoil_picture(png)
                if mode == "flat":
                    with self.assertRaises(Exception):
                        asks.size_of(png)
                else:
                    self.assertNotEqual(asks.size_of(png), [8, 8])

    def test_a_field_that_stands_twice_is_an_error(self):
        self.assertEqual(asks.read_fields('{"a": {"b": [1, {"c": 2}]}}').a.b[1].c, 2)
        self.assertRaisesRegex(ValueError, "duplicate field b", asks.read_fields, '{"a": {"b": 1, "b": 2}}')

    def test_what_is_decided_names_its_entry_and_a_real_difference(self):
        for entry in ({"two": {"is": 3, "allowed": ""}}, {"two": {"is": 2, "allowed": "surface.toml: two"}}, {"three": {"is": 3, "allowed": "surface.toml: two"}}, *({"two": {"is": 3, "allowed": named}} for named in ("surface.toml: asked", "surface.toml: other", "surface.toml: ", "gone.toml: two", "two"))):
            with self.assertRaises(asks.inputs.Refused):
                self.kept({"one": 1, "two": 3}, entry)

    def table(self, folder, script, **more):
        env = asks.private_environment(folder, folder / "battleplan.exe")
        table = asks.Table({"steps": [], **script}, folder / "battleplan.exe", folder, env, lambda *_: None, asks.fields({**SCHEMA, "exitCodes": {"0": "done", "2": "usage: x"}}), **more)
        self.addCleanup(table.programs.__exit__)
        return table

    def test_the_words_of_a_command_as_a_tool(self):
        tool = lambda line: asks.as_tool(line.split(), SCHEMA)
        self.assertEqual(tool("app open a.battleplan --hour 30 --timeout 60 --session s"), ("app_open", {"recording": "a.battleplan", "hour": 30, "timeout": 60.0, "session": "s"}))
        self.assertEqual(tool("app ui --match Reset --role button --all --limit 0"), ("app_ui", {"match": "Reset", "role": "button", "all": True, "limit": 0}))
        self.assertEqual(tool("data read a.battleplan world.factories --hour 1936.1.1"), ("data_read", {"recording": "a.battleplan", "dataset": "world.factories", "hour": "1936.1.1"}))
        self.assertEqual(tool("app widget 3 --option from=a --option to=b=c")[1]["option"], {"from": "a", "to": "b=c"})
        for line in ("app open", "app click 4,5"):
            self.assertIsNotNone(tool(line), line)
        for line in ("app shot", "render a.battleplan", "session start x", "app nothing", "app ui --nothing", "app ui --limit many", "app ui --limit", "app state --fields page,map", "app state extra", "app open a --hour 1 --hour 2", "app ui --json"):
            self.assertIsNone(tool(line), line)

    def test_a_refusal_and_an_exit_status_are_asked_of_the_command_line(self):
        self.assertTrue(asks.asks_only_the_answer(["it.exit == 1", "seen = it.pages", "error.code is None"]))
        for line in ("fails timeout", "exit == 0", "said = out", "'x' in err", "reply == before"):
            self.assertFalse(asks.asks_only_the_answer(["it.a", line]), line)

    def test_one_server_answers_until_a_file_changes_beneath_it(self):
        begun, ended = [], []

        class Server:
            def __init__(self, *_):
                begun.append(self)

            def message(self, given, bare):
                self.given = given

            def next(self):
                refused = self.given["params"]["arguments"].get("match") == "no"
                told = {"ok": False, "error": {"code": "a.b", "class": "usage"}} if refused else {"ok": True, "result": {"nodes": [1]}}
                return asks.fields({"id": self.given["id"], "result": {"content": [{"text": json.dumps({"command": "x", **told})}]}})

            def close(self):
                ended.append(self)

        with tempfile.TemporaryDirectory() as held, mock.patch.object(asks, "Server", Server):
            table = self.table(Path(held), {}, one_server=True)
            self.assertRaises(OSError, table.call, ["app", "ui"], [])
            self.assertEqual(len(begun), 0)
            record = Path(held) / "agent/sessions/default/session.json"
            record.parent.mkdir(parents=True)
            record.write_text('{"pid": 5}')
            alive = {5}
            table.names["running"] = lambda pid: pid in alive
            self.assertEqual(table.call(["app", "ui"], [])[:2], (0, {"command": "x", "ok": True, "result": {"nodes": [1]}}))
            self.assertEqual(table.call(["app", "ui", "--match", "no"], [])[0], 2)
            self.assertEqual((len(begun), len(ended)), (1, 0))
            (Path(held) / "a").write_text("")
            table.step({"rename": ["$(run)/a", "$(run)/b"]})
            self.assertEqual(len(ended), 1)
            table.call(["app", "ui"], [])
            self.assertEqual(len(begun), 2)
            alive.clear()
            self.assertRaises(OSError, table.call, ["app", "ui"], [])
            self.assertEqual((table.call(["library", "list"], [])[0], len(begun)), (0, 2))
            self.assertRaises(OSError, table.call, ["app", "ui"], ["fails x"])

    def test_the_lanes_of_a_loop_do_every_round_once_and_join_what_they_found(self):
        loop = {"for": "number", "in": [1, 2, 3, 4, 5], "lanes": 2, "first": [{"check": ["sum_ = 0", "mine = lane"]}], "joins": ["seen"],
                "do": [{"check": ["sum_ = sum_ + number", "seen = {**seen, str(number): [mine, told_()]}"]}], "last": [{"check": ["lane == mine"]}]}
        with tempfile.TemporaryDirectory() as held:
            table = self.table(Path(held), {"session": "s"})
            table.true(["seen = {'0': 0}", "sum_ = 0", "told_ = lambda: sum_"], "")
            table.do_for(loop)
            self.assertEqual(table.names["seen"], {"0": 0, "1": [0, 1], "3": [0, 4], "5": [0, 9], "2": [1, 2], "4": [1, 6]})
            self.assertEqual(table.names["sum_"], 0)
            self.assertEqual((table.planned, table.passed), (9, 9))
            own = table.lane(1)
            self.assertEqual(own.words(["app", "ui"]), ["app", "ui", "--session", "s-1"])
            self.assertEqual((own.names["run"], table.names["run"]), (str(Path(held) / "lane-1"), held))
            self.assertEqual(own.anywhere([f"{held}/a", f"{own.folder}/b"]), ["<run>/a", "<run>/b"])
            with self.assertRaisesRegex(asks.Wrong, "in lane 1.*with number 4"):
                table.do_for({**loop, "do": [{"check": ["number != 4"]}]})
            with self.assertRaisesRegex(asks.Wrong, "two lanes put 'x'"):
                table.do_for({**loop, "do": [{"check": ["seen = {'x': 1}"]}]})
        self.assertEqual(asks.faults({"about": "", "from": [], "steps": [{"check": ["seen = {}", "told_ = lambda: 0"]}, loop]}, SCHEMA), [])
        self.assertIn("lanes belong together", asks.faults({"about": "", "from": [], "steps": [{"check": ["seen = {}", "told_ = lambda: 0"]}, {part: held for part, held in loop.items() if part != "joins"}]}, SCHEMA)[0])

    def test_lane_kept_mismatch_propagates_wrong(self):
        script = {"steps": [{"for": "number", "in": [1, 2], "lanes": 2, "joins": [], "do": [{"kept": "all", "is": {"one": 1, "two": "$(number + 2)"}}]}]}
        with tempfile.TemporaryDirectory() as held:
            kept = Path(held) / "surface/asks/kept"
            kept.mkdir(parents=True)
            (kept / "all.json").write_text('{"one": 1, "two": 2}', encoding="utf-8")
            with mock.patch.object(asks, "SCRIPTS", Path(held)), mock.patch.object(asks, "PARITY", Path(held)), mock.patch.object(asks.Table, "read_schema", lambda table, known=None: None):
                *_, trouble, _, _, _, wrong = asks.run_guarded("surface/one", script, Path(held) / "battleplan.exe", 0, 0, False, False)
        self.assertIn("in lane", str(trouble))
        self.assertIsNotNone(wrong)
        self.assertIn("two", wrong)

    def test_lane_in_place_joins_mutation_is_caught_and_isolated(self):
        loop = {"for": "number", "in": [1, 2], "lanes": 2, "joins": ["seen"], "do": [{"check": ["seen.update({'x': number}) is None"]}]}
        with tempfile.TemporaryDirectory() as held:
            table = self.table(Path(held), {"session": "s"})
            table.true(["seen = {'0': 0}"], "")
            with self.assertRaisesRegex(asks.Wrong, "two lanes put 'x'"):
                table.do_for(loop)
            self.assertEqual(table.names["seen"], {"0": 0})
            ok_loop = {"for": "number", "in": [1, 2], "lanes": 2, "joins": ["seen"], "do": [{"check": ["seen.update({str(number): number}) is None"]}]}
            table.do_for(ok_loop)
            self.assertEqual(table.names["seen"], {"0": 0, "1": 1, "2": 2})

    def test_fits_shape_does_not_expose_placeholder_across_threads(self):
        import threading

        node = {"type": "object", "properties": {"next": {"$ref": "#/$defs/Node"}}}
        fits = asks.Fits({"Node": node})
        entered, release = threading.Event(), threading.Event()
        real_make = fits.make

        def slow_make(schema):
            if schema is node and not entered.is_set():
                entered.set()
                release.wait(2)
            return real_make(schema)

        fits.make = slow_make
        results, errors = [], []

        def worker(is_second):
            try:
                if is_second:
                    entered.wait(2)
                fn = fits.shape(node)[1]
                results.append(fn({"next": {}}))
            except Exception as err:
                errors.append(err)

        t1 = threading.Thread(target=worker, args=(False,))
        t2 = threading.Thread(target=worker, args=(True,))
        t1.start()
        t2.start()
        entered.wait(2)
        import time
        time.sleep(0.05)
        release.set()
        t1.join(5)
        t2.join(5)
        self.assertEqual(errors, [])
        self.assertEqual(results, [True, True])

    def test_the_quick_look_at_a_reply_says_what_the_slow_one_says(self):
        defs, by_name, chance = SCHEMA["$defs"], {command["name"]: command for command in SCHEMA["commands"]}, random.Random(5)
        fits = asks.Fits(defs)

        def made(schema, depth=0):
            if "$ref" in schema:
                return made(defs[schema["$ref"].removeprefix("#/$defs/")], depth)
            if "anyOf" in schema:
                return made(chance.choice(schema["anyOf"]), depth)
            if "enum" in schema:
                return chance.choice(schema["enum"])
            kind = schema.get("type", "string")
            kind = chance.choice(kind) if isinstance(kind, list) else kind
            if kind == "object":
                wanted = schema.get("required", ())
                return {name: made(part, depth + 1) for name, part in schema.get("properties", {}).items() if name in wanted or depth < 5 and chance.random() < 0.6}
            if kind == "array":
                return [made(schema.get("items", {}), depth + 1) for _ in range(chance.randrange(4))]
            return {"null": None, "boolean": chance.random() < 0.5, "integer": chance.randrange(9), "number": chance.random(), "string": "a"}[kind]

        def spoilt(value):
            """The same with one thing in it that is another."""
            if isinstance(value, dict) and value and chance.random() < 0.8:
                name = chance.choice(list(value))
                if chance.random() < 0.2:
                    return {key: part for key, part in value.items() if key != name} if chance.random() < 0.5 else {**value, "nobody": 1}
                return {**value, name: spoilt(value[name])}
            if isinstance(value, list) and value and chance.random() < 0.8:
                at = chance.randrange(len(value))
                return [*value[:at], spoilt(value[at]), *value[at + 1:]]
            return chance.choice([None, True, 1, 1.5, "b", [], {}, [None]])

        wrong = right = 0
        for name in ("data read", "app state", "app widget", "recording info", "app map", "library list"):
            schema = by_name[name]["result"]
            for _ in range(400):
                value = made(schema)
                for one in (value, spoilt(value)):
                    try:
                        asks.check_reply(one, schema, defs)
                        slow = True
                    except asks.Wrong:
                        slow = False
                    self.assertEqual(fits.shape(schema)[1](one), slow, one)
                    right, wrong = right + slow, wrong + (not slow)
        self.assertGreater(min(right, wrong), 500)

    def test_a_table_that_makes_a_picture_looks_at_it(self):
        for step, looks in (([["app", "state"]], False), ({"play": [2, [{"shot": "sea"}]]}, True), ({"play": [{"snapshot": "sea"}]}, False), ([["render", "$(a)"]], True), ([["app", "click", "Export"]], False),
                            ({"for": "a", "in": [1], "do": [[["app", "shot"]]]}, True)):
            self.assertEqual(asks.looks_at_pictures({"steps": [step]}), looks, step)
        self.assertTrue(asks.looks_at_pictures({"drawn": True, "steps": []}))

    def test_a_limit_that_is_meant_to_run_out_is_no_longer_on_a_full_computer(self):
        with tempfile.TemporaryDirectory() as held:
            table = self.table(Path(held), {"steps": [{"begin": ["app", "wait", "--timeout", "50"], "as": "a"}, {"ended": "a", "so": ["fails timeout"]}]}, patience=3)
            self.assertEqual(table.run_out, {"a"})
            wait = ["app", "wait", "--shown", "x", "--timeout", "50"]
            self.assertEqual((table.words(wait)[-1], table.words(wait, True)[-1]), ("150", "50"))

    def test_a_card_that_can_only_be_this_place_s_is_not_waited_for(self):
        with tempfile.TemporaryDirectory() as held, mock.patch.object(asks.time, "sleep") as sleep:
            table = self.table(Path(held), {})
            cards = {"one": iter(["before", None, None, "a", "a"]),
                     "two": iter(["a", "a", "a"]),
                     "three": iter(["a", "b", "b"])}

            def ask(name, **given):
                return asks.fields({"tooltip": next(cards[given["target"]])} if name == "app_hover" else {})

            self.assertEqual(table.card_at(ask, "one", True), "a")
            slept = sleep.call_count
            self.assertEqual(table.card_at(ask, "two", True), "a")
            self.assertGreater(sleep.call_count, slept)
            slept = sleep.call_count
            self.assertEqual(table.card_at(ask, "three", True), "b")
            self.assertEqual(sleep.call_count, slept)


if __name__ == "__main__":
    unittest.main()
