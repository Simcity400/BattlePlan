"""Tests for paced drag progress reporting in flight.py."""
import io
import pathlib
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import flight


def write_answer(path: pathlib.Path, records: dict[str, bytes]) -> None:
    with path.open("wb") as out:
        for name, data in records.items():
            encoded = name.encode()
            out.write(len(encoded).to_bytes(4, "little") + encoded + len(data).to_bytes(8, "little") + data)


class PacedProgressTest(unittest.TestCase):
    def test_counts_distinct_hours_and_longest_stand(self) -> None:
        rows = [
            {"ms": 0, "asked": 100, "shown": 100},
            {"ms": 16, "asked": 101, "shown": 100},
            {"ms": 32, "asked": 102, "shown": 100},
            {"ms": 48, "asked": 103, "shown": 102},
            {"ms": 64, "asked": 104, "shown": 102},
            {"ms": 80, "asked": 105, "shown": 100},
        ]
        self.assertEqual(flight.paced_progress(rows), (2, 2, 3, 32))

    def test_frozen_paced_drag_reports_stand_and_fails(self) -> None:
        paced_rows = ["ms\tworked\twaited\tdropped\tage\tasked\tshown"]
        for i in range(210):
            paced_rows.append(f"{i * 16}\t1000\t100\t0\t16000\t{1000 + i}\t1000")
        with tempfile.TemporaryDirectory() as tmp:
            answer = pathlib.Path(tmp) / "answer.bin"
            write_answer(answer, {"flight": b"header\n", "paced": ("\n".join(paced_rows) + "\n").encode()})
            buf = io.StringIO()
            with redirect_stdout(buf):
                ok = flight.judge(str(answer), 8.0, 6, "ran", ["swings", "24", "paced", "60", "brief"])
            text = buf.getvalue()
            self.assertFalse(ok)
            self.assertIn("1 shown hours (0 changes), longest stand 210 pictures (3344 ms)", text)
            self.assertIn("FAULT: paced: shown hour stood at 1000 through all 210 pictures while asked moved", text)


if __name__ == "__main__":
    unittest.main()
