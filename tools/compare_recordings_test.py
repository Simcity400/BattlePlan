import unittest
from argparse import Namespace
from unittest.mock import patch

import compare_recordings as coverage


def replay(hours=(10, 11, 12), branch=1):
    header = {
        "hours": len(hours), "campaign": "campaign", "mode": "full", "format": 6,
        "game": "game", "language": "english", "vanilla": [], "mods": [], "dlc": [],
        "retired": [], "omitted": [], "problems": [],
        "tables": {"Clock": 0, "Campaign": 1, "Divisions": 2},
        "branches": [{"id": branch, "first": 10, "commands": {
            "recorded": True, "lost": 0, "unattributed": 0, "players": 1,
            "complete": 1, "apm": 1, "incomplete_clock": 0,
            "confirmed_orders": 0, "paused_orders": 2, "paused_orders_unavailable": 0,
            "paused_unresolved_commands": 0, "unresolved_commands": 0, "unclassified_commands": 0,
        }}],
    }
    frames = [{"branch": branch, "hour": hour, "tables": {
        name: {"rows": 2 if name == "Divisions" else 1, "missing": 0, "sampled": hour}
        for name in header["tables"]
    }} for hour in hours]
    return [header, *frames, {"command": "dev inspect", "ok": True}]


class RecordingCoverage(unittest.TestCase):
    def test_equal_counts_do_not_hide_shifted_or_intermittent_gaps(self):
        proton = replay()
        native = replay(branch=7)
        for frame in proton[1:3] + native[2:4]:
            frame["tables"]["Divisions"] = {"unavailable": "read failed"}
        report = coverage.compare(iter(proton), iter(native))
        self.assertEqual(report["compared_hours"], 3)
        self.assertEqual(report["regressed_tables"], ["Divisions"])
        rows = report["tables"]["Divisions"]
        self.assertEqual(rows["native"]["unavailable"], 2)
        self.assertEqual(rows["regressions"], [{"branch": 7, "first": 12, "last": 12, "reason": "read failed"}])
        self.assertEqual(rows["native_gaps"][0]["first"], 11)
        self.assertEqual(rows["native_gaps"][0]["last"], 12)

    def test_empty_replacements_missing_fields_stale_rows_and_event_faults(self):
        native = replay()
        native[1]["tables"]["Divisions"].update(rows=0, missing=2)
        native[2]["tables"]["Divisions"].update(fields={"strength": 1}, nested={"unit.order": 2})
        native[3]["tables"]["Divisions"].update(sampled=10, events={"damage": {"missed": 1}})
        report = coverage.compare(iter(replay()), iter(native))
        reasons = str(report["tables"]["Divisions"]["regressions"])
        for word in ["missing", "strength", "unit.order", "sampled", "damage"]:
            self.assertIn(word, reasons)
        native[1]["tables"]["Divisions"]["missing"] = 0
        report = coverage.compare(iter(replay()), iter(native))
        self.assertIn("rows", str(report["tables"]["Divisions"]["regressions"]))

    def test_missing_hours_damage_and_command_coverage_fail_even_with_whole_tables(self):
        native = replay((10, 12))
        native[0]["problems"] = ["segment 3 damaged"]
        native[0]["branches"][0]["commands"].update(players=0, complete=0, apm=0)
        report = coverage.compare(iter(replay()), iter(native))
        self.assertEqual(report["compared_hours"], 2)
        self.assertEqual(report["regressed_tables"], [])
        for word in ["11", "segment 3 damaged", "commands"]:
            self.assertIn(word, str(report["problems"]))

    def test_replacing_an_entity_with_another_does_not_preserve_coverage(self):
        proton = replay()
        native = replay()
        proton[1]["tables"]["Divisions"]["keys"] = "first"
        native[1]["tables"]["Divisions"]["keys"] = "second"
        report = coverage.compare(iter(proton), iter(native))
        self.assertIn("keys", str(report["tables"]["Divisions"]["regressions"]))

    def test_coverage_markers_are_separate_from_equipment_loss_counts_and_keys(self):
        proton = replay((10,))
        native = replay((10,))
        for capture in (proton, native):
            capture[0]["tables"]["EquipmentDestruction"] = 269
            capture[1]["tables"]["EquipmentDestruction"] = {"rows": 1, "keys": "loss", "missing": 0, "sampled": 10}
        losses = native[1]["tables"]["EquipmentDestruction"]
        losses.update(rows=2, keys="marker+loss", data={"rows": 1, "keys": "loss"},
                      events={"losses": {"coverage": "SupplementalUnavailable", "reason": "missing transfers"}})
        table = coverage.compare(iter(proton), iter(native))["tables"]["EquipmentDestruction"]
        self.assertEqual(table["native"]["markers"], 1)
        self.assertEqual(table["native"]["rows"], 2)
        self.assertEqual(table["native"]["data_rows"], table["proton"]["data_rows"])
        reason = table["regressions"][0]["reason"]
        self.assertIn("missing transfers", reason)
        self.assertNotIn("rows", reason)
        self.assertNotIn("keys", reason)
        self.assertFalse(coverage.compare(iter(native), iter(proton))["regressed_tables"])
        reference = proton[1]["tables"]["EquipmentDestruction"]
        losses["data"]["keys"] = "other"
        self.assertIn("row keys differ", list(coverage.regressions(reference, losses)))
        losses.update(rows=1, keys="marker", data={"rows": 0})
        self.assertIn("0 rows, expected 1", list(coverage.regressions(reference, losses)))

    def test_paused_orders_missing_disabled_or_unresolved_are_not_confirmed_zeroes(self):
        for counter, changed in (("paused_orders", 0), ("paused_orders", None), ("paused_orders_unavailable", 1),
                                 ("paused_unresolved_commands", 1), ("unresolved_commands", 1),
                                 ("unclassified_commands", 1), ("confirmed_orders", 2)):
            with self.subTest(counter=counter, changed=changed):
                native = replay()
                native[0]["branches"][0]["commands"][counter] = changed
                report = coverage.compare(iter(replay()), iter(native))
                self.assertIn(counter, str(report["problems"]))
        disabled = replay()
        disabled[0]["branches"][0]["commands"].update(paused_orders=None, paused_orders_unavailable=1)
        self.assertIn("paused_orders", str(coverage.compare(iter(disabled), iter(disabled))["problems"]))

    def test_changed_schema_missing_entries_and_partial_cli_output_are_never_clean(self):
        native = replay()
        native[0]["tables"]["Divisions"] = 99
        self.assertIn("tables", str(coverage.compare(iter(replay()), iter(native))["problems"]))
        native = replay()
        del native[1]["tables"]["Divisions"]
        with self.assertRaisesRegex(ValueError, "Divisions"):
            coverage.compare(iter(replay()), iter(native))
        with self.assertRaises(ValueError):
            coverage.compare(iter(replay()), iter(replay()[:-1]))

    def test_shared_gaps_are_reported_without_counting_them_as_regressions(self):
        proton = replay()
        proton[2]["tables"]["Divisions"] = {"unavailable": "awaiting initial observation"}
        proton[3]["tables"]["Divisions"]["fields"] = {"strength": 2}
        report = coverage.compare(iter(proton), iter(proton))
        self.assertFalse(report["problems"])
        self.assertFalse(report["regressed_tables"])
        self.assertEqual(report["tables"]["Divisions"]["native"]["unavailable"], 1)
        self.assertIn("strength", str(report["tables"]["Divisions"]["native_gaps"]))
        self.assertEqual(report["additional_unavailable_tables"], [])

    def test_opening_datasets_compare_values_and_reasons_and_name_failed_reads(self):
        args = Namespace(cli="cli", proton="a", native="b", all_datasets=True, dataset=None)
        report = coverage.compare(iter(replay()), iter(replay()))
        replies = [
            {"datasets": [{"name": name} for name in ("army", "navy", "air")]},
            {"recording": "a", "truncated": False, "readings": [{"rows": [["unit", "Alpha", 7]]}]},
            {"recording": "b", "truncated": False, "readings": [{"rows": [["unit", "Alpha", 8]]}]},
            {"recording": "a", "truncated": False, "reasons": ["unrecorded"]},
            {"recording": "b", "truncated": False, "reasons": ["new failure"]},
            {"recording": "a", "truncated": False, "runs": []},
            {"recording": "b", "truncated": True, "runs": []},
        ]
        with patch.object(coverage, "data", side_effect=replies) as data:
            coverage.datasets(args, report)
        data.assert_any_call("cli", "read", "b", "army", "--hour", "10", "--limit", "0", "--format", "json")
        differences = report["datasets"]["differences"]
        self.assertIn("readings[0].rows[0][2]", differences["army"])
        self.assertIn("reasons[0]", differences["navy"])
        self.assertIn("native", differences["air"])

    def test_unavailable_player_counters_and_blind_hours_keep_their_reasons(self):
        args = Namespace(cli="cli", proton="a", native="b", all_datasets=False, dataset=["players.apm", "history"])
        report = coverage.compare(iter(replay()), iter(replay()))
        replies = [
            {"truncated": False, "recording": "a", "columns": [{"key": "paused"}], "readings": [{"rows": [["p", "", 0]]}]},
            {"truncated": False, "recording": "b", "columns": [{"key": "paused"}], "readings": [{"rows": [["p", "", {"notRecorded": 0}]]}], "reasons": ["paused counter disabled"]},
            {"truncated": False, "recording": "a", "readings": [{"rows": []}]},
            {"truncated": False, "recording": "b", "readings": [{"notRecorded": 0}], "reasons": ["missing orders"]},
            {"truncated": False, "recording": "a", "runs": []},
            {"truncated": False, "recording": "b", "gaps": [{"kind": "blind", "reason": 0}], "reasons": ["missing history"]},
        ]
        with patch.object(coverage, "data", side_effect=replies) as data:
            coverage.datasets(args, report)
        data.assert_any_call("cli", "read", "b", "players.apm", "--hour", "10", "--limit", "0", "--format", "json", "--param", "paused=counted")
        differences = report["datasets"]["differences"]
        self.assertIn("paused counter disabled", differences["players.apm"])
        self.assertIn("missing orders", differences["players.apm[paused=counted]"])
        self.assertIn("missing history", differences["history"])

    def test_blank_or_partial_order_counts_are_not_zeros(self):
        for cell in (None, {"atLeast": 0, "reason": 0}, {"partial": 0, "reason": 0}):
            with self.subTest(cell=cell):
                reply = {
                    "truncated": False, "recording": "a", "columns": [{"key": "orders"}],
                    "readings": [{"rows": [["p", "", cell]]}], "reasons": ["missing orders"],
                }
                with patch.object(coverage, "data", return_value=reply):
                    with self.assertRaisesRegex(ValueError, "orders"):
                        coverage.opening("cli", "a", "players.player-apm", 10)


if __name__ == "__main__":
    unittest.main()
