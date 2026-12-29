"""What the judge of the made recordings must not let pass (python parity/T1-made/judge_test.py)."""
import contextlib
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest

import judge

PROGRAM = """
import hashlib, json, sys
from pathlib import Path
words = sys.argv[1:]
if words[:2] == ["data", "datasets"]:
    print(json.dumps({"ok": True, "result": {"datasets": [{"name": "air.aces"}, {"name": "world.score"}]}}))
    sys.exit(0)
held = next(Path(word).read_text() for word in words if word.endswith(".battleplan"))
out_dir = Path(words[words.index("--out") + 1]) if "--out" in words else None
if out_dir is not None:
    out_dir.mkdir(parents=True, exist_ok=True)
if "--data" in words and words[0] == "dev" or held.startswith("damaged"):
    print(json.dumps({"ok": False, "error": {"code": "args.unknown"}}))
    sys.exit(1)
if words[0] == "digests" and out_dir is not None and not held.startswith("empty"):
    (out_dir / "digests.txt").write_text(f"file format 1 runs 1\\nlog {held.split()[0]}\\n", encoding="utf-8")
elif words[0] == "hours" and out_dir is not None and not held.startswith("empty"):
    if held.startswith(("inherited", "sister-hour")):
        (out_dir / "x.20.txt").write_text("0 10\\n0 15\\n0 30\\n1 25\\n1 28\\n1 35\\n", encoding="utf-8")
    else:
        (out_dir / "x.20.txt").write_text("0 10\\n0 15\\n0 20\\n", encoding="utf-8")
elif words[0] == "answers" and out_dir is not None and not held.startswith("empty"):
    hours_path = Path(words[words.index("--hours") + 1])
    req = [(int(line.split()[0]), int(line.split()[1])) for line in hours_path.read_text(encoding="utf-8").splitlines() if line.strip()]
    rows = held.splitlines() if "\\n" in held else [held.split()[0]]
    def write_ds(title, branch, ds, hr_pairs):
        (out_dir / title).mkdir(parents=True, exist_ok=True)
        lines = []
        for hr, payload_hr in hr_pairs:
            body = json.dumps({"dataset": ds, "instance": ds, "branch": branch, "from": {"hour": payload_hr}, "to": {"hour": payload_hr}, "readings": [{"hour": {"hour": payload_hr}, "rows": rows}]}).encode()
            (out_dir / title / f"{hr}.json").write_bytes(body)
            lines.append(f"{hr}\\t{len(body)}\\t{hashlib.sha256(body).hexdigest()}")
        (out_dir / f"{title}.txt").write_text("\\n".join(lines) + ("\\n" if lines else ""), encoding="utf-8")
    if held.startswith("replay-one"):
        (out_dir / "asked.txt").write_text("air.aces@0\\n", encoding="utf-8")
        write_ds("air.aces@0", 0, "air.aces", [(h, h) for _, h in req])
    elif held.startswith("replay-dup"):
        (out_dir / "asked.txt").write_text("air.aces@0\\nworld.score@0\\n", encoding="utf-8")
        write_ds("air.aces@0", 0, "air.aces", [(h, h) for _, h in req])
        (out_dir / "world.score@0").mkdir(parents=True, exist_ok=True)
        for p in (out_dir / "air.aces@0").glob("*.json"):
            (out_dir / "world.score@0" / p.name).write_bytes(p.read_bytes())
        (out_dir / "world.score@0.txt").write_text((out_dir / "air.aces@0.txt").read_text(encoding="utf-8"), encoding="utf-8")
    elif held.startswith("swapped"):
        (out_dir / "asked.txt").write_text("air.aces@0\\nworld.score@0\\n", encoding="utf-8")
        hrs = [h for _, h in req]
        write_ds("air.aces@0", 0, "air.aces", [(hrs[0], hrs[1]), (hrs[1], hrs[0])])
        write_ds("world.score@0", 0, "world.score", [(h, h) for h in hrs])
    elif held.startswith(("inherited", "sister-hour")):
        (out_dir / "asked.txt").write_text("air.aces@0\\nworld.score@0\\nair.aces@1\\nworld.score@1\\n", encoding="utf-8")
        b0 = [h for r, h in req if r == 0]
        b1 = [h for r, h in req if (r == 0 and h <= 20) or (r == 1 and h >= 20)]
        if held.startswith("sister-hour"):
            b1 = sorted(set(b1 + [30]))
        for ds in ("air.aces", "world.score"):
            write_ds(f"{ds}@0", 0, ds, [(h, h) for h in b0])
            write_ds(f"{ds}@1", 1, ds, [(h, h) for h in b1])
    else:
        (out_dir / "asked.txt").write_text("air.aces@0\\nworld.score@0\\n", encoding="utf-8")
        for ds in ("air.aces", "world.score"):
            write_ds(f"{ds}@0", 0, ds, [(h, h) for _, h in req])
elif words[0] == "dev":
    print(f"revision={len(held)}\\nholds {held.split()[0]}")
elif words[0] == "recording" and words[1] == "branches":
    if held.startswith(("inherited", "sister-hour")):
        branches = [
            {"number": 0, "start": {"hour": 0}, "end": {"hour": 40}, "joins": [], "gaps": []},
            {"number": 1, "start": {"hour": 0}, "end": {"hour": 40}, "joins": [{"parent": 0, "child": 1, "at": {"hour": 20}}], "gaps": []},
        ]
    else:
        branches = [{"number": 0, "start": {"hour": 0}, "end": {"hour": 40}, "joins": [], "gaps": []}]
    print(json.dumps({"ok": True, "result": {"branches": branches, "main": branches[-1]["number"]}}))
elif words[0] == "recording":
    print(json.dumps({"ok": True, "result": {"revision": len(held)}}))
"""


