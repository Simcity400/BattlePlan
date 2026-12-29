"""Writes pkg/script/triggers/rows.blood: the tables that scripts read, and a list of rows for each.

    python parity/S1/rows.py            writes the file; whoever needs another table adds it to TABLES here
    python parity/S1/rows.py --check    says whether the file is what this makes, and exits with 1 if it is not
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

# Of these tables only the columns that scripts ask for, as in the Rust app: a recording from before a column that no script reads was there still
# answers. Nobody can read another one, because the row does not have it.
NARROW = {
    "Provinces": "id state owner controller victory_points controller_area".split(),
    "CountryFactories": "country military_levels naval_levels civilian_levels".split(),
    "Projects": "owner local_id definition_id completed runtime".split(),
    "CountryCounterInputs": """country pride_of_the_fleet owned_state_count controlled_state_count owned_states controlled_states core_states army_leaders
        navy_leaders mio_policies neighbors co_belligerents""".split(),
    "OrdersGroups": "handle country is_army_group theatre theatre_ordinal".split(),
    "OrdersGroupPlans": "group primary_orders".split(),
    "ArmyOrders": "owner_group instance order_type active path".split(),
    "ArmyOrderPlans": "owner_group instance successors".split(),
    "DivisionTemplateIcons": "template subunits country model_unreadable".split(),
    "Characters": "id country name_token_id name token template_present template_tag template_file template_line template_generated gender".split(),
    "AdvisorRoles": "character ordinal idea slot modifier_cache tooltip_keys".split(),
    "ResearchModifiers": "country index ordinal kind raw count".split(),
    "CountryResources": "country resource produced adjustment used".split(),
    "SliceReads": "table owner sample_hour".split(),
}

ONLY = {
    "ResearchModifiers": ("index", "std.u32.MAX"),
    "SliceReads": ("table", "record.tables.Table.StateResourceInputs.id().to_u32()"),
}

# Tables of which some columns move every day while the others stand still for months: those that stand still, and those that move and are asked for.
# Whoever needs one of the latter looks at it as at a table of its own (`World.look_at_moving`); so a text that only names a country holds until its
# name changes. No script asks for the columns that are in neither list, and they are blank in the rows.
MOVING = {
    "Countries": ("canonical_slot tag".split(), ["manpower_residual"]),
    "PoliticalParties": ("is_ruling token tag name_default name long_name".split(), ["popularity"]),
}

HEAD = """/// The recorded rows that scripts ask for, at one hour. `parity/S1/rows.py` writes this file: change the list there.
namespace script.triggers
"""
FIELDS = """
/// Rows are sorted by key. A table that is not whole has the rows that were read.
@derive(Eq, Default)
pub struct Rows {
    pub hour: i32
    /// One for each of `TABLES`.
    standings: Vec<TableState>
    /// One for each of `MOVING`: its columns that move. One that can't be read says nothing of the others.
    moving: Vec<TableState>
    /// The hour in which the resistance of the states was last read.
    pub resistance_read: Option<i32>
    /// The run that the rows were read from. Nothing: they are made up.
    source: Option<Source>
    /// For each of `TABLES` the hours of that run in which nothing of it changes.
    held: Vec<record.hour.Held>
    /// Those of `TABLES` that somebody read. The others were not wanted, which says nothing about the recording.
    read: TableSet"""
PLACE = """
/// Where the table stands in `TABLES`.
fn place_of(table: record.tables.Table) -> u64 {
    match table {"""
PARTS = """
/// What is read of a table: only the columns that somebody asks for where the others cost much.
fn part_of_table(table: record.tables.Table) -> record.hour.Part {
    match table {"""
MOVES = """
/// The tables of which some columns move every day while the others stand still. Behind the places of `TABLES` each has another one for them.
pub const MOVING: [record.tables.Table; COUNT] = [LIST]
const PLACES: u64 = TABLES.len() + MOVING.len()
fn table_at(place: u64) -> record.tables.Table { if place < TABLES.len() { TABLES[place] } else { MOVING[place - TABLES.len()] } }
fn moving_place(table: record.tables.Table) -> Option<u64> { if std.slice.find_index(MOVING, { own => own == table }) is .Some(at) { .Some(TABLES.len() + at) } else { .None } }
priv fn moving_part(table: record.tables.Table) -> record.hour.Part {
    match table {"""
WHOLE = """
fn part_at(place: u64) -> record.hour.Part { if place < TABLES.len() { part_of_table(TABLES[place]) } else { moving_part(table_at(place)) } }
/// Every column that is read of a table.
fn every_part(table: record.tables.Table) -> record.hour.Part {
    let part = part_of_table(table)
    if moving_place(table) is .Some(_) {
        part.columns.append_copy(moving_part(table).columns)
        part.columns.sort()
    }
    part
}
/// The same as bits, one for each column of the row that is made.
fn columns_mask(table: record.tables.Table, columns: [u16]) -> u64 {
    let mask: u64 = 0
    match table {
        NARROW => for at in 0..columns.len() { mask = mask | (1u64 << at) }
        _ => for column in columns { mask = mask | (1u64 << column.to_u64()) }
    }
    mask
}"""
TAKE_MOVING = """
/// Puts the columns that move into the rows of the others.
fn Rows.take_moving(mut rows: Rows, table: record.tables.Table, cut: Cut) fails { record.Invalid } {
    match table {"""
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


def declared(struct):
    """The lines of a row's fields, those of its key among them."""
    for path in sorted((PACKAGES / "record/tables").rglob("*.blood")):
        found = re.search(rf"@record\.rows\.Row\((key_bits: \d+)(?:, [^)]*)?\)\npub struct {struct} {{\n(.*?)\n}}", path.read_text(encoding="utf8"), re.S)
        if found:
            return found[1], [line for line in found[2].split("\n") if "pub " in line]
    raise SystemExit(f"no row is called {struct}")


def moving(rows, name):
    """The numbers of the columns that stand still and of those that move."""
    _, fields = declared(rows[name].rsplit(".", 1)[1])
    columns = [re.search(r"pub (\w+):", line)[1] for line in fields if "key_shift" not in line]
    return [sorted(columns.index(own) for own in list_) for list_ in MOVING[name]]


def others(table):
    """A table that a merge left out of a list would pass for one without rows. The assertion tells its name."""
    return f'        _ => {{ assert {table}.name() == "a table of this list" }}'


def snake(name):
    return re.sub(r"(?<!^)([A-Z])", r"_\1", name).lower()


def qualified(line, home):
    """A field of another namespace: a type of its own namespace gets that in front."""
    field, kind = line.rsplit(": ", 1)
    return f"{field}: " + re.sub(r"(?<![.\w])(?!(?:Option|Vec)\b)([A-Z]\w*)", rf"{home}.\1", kind)


def narrow(rows, name):
    """The struct of a table with some of its columns, and their numbers."""
    struct = rows[name].rsplit(".", 1)[1]
    bits, fields = declared(struct)
    columns = [line for line in fields if "key_shift" not in line]
    named = {re.search(r"pub (\w+):", line)[1]: line for line in fields}
    numbers = [columns.index(named[own]) for own in NARROW[name] if named[own] in columns]
    text = [f"/// The columns of {name} that scripts ask for.", "@derive(Eq, record.rows.Row)", f"@record.rows.Row({bits})", f"pub struct {struct} {{", *[qualified(named[own], rows[name].rsplit(".", 1)[0]) for own in NARROW[name]], "}"]
    return struct, numbers, text


def only(struct, name):
    """The rows that are wanted of a table, as a pattern of its keys: no script asks for another one of `ONLY`, and there are ten thousands of them."""
    if name not in ONLY:
        return ""
    field, number = ONLY[name]
    shift = int(next(re.search(r"key_shift: (\d+)\) pub", line)[1] for line in struct if f"pub {field}:" in line))
    half = lambda word: f"record.file.Key {{ high: 0, low: {word} << {shift} }}"
    assert shift <= 32
    return f", only: .Some(record.hour.KeyPattern {{ bits: {half('0xffff_ffffu64')}, same: {half(number + '.to_u64()')} }})"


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
        lent[name] = f"rows.{snake(name)} = held.rows_of_columns(hour, part_of_table(.{name}).columns)?"
        rows[name], numbers, text = narrow(rows, name)
        structs += ["", *text]
        parts.append(f"        .{name} => record.hour.Part {{ table, columns: {numbers}{only(text, name)} }}")
    moved, taken = [], []
    for name in MOVING:
        still, moves = moving(rows, name)
        parts.append(f"        .{name} => record.hour.Part {{ table, columns: {still} }}")
        moved.append(f"        .{name} => record.hour.Part {{ table, columns: {moves} }}")
        own = snake(name)
        fields = "; ".join(f"rows.{own}[at].{field} = moved[at].{field}" for field in MOVING[name][1])
        taken += [f"        .{name} => {{", f"            let moved: Vec<{rows[name]}> = typed(cut)?", f"            if !are_same_rows(rows.{own}, moved) {{ fail record.Invalid {{ why: \"its columns have other rows\" }} }}",
                  f"            for at in 0..moved.len() {{ {fields} }}", "        }"]
    parts.append("        .ResearchTechnologies => record.hour.Part { table, columns: [0] }")
    lent["ResearchTechnologies"] = f"let whole: Vec<{rows['ResearchTechnologies']}> = held.rows(hour)?; rows.research_technologies = Research.of(whole)"
    lent["LexicalTokens"] = f"let whole: Vec<{rows['LexicalTokens']}> = held.rows(hour)?; rows.lexical_tokens = Tokens.of(whole)"
    made = {name: f"typed(cut)?" for name in TABLES} | {"ResearchTechnologies": "Research.of_cut(cut)", "LexicalTokens": "Tokens.of_cut(cut)?"}
    kind = {name: f"Vec<{rows[name]}>" for name in TABLES} | {"ResearchTechnologies": "Research", "LexicalTokens": "Tokens"}
    return "\n".join([
        HEAD, f"pub const TABLES: [record.tables.Table; {len(TABLES)}] = [", *listed(), "]", *structs, FIELDS,
        *[f"    pub {snake(name)}: {kind[name]}" for name in TABLES], "}",
        PLACE, *[f"        .{name} => {at}" for at, name in enumerate(TABLES)], "        _ => {\n            assert false\n            0\n        }", end,
        MOVES.replace("COUNT", str(len(MOVING))).replace("LIST", ", ".join(f".{name}" for name in MOVING)), *moved, '        _ => { assert table.name() == "a table with columns that move"; record.hour.Part.whole(table) }', end,
        WHOLE.replace("NARROW", " | ".join(f".{name}" for name in NARROW)),
        PARTS, *parts, "        _ => record.hour.Part.whole(table)", end,
        TAKE, *[f"        .{name} => {{ rows.{snake(name)} = {made[name]} }}" for name in TABLES], others("table"), end,
        TAKE_MOVING, *taken, others("table"), end,
        HELD, *[f"        .{name} => {{ {lent[name]} }}" for name in TABLES], others("held.table"), end,
        OVER, *[f"        .{name} => {{ rows.{snake(name)} = std.mem.take(mut before.{snake(name)}) }}" for name in TABLES], others("table"), end, "",
    ])


def main():
    fresh = written()
    if sys.argv[1:] == ["--check"]:
        same = OUT.exists() and OUT.read_text(encoding="utf8") == fresh
        print(f"{OUT.name} is {'what' if same else 'NOT what'} parity/S1/rows.py makes")
        return 0 if same else 1
    OUT.write_text(fresh, encoding="utf8", newline="\n")
    print(f"{len(TABLES)} tables")
    return 0


if __name__ == "__main__":
    sys.exit(main())
