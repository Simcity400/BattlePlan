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
        old = check.tables_by_id(clock("seed", "speed"))
        self.assertEqual(check.check_monotonic(old, check.tables_by_id(clock("seed", "speed", "hour"))), [])
        errors = check.check_monotonic(old, check.tables_by_id(clock("speed", "seed")))
        self.assertTrue(any("Clock" in error and "seed" in error and "speed" in error for error in errors), errors)

    def test_a_removed_table_is_refused(self):
        errors = check.check_monotonic(check.tables_by_id(clock("seed")), {})
        self.assertTrue(any("Clock" in error and "removed" in error for error in errors), errors)


if __name__ == "__main__":
    unittest.main()
