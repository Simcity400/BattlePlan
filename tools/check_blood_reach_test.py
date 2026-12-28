"""Tests for tools/check-blood-reach.py: python tools/check_blood_reach_test.py"""
import contextlib
import importlib.util
import io
from pathlib import Path
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("check_blood_reach", ROOT / "tools" / "check-blood-reach.py")
checker = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(checker)

LOOKUP = """namespace record.derive
pub fn column_at(table: record.tables.Table, name: str) -> u64 { table.%s ?? 0 }
pub fn mask_of(table: record.tables.Table, name: str) -> u64 { 1u64 << column_at(table, name) }
"""


def many(count):
    """A type that reaches `count` others, half of them only through another type."""
    small = "".join(f"pub struct T{n} {{ pub at: u64 }}\n" for n in range(count - 1))
    fields = ", ".join(f"t{n}: many.T{n}" for n in range((count - 1) // 2, count - 1))
    half = ", ".join(f"t{n}: T{n}" for n in range((count - 1) // 2))
    return f"namespace many\n{small}struct Half {{ {half} }}\npub struct Whole {{ half: Half, {fields} }}\n"


class CheckBloodReachTests(unittest.TestCase):
    def told(self, files, *args):
        with tempfile.TemporaryDirectory() as tmp:
            for place, text in files.items():
                path = Path(tmp) / place
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = checker.main([tmp, *args])
            return code, out.getvalue()

    def test_a_type_over_a_thousand_is_named_and_one_at_a_thousand_is_not(self):
        code, told = self.told({"pkg/many/many.blood": many(1001)})
        self.assertEqual(code, 1)
        self.assertIn("pkg/many/many.blood:1003: `many.Whole` reaches 1001 other types", told)
        self.assertNotIn("many.Half", told)
        self.assertEqual(self.told({"pkg/many/many.blood": many(1000)}), (0, ""))

    def test_the_list_holds_what_is_there_and_nothing_else(self):
        files = {"pkg/many/many.blood": many(1001), "tools/blood-reach.txt": "many.Whole\n"}
        self.assertEqual(self.told(files), (0, ""))
        code, told = self.told({"pkg/many/many.blood": many(20), "tools/blood-reach.txt": "many.Gone\nmany.Whole\n"})
        self.assertEqual(code, 1)
        self.assertIn("`many.Whole` reaches no more than 1000", told)
        self.assertIn("`many.Gone` is gone", told)

    def test_a_constant_that_asks_every_table_is_named_through_the_functions_between(self):
        reads = "namespace a\nconst PLACE: u64 = record.derive.mask_of(.Clock, \"hour\")\nfn at_run_time() -> u64 { record.derive.mask_of(.Clock, \"hour\") }\nconst OTHER: u64 = 3\n"
        code, told = self.told({"pkg/record/read.blood": LOOKUP % "columns().find(name)", "pkg/a/a.blood": reads})
        self.assertEqual(code, 1)
        self.assertIn("pkg/a/a.blood:2: the constant `a.PLACE` asks the columns of every table (in `record.derive.column_at`)", told)
        self.assertEqual(told.count("\n"), 1)
        self.assertEqual(self.told({"pkg/record/read.blood": LOOKUP % "column_place(name)", "pkg/a/a.blood": reads}), (0, ""))

    def test_a_constant_on_the_list_stays_and_a_text_over_lines_asks_nothing(self):
        files = {
            "pkg/record/read.blood": LOOKUP % "columns().find(name)",
            "pkg/a/a.blood": "namespace a\nconst PLACE: u64 = record.derive.column_at(.Clock, \"hour\")\nconst USAGE: str = \"first // line\n  record.derive.column_at(\"\nconst AFTER: u64 = 1\n",
        }
        self.assertIn("`a.PLACE`", self.told(files)[1])
        self.assertNotIn("USAGE", self.told(files)[1])
        self.assertEqual(self.told({**files, "tools/blood-reach.txt": "a.PLACE\n"}), (0, ""))

    def test_tests_and_parity_are_left_out(self):
        self.assertEqual(self.told({"pkg/many/many_tests.blood": many(1001), "apps/parity/a/main.blood": many(1001)}), (0, ""))


if __name__ == "__main__":
    unittest.main()
