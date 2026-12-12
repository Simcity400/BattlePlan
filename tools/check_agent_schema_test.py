import copy
import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("check_agent_schema", Path(__file__).with_name("check-agent-schema.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

BASE = {
    "schemaVersion": 1,
    "cellStates": ["partial", "notRecorded"],
    "exitCodes": {"0": "done"},
    "$defs": {"Error": {"type": "object", "properties": {"class": {"enum": ["usage"]}}}},
    "commands": [
        {
            "name": "data read",
            "effect": "read",
            "confirm": "never",
            "args": {"type": "object", "properties": {"recording": {"type": "string"}, "limit": {"type": "integer"}, "format": {"type": "string", "enum": ["json", "csv"]}}, "required": ["recording"]},
            "positional": ["recording", "dataset"],
            "result": {"type": "object", "properties": {"rows": {"type": "array", "items": {"type": "integer"}}}},
            "errors": [{"code": "dataset.unknown", "class": "usage"}],
        },
        {"name": "dev inspect", "unstable": True, "effect": "read", "confirm": "never", "args": {"properties": {}}, "result": {}, "errors": []},
    ],
}


class AdditiveTest(unittest.TestCase):
    def test_additions_pass_and_a_new_version_allows_anything(self):
        grown = copy.deepcopy(BASE)
        command = grown["commands"][0]
        command["args"]["properties"]["every"] = {"type": "integer"}
        command["args"]["properties"]["format"]["enum"].append("jsonl")
        command["result"]["properties"]["next"] = {"type": "string"}
        command["errors"].append({"code": "column.unknown", "class": "usage"})
        grown["commands"].append({"name": "data export", "effect": "writes-file", "confirm": "always", "args": {}, "result": {}, "errors": []})
        grown["commands"] = [c for c in grown["commands"] if c["name"] != "dev inspect"]
        self.assertEqual(check.compare(BASE, grown), [], "additions and an unstable dev command's removal are allowed")
        nullable = copy.deepcopy(BASE)
        nullable["commands"][0]["result"]["properties"]["page"] = {"anyOf": [{"type": "object", "properties": {"title": {"type": "string"}}}, {"type": "null"}]}
        grown_page = copy.deepcopy(nullable)
        grown_page["commands"][0]["result"]["properties"]["page"]["anyOf"][0]["properties"]["says"] = {"type": "string"}
        self.assertEqual(check.compare(nullable, grown_page), [], "a field added inside a nullable object is an addition")
        self.assertTrue(check.compare(grown_page, nullable), "and its removal is still a break")
        bumped = {"schemaVersion": 2, "commands": []}
        self.assertEqual(check.compare(BASE, bumped), [])

    def test_every_break_is_named(self):
        cases = {
            "removed": lambda s: s["commands"].pop(0),
            "effect changed": lambda s: s["commands"][0].update(effect="writes-file"),
            "argument recording was removed": lambda s: s["commands"][0]["args"]["properties"].pop("recording"),
            "changed type": lambda s: s["commands"][0]["args"]["properties"].update(limit={"type": "string"}),
            "lost a choice": lambda s: s["commands"][0]["args"]["properties"]["format"]["enum"].remove("csv"),
            "became required": lambda s: s["commands"][0]["args"]["required"].append("limit"),
            "reordered": lambda s: s["commands"][0].update(positional=["dataset", "recording"]),
            "rows: removed": lambda s: s["commands"][0]["result"]["properties"].pop("rows"),
            "dataset.unknown was removed": lambda s: s["commands"][0].update(errors=[]),
            "cellStates changed": lambda s: s["cellStates"].append("guessed"),
            "error classes changed": lambda s: s["$defs"]["Error"]["properties"]["class"]["enum"].append("other"),
        }
        for said, change in cases.items():
            broken = copy.deepcopy(BASE)
            change(broken)
            problems = check.compare(BASE, broken)
            self.assertTrue(any(said in problem for problem in problems), f"{said}: {problems}")


if __name__ == "__main__":
    unittest.main()
