"""Writes blood/pkg/script/triggers/rows.blood: the tables that scripts read, and a list of rows for each.

    python blood/parity/S1/rows.py            writes the file; whoever needs another table adds it to TABLES here
    python blood/parity/S1/rows.py --check    says whether the file is what this makes, and exits with 1 if it is not
"""
import pathlib
import re
import sys

PACKAGES = pathlib.Path(__file__).resolve().parents[2] / "pkg"
OUT = PACKAGES / "script/triggers/rows.blood"
TABLES = """CountryLinks Countries Provinces States LexicalTokens FactionMembers ReservedCountryNaming WarRelations Subjects CountryAppearance
CompletedFocuses ResearchTechnologies TechnologyDefinitions Projects PoliticalParties PartyLeaders Politics ScriptFlags DynamicModifiers
StateDynamicModifiers StateBuildings ProvinceBuildings CountryCounterInputs LandTheatres OrdersGroups OrdersGroupPlans ArmyOrders
ArmyOrderPlans InvasionPreparations ScriptVariables ScriptVariableNames ScriptVariableValues Characters CountryCharacters
CountryRetiredCharacters UnitLeaders UnitLeaderTraits CharacterRoleTraits CharacterOperatives CountryLeaderRoles CountryCivilWars
AdvisorTokens FactionAdvisors HiredAdvisors AdvisorRoles ActiveIdeas RelationOpinions CountryFactories DivisionTemplates
DivisionTemplateIcons StateCores Nukes Scientists ScientistSkills CountryWars IndustrialOrganisations IndustrialOrganisationDetails
Raids Divisions GlobalSavedEventTargets ModifierDefinitions CountryStabilityInputs StateResistance SimulationFeatures RaidCountryInputs
HumanControllers Players ResearchModifiers Capitulation WarOverviewCountries CountryGameScoreInputs Focus ResourceDefinitions
CountryResources CountryBuildingResources SliceReads StateBaseResources StateResourceInputs StateResources TrainInventory
LocalPlayer ProvinceNames IntelligenceAgencies Factions PowerBalances PowerBalanceMembers PowerBalanceModifierBreakdowns Autonomy Clock
RaidTooltipOperands""".split()

HEAD = """/// The recorded rows that scripts ask for, at one hour. `blood/parity/S1/rows.py` writes this file: change the list there.
namespace script.triggers
"""
FIELDS = """
/// Rows are sorted by key. A table that is not whole has the rows that were read.
@derive(Eq, Default)
pub struct Rows {
    pub hour: i32
    /// One for each of `TABLES`.
    standings: Vec<TableState>
    /// The hour in which the resistance of the states was last read.
    pub resistance_read: Option<i32>
    /// The run that the rows were read from. Nothing: they are made up.
    source: Option<Source>
    /// For each of `TABLES` the hours of that run in which nothing of it changes.
    held: Vec<record.hour.Held>"""
PLACE = """
/// Where the table stands in `TABLES`.
fn place_of(table: record.tables.Table) -> u64 {
    match table {"""
TAKE = """
fn Rows.take(mut rows: Rows, table: record.tables.Table, cut: Cut) fails { record.Invalid } {
    match table {"""
OVER = """
/// Gives the rows of a table away.
fn Rows.hand_over(mut before: Rows, table: record.tables.Table, mut rows: Rows) {
    match table {"""


def snake(name):
    return re.sub(r"(?<!^)([A-Z])", r"_\1", name).lower()


def listed():
    lines, line = [], "    "
    for name in TABLES:
        if len(line) + len(name) + 3 > 150:
            lines.append(line.rstrip())
            line = "    "
        line += f".{name}, "
    return [*lines, line.rstrip().rstrip(",")]


def written():
    text = (PACKAGES / "record/tables/rows.blood").read_text(encoding="utf8")
    rows = {found[1]: found[2] for found in re.finditer(r"^    (\w+)\(Vec<([\w.]+)>\)$", text, re.M)}
    end = "    }\n}"
    return "\n".join([
        HEAD, f"pub const TABLES: [record.tables.Table; {len(TABLES)}] = [", *listed(), "]", FIELDS,
        *[f"    pub {snake(name)}: Vec<{rows[name]}>" for name in TABLES], "}",
        PLACE, *[f"        .{name} => {at}" for at, name in enumerate(TABLES)], "        _ => {\n            assert false\n            0\n        }", end,
        TAKE, *[f"        .{name} => {{ rows.{snake(name)} = typed(cut)? }}" for name in TABLES], "        _ => ()", end,
        OVER, *[f"        .{name} => {{ rows.{snake(name)} = std.mem.take(mut before.{snake(name)}) }}" for name in TABLES], "        _ => ()", end, "",
    ])


def main():
    fresh = written()
    if sys.argv[1:] == ["--check"]:
        same = OUT.exists() and OUT.read_text(encoding="utf8") == fresh
        print(f"{OUT.name} is {'what' if same else 'NOT what'} blood/parity/S1/rows.py makes")
        return 0 if same else 1
    OUT.write_text(fresh, encoding="utf8", newline="\n")
    print(f"{len(TABLES)} tables")
    return 0


if __name__ == "__main__":
    sys.exit(main())
