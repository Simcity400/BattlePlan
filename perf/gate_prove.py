"""Shows that perf/gate.py plans, goes on and tells its table right, on made-up runs (Python 3.11+). No program is started.

    python perf/gate_prove.py
"""
import argparse
import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile

import gate
import pace
import pace_judge
from pace_judge import CORES, Failed, row_named
from pace_prove import made_up, proven


def prove_gate(check):
    """The table of gate.py over made-up runs: what it plans, what it finds there already and what it says of a row."""
    row = row_named("dashboard_page_switch_cold")
    with tempfile.TemporaryDirectory() as folder:
        for name in ("rust.exe", "blood.exe"):
            (Path(folder) / name).write_bytes(name.encode())
        options = argparse.Namespace(rust=f"{folder}/rust.exe", blood=f"{folder}/blood.exe", recording="r.battleplan", blood_recording=None, game="g", user="u", out=folder, rows=None, processes=None, runs=3, starts=None, chip=None, eight_cores=False, no_old=True, table=True)
        rows = gate.rows_asked(options)
        check("lines of the table: the rows, and what stands beside ten of them", len(rows), 59 + 10, 0)
        planned = gate.plan(options, rows)
        check("runs that a whole pass makes: three on four cores for each of twelve processes", len(planned), 3 * 12, 0)
        check("rows that are done in each of the three: all but the nine that are judged on others' rounds", sum(len(one.rows) for one in planned), 3 * (len(rows) - 9), 0)
        options.eight_cores = True
        eight = gate.plan(options, rows)
        check("the run on eight cores: the ten rows of the baseline that take longest, and no other run", float({name for one in eight for name in one.rows} == {
            "recording_first_open", "map_load_cold", "map_drag_settle", "map_load_repeat", "map_storm_used_change", "export_preview_scrub_cold_p50", "dashboard_drag_settle", "map_seek_cold_p50", "map_storm_seek_far_p50", "dashboard_seek_cold_p50",
        } and {one.purpose for one in eight} == {"eight"}), 1, 0)
        options.eight_cores = False
        check("the runs of one process lie apart: how many of others lie between its first two", [one.process for one in planned].index(planned[0].process, 1) - 1, 12 - 1, 0)
        uneven, unlike = [], []
        for one in planned[:12]:
            asked = [pace.read_words(gate.words_of(options, one, name)) for name in one.rows]
            for each in asked:
                pace.for_the_row(each, pace.MOST_PAIRS)
                turns = [pace.part_of(each, pair) for pair in range(each.pairs or pace.whole_pairs(each, pace.LEAST_PAIRS))]
                uneven += [each.row] if pace_judge.uneven(each.inputs, turns) else []
            unlike += [one.process] if len({(each.starts, each.cores, each.threads, each.clock, each.rust_beside) for each in asked}) > 1 else []
        check("rows whose turns, as gate.py asks for them, do not do every input equally often", len(uneven), 0, 0)
        check("processes whose rows, as gate.py asks for them, cannot share their starts", len(unlike), 0, 0)
        later = row_named("map_drag_warm_p50 beside")
        check("the drag of the first seconds: judged at the 95th percentile against Rust in the same run, without a fixed ms goal", float(pace_judge.goal_ms(later) is None and later.get("at") == 95 and pace_judge.goal_ms(row_named("map_drag_warm_p50")) == 4), 1, 0)
        options.processes = ["export"]
        check("the rows of one process alone", float([one["name"] for one in gate.rows_asked(options)] == [one["name"] for one in rows if one["process"] == "export"] and len(gate.rows_asked(options)) == 3), 1, 0)
        options.processes = ["no such"]
        with contextlib.suppress(Failed):
            gate.rows_asked(options)
            check("a process that no row has is refused", 0, 1, 0)
        options.processes = None
        nothing = gate.lines(options, [row])[0]
        check("a row without a run: that it is open and has no figures but its goal", float(nothing.verdict == "open" and [name for name, value in nothing.figures.items() if value is not None] == ["goal ms"]), 1, 0)
        for at, purpose in enumerate(("four", "four", "emptied", "eight")):
            lines = made_up(row=row["name"], operation=row["number"], recording=next(iter(row["recordings"])), clock="chain", rust_ms=row["baseline_ms"] * 0.8, past=0.9, emptied=purpose == "emptied", cores=8 if purpose == "eight" else CORES,
                            began=f"2026-01-01 1{at}:00:00", ended=None if purpose == "eight" else f"2026-01-01 1{at}:10:00", programs={"blood": "b"})
            raw = gate.raw_of(options, row, purpose, at % 2 if purpose == "four" else 0)
            raw.parent.mkdir(parents=True, exist_ok=True)
            raw.write_text("".join(json.dumps(line) + "\n" for line in lines), encoding="utf-8")
        check("a pass that goes on: runs of the row that are left when its three are there", len(gate.plan(options, [row])), 0, 0)
        second = gate.raw_of(options, row, "four", 1)
        whole = second.read_text(encoding="utf-8")
        second.write_text(whole[:whole.rindex('{"ended"')], encoding="utf-8")
        check("a pass that goes on: runs of the row that are left, the one that was broken off", float([(one.purpose, one.at) for one in gate.plan(options, [row])] == [("four", 1)]), 1, 0)
        second.write_text(whole, encoding="utf-8")
        line = gate.lines(options, [row])[0]
        check("a row with three right runs: that it is met", float(line.verdict == "met"), 1, 0)
        check("a row with three right runs: how many times as fast at least", line.figures["times"], 12.45, 0.1)
        check("a row with three right runs: Blood's length, ms", line.figures["Blood ms"], 0.08 * 0.8 * row["baseline_ms"], 0.02)
        check("a row with three right runs: that eight cores and the old way are not told", float(line.figures.get("Blood 8 cores") is None and line.figures["old Rust"] is None), 1, 0)
        hover, asked = row_named("map_hover_cold_p50"), []

        class Hasty:
            """An app whose card comes later: it says so at the inputs 0 and 1, calls the picture without it exact at 2, and has it at once at 3."""
            def __init__(self, *_, **__):
                pass

            def ready(self):
                return self

            def end(self):
                pass

            def turn(self, operation, at, warm, count, settled=False):
                asked.append(settled)
                return [{"behind": int(not settled and place < 2), "answer": str(place) if settled or place == 3 else "no card"} for place in range(at, at + count)], {}
        kept_fresh, gate.Fresh = gate.Fresh, Hasty
        with contextlib.redirect_stdout(io.StringIO()) as named:
            answers = gate.once(options, "rust", [hover], {})
            shot = gate.once(options, "rust", [hover], {}, "--pictures", folder)
        gate.Fresh = kept_fresh
        check("an app that calls a picture exact before its card is there: that input has no answer, the others have theirs, and it is named", float(answers == {hover["name"]: ["0", "1", None, "3"]} and "calls a picture exact that is not, at 2" in named.getvalue()), 1, 0)
        check("the quick round comes before the one with all the time, and there is none for pictures", float(asked == [False, True, True] and shot[hover["name"]] == ["0", "1", "2", "3"]), 1, 0)
        storm, every, both = row_named("dashboard_storm_page_p95"), row_named("dashboard_storm_change"), []
        # What is found in the rounds of a kind counts for the rows that are judged on them, behind the 125 near seeks and the 84 far ones where these come first.
        kept_once = gate.once
        gate.once = lambda options, side, rows, *more: both.append(side) or {one["name"]: [f"{at}{side * (one['name'] == 'dashboard_storm_page_p50' and at in (3, 4, 9))}" for at in range(one["inputs"])] for one in rows}
        with contextlib.redirect_stdout(io.StringIO()):
            for _ in range(2):
                gate.unlike(options, gate.with_rounds([row, storm, every]), {})
        gate.once = kept_once
        apart = [gate.kept_of(options, one, "said") for one in (row, storm, every)]
        check("two apps that say something else to three of 91 inputs of a storm: the inputs, and that they are asked once", float(apart == [[], [3, 4, 9], [212, 213, 218]] and both == ["rust", "blood"]), 1, 0)
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            codes = [gate.tell_unlike(options, held) for held in ([row], [row, storm, every])]
        check("two apps that say something else, when only that is asked: how it ends without such a row and with two, and what it names", float(codes == [pace_judge.COUNTS, pace_judge.NOT_MET] and "dashboard_storm_change: something else to 3 of 300 inputs (212 to 213, 218)" in said.getvalue()), 1, 0)
        texts = [Path(folder) / name for name in ("rust.txt", "blood.txt")]
        for file, text in zip(texts, ("[5]\na\nb\n", "[5]\na\n"), strict=True):
            file.write_text(text, encoding="utf-8")
        check("the texts of two answers: the first line that differs, none in the same, none where an app wrote none", float([gate.first_apart(*texts), gate.first_apart(texts[0], texts[0]), gate.first_apart(texts[0], Path(folder) / "none.txt")] == [("b", "nothing more"), None, None]), 1, 0)
        check("two apps that say something else: that the table names the inputs", float("3 of 91 inputs (3 to 4, 9)" in " ".join(gate.lines(options, [storm])[0].reasons)), 1, 0)

        # Settled round giving None reports empty settled answer rather than false-exact.
        class EmptySettled:
            def __init__(self, *_, **__):
                pass
            def ready(self):
                return self
            def end(self):
                pass
            def turn(self, operation, at, warm, count, settled=False):
                return [{"behind": 0, "answer": None if settled else "a"} for _ in range(count)], {}
        gate.Fresh = EmptySettled
        with contextlib.redirect_stdout(io.StringIO()) as empty_out:
            empty_answers = gate.once(options, "rust", [hover], {})
        gate.Fresh = kept_fresh
        check("a settled round with no answer is reported as empty, not false-exact", float(empty_answers == {hover["name"]: [None] * hover["inputs"]} and "gave no answer when settled" in empty_out.getvalue() and "calls a picture exact" not in empty_out.getvalue()), 1, 0)

        # Changing the recording invalidates kept --said results and kept timings.
        rec1, rec2 = Path(folder) / "rec1.battleplan", Path(folder) / "rec2.battleplan"
        rec1.write_bytes(b"first-recording")
        rec2.write_bytes(b"second-recording")
        opts_live = argparse.Namespace(**{**vars(options), "table": False, "recording": str(rec1)})
        gate.keep(opts_live, row, "said", [])
        check("kept said stays valid for the same recording", float(gate.kept_of(opts_live, row, "said") == []), 1, 0)
        opts_other = argparse.Namespace(**{**vars(opts_live), "recording": str(rec2)})
        check("kept said is invalidated when the recording changes", float(gate.kept_of(opts_other, row, "said") is None), 1, 0)
        opts_table_other = argparse.Namespace(**{**vars(options), "table": True, "recording": str(rec2)})
        check("kept said is invalidated in --table too when recording changes", float(gate.kept_of(opts_table_other, row, "said") is None), 1, 0)

        # Reader's exact cases:
        # 1. One 500 MiB peak against Rust's 100 in the fastest run fails AND displays 500 MiB (not 40 MiB from the slowest run).
        with tempfile.TemporaryDirectory() as peak_dir:
            for name in ("rust.exe", "blood.exe"):
                (Path(peak_dir) / name).write_bytes(name.encode())
            rec_a = Path(peak_dir) / "a.battleplan"
            rec_b = Path(peak_dir) / "b.battleplan"
            rec_a.write_bytes(b"recording-a")
            rec_b.write_bytes(b"recording-b")
            spain = next(iter(row["recordings"]))
            rec_a_sha = pace.digest_of(rec_a)
            opts_a = argparse.Namespace(**{**vars(options), "rust": f"{peak_dir}/rust.exe", "blood": f"{peak_dir}/blood.exe", "recording": str(rec_a), "out": peak_dir, "table": True})
            opts_b = argparse.Namespace(**{**vars(opts_a), "recording": str(rec_b)})
            # Patch row recordings temporarily isn't needed: use spain inside runs and check meta invalidation via write_timing_meta,
            # plus verify real recording digest mismatch on opts_b.
            for at, (purpose, ratio) in enumerate((("four", 0.05), ("four", 0.08), ("emptied", 0.07))):
                run_lines = made_up(row=row["name"], operation=row["number"], recording=spain, clock="chain", rust_ms=row["baseline_ms"] * 0.8, ratio=ratio, past=0.9, emptied=purpose == "emptied",
                                    memory=(100.0, 40.0), peak=(100.0, 40.0), began=f"2026-01-01 1{at}:00:00", ended=f"2026-01-01 1{at}:10:00", programs={"blood": "b"})
                if at == 0:
                    run_lines[1]["first"]["blood"]["memory"]["peak_private"] = 500 * 1048576
                raw = gate.raw_of(opts_a, row, purpose, at % 2 if purpose == "four" else 0)
                raw.parent.mkdir(parents=True, exist_ok=True)
                raw.write_text("".join(json.dumps(one) + "\n" for one in run_lines), encoding="utf-8")
            # With recording=None (table-only without --recording), all 3 runs are read: fastest run's single 500 MiB peak must fail AND show 500 MiB.
            opts_plain = argparse.Namespace(**{**vars(opts_a), "recording": None})
            peak_line = gate.lines(opts_plain, [row])[0]
            check("a single 500 MiB peak in the fastest run fails and displays 500 MiB", float(peak_line.verdict == "NOT met" and round(peak_line.figures["MiB Blood"]) == 500), 1, 0)
            # Clean runs (no 500 MiB spike): pass for matching recording/settings, but fail/reopen on changed recording, settings, differing answer, or missing picture.
            for at, (purpose, ratio) in enumerate((("four", 0.05), ("four", 0.08), ("emptied", 0.07))):
                run_lines = made_up(row=row["name"], operation=row["number"], recording=spain, clock="chain", rust_ms=row["baseline_ms"] * 0.8, ratio=ratio, past=0.9, emptied=purpose == "emptied",
                                    memory=(100.0, 40.0), peak=(100.0, 40.0), began=f"2026-01-01 1{at}:00:00", ended=f"2026-01-01 1{at}:10:00", programs={"blood": "b"})
                raw = gate.raw_of(opts_a, row, purpose, at % 2 if purpose == "four" else 0)
                raw.write_text("".join(json.dumps(one) + "\n" for one in run_lines), encoding="utf-8")
                gate.write_timing_meta(opts_plain, row, purpose, raw)
            check("clean runs pass with matching inputs", float(gate.lines(opts_plain, [row])[0].verdict == "met"), 1, 0)
            # Changing recording refuses to reuse old timings (both via digest mismatch and via plan).
            check("changing recording refuses old timings in table and replans", float(gate.lines(opts_b, [row])[0].verdict == "open" and len(gate.plan(opts_b, [row])) == 3), 1, 0)
            # Changing settings (game folder / starts) refuses old timings via meta.
            for at, purpose in enumerate(("four", "four", "emptied")):
                raw = gate.raw_of(opts_a, row, purpose, at % 2 if purpose == "four" else 0)
                # Write a run whose recording matches rec_a_sha so recording matches, then flip game/starts.
                data = [json.loads(l) for l in raw.read_text(encoding="utf-8").splitlines()]
                data[0]["recordings"] = {"rust": rec_a_sha, "blood": rec_a_sha}
                raw.write_text("".join(json.dumps(one) + "\n" for one in data), encoding="utf-8")
                gate.write_timing_meta(opts_a, row, purpose, raw)
            check("changing game folder invalidates kept timings", float(len(gate.plan(argparse.Namespace(**{**vars(opts_a), "game": "other_game"}), [row])) == 3), 1, 0)
            check("changing --starts invalidates kept timings", float(len(gate.plan(argparse.Namespace(**{**vars(opts_a), "starts": 12}), [row])) == 3), 1, 0)
            # Restore spain runs on opts_plain for answer/picture failure checks.
            for at, (purpose, ratio) in enumerate((("four", 0.05), ("four", 0.08), ("emptied", 0.07))):
                run_lines = made_up(row=row["name"], operation=row["number"], recording=spain, clock="chain", rust_ms=row["baseline_ms"] * 0.8, ratio=ratio, past=0.9, emptied=purpose == "emptied",
                                    memory=(100.0, 40.0), peak=(100.0, 40.0), began=f"2026-01-01 1{at}:00:00", ended=f"2026-01-01 1{at}:10:00", programs={"blood": "b"})
                raw = gate.raw_of(opts_plain, row, purpose, at % 2 if purpose == "four" else 0)
                raw.write_text("".join(json.dumps(one) + "\n" for one in run_lines), encoding="utf-8")
                raw.with_name(f"{raw.stem}.meta.json").unlink(missing_ok=True)
            # One differing answer fails verdict even with 3 passing timing runs on disk.
            gate.keep(opts_plain, row, "said", [0])
            check("one differing answer fails verdict even when timings exist", float(gate.lines(opts_plain, [row])[0].verdict == "NOT met"), 1, 0)
            gate.keep(opts_plain, row, "said", [])
            # Missing picture (either recorded as None or deleted on disk) fails verdict.
            gate.keep(opts_plain, row, "pictures", [(0, None, None)])
            check("a missing picture in pictures.json fails verdict", float(gate.lines(opts_plain, [row])[0].verdict == "NOT met"), 1, 0)
            pics_root = gate.held_at(opts_plain) / "pictures"
            for side in ("rust", "blood"):
                (pics_root / side).mkdir(parents=True, exist_ok=True)
                (pics_root / side / f"{row['number']}-0.png").write_bytes(b"png")
            gate.keep(opts_plain, row, "pictures", [(0, 0, 0)])
            check("present pictures pass verdict", float(gate.lines(opts_plain, [row])[0].verdict == "met"), 1, 0)
            (pics_root / "blood" / f"{row['number']}-0.png").unlink()
            check("removing a picture file on disk fails verdict", float(gate.lines(opts_plain, [row])[0].verdict == "NOT met"), 1, 0)
            import shutil
            shutil.rmtree(pics_root)
            check("removing the whole pictures folder fails verdict", float(gate.lines(opts_plain, [row])[0].verdict == "NOT met"), 1, 0)


if __name__ == "__main__":
    sys.exit(proven(prove_gate))
