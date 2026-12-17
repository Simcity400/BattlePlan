import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("check_recording_schema", Path(__file__).with_name("check-recording-schema.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def clock(*fields, steps=None, facts=None):
    columns = [{"name": field, "kind": "I64", "stored": "number"} for field in fields]
    for column in columns:
        if steps and column["name"] in steps:
            column["step"] = steps[column["name"]]
    schema = {"format": 1, "tables": [{"id": 0, "name": "Clock", "shape": "state", "key_bits": 0, "columns": columns}]}
    if facts is not None:
        schema["facts"] = facts
    return schema


STEPPED = ["kind", "name", "step", "stored"]


class RecordingSchemaTest(unittest.TestCase):
    def test_same_kind_columns_keep_their_positions(self):
        old = clock("seed", "speed")
        self.assertEqual(check.check_monotonic(old, clock("seed", "speed", "hour")), [])
        errors = check.check_monotonic(old, clock("speed", "seed"))
        self.assertTrue(any("Clock" in error and "seed" in error and "speed" in error for error in errors), errors)

    def test_a_removed_table_is_refused(self):
        errors = check.check_monotonic(clock("seed"), {"tables": []})
        self.assertTrue(any("Clock" in error and "removed" in error for error in errors), errors)

    def test_steps_recorded_for_the_first_time_are_accepted(self):
        self.assertEqual(check.check_monotonic(clock("seed", "hp"), clock("seed", "hp", steps={"hp": 10_000}, facts=STEPPED)), [])

    def test_a_recorded_step_may_not_change_appear_or_go(self):
        old = clock("seed", "hp", steps={"hp": 10_000}, facts=STEPPED)
        for new in (clock("seed", "hp", steps={"hp": 1_000}, facts=STEPPED), clock("seed", "hp", facts=STEPPED), clock("seed", "hp", steps={"hp": 10_000, "seed": 10}, facts=STEPPED)):
            errors = check.check_monotonic(old, new)
            self.assertTrue(any("Clock" in error and "step" in error for error in errors), errors)

    def test_a_fact_no_longer_recorded_is_refused(self):
        errors = check.check_monotonic(clock("hp", steps={"hp": 10_000}, facts=STEPPED), clock("hp"))
        self.assertTrue(any("no longer records" in error and "step" in error for error in errors), errors)


if __name__ == "__main__":
    unittest.main()
