"""Unit controls for artwork/compare.py memory and peak-memory checks."""
import pathlib
import sys
import tempfile
import types
import unittest

HERE = pathlib.Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))
import compare


class ArtworkCompareMemoryTests(unittest.TestCase):
    def test_parse_memory_reads_both_rust_debug_and_blood_spellings(self):
        self.assertEqual(
            compare.parse_memory("Memory { private: 10, peak_private: 12, working_set: 20, private_working_set: 15 }"),
            (10, 12),
        )
        self.assertEqual(compare.parse_memory("private 8 peak 11 working 20"), (8, 11))
        self.assertEqual(compare.parse_memory("Memory { private: 10, working_set: 20 }"), (10, None))

    def _run_cost(self, blood_mem: str, rust_mem: str):
        with tempfile.TemporaryDirectory() as td:
            work = pathlib.Path(td)

            class FakeCase:
                name = "control"
                args = types.SimpleNamespace(rounds=3)

                def __init__(self):
                    self.work = work

                def listed(self):
                    return ["a"]

                def run(self, side, kind, inp, name):
                    p = work / f"{name}.txt"
                    mem = blood_mem if side == "blood" else rust_mem
                    p.write_text(
                        f"open\t1.0\t1.0\n"
                        f"page 0 first\t1.0\t1.0\t1 of 1\t{mem}\n"
                        f"page 0 again\t1.0\t1.0\t1 of 1\t{mem}\n",
                        encoding="utf-8",
                    )
                    return p

            orig_pages = compare.pages
            compare.pages = lambda c, l: {"p0": ["a"]}
            try:
                return compare.cost(FakeCase())
            finally:
                compare.pages = orig_pages

    def test_cost_fails_when_blood_peak_exceeds_rust_peak_private(self):
        rc, _ = self._run_cost(
            "private 8000000 peak 11000000 working 20000000",
            "Memory { private: 10000000, peak_private: 10000000, working_set: 20000000, private_working_set: 15000000 }",
        )
        self.assertEqual(rc, 1)

    def test_cost_passes_when_private_and_peak_are_within_rust(self):
        rc, _ = self._run_cost(
            "private 8000000 peak 9000000 working 20000000",
            "Memory { private: 10000000, peak_private: 10000000, working_set: 20000000, private_working_set: 15000000 }",
        )
        self.assertEqual(rc, 0)

    def test_cost_refuses_missing_peak_field(self):
        rc, issues = self._run_cost(
            "private 8000000 peak 9000000 working 20000000",
            "Memory { private: 10000000, working_set: 20000000 }",
        )
        self.assertEqual(rc, 1)
        self.assertTrue(any("missing private or peak memory field" in s for s in issues))


if __name__ == "__main__":
    unittest.main()
