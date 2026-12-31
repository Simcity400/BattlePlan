"""Check the native inventory against the actual collector entry points."""
import importlib.util
from pathlib import Path
import unittest
from dataclasses import replace
from types import SimpleNamespace

import native_paths
from witness import GENERATED, Input, pack, runs, whole


class NativeReaders(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.readers = whole()
        cls.columns = list(cls.readers.columns())
        cls.inputs = {column: {item.name for item in needs}
                      for _, _, column, needs in cls.columns}

    def test_a_run_can_start_at_zero_and_the_next_counts_from_its_last_member(self):
        self.assertEqual(list(runs([])), [])
        self.assertEqual(list(runs([0, 1, 2, 8, 10, 11, 13])), [1, 2, 12, 5, 1, 4])

    def test_keys_precede_numbered_columns(self):
        previous = {}
        for table, number, name, needs in self.columns:
            self.assertTrue(needs, name)
            expected = previous.get(table, 0)
            if number == -1:
                self.assertEqual(expected, 0, name)
            else:
                self.assertEqual(number, expected, name)
                self.assertLess(number, 64, name)
                previous[table] = expected + 1
        self.assertEqual(len(self.inputs), len(self.columns))
        self.assertEqual(pack(self.columns, self.readers).encode("ascii"), GENERATED.read_bytes())

    def test_no_two_entries_read_as_a_mail_address(self):
        """The leak gate stops a release with one, and no pull request would say so."""
        at = importlib.util.spec_from_file_location("leak_gate", Path(__file__).resolve().parents[1] / "leak-gate.py")
        gate = importlib.util.module_from_spec(at)
        at.loader.exec_module(gate)
        self.assertEqual(gate.addresses(GENERATED.read_bytes().lower()), 0)

    def test_embedded_members_keep_both_receivers(self):
        for field in ("available", "locked"):
            inputs = self.inputs["States.manpower_" + field]
            self.assertIn("world.State.MANPOWER", inputs)
            self.assertIn("world.StateManpower." + field.upper(), inputs)
        self.assertNotIn("world.StateManpower.LOCKED", self.inputs["States.manpower_available"])
        self.assertIn("ship.TaskForce.NAVAL_MISSION", self.inputs["TaskForces.mission"])
        self.assertIn("parts.NavalMission.KIND", self.inputs["TaskForces.mission"])
        self.assertIn("ship.TaskForce.REPAIR_LAST_MISSION", self.inputs["TaskForceCounterInputs.repair_last_mission"])
        self.assertIn("world.State.RESISTANCE", self.inputs["RaidTooltipOperands.raw"])
        self.assertIn("projects.RESISTANCE_LEVEL", self.inputs["RaidTooltipOperands.raw"])

    def test_saved_optional_collector_keeps_its_receiver(self):
        inputs = self.inputs["TaskForceCounterInputs.port_mission"]
        for member in ("ship.TASK_SEARCHED_BY", "ship.TASK_ENGAGEMENT_TARGET", "ship.TASK_AVOIDED"):
            self.assertIn(member, inputs)

    def test_key_paths_stop_at_their_own_registry(self):
        paths = {
            "Countries.id": ["world.GameState.COUNTRIES", "country.Country.ID", "world.GameState.COUNTRY_LINKS"],
            "States.id": ["world.GameState.STATES", "world.State.ID"],
            "DivisionStatus.division": ["country.Country.DIVISIONS", "army.Unit.HANDLE"],
            "ProductionLines.handle": ["equipment.ProductionStatus.LINES", "equipment.LINE_STATUS", "equipment.LINE_HANDLE"],
            "ResearchSlots.index": ["parts.TechnologyStatus.RESEARCH_SLOTS_DATA", "research.ResearchSlot.INDEX"],
            "ResearchSlots.country": ["country.Country.TECHNOLOGY_STATUS", "parts.TechnologyStatus.COUNTRY"],
            "LandCombats.id": ["world.GameState.COMBATS", "army.LandCombat.HANDLE"],
        }
        for column, path in paths.items():
            inputs = self.inputs[column]
            self.assertTrue(set(path) <= inputs, column)
            self.assertFalse({"unresolved reader", "world.GameState.WEATHER_MANAGER"} & inputs, column)
            self.assertIn("world.GameState.SINGLETON_RVA", inputs)

    def test_named_save_paths_include_their_indirect_operands(self):
        for column, token in [
                ("Countries.stability_raw", "stability"), ("DivisionStatus.entrenchment", "dig_in"),
                ("States.manpower_available", "available"), ("ProductionLines.cost_raw", "cost"),
                ("ResearchSlots.applied_days_raw", "used_saved_points"), ("LandCombats.duration", "duration")]:
            self.assertIn(token, self.inputs[column])
        self.assertIn("army.LandCombat.PROVINCE", self.inputs["LandCombats.province"])
        self.assertIn("world.Province.ID", self.inputs["LandCombats.province"])
        self.assertIn("army.Army.OUT_OF_SUPPLY_DAYS", self.inputs["DivisionStatus.supply_grace_remaining"])
        for kind in ("Military", "Naval", "ShipRefit", "RailwayGun"):
            self.assertIn("parts." + kind + "ProductionLine.VTABLE_RVA", self.inputs["ProductionLines.handle"])

        units = self.inputs["LandCombats.attackers"]
        for role in ("attacker", "defender", "unit", "army.LandCombatant.UNITS", "army.Unit.CLASS",
                     "army.Army.SECONDARY_VTABLE_RVA", "parts.RailwayGun.VTABLE_RVA", "ship.TaskForce.VTABLE_RVA"):
            self.assertIn(role, units)

    def test_moved_or_narrowed_projection_no_longer_has_its_old_witness(self):
        for member, column in [
                ("country.Country.STABILITY", "Countries.stability_raw"),
                ("army.Army.ENTRENCHMENT", "DivisionStatus.entrenchment"),
                ("world.State.OWNER", "States.owner"),
                ("equipment.LINE_HANDLE", "ProductionLines.handle"),
                ("research.ResearchSlot.INDEX", "ResearchSlots.index"),
                ("army.LandCombat.PROVINCE", "LandCombats.province")]:
            self.assertNotIn("unresolved reader", self.inputs[column])
            symbol = "engine." + member
            original, = self.readers.inputs[symbol]
            for changed in (replace(original, offset=original.offset + 8), replace(original, width=2)):
                amended = SimpleNamespace(inputs={**self.readers.inputs, symbol: {changed}})
                needs = native_paths.projections(amended, Input)[column]
                self.assertIn("unresolved reader", {item.name for item in needs}, member)

    def test_a_column_that_names_only_how_a_text_lies_is_withheld(self):
        for column in ("OrdersGroupPlans.primary_orders", "OrdersGroupPlans.fallback_orders", "OrdersGroupPlans.name", "Characters.name"):
            self.assertIn("unresolved reader", self.inputs[column])
        self.assertEqual([column for column, needs in self.inputs.items() if all(name.startswith("memory.") for name in needs)], [])

    def test_numeric_loads_and_their_siblings(self):
        self.assertIn("events.Nuke.AMOUNT", self.inputs["Nukes.amount_raw"])
        self.assertNotIn("events.Nuke.AMOUNT", self.inputs["Nukes.ready"])
        self.assertIn("world.State.ID", self.inputs["States.id"])
        self.assertIn("world.Province.ID", self.inputs["Provinces.id"])
        self.assertIn("equipment.EquipmentVariant.TYPE", self.inputs["VariantDefinitions.id"])
        self.assertIn("world.GameState.CAMPAIGN_ID", self.inputs["Campaign.id"])
        self.assertEqual(self.inputs["GameScoreMultipliers.army_raw"],
                         {"air.GameScoreInputs.ARMY_SCORE_MULTIPLIER_RVA"})
        self.assertEqual(self.inputs["GameScoreMultipliers.navy_raw"],
                         {"air.GameScoreInputs.NAVY_SCORE_MULTIPLIER_RVA"})


if __name__ == "__main__":
    unittest.main()
