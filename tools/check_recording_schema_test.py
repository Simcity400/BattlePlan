import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("check_recording_schema", Path(__file__).with_name("check-recording-schema.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def clock(*fields):
    columns = [{"name": field, "kind": "I32", "stored": "number"} for field in fields]
    return {"format": 1, "tables": [{"id": 0, "name": "Clock", "shape": "state", "key_bits": 0, "columns": columns}]}


class RecordingSchemaTest(unittest.TestCase):
    def test_same_kind_columns_keep_their_positions(self):
        old, _ = check.validate_schema(clock("seed", "speed"), "base")
        grown, _ = check.validate_schema(clock("seed", "speed", "hour"), "current")
        self.assertEqual(check.check_monotonic(old, grown), [])
        swapped, _ = check.validate_schema(clock("speed", "seed"), "current")
        errors = check.check_monotonic(old, swapped)
        self.assertTrue(any("Clock" in error and "seed" in error and "speed" in error for error in errors), errors)

    def test_columns_need_a_name(self):
        _, errors = check.validate_schema(clock("seed", ""), "current")
        self.assertTrue(any("Clock" in error and "column 1" in error for error in errors), errors)


if __name__ == "__main__":
    unittest.main()
