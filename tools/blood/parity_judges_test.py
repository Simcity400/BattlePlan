"""Faults that used to pass when the two programs answered different questions."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

import judge as runner


def judge(path, isolate=()):
    saved = {name: sys.modules.pop(name) for name in isolate if name in sys.modules}
    try:
        spec = importlib.util.spec_from_file_location(path.stem, path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module
    finally:
        for name in isolate:
            sys.modules.pop(name, None)
        sys.modules.update(saved)


TREE = runner.blood.TREE
charts = judge(TREE / "parity/charts.py")
charts_gaps = judge(TREE / "parity/charts-gaps.py")
f2_judge = judge(TREE / "parity/F2.py")
t1_made_judge = judge(TREE / "parity/T1-made/judge.py")
cards = judge(TREE / "apps/parity/M18/compare.py")
windows = judge(TREE / "apps/parity/X2/compare.py")
settings = judge(TREE / "parity/G1/compare.py")
frames = judge(TREE / "apps/parity/W3/compare.py")
widgets = judge(TREE / "apps/parity/W4/compare.py")
tables = judge(TREE / "apps/parity/W2/compare.py")
equipment = judge(TREE / "apps/parity/E6/compare.py")
triggers = judge(TREE / "apps/parity/S1/compare.py")
naval_readers = judge(TREE / "apps/parity/E10/compare.py")
production_readers = judge(TREE / "apps/parity/E12/compare.py")
workers_judge = judge(TREE / "apps/parity/K2/compare.py")
hooks_judge = judge(TREE / "apps/parity/K4/compare.py")
sprites_judge = judge(TREE / "apps/parity/M12/compare.py")
agent_whole = judge(TREE / "parity/agent-nodes/whole.py", isolate=("judge", "compare"))
paired_datasets = judge(TREE / "parity/datasets.py")
data_read_compare = judge(TREE / "apps/parity/data-read/compare.py")


class Made(unittest.TestCase):
    def test_made_amendments(self):
        import subprocess
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            # T1-made/judge.py refuses empty outputs, replayed answers, sharded extra recordings, and handles Wine prefix on POSIX.
            import hashlib

            def fake_run(cmd, **_):
                words = [str(w) for w in cmd[(2 if cmd and cmd[0] == "wine" else 1):]]
                if words[:2] == ["data", "datasets"]:
                    return subprocess.CompletedProcess(cmd, 0, stdout=json.dumps({"ok": True, "result": {"datasets": [{"name": "air.aces"}, {"name": "world.score"}]}}), stderr="")
                held = next(Path(w).read_text(encoding="utf-8") for w in words if w.endswith(".battleplan"))
                out_dir = Path(words[words.index("--out") + 1]) if "--out" in words else None
                if out_dir is not None:
                    out_dir.mkdir(parents=True, exist_ok=True)
                stdout = ""
                if words[0] == "digests" and out_dir and not held.startswith("empty"):
                    (out_dir / "digests.txt").write_text("log ok\n", encoding="utf-8")
                elif words[0] == "hours" and out_dir and not held.startswith("empty"):
                    if held.startswith(("inherited", "sister-hour")):
                        (out_dir / "x.20.txt").write_text("0 10\n0 15\n0 30\n1 25\n1 28\n1 35\n", encoding="utf-8")
                    else:
                        (out_dir / "x.20.txt").write_text("0 10\n0 15\n0 20\n", encoding="utf-8")
                elif words[0] == "answers" and out_dir and not held.startswith("empty"):
                    req = [(int(line.split()[0]), int(line.split()[1])) for line in Path(words[words.index("--hours") + 1]).read_text(encoding="utf-8").splitlines() if line.strip()]
                    def write_ds(title, branch, ds, hr_pairs):
                        (out_dir / title).mkdir(parents=True, exist_ok=True)
                        lines = []
                        for hr, payload_hr in hr_pairs:
                            body = json.dumps({"dataset": ds, "instance": ds, "branch": branch, "from": {"hour": payload_hr}, "to": {"hour": payload_hr}, "readings": [{"hour": {"hour": payload_hr}, "rows": [held]}]}).encode()
                            (out_dir / title / f"{hr}.json").write_bytes(body)
                            lines.append(f"{hr}\t{len(body)}\t{hashlib.sha256(body).hexdigest()}")
                        (out_dir / f"{title}.txt").write_text("\n".join(lines) + ("\n" if lines else ""), encoding="utf-8")
                    if held.startswith("replay-one"):
                        (out_dir / "asked.txt").write_text("air.aces@0\n", encoding="utf-8")
                        write_ds("air.aces@0", 0, "air.aces", [(h, h) for _, h in req])
                    elif held.startswith("replay-dup"):
                        (out_dir / "asked.txt").write_text("air.aces@0\nworld.score@0\n", encoding="utf-8")
                        write_ds("air.aces@0", 0, "air.aces", [(h, h) for _, h in req])
                        (out_dir / "world.score@0").mkdir(parents=True, exist_ok=True)
                        for p in (out_dir / "air.aces@0").glob("*.json"):
                            (out_dir / "world.score@0" / p.name).write_bytes(p.read_bytes())
                        (out_dir / "world.score@0.txt").write_text((out_dir / "air.aces@0.txt").read_text(encoding="utf-8"), encoding="utf-8")
                    elif held.startswith("swapped"):
                        (out_dir / "asked.txt").write_text("air.aces@0\nworld.score@0\n", encoding="utf-8")
                        hrs = [h for _, h in req]
                        write_ds("air.aces@0", 0, "air.aces", [(hrs[0], hrs[1]), (hrs[1], hrs[0])])
                        write_ds("world.score@0", 0, "world.score", [(h, h) for h in hrs])
                    elif held.startswith(("inherited", "sister-hour")):
                        (out_dir / "asked.txt").write_text("air.aces@0\nworld.score@0\nair.aces@1\nworld.score@1\n", encoding="utf-8")
                        b0 = [h for r, h in req if r == 0]
                        b1 = [h for r, h in req if (r == 0 and h <= 20) or (r == 1 and h >= 20)]
                        if held.startswith("sister-hour"):
                            b1 = sorted(set(b1 + [30]))
                        for ds in ("air.aces", "world.score"):
                            write_ds(f"{ds}@0", 0, ds, [(h, h) for h in b0])
                            write_ds(f"{ds}@1", 1, ds, [(h, h) for h in b1])
                    else:
                        (out_dir / "asked.txt").write_text("air.aces@0\nworld.score@0\n", encoding="utf-8")
                        for ds in ("air.aces", "world.score"):
                            write_ds(f"{ds}@0", 0, ds, [(h, h) for _, h in req])
                elif words[0] == "dev":
                    stdout = "ok\n"
                elif words[0] == "recording" and words[1] == "branches":
                    if held.startswith(("inherited", "sister-hour")):
                        branches = [
                            {"number": 0, "start": {"hour": 0}, "end": {"hour": 40}, "joins": [], "gaps": []},
                            {"number": 1, "start": {"hour": 0}, "end": {"hour": 40}, "joins": [{"parent": 0, "child": 1, "at": {"hour": 20}}], "gaps": []},
                        ]
                    else:
                        branches = [{"number": 0, "start": {"hour": 0}, "end": {"hour": 40}, "joins": [], "gaps": []}]
                    stdout = json.dumps({"ok": True, "result": {"branches": branches, "main": branches[-1]["number"]}})
                elif words[0] == "recording":
                    stdout = json.dumps({"ok": True, "result": {"revision": 1}})
                return subprocess.CompletedProcess(cmd, 0, stdout=stdout, stderr="")

            for side in ("rust", "ours"):
                (root / side).mkdir()
            with mock.patch.object(t1_made_judge.subprocess, "run", side_effect=fake_run), contextlib.redirect_stdout(io.StringIO()):
                for text_r, text_o, want in (
                    ("empty", "empty", 1),
                    ("replay-one", "replay-one", 1),
                    ("replay-dup", "replay-dup", 1),
                    ("swapped", "swapped", 1),
                    ("inherited", "inherited", 0),
                    ("sister-hour", "sister-hour", 1),
                    ("row0 born=10 amended=20 v=250\nrow1 born=15 v=50", "row0 born=10 amended=20 v=250\nrow1 born=15 v=50", 0),
                    ("row0 born=10 amended=20 v=250\nrow1 born=15 v=50", "row0 born=10 amended=- v=100\nrow1 born=15 v=50", 1),
                ):
                    (root / "rust/a.battleplan").write_text(text_r, encoding="utf-8")
                    (root / "ours/a.battleplan").write_text(text_o, encoding="utf-8")
                    self.assertEqual(t1_made_judge.main(root / "rust", root / "ours", "ref", "cli", root / "work"), want)
                # Wine-prefixed (POSIX/Boat) invocation works identically.
                (root / "rust/a.battleplan").write_text("ok", encoding="utf-8")
                (root / "ours/a.battleplan").write_text("ok", encoding="utf-8")
                with mock.patch.object(t1_made_judge, "runner_prefix", return_value=["wine"]):
                    self.assertEqual(t1_made_judge.main(root / "rust", root / "ours", "ref", "cli", root / "work"), 0)
                # Sharded run still catches surplus recordings in ours.
                (root / "ours/surplus.battleplan").write_text("extra", encoding="utf-8")
                self.assertEqual(t1_made_judge.main(root / "rust", root / "ours", "ref", "cli", root / "work", 0, 2), 1)


class Logs(unittest.TestCase):
    def test_replacement_requires_its_own_plan_and_unchanged_bytes(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            ours, rust, other = [root / name for name in ("ours", "rust", "other")]
            name = "players.clock@0"
            left = {"gaps": [], "runs": [[1, "key", 3, 6, 8]]}
            right = {**left, "dataset": "players.clock", "instance": "players.clock", "branch": 0, "to": {"hour": 7}, "reasons": []}
            for directory, value in ((ours, left), (rust, {**right, "runs": [[1, "key", 2, 6, 8]]}), (other, right)):
                (directory / name).mkdir(parents=True)
                (directory / name / "7.json").write_text(json.dumps(value))

            def plan(directory):
                path = directory / name / "7.json"
                (directory / "asked.txt").write_text(name + "\n")
                (directory / f"{name}.txt").write_text(f"7\t{path.stat().st_size}\t{runner.blood.sha256(path)}\n")

            def compare():
                with mock.patch.object(sys, "argv", ["charts", str(ours), str(rust), "--instead", str(other)]), mock.patch.object(sys, "stdout"):
                    return charts.main()

            plan(rust)
            self.assertEqual(compare(), 1)
            plan(other)
            self.assertEqual(compare(), 0)
            (other / name / "7.json").write_text(json.dumps(right) + " ")
            self.assertEqual(compare(), 1)

    def compare(self, mine, wanted, change=None):
        def record(index, ours):
            row = {"id": index, "position": index, "born": 5, "amended": 7}
            if ours:
                return {**row, "cells": [{"art": "flag", "paint": "#112233", "value": 42}]}
            return {**row, "cells": ["flag", "#112233", 42], "children": []}

        theirs = {"dataset": "land.division-log", "columns": [{"key": key} for key in ("art", "paint", "value")],
                  "reasons": [], "gaps": [], "occurrences": [record(index, False) for index in wanted]}
        ours = {"gaps": [], "occurrences": [record(index, True) for index in mine]}
        if change:
            change(ours["occurrences"][0])
        return charts.differences(7, json.dumps(ours), json.dumps(theirs), set(), {}, {}).wrong

    def test_positions_are_unique_in_order_and_paired_even_when_nothing_overlaps(self):
        self.assertFalse(self.compare([1, 2], [1, 2]))
        for mine, wanted in [([1], [2]), ([1, 2], [2, 1]), ([1], [1, 1]), ([1, 1], [1]),
                             ([], [1]), ([2, 3], [2]), (range(166), range(1000, 4378))]:
            with self.subTest(mine=mine, wanted=wanted):
                self.assertTrue(self.compare(mine, wanted))

    def test_cells_and_an_amendment_of_an_older_row_are_judged(self):
        for change in [lambda row: row.update(amended=6), lambda row: row["cells"][0].pop("art"),
                       lambda row: row["cells"][0].pop("paint"), lambda row: row["cells"][0].update(value=41)]:
            self.assertTrue(self.compare([1], [1], change))

    def test_a_choice_is_never_guessed(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "d[choice=other]@1").mkdir()
            self.assertEqual(charts.place_of(root, "d@1"), root / "d@1")

    def test_no_unpaired_hours_datasets_or_empty_answers(self):
        with tempfile.TemporaryDirectory() as folder:
            own, rust = [Path(folder) / who for who in ("ours", "rust")]
            left = {"gaps": [], "runs": [[1, "key", 2, 6, 8]]}
            right = {**left, "dataset": "d", "instance": "d", "branch": 1, "to": {"hour": 7}, "reasons": []}
            for path, answer in ((own, left), (rust, right)):
                (path / "d@1").mkdir(parents=True)
                (path / "d@1/7.json").write_text(json.dumps(answer))

            def run():
                with mock.patch.object(sys, "argv", ["charts", str(own), str(rust)]), mock.patch.object(sys, "stdout") as output:
                    return charts.main(), str(output.write.call_args_list)

            self.assertEqual(run()[0], 0)
            for side in (own, rust):
                day = side / "d@1/8.json"
                day.write_text(json.dumps(left))
                self.assertEqual(run()[0], 1)
                day.unlink()
            (own / "other[choice=x]@1").mkdir()
            (own / "other[choice=x]@1/9.json").write_text(json.dumps(left))
            status, message = run()
            self.assertEqual(status, 1)
            self.assertIn("other[choice=x]@1", message)
            self.assertTrue(charts.differences(7, '{"gaps":[],"runs":[]}', '{"gaps":[],"runs":[],"dataset":"d"}', set(), {}, {}).wrong)

    def test_a_named_dataset_needs_hours_and_the_answer_for_that_instance(self):
        with tempfile.TemporaryDirectory() as folder:
            own, rust = [Path(folder) / who for who in ("ours", "rust")]
            name = "d[choice=x]@1"
            left = {"gaps": [], "runs": [[1, "key", 2, 6, 8]]}
            right = {**left, "dataset": "d", "instance": "d?choice=x", "reasons": [], "branch": 1, "to": {"hour": 7}}
            for path, answer in ((own, left), (rust, right)):
                (path / name).mkdir(parents=True)
                (path / name / "7.json").write_text(json.dumps(answer))

            def run():
                with mock.patch.object(sys, "argv", ["charts", str(own), str(rust)]), mock.patch.object(sys, "stdout"):
                    return charts.main()

            self.assertEqual(run(), 0)
            for change in ({"branch": 2}, {"dataset": "other"}, {"instance": "d"}, {"to": {"hour": 8}}):
                with self.subTest(change=change):
                    (rust / name / "7.json").write_text(json.dumps({**right, **change}))
                    self.assertEqual(run(), 1)
            (rust / name / "7.json").write_text(json.dumps(right))
            (rust / "asked.txt").write_text(name + "\nmissing@1\n")
            (rust / (name + ".txt")).write_text("7\t{}\t{}\n".format(len(json.dumps(right)), runner.blood.sha256(rust / name / "7.json")))
            (rust / "missing@1.txt").write_text("")
            self.assertEqual(run(), 1)

    def test_duplicate_spans_and_truncated_results_fail_even_when_the_rows_agree(self):
        pair = [1, "key", 2, 6, 8]
        for runs, truncated in (([pair, pair], False), ([pair], True)):
            left = {"gaps": [], "runs": runs, "truncated": truncated}
            right = {"gaps": [], "runs": runs, "dataset": "d", "reasons": []}
            self.assertTrue(charts.differences(7, json.dumps(left), json.dumps(right), set(), {}, {}).wrong)

    def test_wrong_art_colour_and_numeric_type_are_detected(self):
        for key, value in (("paint", "#113322"), ("art", "other flag"), ("value", True)):
            self.assertTrue(self.compare([1], [1], lambda row: row["cells"][0].update({key: value})))

    def test_disappearing_rows_even_in_the_same_chart_slot(self):
        reference = {"dataset": "score", "reasons": [], "readings": [{"rows": [["GER#1", "Germany", 1, 0, 5, 16]]}],
                     "columns": [{"key": key, "kind": "value"} for key in ("slot", "part", "key", "score")]}
        own = {"missing": None, "refused": None, "unplaced": 0, "breakdown": None, "rows": [["#1:0", {"score": 16, "name": "Germany"}]]}
        compare = lambda: charts.differences(7, json.dumps(own), json.dumps(reference), set(), {}, {}).wrong
        self.assertFalse(compare())
        reference["columns"].append({"key": "art", "kind": "art"})
        reference["readings"][0]["rows"][0].append("flag")
        self.assertTrue(compare())
        own["rows"][0][1]["art"] = "flag"
        self.assertFalse(compare())
        own["rows"].append(["#1", {"score": 16}])
        self.assertTrue(compare())
        own["rows"].pop()
        own["rows"][0][1].pop("score")
        self.assertTrue(compare())

    def test_colliding_power_spending_checks_data_columns_and_rejects_corrupt_active_ideas(self):
        rust_ps = {
            "dataset": "politics.power-spending", "reasons": [],
            "columns": [{"key": "cost", "kind": "value"}],
            "readings": [{"rows": [["GER#1", "Germany", 225], ["GER#1/adv/foo", "Foo", 150]]}],
        }
        good_ps = {"missing": None, "refused": None, "unplaced": 0, "breakdown": None,
                   "rows": [["GER#1", {"name": "Germany", "cost": 225}], ["GER#1/k1/foo", {"name": "Foo", "cost": 150}], ["GER#1/k2/foo", {"name": "Foo", "cost": 75}]]}
        bad_second_999999 = {"missing": None, "refused": None, "unplaced": 0, "breakdown": None,
                             "rows": [["GER#1", {"name": "Germany", "cost": 225}], ["GER#1/k1/foo", {"name": "Foo", "cost": 150}], ["GER#1/k2/foo", {"name": "Foo", "cost": 999999}]]}
        bad_vals = {"missing": None, "refused": None, "unplaced": 0, "breakdown": None,
                    "rows": [["GER#1", {"name": "Germany", "cost": 225}], ["GER#1/k1/foo", {"name": "Foo", "cost": 9999}], ["GER#1/k2/foo", {"name": "Foo", "cost": 8888}]]}
        wrong_kind_no_collision = {"missing": None, "refused": None, "unplaced": 0, "breakdown": None,
                                   "rows": [["GER#1", {"name": "Germany", "cost": 225}], ["GER#1/k1/foo", {"name": "Foo", "cost": 150}]]}
        self.assertFalse(charts.differences(7, json.dumps(good_ps), json.dumps(rust_ps), set(), {}, {}).wrong)
        self.assertTrue(charts.differences(7, json.dumps(bad_second_999999), json.dumps(rust_ps), set(), {}, {}).wrong)
        self.assertTrue(charts.differences(7, json.dumps(bad_vals), json.dumps(rust_ps), set(), {}, {}).wrong)
        self.assertTrue(charts.differences(7, json.dumps(wrong_kind_no_collision), json.dumps(rust_ps), set(), {}, {}).wrong)
        # Without a parent total proving the second row, a differing second spending amount (999999) is also rejected.
        rust_no_parent = {"dataset": "politics.power-spending", "reasons": [], "columns": [{"key": "cost", "kind": "value"}],
                          "readings": [{"rows": [["GER#1/adv/foo", "Foo", 150]]}]}
        ours_no_parent_999 = {"missing": None, "refused": None, "unplaced": 0, "breakdown": None,
                              "rows": [["GER#1/k1/foo", {"name": "Foo", "cost": 150}], ["GER#1/k2/foo", {"name": "Foo", "cost": 999999}]]}
        self.assertTrue(charts.differences(7, json.dumps(ours_no_parent_999), json.dumps(rust_no_parent), set(), {}, {}).wrong)

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            ours, rust = root / "ours", root / "rust"
            name = "politics.idea-names@0"
            for d in (ours / name, rust / name, rust / "politics.active-ideas@0"):
                d.mkdir(parents=True)
            ours_id = {"missing": None, "refused": None, "unplaced": 0, "breakdown": None, "rows": [["#1", {"name": "Advisor"}], ["GER/1", {"name": "German Advisor"}]]}
            rust_id = {"dataset": "politics.idea-names", "instance": "politics.idea-names", "branch": 0, "to": {"hour": 7}, "reasons": [],
                       "columns": [{"key": "name", "kind": "text"}], "readings": [{"rows": [["#1", "Advisor", "Advisor"]]}]}
            (ours / name / "7.json").write_text(json.dumps(ours_id))
            (rust / name / "7.json").write_text(json.dumps(rust_id))
            good_active = {"dataset": "politics.active-ideas", "instance": "politics.active-ideas", "branch": 0, "to": {"hour": 7}, "readings": [{"hour": {"hour": 7}, "rows": [["GER#1/1", "German Advisor"]]}]}
            for bad_active in (
                "data.notRecorded: broken active-ideas",
                json.dumps({**good_active, "readings": [{"rows": [["GER#1/1", "German Advisor"]]}]}),
                json.dumps({**good_active, "to": {"hour": 8}}),
                json.dumps({**good_active, "readings": [{"hour": {"hour": 6}, "rows": [["GER#1/1", "German Advisor"]]}]}),
                json.dumps({**good_active, "dataset": "world.score", "instance": "world.score"}),
                json.dumps({**good_active, "branch": 1}),
            ):
                (rust / "politics.active-ideas@0" / "7.json").write_text(bad_active)
                with mock.patch.object(sys, "argv", ["charts", str(ours), str(rust), "--only", "politics.idea-names"]), mock.patch.object(sys, "stdout"):
                    self.assertEqual(charts.main(), 1, bad_active)
            (rust / "politics.active-ideas@0" / "7.json").write_text(json.dumps(good_active))
            with mock.patch.object(sys, "argv", ["charts", str(ours), str(rust), "--only", "politics.idea-names"]), mock.patch.object(sys, "stdout"):
                self.assertEqual(charts.main(), 0)
            # --hours enforces every asked hour even if removed from both sides.
            hours_file = root / "uk8.txt"
            hours_file.write_text("0 7\n0 60819710\n", encoding="utf-8")
            with mock.patch.object(sys, "argv", ["charts", str(ours), str(rust), "--only", "politics.idea-names", "--hours", str(hours_file)]), mock.patch.object(sys, "stdout"):
                self.assertEqual(charts.main(), 1)

    def test_charts_gaps_and_f2_refuse_absent_datasets_empty_lines_and_duplicate_blocks(self):
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()):
            root = Path(folder)
            # asks() fails on missing datasets, unknown views, or missing views; passes when exact.
            (root / "ours.txt").write_text("bars/foo\tdataset.a\nbars/bogus\tdataset.x\n", encoding="utf-8")
            (root / "reads.txt").write_text("bars/foo\tdataset.a dataset.b\nbars/missing\tdataset.c\n", encoding="utf-8")
            self.assertTrue(charts_gaps.asks(root / "ours.txt", root / "reads.txt"))
            (root / "ours.txt").write_text("bars/foo\tdataset.a dataset.b\nbars/missing\tdataset.c\n", encoding="utf-8")
            self.assertFalse(charts_gaps.asks(root / "ours.txt", root / "reads.txt"))

            # rows() fails when any dataset in ours is absent from replies; passes when all present and equal.
            replies = root / "replies"
            (replies / "world.a" / "world.a@0").mkdir(parents=True)
            (replies / "world.a" / "world.a@0" / "7.json").write_text(json.dumps({"reasons": [], "columns": [{"key": "v"}], "readings": [{"rows": [["GER", "Germany", 5]]}]}))
            ours_rows = root / "rows.txt"
            ours_rows.write_text("@ world.a@0 7\nGER\tv:0=5\n@ world.absent@0 7\nGER\tv:0=999\n", encoding="utf-8")
            self.assertTrue(charts_gaps.rows(ours_rows, replies))
            ours_rows.write_text("@ world.a@0 7\nGER\tv:0=5\n", encoding="utf-8")
            self.assertFalse(charts_gaps.rows(ours_rows, replies))

            # lines() fails on all-empty hours, extra files in ours, removed hour (60819710) still on disk or in --hours; passes when populated hour matches.
            l_ours, l_rep = root / "l_ours", root / "l_rep"
            (l_ours / "a@0").mkdir(parents=True)
            (l_rep / "a@0").mkdir(parents=True)
            (l_ours / "a@0.txt").write_text("7\thash_a\n")
            (l_rep / "a@0.txt").write_text("7\thash_b\n")
            (l_ours / "a@0" / "7.txt").write_text("frame\nfoo known 1\n")
            (l_rep / "a@0" / "7.txt").write_text("frame\n")
            (l_ours / "extra@0.txt").write_text("7\thash_extra\n")
            self.assertTrue(charts_gaps.lines(l_ours, l_rep))
            (l_ours / "extra@0.txt").unlink()
            self.assertTrue(charts_gaps.lines(l_ours, l_rep))
            (l_ours / "a@0.txt").write_text("7\thash_same\n")
            (l_rep / "a@0.txt").write_text("7\thash_same\n")
            self.assertFalse(charts_gaps.lines(l_ours, l_rep))
            # Removing 60819710 from both index files while 60819710.txt exists on disk or is requested via --hours fails.
            (l_ours / "a@0" / "60819710.txt").write_text("frame\n")
            (l_rep / "a@0" / "60819710.txt").write_text("frame\n")
            self.assertTrue(charts_gaps.lines(l_ours, l_rep))
            (l_ours / "a@0" / "60819710.txt").unlink()
            (l_rep / "a@0" / "60819710.txt").unlink()
            req_hours = root / "uk8.hours.txt"
            req_hours.write_text("0 7\n0 60819710\n", encoding="utf-8")
            self.assertTrue(charts_gaps.lines(l_ours, l_rep, req_hours))
            self.assertTrue(charts_gaps.rows(ours_rows, replies, req_hours))

            # F2.logs refuses duplicate (name, hour) blocks that would otherwise mask an omitted hour.
            kept = root / "f2_kept"
            (kept / "politics.events@0").mkdir(parents=True)
            reply = {"dataset": "politics.events", "reasons": [], "gaps": [], "occurrences": []}
            for hr in (7, 8):
                (kept / "politics.events@0" / f"{hr}.json").write_text(json.dumps(reply))
            ours_f2 = root / "f2_ours.txt"
            ours_f2.write_text("@ politics.events@0 7\n@ politics.events@0 7\n", encoding="utf-8")
            self.assertEqual(f2_judge.logs(ours_f2, kept), 1)
            ours_f2.write_text("@ politics.events@0 7\n@ politics.events@0 8\n", encoding="utf-8")
            self.assertEqual(f2_judge.logs(ours_f2, kept), 0)


class Cards(unittest.TestCase):
    def test_every_appearance_including_a_repeated_hover_has_a_turn(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            text = "".join(f"== {name}\nask: land\t7\ntitle: Ready\n99%\n" for name in ("first", "again", "plain one", "nato one"))
            held = cards.cards(text)
            plan = cards.asked(held, root / "asks.txt")
            self.assertEqual(len(plan.read_text().splitlines()), 4)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertFalse(cards.tell(held, held, root))
                for name in held:
                    gone = {key: card for key, card in held.items() if key != name}
                    self.assertTrue(cards.tell(gone, gone, root))
                wrong = {name: ["ask: land\t8", *card[1:]] for name, card in held.items()}
                self.assertTrue(cards.tell(wrong, wrong, root))

    def test_a_duplicate_or_empty_card_cannot_replace_an_answer(self):
        card = "== first\nask: land\t7\ntitle: Army\n"
        for text in (card + card, "== first\nask: land\t7\n", "== first\nask: land\t7\ntitle: \n"):
            with self.subTest(text=text), self.assertRaisesRegex(ValueError, "first"):
                cards.cards(text)

    def test_a_missing_survey_cannot_borrow_the_other_survey(self):
        with tempfile.TemporaryDirectory() as folder:
            plan = Path(folder) / "asks.txt"
            plan.write_text("places guns 1 500\nplaces forces 1 500\n")
            with self.assertRaisesRegex(ValueError, "places forces"):
                cards.check_requests(plan, {"seen from 3,4,500 look 0 places guns 1 500 land 1": ["ask: land\t1", "title: Gun"]})

    def test_an_empty_card_fails_even_when_both_sides_have_the_same_title_field(self):
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()):
            work = Path(folder)
            (work / "asks.txt").write_text("land\tland\t7\n")
            empty = {"land": ["ask: land\t7", "title: "]}
            self.assertTrue(cards.tell(empty, empty, work))

    def test_survey_and_sweep_reject_whitespace_and_all_blank_cards_and_catch_wrong_row(self):
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()):
            work = Path(folder)
            plan = work / "survey.txt"
            plan.write_text("places guns 1 500\n", encoding="utf-8")
            blank_answer = {"seen from 3,4,500 look 0 places guns 1 500 land 1": ["ask: land\t1", "title:   ", "  "]}
            with self.assertRaisesRegex(ValueError, "answered blank"):
                cards.check_requests(plan, blank_answer)
            with self.assertRaisesRegex(ValueError, "empty card"):
                cards.asked(blank_answer, work / "out.txt")
            self.assertTrue(runner.asks.blank_card(runner.asks.fields({"title": "   ", "lines": ["", " "], "rows": []})))
            self.assertFalse(runner.asks.blank_card(runner.asks.fields({"title": "Army", "lines": [], "rows": []})))
            good = {"a": ["ask: land\t1", "title: Army", "row 1"], "a again": ["ask: land\t1", "title: Army", "row 1"]}
            cards.asked(good, work / "asks.txt")
            self.assertFalse(cards.tell(good, good, work))
            bad = {**good, "a again": ["ask: land\t1", "title: Army", "row 2"]}
            self.assertTrue(cards.tell(bad, good, work))


class Surfaces(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))

    def pair(self, part, left, right):
        paths = [self.folder / f"{part}.{side}" for side in ("rust", "blood")]
        for path, words in zip(paths, (left, right)):
            path.write_text(words, encoding="utf-8", newline="\n")
        return paths

    def test_a_setting_cannot_hide_an_earlier_answer_by_repeating_the_key(self):
        right = "setting zoom\tvalue\t125\n"
        paths = self.pair("settings", right, "setting zoom\tvalue\t150\n" + right)
        self.assertNotEqual(settings.compare(*paths), 0)

    def test_the_rebuild_flag_cannot_hide_a_different_frame(self):
        self.assertTrue(frames.compared("bars", ["widget a", "frame 2 true", "bar"], ["widget a", "frame 2 false", "bar"]))
        self.assertFalse(frames.compared("bars", ["widget a", "frame 2 true", "bar"], ["widget a", "frame 3 true", "bar"]))
        self.assertFalse(frames.compared("bars", [], []))

    def test_a_missing_digit_in_the_same_place_is_seen(self):
        digit = " m 1 x y 00ffffff z a b 48"
        self.assertTrue(frames.rolls(["step a", digit], ["step a", digit[:-1] + "9"]))
        self.assertFalse(frames.rolls(["step a", digit, digit], ["step a", digit]))

    def test_visible_list_count_cannot_be_lost(self):
        given = '> ListBox group 0\n> ListBoxOption mark 1 1/3 "one"\n'
        paths = self.pair("spoken", given, given.replace("1/3", "1/?"))
        self.assertEqual(windows.answers(*paths).differ, 1)
        clipped = given.replace("ListBox group 0", "Group group 1" + " 0000000000000000" * 4)
        paths = self.pair("spoken", clipped, clipped.replace("1/3", "1/?"))
        self.assertEqual(windows.answers(*paths).allowed["an entry whose list is out of sight"], 1)
        paths = self.pair("spoken", clipped, clipped.replace("1/3", "2/?"))
        self.assertEqual(windows.answers(*paths).differ, 1)

    def test_a_stationary_panel_cannot_excuse_a_menu_two_points_off(self):
        keys = "P 1\nI a b c A B D\nI t u v\nI r s f z\nI f m list k\nI g n more l\n"
        turn = ("D 1 B-\no - -\nS B 00000000 3f800000 40000000 40000000 0 0 3f800000\n"
                "S list 00000000 40800000 40000000 40000000 0 0 3f800000\n")
        shown = "F -\nO B B menu\nS B 00000000 3f800000 3f800000\nS B menu 00000000 40800000 3f800000\n.\n"
        tape = keys + turn.replace("S B 00000000 3f800000", "S B 00000000 00000000") + turn * 6
        ours = shown.replace("S B 00000000 3f800000", "S B 00000000 00000000") + shown * 5
        self.assertEqual(windows.popups(*self.pair("popup", tape, ours + shown)).differ, 0)
        self.assertEqual(windows.popups(*self.pair("popup", tape, ours + shown.replace("40800000", "40c00000"))).differ, 1)

    def test_wrong_timeline_lane_axis_and_table_cell(self):
        for part, value in (("timelines", "lane"), ("charts", "axis"), ("table", "scale")):
            heading = "table" if part == "table" else "widget"
            text = f"{heading} x\nstep 1\n {value} 20\n"
            self.pair(part, text, text.replace("20", "21"))
            self.assertTrue(tables.compare(self.folder, part) if part == "table" else widgets.differences(part, self.folder))
            self.pair(part, f"{heading} x\n", f"{heading} x\n")
            self.assertTrue(tables.compare(self.folder, part) if part == "table" else widgets.differences(part, self.folder))

    def test_a_different_reason_is_a_different_answer(self):
        sections = [[[b"hour 1", b"value !unavailable"]], [[b"hour 1", b"value !other"]]]
        with mock.patch.object(equipment, "sections", side_effect=sections), mock.patch.object(equipment.options, "what", ["made"], create=True):
            self.assertFalse(equipment.agree())

    def test_s1_words_catches_first_line_and_block_count_differences(self):
        rust, ours = self.folder / "s1r", self.folder / "s1b"
        rust.mkdir(); ours.mkdir()
        (rust / "1.txt").write_text("block A true\nsame\n", encoding="utf-8")
        (ours / "1.txt").write_text("block A false\nsame\n", encoding="utf-8")
        self.assertEqual(triggers.words(rust, ours), 1)
        (ours / "1.txt").write_text("block A true\nsame\n\nextra block\n", encoding="utf-8")
        self.assertEqual(triggers.words(rust, ours), 1)
        (ours / "1.txt").write_text("block A true\nsame\n", encoding="utf-8")
        self.assertEqual(triggers.words(rust, ours), 0)

    def test_e10_no_room_checks_values_before_the_refusal(self):
        rust, ours = self.folder / "e10.rust", self.folder / "e10.blood"
        rust.write_bytes(b"hour 1\nraid target 10 20 !capture buffer allocation failed\n")
        ours.write_bytes(b"hour 1\nraid target 99 88 !other\n")
        others, reasons, rooms = naval_readers.differences(rust, ours)
        self.assertTrue(others or reasons)
        self.assertFalse(rooms)
        ours.write_bytes(b"hour 1\nraid target 10 20 !other\n")
        others, reasons, rooms = naval_readers.differences(rust, ours)
        self.assertFalse(others or reasons)
        self.assertEqual(rooms, {"raid target": 1})

    def test_e12_only_allows_another_reason_in_damaged_sections(self):
        work = self.folder / "e12"
        work.mkdir()
        with mock.patch.object(production_readers, "out", work):
            (work / "production.rust").write_bytes(b"hour 1\norigin 1 !alpha\n")
            (work / "production.blood").write_bytes(b"hour 1\norigin 1 !beta\n")
            self.assertFalse(production_readers.agree())
            (work / "production.rust").write_bytes(b"hour 1\norigin 1 10\nseed 1\norigin 1 !alpha\n")
            (work / "production.blood").write_bytes(b"hour 1\norigin 1 10\nseed 1\norigin 1 !beta\n")
            self.assertTrue(production_readers.agree())

    def test_k2_other_words_requires_both_sides_to_refuse(self):
        work = self.folder / "k2"
        work.mkdir()
        (work / "made.rust").write_text("seed 1.1\nLandCombatDetails unavailable bad_ptr\n", encoding="utf-8")
        (work / "made.ours").write_text("seed 1.1\nLandCombatDetails\n", encoding="utf-8")
        ns = type("A", (), dict(rust="r", ours="o", out=work, game=None, trace=None, captures=1, damaged=1, rate=1, seeds=1, steps=1, show=5, width=200))()
        with mock.patch.object(workers_judge, "start", lambda *a, **kw: ""):
            self.assertEqual(workers_judge.judge("made", ns), 1)
            (work / "made.ours").write_text("seed 1.1\nLandCombatDetails unavailable other_reason\n", encoding="utf-8")
            self.assertEqual(workers_judge.judge("made", ns), 0)
            # Another table's refusal cannot excuse a different table.
            (work / "made.rust").write_text("seed 1.1\nowners 1 2 3\n", encoding="utf-8")
            (work / "made.ours").write_text("seed 1.1\nbattles unavailable bad_ptr\n", encoding="utf-8")
            self.assertEqual(workers_judge.judge("made", ns), 1)
            (work / "made.ours").write_text("seed 1.1\nowners unavailable bad_ptr\n", encoding="utf-8")
            self.assertEqual(workers_judge.judge("made", ns), 0)

    def test_k4_bombing_health_allowance_refuses_empty_or_refusal(self):
        rust = ["bombing refused building damage health unreadable"]
        # Pre-snapshot, unhooked, census, ambiguous, malformed, or empty outputs are refused.
        for bad in (
            [],
            ["bombing refused other"],
            ["bombing refused building bombing clock unreadable"],
            ["bombing refused building bombing game state unreadable"],
            ["bombing refused building bombing hook unavailable (see status unhooked)"],
            ["bombing refused building bombing native world awaits hourly boundary"],
            ["bombing refused building damage vtable mismatch"],
            ["bombing refused building damage type unreadable"],
            ["bombing refused building damage status unreadable"],
            ["bombing refused building damage template unreadable"],
            ["bombing refused building damage health unreadable"],
            ["bombing refused building damage address overflow"],
            ["bombing refused building damage census root invalid"],
            ["bombing garbage non_numeric"],
            ["bombing refused building damage identity changed during call", "bombing 1 2 3"],
        ):
            with self.subTest(bad=bad):
                self.assertIsNone(hooks_judge.allowed_told("bombing", rust, bad, []))
        self.assertEqual(hooks_judge.allowed_told("bombing", rust, ["bombing 1 2 3"], []),
                         "the unused bytes in a building's health can't be read")
        # Real approved post-health faults (including k4-work/final/judged3.txt 30043/27 & 30055/100) stay accepted.
        for post_fault in (
            "bombing refused building damage identity changed during call",
            "bombing refused building damage post vtable mismatch",
            "bombing refused building bombing credited damage unreadable",
            "bombing refused building bombing game root changed during native call",
            "bombing refused building bombing return pointer differs",
            "bombing refused building damage source kind unreadable",
            "bombing refused building damage status vtable mismatch",
        ):
            with self.subTest(post_fault=post_fault):
                self.assertEqual(hooks_judge.allowed_told("bombing", rust, [post_fault], []),
                                 "the unused bytes in a building's health can't be read")

    def test_d1_ridden_allows_only_rust_none_against_a_real_mark(self):
        import subprocess
        rust, ours = self.folder / "d1r", self.folder / "d1b"
        rust.mkdir(); ours.mkdir()
        mark = "ridden 1 00000000 00000000 3f800000 3f800000 00000000 00000000\n"
        (rust / "a.txt").write_text(mark, encoding="utf-8")
        (ours / "a.txt").write_text(mark.replace("ridden 1", "ridden 2"), encoding="utf-8")
        bad = subprocess.run([sys.executable, "-B", str(TREE / "apps/parity/D1/same.py"), str(rust), str(ours)], capture_output=True, text=True)
        self.assertEqual(bad.returncode, 1)
        # Moved mark found at BOTH old and new locations must fail.
        (rust / "a.txt").write_text("transform true\nridden none\nridden none\n", encoding="utf-8")
        (ours / "a.txt").write_text("transform true\n" + mark + mark, encoding="utf-8")
        both = subprocess.run([sys.executable, "-B", str(TREE / "apps/parity/D1/same.py"), str(rust), str(ours)], capture_output=True, text=True)
        self.assertEqual(both.returncode, 1)
        # Moved mark found only at the new location (old location stayed ridden none) passes.
        (ours / "a.txt").write_text("transform true\nridden none\n" + mark, encoding="utf-8")
        good = subprocess.run([sys.executable, "-B", str(TREE / "apps/parity/D1/same.py"), str(rust), str(ours)], capture_output=True, text=True)
        self.assertEqual(good.returncode, 0)

    def test_m12_counts_noted_lines_it_skips(self):
        rust, ours = self.folder / "m12.rust", self.folder / "m12.ours"
        rust.write_text("line 1\n", encoding="utf-8")
        ours.write_text("fallback shader%20a\nunshown x\nline 1\n", encoding="utf-8")
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            self.assertEqual(sprites_judge.compare(rust, ours, False), 0)
        self.assertIn("2 noted", buf.getvalue())

    def test_agent_whole_passes_clean_control_and_fails_on_real_diffs_and_refusals(self):
        from types import SimpleNamespace
        out = self.folder / "whole"
        (out / "rust").mkdir(parents=True)
        (out / "ours").mkdir(parents=True)

        def run_cmp(rust_rows, ours_rows, short=True):
            (out / "rust/answers.jsonl").write_text("\n".join(json.dumps(x) for x in rust_rows), encoding="utf-8")
            (out / "ours/answers.jsonl").write_text("\n".join(json.dumps(x) for x in ours_rows), encoding="utf-8")
            return agent_whole.compare(SimpleNamespace(out=out, short=short, width=120))

        # Empty answers must fail.
        self.assertEqual(run_cmp([], []), 1)
        # Clean control with approved differences passes both with and without --short.
        clean_rust = [
            ["mcp info", 0.1, {"ok": True, "result": {"analytics": {"stale": 10}, "bytes": 100}}],
            ["mcp wait", 0.1, {"ok": True, "result": {"waitedSeconds": 0.1}}],
            ["mcp ui", 0.1, {"ok": True, "result": {"nodes": [{"role": "button", "name": "Play", "ref": "r1", "depth": 1, "box": [0, 0, 100, 50]}]}}],
        ]
        clean_ours = [
            ["mcp info", 0.1, {"ok": True, "result": {"analytics": {"stale": 0}, "bytes": 120}}],
            ["mcp wait", 0.1, {"ok": True, "result": {"waitedSeconds": 0.3}}],
            ["mcp ui", 0.1, {"ok": True, "result": {"nodes": [{"role": "button", "name": "Play", "ref": "r9", "depth": 3, "box": [0.5, 0, 100, 50]}]}}],
        ]
        self.assertEqual(run_cmp(clean_rust, clean_ours, short=True), 0)
        self.assertEqual(run_cmp(clean_rust, clean_ours, short=False), 0)
        # Wrong tool answer, missing field, unapproved warning, empty box, 0 bytes -> exit 1.
        for bad in (
            [*clean_ours[:1], ["mcp wait", 0.1, {"ok": True, "result": {"waitedSeconds": 0.3, "hour": 9}}], clean_ours[2]],
            [["mcp info", 0.1, {"ok": True, "result": {"analytics": {"stale": 0}}}], *clean_ours[1:]],
            [*clean_ours[:1], ["mcp wait", 0.1, {"ok": True, "warnings": [{"code": "surprise"}], "result": {"waitedSeconds": 0.3}}], clean_ours[2]],
            [*clean_ours[:2], ["mcp ui", 0.1, {"ok": True, "result": {"nodes": [{"role": "button", "name": "Play", "ref": "r9", "depth": 3, "box": []}]}}]],
            [*clean_ours[:2], ["mcp ui", 0.1, {"ok": True, "result": {"nodes": [{"role": "button", "name": "Play", "depth": 3, "box": [0, 0, 100, 50]}]}}]],
            [*clean_ours[:2], ["mcp ui", 0.1, {"ok": True, "result": {"nodes": [{"role": "button", "name": "Play", "ref": "", "depth": 3, "box": [0, 0, 100, 50]}]}}]],
            [["mcp info", 0.1, {"ok": True, "result": {"analytics": {"stale": 0}, "bytes": 0}}], *clean_ours[1:]],
        ):
            self.assertEqual(run_cmp(clean_rust, bad), 1)
        # One-sided refusal (envelope ok:False or JSON-RPC error) -> exit 2.
        for refused in (
            [*clean_ours[:1], ["mcp wait", 0.1, {"ok": False, "error": {"code": "map.timeout"}}], clean_ours[2]],
            [*clean_ours[:1], ["mcp wait", 0.1, {"jsonrpc": "2.0", "id": 1, "error": {"code": -32603, "message": "boom"}}], clean_ours[2]],
        ):
            self.assertEqual(run_cmp(clean_rust, refused), 2)

    def test_paired_datasets_reject_wrong_naval_bound_advisor_name_power_spending_and_division_count(self):
        # 1. Monthly naval lower bound must call period="running", preserve attribution="sunkBy", and match Rust's running delta.
        running = {
            ("naval.losses", None, 60820082): {"ITA#1": ["ITA#1", "Italy", 278], "DEN#2": ["DEN#2", "Denmark", 16]},
            ("naval.losses", None, 60819935): {"ITA#1": ["ITA#1", "Italy", 277], "DEN#2": ["DEN#2", "Denmark", 15]},
            ("naval.sunk-classes", "sunkBy", 60820082): {"USA#68": ["USA#68", "USA", 919]},
            ("naval.sunk-classes", "sunkBy", 60819935): {"USA#68": ["USA#68", "USA", 917]},
        }
        seen_params = []
        def helper(name, hour, **param):
            seen_params.append((name, hour, param))
            if name.startswith("naval.") and param.get("period") != "running":
                raise AssertionError(f"expected period='running', got {param}")
            return running.get((name, param.get("attribution"), hour), {})

        game_dir = self.folder / "game"
        (game_dir / "common/names").mkdir(parents=True)
        (game_dir / "common/names/00_names.txt").write_text(
            'default = { names = { "John" } surnames = { "Smith" } }\n'
            'GER = { male = { names = { "Hans" } } surnames = { "Muller" } }\n',
            encoding="utf-8",
        )
        helper.valid_name = paired_datasets.make_name_checker([game_dir])

        rust_naval = {"ok": True, "result": {"dataset": "naval.losses", "instance": "naval.losses?period=month", "columns": [{"key": "sunk"}], "reasons": [paired_datasets.MONTH_DOUBTED],
                      "readings": [{"hour": {"hour": 60820082}, "rows": [["ITA#1", "Italy", {"atLeast": 0, "reason": 0}], ["DEN#2", "Denmark", {"atLeast": 0, "reason": 0}]]}]}}
        good_naval = {"ok": True, "result": {"dataset": "naval.losses", "instance": "naval.losses?period=month", "columns": [{"key": "sunk"}], "reasons": [],
                      "readings": [{"hour": {"hour": 60820082}, "rows": [["ITA#1", "Italy", 1], ["DEN#2", "Denmark", 1]]}]}}
        bad_naval = {"ok": True, "result": {"dataset": "naval.losses", "instance": "naval.losses?period=month", "columns": [{"key": "sunk"}], "reasons": [],
                     "readings": [{"hour": {"hour": 60820082}, "rows": [["ITA#1", "Italy", 2], ["DEN#2", "Denmark", 1]]}]}}
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_naval, good_naval, helper))["differences"], 0)
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_naval, bad_naval, helper))["differences"], 1)

        rust_sunk = {"ok": True, "result": {"dataset": "naval.sunk-classes", "instance": "naval.sunk-classes?attribution=sunkBy&period=month", "columns": [{"key": "both"}], "reasons": [paired_datasets.MONTH_DOUBTED],
                     "readings": [{"hour": {"hour": 60820082}, "rows": [["USA#68", "USA", {"atLeast": 0, "reason": 0}]]}]}}
        good_sunk = {"ok": True, "result": {"dataset": "naval.sunk-classes", "instance": "naval.sunk-classes?attribution=sunkBy&period=month", "columns": [{"key": "both"}], "reasons": [],
                     "readings": [{"hour": {"hour": 60820082}, "rows": [["USA#68", "USA", 2]]}]}}
        bad_sunk = {"ok": True, "result": {"dataset": "naval.sunk-classes", "instance": "naval.sunk-classes?attribution=sunkBy&period=month", "columns": [{"key": "both"}], "reasons": [],
                    "readings": [{"hour": {"hour": 60820082}, "rows": [["USA#68", "USA", 9]]}]}}
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_sunk, good_sunk, helper))["differences"], 0)
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_sunk, bad_sunk, helper))["differences"], 1)
        self.assertTrue(any(name == "naval.sunk-classes" and param == {"period": "running", "attribution": "sunkBy"} for name, _, param in seen_params))

        # 2. Political advisor name must come from game name pools; valid missing-name cases stay equal.
        rust_pol = {"ok": True, "result": {"dataset": "politics.idea-names", "columns": [], "reasons": ["This text is blank in the recording"],
                    "readings": [{"hour": {"hour": 60759392}, "rows": [["GER#1/a", {"notRecorded": 0}], ["GER#1/b", {"notRecorded": 0}]]}]}}
        good_pol = {"ok": True, "result": {"dataset": "politics.idea-names", "columns": [], "reasons": ["This text is blank in the recording"],
                    "readings": [{"hour": {"hour": 60759392}, "rows": [["GER#1/a", "Hans Muller"], ["GER#1/b", {"notRecorded": 0}]]}]}}
        bad_pol = {"ok": True, "result": {"dataset": "politics.idea-names", "columns": [], "reasons": ["This text is blank in the recording"],
                   "readings": [{"hour": {"hour": 60759392}, "rows": [["GER#1/a", "Totally Bogus"], ["GER#1/b", {"notRecorded": 0}]]}]}}
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_pol, good_pol, helper))["differences"], 0)
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_pol, bad_pol, helper))["differences"], 1)

        # 3. Colliding power-spending kinds must match Rust's surviving row, role key/part/name, parent subtotal, and last hour.
        ps_cols = [{"key": k, "kind": "value"} for k in ("owner", "part", "parent", "value", "last")]
        ps_parents = [
            ["GER#1/advisors/advisor:a", "A", "GER#1", "advisor:a", "advisors", 10, 60759380],
            ["GER#1/advisors/advisor:b", "B", "GER#1", "advisor:b", "advisors", 20, 60759390],
        ]
        rust_ps = {"ok": True, "result": {"dataset": "politics.power-spending", "columns": ps_cols, "reasons": [],
                   "readings": [{"hour": {"hour": 60759392}, "rows": [*ps_parents, ["GER#1/advisor:a/foo", "Foo", "GER#1", "foo", "advisor:a", 10, 60759380]]}]}}
        good_ps = {"ok": True, "result": {"dataset": "politics.power-spending", "columns": ps_cols, "reasons": [],
                   "readings": [{"hour": {"hour": 60759392}, "rows": [*ps_parents, ["GER#1/advisor:a/foo", "Foo", "GER#1", "foo", "advisor:a", 10, 60759380], ["GER#1/advisor:b/foo", "Foo", "GER#1", "foo", "advisor:b", 20, 60759390]]}]}}
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_ps, good_ps, helper))["differences"], 0)

        def chart_faults(answer):
            names = ["name", *(column["key"] for column in ps_cols)]
            rows = [[row[0], dict(zip(names, row[1:]))] for row in answer["result"]["readings"][0]["rows"]]
            ours = {"missing": None, "refused": None, "unplaced": 0, "breakdown": None, "rows": rows}
            return charts.differences(60759392, json.dumps(ours), json.dumps(rust_ps["result"]), set(), {}, {}).wrong

        self.assertFalse(chart_faults(good_ps))
        for bad_extra in (
            ["GER#1/advisor:b/foo", "Foo", "GER#1", "foo", "advisor:b", 999999, 60759390],       # wrong amount
            ["GER#1/wrong/foo", "Foo", "GER#1", "foo", "advisor:b", 20, 60759390],
            ["GER#1/advisor:wrong/foo", "Foo", "GER#1", "foo", "advisor:b", 20, 60759390],       # wrong role key
            ["GER#1/advisor:b/foo", "Wrong Name", "GER#1", "foo", "advisor:b", 20, 60759390],    # wrong name
            ["GER#1/advisor:b/foo", "Foo", "GER#1", "other", "advisor:b", 20, 60759390],         # wrong part
            ["GER#1/advisor:b/foo", "Foo", "GER#1", "foo", "advisor:b", 20, 60759391],           # last > parent last
            ["GER#1/advisor:b/foo", "Foo", "GER#1", "foo", "advisor:b", 20, 60759389],           # sole child last < parent last
            ["GER#1/advisor:b/foo", "Foo", "GER#1", "foo", "advisor:b", 20, None],               # missing last
        ):
            with self.subTest(bad_extra=bad_extra):
                bad_ps = {"ok": True, "result": {"dataset": "politics.power-spending", "columns": ps_cols, "reasons": [],
                          "readings": [{"hour": {"hour": 60759392}, "rows": [*ps_parents, ["GER#1/advisor:a/foo", "Foo", "GER#1", "foo", "advisor:a", 10, 60759380], bad_extra]}]}}
                self.assertTrue(chart_faults(bad_ps))
                self.assertGreater(paired_datasets.judge(*paired_datasets.approved(rust_ps, bad_ps, helper))["differences"], 0)

        # Unmatched second parent subtotal (e.g. parent="minister") is rejected in both charts.py and datasets.py.
        rust_sub = {"ok": True, "result": {"dataset": "politics.power-spending",
                    "columns": [{"key": k, "kind": "value"} for k in ("owner", "part", "parent", "value")], "reasons": [],
                    "readings": [{"hour": {"hour": 101}, "rows": [["PRC#81/advisors", "Advisors", "PRC#81", "advisors", "", 125], ["PRC#81/advisors/mao", "Mao", "PRC#81", "mao", "advisors", 125]]}]}}
        bad_sub = {"ok": True, "result": {"dataset": "politics.power-spending",
                   "columns": [{"key": k, "kind": "value"} for k in ("owner", "part", "parent", "value")], "reasons": [],
                   "readings": [{"hour": {"hour": 101}, "rows": [["PRC#81/advisors", "Advisors", "PRC#81", "advisors", "", 125], ["PRC#81/k1/mao", "Mao", "PRC#81", "mao", "advisors", 125], ["PRC#81/k2/mao", "Mao", "PRC#81", "mao", "minister", 999999]]}]}}
        self.assertGreater(paired_datasets.judge(*paired_datasets.approved(rust_sub, bad_sub, helper))["differences"], 0)
        names_sub = ("owner", "part", "parent", "value")
        own_sub = {"missing": None, "refused": None, "unplaced": 0, "breakdown": None,
                   "rows": [[r[0], {"name": r[1], **dict(zip(names_sub, r[2:]))}] for r in bad_sub["result"]["readings"][0]["rows"]]}
        self.assertTrue(charts.differences(101, json.dumps(own_sub), json.dumps(rust_sub["result"]), set(), {}, {}).wrong)

        # 4. seen_more_before uses Rust's own pre/post-load max, never Blood's inflated count.
        load = paired_datasets.LOADS[0]
        def battle_row(pos, born, key, result, d8, d9, amended=None):
            return {"id": pos, "position": pos, "born": born, "amended": amended,
                    "cells": ["p", "Normandy", "cn:1", "cn:2", 0, 0, 0, 0, d8, d9, result, 0, key, 1, 100]}
        whole_log = {"ok": True, "result": {"occurrences": [
            battle_row(0, load - 5, f"land:42:{load - 5}", "Ongoing", 5, 4, load - 1),
            battle_row(1, load, f"land:42:{load}", "Victory", 3, 2, load + 2),
        ]}}
        helper.log = lambda name, to: json.loads(json.dumps(whole_log))
        rust_bl = {"ok": True, "result": {"dataset": "land.battles-log", "branch": paired_datasets.CASES["long8"][2], "to": {"hour": load + 5},
                   "count": 1, "occurrences": [battle_row(0, load - 5, f"land:42:{load - 5}", "Ongoing", 5, 4, load - 1)]}}
        good_bl = {"ok": True, "result": {"dataset": "land.battles-log", "branch": paired_datasets.CASES["long8"][2], "to": {"hour": load + 5},
                   "count": 1, "occurrences": [battle_row(0, load - 5, f"land:42:{load - 5}", "Victory", 5, 4, load + 2)]}}
        bad_bl = {"ok": True, "result": {"dataset": "land.battles-log", "branch": paired_datasets.CASES["long8"][2], "to": {"hour": load + 5},
                  "count": 1, "occurrences": [battle_row(0, load - 5, f"land:42:{load - 5}", "Victory", 6, 4, load + 2)]}}
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_bl, good_bl, helper))["differences"], 0)
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_bl, bad_bl, helper))["differences"], 1)

        # 5. Table/series questions include a neighboring-hour query.
        qs = list(paired_datasets.questions("fixture8", {"name": "world.factories", "kind": "table", "parameters": []}))
        self.assertTrue(any(q["to"] - q["from"] == 1 and q["every"] == 1 for q in qs))

    def test_e286_data_read_known_requires_exact_fields_reasons_and_counts(self):
        rust = json.dumps({
            "ok": True,
            "result": {
                "reasons": ["reason-a", "reason-b"],
                "readings": [{"rows": [
                    ["GER#1", "Germany", {"notRecorded": 0}],
                    ["ENG#2", "United Kingdom", {"notRecorded": 1}],
                ]}],
            },
        })
        # Two independent differences in the same column (`cells[1]`): GER#1 is known, ENG#2 is a planted wrong value.
        ours_two = json.dumps({
            "ok": True,
            "result": {
                "reasons": [],
                "readings": [{"rows": [
                    ["GER#1", "Germany", "known-value"],
                    ["ENG#2", "United Kingdom", "planted-wrong"],
                ]}],
            },
        })
        found = {}
        data_read_compare.differences(data_read_compare.reply(ours_two), data_read_compare.reply(rust), "$", found)
        # Both independent differences must be preserved rather than collapsed into the first one.
        self.assertEqual(len(found), 2)
        known_one = [{
            "dataset": "politics.idea-names",
            "place": "$.result.readings[].rows.cells[1]",
            "rust": "{'notRecorded': 'reason-a'}",
            "ours": "known-value",
            "count": 1,
        }]
        unmatched_two = data_read_compare.unmatched_differences("politics.idea-names", found, known_one)
        self.assertEqual(len(unmatched_two), 1)
        # Adding an exact entry for the second difference (exact field, reason, value, and count) passes both.
        known_both = [*known_one, {
            "dataset": "politics.idea-names",
            "place": "$.result.readings[].rows.cells[1]",
            "rust": "{'notRecorded': 'reason-b'}",
            "ours": "planted-wrong",
            "count": 1,
        }]
        self.assertEqual(data_read_compare.unmatched_differences("politics.idea-names", found, known_both), [])
        # Wrong count or overly broad entry (missing rust/ours/count) must fail.
        wrong_count = [{**known_one[0], "count": 2}, known_both[1]]
        self.assertTrue(data_read_compare.unmatched_differences("politics.idea-names", found, wrong_count))
        broad = [{"dataset": "politics.idea-names", "place": "$.result.readings[].rows.cells[1]"}]
        self.assertTrue(data_read_compare.unmatched_differences("politics.idea-names", found, broad))
        # Two unequal values sharing a 160-character prefix must NOT collapse into one group.
        long_prefix = "x" * 160
        long_found = {}
        data_read_compare.note(long_found, "$.field", long_prefix + "A", long_prefix + "X")
        data_read_compare.note(long_found, "$.field", long_prefix + "B", long_prefix + "Y")
        self.assertEqual(len(long_found), 2)
        self.assertEqual([v[0] for v in long_found.values()], [1, 1])

    def test_e288_data_read_fails_on_silent_or_missing_reference(self):
        profile = self.folder / "settings.json"
        profile.write_text("{}", encoding="utf-8")
        datasets_reply = json.dumps({"ok": True, "result": {"datasets": [{"name": "politics.feed"}]}}).encode("utf-8")
        ok_reply = json.dumps({"ok": True, "result": {"readings": []}}).encode("utf-8")

        def run_main(rust_answer, ours_answer, rust_ms=10.0, ours_ms=10.0, extra=()):
            work = self.folder / f"e288-{abs(hash((rust_answer, ours_answer, rust_ms, ours_ms, extra)))}"
            def fake_ask(program, env, words, patience=240, is_cold=False):
                if words[:2] == ["data", "datasets"]:
                    return (0, datasets_reply), {"ms": 1.0, "cpu": 1.0, "MB": 1.0}
                if "rust" in str(program):
                    return rust_answer, {"ms": rust_ms, "cpu": 1.0, "MB": 1.0}
                return ours_answer, {"ms": ours_ms, "cpu": 1.0, "MB": 1.0}
            argv = ["compare.py", str(self.folder / "rust.exe"), str(self.folder / "ours.exe"), str(work),
                    "--profile", str(profile), "--recording", "fixture8", "--only", "politics.feed", "--side", "1", *extra]
            with mock.patch.object(sys, "argv", argv), \
                 mock.patch.object(data_read_compare, "ask", side_effect=fake_ask), \
                 contextlib.redirect_stdout(io.StringIO()):
                return data_read_compare.main()

        # Timed-out / silent reference (-1, b"") or empty reference (0, b"") MUST fail even with --no-cost.
        self.assertEqual(run_main((-1, b""), (0, ok_reply)), 1)
        self.assertEqual(run_main((-1, b""), (0, ok_reply), extra=("--no-cost",)), 1)
        self.assertEqual(run_main((0, b""), (0, ok_reply)), 1)
        # Single slow dataset fails without --no-cost and passes with --no-cost.
        self.assertEqual(run_main((0, ok_reply), (0, ok_reply), rust_ms=100.0, ours_ms=500.0), 1)
        self.assertEqual(run_main((0, ok_reply), (0, ok_reply), rust_ms=100.0, ours_ms=500.0, extra=("--no-cost",)), 0)
        # Clean matching run passes.
        self.assertEqual(run_main((0, ok_reply), (0, ok_reply)), 0)

    def test_e556_datasets_adjacent_hours_first_changed_hour_and_witnesses(self):
        # 1. Neighboring-hour queries cover non-default parameter choices too.
        desc = {"name": "production.conversions", "kind": "table", "parameters": [{"name": "period", "default": "month", "choices": ["month", "running"]}]}
        qs = list(paired_datasets.questions("long8", desc))
        near_periods = {q["param"]["period"] for q in qs if q["to"] - q["from"] == 1 and q["every"] == 1}
        self.assertEqual(near_periods, {"month", "running"})
        # 2. judge() preserves the exact hour that first changes across consecutive readings.
        ref = {"ok": True, "result": {"readings": [
            {"hour": {"hour": 100}, "rows": [["GER#1", "Germany", 10]]},
            {"hour": {"hour": 101}, "rows": [["GER#1", "Germany", 12]]},
            {"hour": {"hour": 102}, "rows": [["GER#1", "Germany", 15]]},
        ]}}
        cand = {"ok": True, "result": {"readings": [
            {"hour": {"hour": 100}, "rows": [["GER#1", "Germany", 10]]},
            {"hour": {"hour": 101}, "rows": [["GER#1", "Germany", 10]]},
            {"hour": {"hour": 102}, "rows": [["GER#1", "Germany", 15]]},
        ]}}
        verdict = paired_datasets.judge(ref, cand)
        self.assertEqual(verdict["differences"], 1)
        self.assertEqual(verdict["first_changed_hour"], 101)
        self.assertIsNone(paired_datasets.judge(ref, ref)["first_changed_hour"])
        # 3. Single-witness targets (participants, market-requests, sinkings-log, conversions) get wider/extra witness queries.
        sink_qs = list(paired_datasets.questions("long8", {"name": "naval.sinkings-log", "kind": "log", "parameters": []}))
        self.assertTrue(any(q["from"] == 60820082 and q["to"] == 60822765 for q in sink_qs))

    def test_a_receipt_names_what_is_wrong(self):
        """The number alone can't tell whether the next version has the same wrong or another."""
        script = self.folder / "wrong.json"
        script.write_text('{"steps": []}', encoding="utf-8")
        refusal = runner.inputs.Refused("9 differ, see x")
        refusal.wrong = {"01-a.png": 9}
        from types import SimpleNamespace
        with mock.patch.object(runner, "fingerprint", return_value="f"), mock.patch.object(runner, "collection_info", return_value={}), mock.patch.object(runner, "judge_picture", side_effect=refusal), \
             mock.patch.object(runner.asks, "run_table", return_value=("n", 1, "step 1. 1 of 2 are not what they were", None, 0, 1, {"one": "ab"})):
            table, look = (runner.run(1, ("widgets/sample", script, look), self.folder / "battleplan.exe", self.folder, SimpleNamespace(seconds=0)) for look in (None, "dark@1"))
        self.assertEqual((table["wrong"], look["wrong"], look["error"]), ({"one": "ab"}, {"01-a.png": 9}, "Refused: 9 differ, see x"))

    def test_e557_datasets_interrupted_shard_names_shard_and_resume_command(self):
        import shlex
        from types import SimpleNamespace
        work = self.folder / "boat-e557"
        bin_dir = self.folder / "bin-e557"
        bin_dir.mkdir()
        app_exe = bin_dir / "battleplan.exe"
        app_exe.write_bytes(b"exe")
        profile = self.folder / "profile-e557.json"
        profile.write_text("{}", encoding="utf-8")
        launcher = self.folder / "boat-run.py"
        launcher.write_text("", encoding="utf-8")
        game_dir = self.folder / "game"
        game_dir.mkdir()
        rec_path = f"{self.folder.as_posix()}/reference/inputs/long8.battleplan"
        # One finished sibling (uk8-2) + one partial shard (long8-1) with proof, 1 data_read, and a truncated final line.
        first_q = {"dataset": "world.score", "recording": rec_path, "branch": 1, "from": 60820080, "to": 60820080, "every": 1, "limit": 0}
        def fake_run(cmd, env=None):
            if any("long8-1" in str(a) for a in cmd):
                (work / "uk8-2.jsonl").write_text(
                    json.dumps({"case": "uk8", "proof": ["UK", "UK"]}) + "\n" +
                    json.dumps({"case": "uk8", "part": 2, "parts": 4, "complete": True, "reads": 1}) + "\n",
                    encoding="utf-8",
                )
                (work / "long8-1.jsonl").write_text(
                    json.dumps({"case": "long8", "proof": ["Germany", "Germany"]}) + "\n" +
                    json.dumps({"case": "long8", "tool": "data_read", "query": first_q, "differences": 0, "rows": [1, 1]}) + "\n{truncated",
                    encoding="utf-8",
                )
                return SimpleNamespace(returncode=1)
            for case, part, parts in [("uk8", 0, 4), ("long8", 0, 3), ("fixture8", 0, 2), ("uk8", 1, 4), ("uk8", 3, 4), ("long8", 2, 3), ("open8", 0, 1)]:
                if any(f"{case}-{part}" in str(a) for a in cmd):
                    (work / f"{case}-{part}.jsonl").write_text(
                        json.dumps({"case": case, "part": part, "parts": parts, "complete": True, "reads": 1}) + "\n",
                        encoding="utf-8",
                    )
            return SimpleNamespace(returncode=0)

        args = SimpleNamespace(launcher=launcher, blood=app_exe, root=self.folder.as_posix(), profile=profile, work=work, machines=None)
        buf = io.StringIO()
        with mock.patch.object(paired_datasets.subprocess, "run", side_effect=fake_run), contextlib.redirect_stdout(buf):
            rc = paired_datasets.on_boat(args)
        out = buf.getvalue()
        self.assertEqual(rc, 1)
        # Completed sibling uk8-2 must NOT be marked interrupted even though its sandbox batch exited 1.
        self.assertNotIn("  uk8-2 ", out)
        # Interrupted partial shard long8-1 must be named with a fresh output != --resume file.
        line = next(l for l in out.splitlines() if l.strip().startswith("long8-1 "))
        self.assertIn("--part 1 --parts 3", line)
        self.assertIn("--resume", line)
        printed_cmd = shlex.split(line.split("): ", 1)[1])
        resume_idx = printed_cmd.index("--resume")
        resume_file = Path(printed_cmd[resume_idx + 1])
        out_file = Path(printed_cmd[9])
        self.assertEqual(resume_file, work / "long8-1.jsonl")
        self.assertNotEqual(out_file, resume_file)
        # Actually execute the printed command via compare() against the partial file with a truncated trailing line.
        run_args = SimpleNamespace(
            rust=Path(printed_cmd[3]), blood=Path(printed_cmd[4]), game=printed_cmd[5],
            profile=Path(printed_cmd[6]), case=printed_cmd[7], work=Path(printed_cmd[8]),
            output=out_file, part=1, parts=3, only=None,
            keep=Path(printed_cmd[printed_cmd.index("--keep") + 1]), resume=[resume_file],
        )
        seen_reads = []
        class FakeServer:
            def __enter__(self):
                return self.call
            def __exit__(self, *a):
                return False
            def call(self, tool, **query):
                if tool == "data_datasets":
                    return {"ok": True, "result": {"datasets": [{"name": "a.skip"}, {"name": "world.score"}]}}, 0.01
                if tool == "data_describe":
                    return {"ok": True, "result": {"name": query["dataset"], "kind": "table", "parameters": []}}, 0.01
                if query.get("dataset") == "world.countries":
                    return {"ok": True, "result": {"readings": [{"hour": {"hour": query["hour"]}, "rows": [["GER#1", "Germany"]]}], "truncated": False}}, 0.01
                seen_reads.append(query)
                return {"ok": True, "result": {"readings": [{"hour": {"hour": query.get("from", 0)}, "rows": [["GER", 1]]}], "truncated": False}}, 0.01

        with mock.patch.object(paired_datasets, "server", side_effect=lambda *a, **kw: FakeServer()), \
             mock.patch.object(paired_datasets, "make_name_checker", return_value=lambda *a: True), \
             mock.patch.object(paired_datasets, "COUNT", 2), \
             mock.patch.object(paired_datasets, "questions", return_value=[
                 {"dataset": "world.score", "branch": 1, "from": 60820080, "to": 60820080, "every": 1, "limit": 0},
                 {"dataset": "world.score", "branch": 1, "from": 60820081, "to": 60820081, "every": 1, "limit": 0},
             ]), \
             contextlib.redirect_stdout(io.StringIO()):
            paired_datasets.compare(run_args)
        # First query was skipped via --resume; second query ran; fresh output ends with complete=True.
        self.assertEqual([q["from"] for q in seen_reads], [60820081, 60820081])
        complete, rows = paired_datasets._shard_status(out_file)
        self.assertTrue(complete)
        self.assertGreaterEqual(rows, 5)
        # End-to-end summary() over a folder containing BOTH the truncated partial shard and its resumed output succeeds,
        # carrying forward the earlier answer from the truncated file and skipping the superseded truncated file.
        summary_dir = self.folder / "summary-e557"
        summary_dir.mkdir()
        (summary_dir / "long8-1.jsonl").write_text((work / "long8-1.jsonl").read_text(encoding="utf-8"), encoding="utf-8")
        (summary_dir / out_file.name).write_text(out_file.read_text(encoding="utf-8"), encoding="utf-8")
        with mock.patch.dict(paired_datasets.CASES, {"long8": paired_datasets.CASES["long8"]}, clear=True), \
             mock.patch.object(paired_datasets, "COUNT", 2), \
             mock.patch.object(paired_datasets, "questions", side_effect=lambda c, d: [
                 {"dataset": "world.score", "branch": 1, "from": 60820080, "to": 60820080, "every": 1, "limit": 0},
                 {"dataset": "world.score", "branch": 1, "from": 60820081, "to": 60820081, "every": 1, "limit": 0},
             ] if d["name"] == "world.score" else []), \
             contextlib.redirect_stdout(io.StringIO()):
            # Also add descriptor for a.skip so summary sees the full 2-dataset catalogue.
            raw_lines = (summary_dir / out_file.name).read_text(encoding="utf-8").splitlines()
            desc_skip = json.dumps({"case": "long8", "tool": "data_describe", "query": {"dataset": "a.skip"}, "differences": 0, "rows": [0, 0], "descriptor": {"name": "a.skip", "kind": "table", "parameters": []}})
            (summary_dir / out_file.name).write_text("\n".join([*raw_lines[:-1], desc_skip, raw_lines[-1]]) + "\n", encoding="utf-8")
            self.assertEqual(paired_datasets.summary([summary_dir]), 0)
        # Cut right between the last answer and complete=True: resuming with 0 remaining queries must succeed cleanly.
        cut_file = work / "long8-cut.jsonl"
        cut_lines = [l for l in out_file.read_text(encoding="utf-8").splitlines() if '"complete": true' not in l]
        cut_file.write_text("\n".join(cut_lines) + "\n", encoding="utf-8")
        cut_out = work / "long8-cut-resume-1.jsonl"
        cut_args = SimpleNamespace(**{**vars(run_args), "output": cut_out, "resume": [cut_file], "work": work / "cut-w"})
        seen_reads.clear()
        with mock.patch.object(paired_datasets, "server", side_effect=lambda *a, **kw: FakeServer()), \
             mock.patch.object(paired_datasets, "make_name_checker", return_value=lambda *a: True), \
             mock.patch.object(paired_datasets, "COUNT", 2), \
             mock.patch.object(paired_datasets, "questions", return_value=[
                 {"dataset": "world.score", "branch": 1, "from": 60820080, "to": 60820080, "every": 1, "limit": 0},
                 {"dataset": "world.score", "branch": 1, "from": 60820081, "to": 60820081, "every": 1, "limit": 0},
             ]), \
             contextlib.redirect_stdout(io.StringIO()):
            paired_datasets.compare(cut_args)
        self.assertEqual(seen_reads, [])
        self.assertTrue(paired_datasets._shard_status(cut_out)[0])
        # A second interruption must not make the original truncated file active again.
        end = json.loads(cut_out.read_text(encoding="utf-8").splitlines()[-1])
        self.assertCountEqual(end["resumed_from"], [cut_file.name, resume_file.name])

    def test_e413_reference_selection_refuses_missing_root_and_records_collection_in_receipt(self):
        # 1. Missing configured reference root must be refused instead of silently accepted.
        missing = self.folder / "no-such-reference"
        with mock.patch.dict(runner.os.environ, {"BATTLEPLAN_BLOOD_REFERENCE": str(missing)}):
            with self.assertRaisesRegex(runner.inputs.Refused, "missing"):
                runner.inputs.home_source()
        # 2. Existing env root reports env source; saved root reports saved source when env is unset.
        ref_dir = self.folder / "ref-e413"
        ref_dir.mkdir()
        with mock.patch.dict(runner.os.environ, {"BATTLEPLAN_BLOOD_REFERENCE": str(ref_dir)}):
            path, source = runner.inputs.home_source()
            self.assertEqual((path, source), (ref_dir, "env:BATTLEPLAN_BLOOD_REFERENCE"))
        clean_env = {k: v for k, v in runner.os.environ.items() if k != "BATTLEPLAN_BLOOD_REFERENCE"}
        with mock.patch.dict(runner.os.environ, clean_env, clear=True), \
             mock.patch.object(runner.inputs.blood, "saved", return_value={"reference": str(ref_dir)}):
            path, source = runner.inputs.home_source()
            self.assertEqual((path, source), (ref_dir, "saved"))
        # 3. Every judge receipt records the actual reference root, source and pictures collection.
        script = self.folder / "e413-table.json"
        script.write_text('{"steps": []}', encoding="utf-8")
        out_dir = self.folder / "e413-out"
        out_dir.mkdir()
        from types import SimpleNamespace
        with mock.patch.dict(runner.os.environ, {"BATTLEPLAN_BLOOD_REFERENCE": str(ref_dir)}), \
             mock.patch.object(runner.asks, "run_table", return_value=(None, None, None, None, 1, 1, None)):
            row = runner.run(1, ("widgets/sample", script, None), self.folder / "battleplan.exe", out_dir, SimpleNamespace(seconds=0))
        self.assertEqual(row["collection"]["root"], str(ref_dir.resolve()))
        self.assertEqual(row["collection"]["source"], "env:BATTLEPLAN_BLOOD_REFERENCE")
        self.assertEqual(row["collection"]["pictures"], runner.inputs.named()["pictures"]["kept"])

    def test_e253_advisor_name_patterns(self):
        # E253: Simplified Chinese middle dot and localized order from POLITICS_ADVISOR_NAME_PATTERN.
        zh_dir = self.folder / "zh_game"
        (zh_dir / "common/names").mkdir(parents=True)
        (zh_dir / "localisation/simp_chinese").mkdir(parents=True)
        (zh_dir / "common/names/00_names.txt").write_text(
            'default = { names = { "John" } surnames = { "Smith" } }\n'
            'GER = { male = { names = { "Hans" } } surnames = { "Muller" } }\n',
            encoding="utf-8",
        )
        (zh_dir / "localisation/simp_chinese/politics_l_simp_chinese.yml").write_text(
            '\ufeffl_simp_chinese:\n POLITICS_ADVISOR_NAME_PATTERN: "$NAME$·$SURNAME$"\n',
            encoding="utf-8",
        )
        zh_check = paired_datasets.make_name_checker([zh_dir])
        self.assertTrue(zh_check("GER", "Hans·Muller"))
        self.assertFalse(zh_check("GER", "Hans Muller"))
        self.assertFalse(zh_check("GER", "Muller·Hans"))

        # The same installation normally has more than one language.
        (zh_dir / "localisation/english").mkdir()
        (zh_dir / "localisation/english/politics_l_english.yml").write_text(
            '\ufeffl_english:\n POLITICS_ADVISOR_NAME_PATTERN: "$NAME$ $SURNAME$"\n', encoding="utf-8",
        )
        (zh_dir / "localisation/english/unused.yml").write_text(
            '\ufeffl_english:\n POLITICS_ADVISOR_NAME_PATTERN: "$SURNAME$ $NAME$"\n', encoding="utf-8",
        )
        english = paired_datasets.make_name_checker([zh_dir], "l_english")
        self.assertTrue(english("GER", "Hans Muller"))
        self.assertFalse(english("GER", "Hans·Muller"))
        chinese = paired_datasets.make_name_checker([zh_dir], "simp_chinese")
        self.assertTrue(chinese("GER", "Hans·Muller"))
        self.assertFalse(chinese("GER", "Hans Muller"))
        self.assertFalse(paired_datasets.make_name_checker([zh_dir], "l_absent")("GER", "Hans Muller"))

        rev_dir = self.folder / "rev_game"
        (rev_dir / "common/names").mkdir(parents=True)
        (rev_dir / "localisation/custom").mkdir(parents=True)
        (rev_dir / "common/names/00_names.txt").write_text(
            'default = { names = { "John" } surnames = { "Smith" } }\n'
            'GER = { male = { names = { "Hans" } } surnames = { "Muller" } }\n',
            encoding="utf-8",
        )
        (rev_dir / "localisation/custom/politics_l_custom.yml").write_text(
            'l_custom:\n POLITICS_ADVISOR_NAME_PATTERN:0 "$SURNAME$ $NAME$"\n',
            encoding="utf-8",
        )
        rev_check = paired_datasets.make_name_checker([rev_dir])
        self.assertTrue(rev_check("GER", "Muller Hans"))
        self.assertFalse(rev_check("GER", "Hans Muller"))

        # Mod override replaces the same language's pattern instead of keeping the stale vanilla one.
        mod_dir = self.folder / "mod_game"
        (mod_dir / "localisation/simp_chinese").mkdir(parents=True)
        (mod_dir / "localisation/simp_chinese/politics_l_simp_chinese.yml").write_text(
            '\ufeffl_simp_chinese:\n POLITICS_ADVISOR_NAME_PATTERN: "$SURNAME$·$NAME$"\n',
            encoding="utf-8",
        )
        mod_check = paired_datasets.make_name_checker([zh_dir, mod_dir])
        self.assertTrue(mod_check("GER", "Muller·Hans"))
        self.assertFalse(mod_check("GER", "Hans·Muller"))

        # End-to-end through paired_datasets.approved on politics.idea-names.
        def helper(name, hour, **param):
            return {}
        helper.valid_name = zh_check
        rust_pol = {"ok": True, "result": {"dataset": "politics.idea-names", "columns": [], "reasons": ["This text is blank in the recording"],
                    "readings": [{"hour": {"hour": 60759392}, "rows": [["GER#1/a", {"notRecorded": 0}]]}]}}
        good_zh = {"ok": True, "result": {"dataset": "politics.idea-names", "columns": [], "reasons": [],
                   "readings": [{"hour": {"hour": 60759392}, "rows": [["GER#1/a", "Hans·Muller"]]}]}}
        bad_zh = {"ok": True, "result": {"dataset": "politics.idea-names", "columns": [], "reasons": [],
                  "readings": [{"hour": {"hour": 60759392}, "rows": [["GER#1/a", "Hans/Muller"]]}]}}
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_pol, good_zh, helper))["differences"], 0)
        self.assertEqual(paired_datasets.judge(*paired_datasets.approved(rust_pol, bad_zh, helper))["differences"], 1)

    def test_e254_advisor_name_pools(self):
        # E254: non-empty male.surnames (POL, SIL, KSH, GAL, GEN) keep general/female surnames out,
        # and empty-male fallback mirrors names.blood copy_if_empty + has_names.
        pool_dir = self.folder / "pool_game"
        (pool_dir / "common/names").mkdir(parents=True)
        blocks = ['default = { male = { names = { "John" } surnames = { "Smith" } } }']
        for tag in ("POL", "SIL", "KSH", "GAL", "GEN"):
            blocks.append(
                f'{tag} = {{\n'
                f'  male = {{ names = {{ "{tag}Male" }} surnames = {{ "{tag}MaleSur" }} }}\n'
                f'  female = {{ names = {{ "{tag}Fem" }} surnames = {{ "{tag}FemSur" }} }}\n'
                f'  surnames = {{ "{tag}GenSur" }}\n'
                f'}}\n'
            )
        blocks.append('NOSUR = { male = { names = { "OnlyFirst" } } }\n')
        blocks.append('FEMONLY = { female = { names = { "Anna" } surnames = { "Kowalska" } } }\n')
        (pool_dir / "common/names/00_names.txt").write_text("\n".join(blocks), encoding="utf-8")
        pool_check = paired_datasets.make_name_checker([pool_dir])
        for tag in ("POL", "SIL", "KSH", "GAL", "GEN"):
            self.assertTrue(pool_check(tag, f"{tag}Male {tag}MaleSur"))
            self.assertFalse(pool_check(tag, f"{tag}Male {tag}GenSur"))
            self.assertFalse(pool_check(tag, f"{tag}Male {tag}FemSur"))
            self.assertFalse(pool_check(tag, f"{tag}Fem {tag}MaleSur"))
            self.assertFalse(pool_check(tag, f"{tag}Male Smith"))
        # Missing surnames in both male and female -> falls back to default.male, not cross-joined with tag's firsts.
        self.assertTrue(pool_check("NOSUR", "John Smith"))
        self.assertFalse(pool_check("NOSUR", "OnlyFirst Smith"))
        # Female-only tag satisfies has_names() so does not fall back to default.male, and male is empty.
        self.assertFalse(pool_check("FEMONLY", "John Smith"))
        self.assertFalse(pool_check("FEMONLY", "Anna Kowalska"))
        # Mod overriding a tag replaces it rather than merging stale surnames from vanilla.
        mod_dir = self.folder / "pool_mod"
        (mod_dir / "common/names").mkdir(parents=True)
        (mod_dir / "common/names/01_mod.txt").write_text(
            'POL = { male = { names = { "Jan" } surnames = { "Nowak" } } }\n',
            encoding="utf-8",
        )
        mod_check = paired_datasets.make_name_checker([pool_dir, mod_dir])
        self.assertTrue(mod_check("POL", "Jan Nowak"))
        self.assertFalse(mod_check("POL", "POLMale POLMaleSur"))

    def test_l134_opening_isolates_same_basename_user_folders_and_reports_wall_time(self):
        opening = judge(TREE / "parity/sim-joined/opening.py")
        root = self.folder / "opening-l134"
        user_a = root / "stack-a" / "user"
        user_b = root / "stack-b" / "user"
        user_a.mkdir(parents=True)
        user_b.mkdir(parents=True)
        homes = root / "homes"
        seen_homes = []

        def fake_run(words, home):
            seen_homes.append(Path(home))
            return 1.0, 100.0, 2.5

        buf = io.StringIO()
        with mock.patch.object(opening, "run", side_effect=fake_run), contextlib.redirect_stdout(buf):
            rc = opening.main("ours.exe", "rust.exe", "game", str(homes), "1", str(user_a), str(user_b))
        self.assertEqual(rc, 0)
        # Same-basename user folders ("user" under stack-a and stack-b) must get distinct cache dirs.
        ours_homes = [h for h in seen_homes if "ours" in h.name]
        self.assertEqual(len(ours_homes), 2)
        self.assertNotEqual(ours_homes[0], ours_homes[1])
        self.assertIn("wall", buf.getvalue().lower())


if __name__ == "__main__":
    unittest.main()