class Judge(unittest.TestCase):
    def judged(self, rust, ours, extra_ours=None, part=0, of=1):
        """What the judge ends with for two files of these texts, and what it says."""
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            (folder / "program.py").write_text(PROGRAM, encoding="utf-8")
            program = folder / ("program.bat" if os.name == "nt" else "program")
            program.write_text(f'@"{sys.executable}" "{folder / "program.py"}" %*\n' if os.name == "nt" else f'#!/bin/sh\nexec "{sys.executable}" "{folder / "program.py"}" "$@"\n', encoding="utf-8")
            program.chmod(0o755)
            for side, text in (("rust", rust), ("ours", ours)):
                (folder / side).mkdir()
                (folder / side / "a.battleplan").write_text(text)
            if extra_ours:
                (folder / "ours" / extra_ours).write_text("extra")
            with contextlib.redirect_stdout(io.StringIO()) as said:
                return judge.main(folder / "rust", folder / "ours", str(program), str(program), folder / "work", part, of), said.getvalue()

    def test_full_answer_requires_the_requested_interval_and_reading(self):
        reply = {"dataset": "air.aces", "instance": "air.aces", "branch": 0, "kind": "table",
                 "from": {"hour": 42}, "to": {"hour": 42}}

        def fault(**fields):
            return judge.check_answer_identity("air.aces@0", "42", json.dumps({**reply, **fields}).encode())

        self.assertIsNone(fault(readings=[{"hour": 42}]))
        self.assertIsNone(fault(readings=[{"hour": {"hour": 42}}]))
        self.assertIsNotNone(fault())
        self.assertIsNotNone(fault(readings=[{}]))
        self.assertIsNotNone(fault(readings=[{"hour": 42}], **{"from": {"hour": 41}}))

    def test_the_same_recording_written_twice_passes(self):
        code, said = self.judged("one", "one more often")
        self.assertEqual(code, 0, said)

    def test_what_only_dev_inspect_tells_apart_is_found(self):
        code, said = self.judged("one", "two")
        self.assertEqual(code, 1)
        self.assertIn("APART in", said)
        self.assertIn("dev inspect", said)

    def test_two_files_that_are_refused_alike_are_no_proof(self):
        code, said = self.judged("damaged", "damaged")
        self.assertEqual(code, 1)
        self.assertIn("REFUSED digests, hours, answers, recording info, recording branches, dev inspect", said)

    def test_empty_reference_outputs_replayed_answers_and_sharded_extra_ours_are_refused(self):
        code, said = self.judged("empty", "empty")
        self.assertEqual(code, 1)
        self.assertIn("REFUSED digests, hours, answers", said)
        code_one, said_one = self.judged("replay-one", "replay-one")
        self.assertEqual(code_one, 1, said_one)
        self.assertIn("misses 1 of 2 datasets", said_one)
        code_dup, said_dup = self.judged("replay-dup", "replay-dup")
        self.assertEqual(code_dup, 1, said_dup)
        self.assertIn("carries dataset='air.aces'", said_dup)
        # Digest-only repeated reply (without full JSON) is also caught by duplicate digest check.
        with tempfile.TemporaryDirectory() as d:
            ad = Path(d)
            (ad / "two.txt").write_text("0 15\n0 20\n", encoding="utf-8")
            (ad / "asked.txt").write_text("air.aces@0\n", encoding="utf-8")
            h = "a" * 64
            (ad / "air.aces@0.txt").write_text(f"15\t10\t{h}\n20\t10\t{h}\n", encoding="utf-8")
            self.assertIn("replayed answer digest", judge.validate_answers(ad, ad / "two.txt", {"air.aces"}) or "")
        code_swap, said_swap = self.judged("swapped", "swapped")
        self.assertEqual(code_swap, 1, said_swap)
        self.assertIn("carries to.hour=", said_swap)
        code_inh, said_inh = self.judged("inherited", "inherited")
        self.assertEqual(code_inh, 0, said_inh)
        code_sis, said_sis = self.judged("sister-hour", "sister-hour")
        self.assertEqual(code_sis, 1, said_sis)
        self.assertIn("disagree with projected branch 1", said_sis)
        code_extra, said_extra = self.judged("one", "one", extra_ours="extra.battleplan")
        self.assertEqual(code_extra, 1)
        self.assertIn("present in ours alone", said_extra)
        code_shard, said_shard = self.judged("one", "one", extra_ours="extra.battleplan", part=0, of=2)
        self.assertEqual(code_shard, 1)
        self.assertIn("present in ours alone", said_shard)

    def test_amended_older_log_row_passes_once_and_stale_row_fails(self):
        amended = "log\nrow0 born=10 amended=20 value=250 victory\nrow1 born=15 value=50\nrow2 born=20 value=75"
        stale = "log\nrow0 born=10 amended=- value=100 ongoing\nrow1 born=15 value=50\nrow2 born=20 value=75"
        duplicated = amended + "\nrow0 born=20 amended=20 value=250 victory"
        self.assertEqual(self.judged(amended, amended)[0], 0)
        self.assertEqual(self.judged(amended, stale)[0], 1)
        self.assertEqual(self.judged(amended, duplicated)[0], 1)


if __name__ == "__main__":
    unittest.main()
