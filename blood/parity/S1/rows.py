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

NARROW = {"Provinces": "id state owner controller victory_points controller_area".split()}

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
PARTS = """
/// What is read of a table: only the columns that somebody asks for where the others cost much.
fn part_of_table(table: record.tables.Table) -> record.hour.Part {
    match table {"""
FACTORIES = """        // What the factories are used for came later than the rest, and no script asks for it: a recording without it still says how many there
        // are. It is the last column, so those that are read are the first ones, as `typed` takes them.
        .CountryFactories => {
            let all = table.columns()
            assert all[all.len() - 1].name == "sinks"
            record.hour.Part { table, columns: [at.to_u16() for at in 0..all.len() - 1] }
        }"""
TAKE = """
fn Rows.take(mut rows: Rows, table: record.tables.Table, cut: Cut) fails { record.Invalid } {
    match table {"""
HELD = """
/// The same out of a frame's table, whose columns `World.of_held` has looked at: one that nobody read would pass for a value.
fn Rows.take_held(mut rows: Rows, held: record.derive.Held) fails { record.Invalid } {
    let hour = rows.hour
    match held.table {"""
OVER = """
/// Gives the rows of a table away.
fn Rows.hand_over(mut before: Rows, table: record.tables.Table, mut rows: Rows) {
    match table {"""


def others(table):
    """A table that a merge left out of a list would pass for one without rows. The assertion tells its name."""
    return f'        _ => {{ assert {table}.name() == "a table of this list" }}'


def snake(name):
    return re.sub(r"(?<!^)([A-Z])", r"_\1", name).lower()


def narrow(rows, name):
    """The struct of a table with some of its columns, and their numbers."""
    struct = rows[name].rsplit(".", 1)[1]
    for path in sorted((PACKAGES / "record/tables").rglob("*.blood")):
        found = re.search(rf"@record\.rows\.Row\((key_bits: \d+)\)\npub struct {struct} {{\n(.*?)\n}}", path.read_text(encoding="utf8"), re.S)
        if found:
            break
    fields = [line for line in found[2].split("\n") if "pub " in line]
    columns = [line for line in fields if "key_shift" not in line]
    named = {re.search(r"pub (\w+):", line)[1]: line for line in fields}
    numbers = [columns.index(named[own]) for own in NARROW[name] if named[own] in columns]
    text = [f"/// The columns of {name} that scripts ask for.", "@derive(Eq, record.rows.Row)", f"@record.rows.Row({found[1]})", f"pub struct {struct} {{", *[named[own] for own in NARROW[name]], "}"]
    return struct, numbers, text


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
    structs, parts, lent = [], [], {name: f"rows.{snake(name)} = held.rows(hour)?" for name in TABLES}
    for name in NARROW:
        own = ", ".join(f"{field}: row.{field}" for field in NARROW[name])
        lent[name] = f"let whole: Vec<{rows[name]}> = held.rows(hour)?; rows.{snake(name)} = [{rows[name].rsplit('.', 1)[1]} {{ {own} }} for row in whole]"
        rows[name], numbers, text = narrow(rows, name)
        structs += ["", *text]
        parts.append(f"        .{name} => record.hour.Part {{ table, columns: {numbers} }}")
    parts.append("        .ResearchTechnologies => record.hour.Part { table, columns: [0] }")
    parts += FACTORIES.splitlines()
    lent["ResearchTechnologies"] = f"let whole: Vec<{rows['ResearchTechnologies']}> = held.rows(hour)?; rows.research_technologies = Research.of(whole)"
    rows["ResearchTechnologies"] = "Research"
    made = {name: f"typed(cut)?" for name in TABLES} | {"ResearchTechnologies": "Research.of_cut(cut)"}
    kind = {name: f"Vec<{rows[name]}>" for name in TABLES} | {"ResearchTechnologies": "Research"}
    return "\n".join([
        HEAD, f"pub const TABLES: [record.tables.Table; {len(TABLES)}] = [", *listed(), "]", *structs, FIELDS,
        *[f"    pub {snake(name)}: {kind[name]}" for name in TABLES], "}",
        PLACE, *[f"        .{name} => {at}" for at, name in enumerate(TABLES)], "        _ => {\n            assert false\n            0\n        }", end,
        PARTS, *parts, "        _ => record.hour.Part.whole(table)", end,
        TAKE, *[f"        .{name} => {{ rows.{snake(name)} = {made[name]} }}" for name in TABLES], others("table"), end,
        HELD, *[f"        .{name} => {{ {lent[name]} }}" for name in TABLES], others("held.table"), end,
        OVER, *[f"        .{name} => {{ rows.{snake(name)} = std.mem.take(mut before.{snake(name)}) }}" for name in TABLES], others("table"), end, "",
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
