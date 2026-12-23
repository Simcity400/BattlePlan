use std::collections::{BTreeMap, BTreeSet, HashMap};
use widget_data::missing::Missing;
use std::sync::Arc;

use replay_data::rows::{COMBAT_LOG_VARIANT_TYPE, TableId};
use widget_data::model::{Cell, Column, Paint};
use widget_data::{Fixed, Format, Reason, TextValue, Value};

use crate::Names;
use crate::descriptor::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, ParamSpec, Shape, TAG};
use crate::factories::columns;
use crate::later::Later;
use crate::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use crate::rows::{Population, count, reason};
use crate::state::Shown;

pub const PART: &str = "part:";
pub const UNORDERED: Paint = Paint::Role(scene_style::ColourRole::Missing);
pub const PART_BATTALIONS: u32 = 0;
pub const PART_DIVISIONS: u32 = 1;
pub const PART_MANPOWER: u32 = 2;
pub const PART_STRENGTH: u32 = 3;
pub const PART_SUPPORT: u32 = 4;
pub const PART_EQUIPMENT: u32 = 5;
pub const EQUIPMENT_DECIMALS: u8 = 5;

const fn part_key(slot: u32, part: u32) -> u64 {
    ((slot as u64) << 32) | part as u64
}

pub const COUNT: ParamSpec = ParamSpec {
    name: "count",
    choices: &["owner", "host"],
    default: "owner",
    meaning: "Whether expeditionary forces count for the country that owns them or the one hosting them",
};

pub const PARTS: ParamSpec = ParamSpec {
    name: "parts",
    choices: &["none", "line", "support", "equipment", "group-divisions", "group-manpower", "group-strength"],
    default: "none",
    meaning: "Which measure the part columns split: line battalions or support companies by unit group, the equipment value by equipment type, divisions, fielded manpower or strength by army group, or none",
};

pub const PARTS_OF: &[(&str, &str)] = &[
    ("battalions", "line"),
    ("support", "support"),
    ("equipment", "equipment"),
    ("divisions", "group-divisions"),
    ("manpower", "group-manpower"),
    ("strength", "group-strength"),
];

pub static ARMY: Descriptor = Descriptor {
    name: "land.army",
    version: 4,
    title: "Army size by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a tag that the recording holds army totals for at the hour; the part columns are those the parts param names; the companion series keys each measure by (slot << 32) | measure (0 line battalions, 1 divisions, 2 manpower, 3 strength, 4 support companies, 5 equipment value in hundred-thousandths of IC), and each part the slot holds of the measure the parts param names by (slot << 32) | the series id of the part column's key (2^31 and above)",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new("battalions", CellKind::Value, "Line battalions counted for the country: the recorded sub-units of its divisions that the recorded content does not class as support").label("Line Battalions").unit("Battalions"),
        ColumnSpec::new("support", CellKind::Value, "Support companies counted for the country: the recorded sub-units of its divisions that the recorded content classes as support").label("Support Companies").unit("Companies"),
        ColumnSpec::new("divisions", CellKind::Value, "Divisions counted for the country").label("Divisions").unit("Divisions"),
        ColumnSpec::new("manpower", CellKind::Value, "Fielded manpower counted for the country").label("Fielded Manpower").unit("Manpower"),
        ColumnSpec::new("strength", CellKind::Value, "Army strength (HP) counted for the country; the recording holds hundred-thousandths").label("Strength").unit("Strength").decimals(5),
        ColumnSpec::new("equipment", CellKind::Value, "The equipment the country's divisions hold, valued at IC: the items of each design times that design's recorded IC cost at the hour, summed; foreign, captured and licensed designs at their own cost; no stockpile and no divisions still training").label("Equipment Value").unit("IC").decimals(5),
        COMPOSITION,
        ColumnSpec::new(PART, CellKind::Value, "One part of the measure the parts param names: line battalions or support companies of one unit group, labelled with the recorded content's group name and painted at its recorded content ordinal; the equipment value of one equipment type, labelled through the recording's localisation; or the divisions, fielded manpower or strength (hundred-thousandths) of one army group, labelled with its stored name through the recording's localisation, with the divisions outside any army group as one part").family().words(part_words),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[COUNT, PARTS],
    missing: "A measure the recording does not hold is not recorded with its reason, never zero: line battalions and support companies while a sub-unit's class or count is unknown, the equipment value while any division's equipment was not read or any held design's cost is not recorded, an army group's strength or manpower while one of its divisions' is unknown; a part without a recorded split is not recorded for that row, and why is kept in its composition cell; a recording made before army groups were totalled holds no army group parts",
};

const TOTAL_COLUMNS: [&str; 8] = [
    "owner_battalions",
    "host_battalions",
    "owner_divisions",
    "host_divisions",
    "owner_manpower",
    "host_manpower",
    "owner_strength_raw",
    "host_strength_raw",
];

const COST: &str = "values[9]";
const GROUP_COLUMNS: [&str; 3] = ["divisions", "manpower", "strength_raw"];
const OUTSIDE_GROUPS_KEY: &str = ":outside";
const UNNAMED_GROUPS_KEY: &str = ":unnamed";
const OUTSIDE_GROUPS_LABEL: &str = "Outside Any Army Group";
const UNNAMED_GROUP: &str = "Unnamed Army Group";

pub static DATASET: Dataset = Dataset {
    descriptor: &ARMY,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::ArmyTotals, columns: &TOTAL_COLUMNS, keyed: false },
        Input { table: TableId::ArmyMix, columns: &["battalions"], keyed: false },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        Input { table: TableId::DivisionEquipmentCounts, columns: &["unpooled", "unresolved"], keyed: true },
        Input { table: TableId::DivisionEquipmentByDesign, columns: &["held"], keyed: true },
        Input { table: TableId::VariantStats, columns: &[COST], keyed: true },
        Input { table: TableId::ArmyGroupTotals, columns: &GROUP_COLUMNS, keyed: false },
        Input { table: TableId::OrdersGroups, columns: &["name"], keyed: true },
    ],
    stored: Stored::Nothing,
    seed: Seed::Hour,
    series: true,
    open: |instance, facts| fold::lent(Army::new(facts, instance.params.get(COUNT.name) == Some("host"), Split::of(instance.params.get(PARTS.name).unwrap_or(PARTS.default))), facts, DATASET.inputs),
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Part {
    pub key: String,
    pub label: String,
    pub missing: Option<String>,
    pub support: Result<bool, String>,
}

#[derive(Clone, Debug, Default)]
pub struct Groups {
    pub parts: BTreeMap<String, Part>,
    pub order: BTreeMap<String, u32>,
    later: Option<Arc<Later<Groups>>>,
}

pub const GROUP_NAME_MISSING: &str = "This unit group's name is not in this recording.";
pub(crate) const SUPPORT_UNKNOWN: &str = "this sub-unit is not in this recording's content";
const UNIT_GROUP_NOT_RECORDED: &str = "Unit group not recorded";

impl PartialEq for Groups {
    fn eq(&self, other: &Self) -> bool {
        let (this, that) = (self.held(), other.held());
        this.parts == that.parts && this.order == that.order
    }
}

impl Eq for Groups {}

impl Groups {
    pub fn new(parts: BTreeMap<String, Part>, order: BTreeMap<String, u32>) -> Self {
        Self { parts, order, later: None }
    }

    pub fn later(make: impl FnOnce() -> Groups + Send + 'static) -> Self {
        Self { later: Some(Arc::new(Later::new(make, Groups::default))), ..Self::default() }
    }

    fn held(&self) -> &Groups {
        match &self.later {
            Some(later) => later.get().held(),
            None => self,
        }
    }

    pub fn made(&self) -> bool {
        self.later.as_ref().is_none_or(|later| later.made())
    }

    pub fn part(&self, name: &str) -> Part {
        self.held().parts.get(name).cloned().unwrap_or_else(|| Part {
            key: format!("unknown:{name}"),
            label: String::new(),
            missing: Some(GROUP_NAME_MISSING.to_owned()),
            support: Err(format!("sub-unit {name}: {SUPPORT_UNKNOWN}")),
        })
    }

    pub fn ordinal(&self, key: &str) -> Option<u32> {
        self.held().order.get(key).copied()
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        let this = self.held();
        for (name, part) in &this.parts {
            let support = match &part.support {
                Ok(true) => "support",
                Ok(false) => "line",
                Err(why) => why.as_str(),
            };
            for text in [name.as_str(), part.key.as_str(), part.label.as_str(), part.missing.as_deref().unwrap_or(""), support] {
                hash.update(&(text.len() as u64).to_le_bytes());
                hash.update(text.as_bytes());
            }
        }
        for (key, ordinal) in &this.order {
            hash.update(&(key.len() as u64).to_le_bytes());
            hash.update(key.as_bytes());
            hash.update(&ordinal.to_le_bytes());
        }
    }
}

const NOT_SPLIT: &str = "Part breakdown was not recorded at this hour";
const NOT_RECONCILED: &str = "Part breakdown does not reconcile with the recorded total at this hour";
const NOT_COUNTED: &str = "The battalions of a unit group were not recorded at this hour";

enum Unsplit {
    Uncounted,
    Refused(Arc<str>),
}

impl Unsplit {
    fn why(self) -> Arc<str> {
        match self {
            Unsplit::Uncounted => Arc::from(NOT_COUNTED),
            Unsplit::Refused(why) => why,
        }
    }
}

const NO_TOTAL: &str = "battalions was not recorded at this hour";
const NO_SUB_UNITS: &str = "The sub-units of the divisions were not recorded at this hour, so line battalions and support companies are not known";
const NO_DIVISIONS: &str = "divisions was not recorded at this hour";
const NO_MANPOWER: &str = "fielded manpower was not recorded at this hour";
const NO_STRENGTH: &str = "army strength was not recorded at this hour";
const UNSCALED_STRENGTH: &str = "This army strength is too large to show";
const UNPLACED_WHY: &str = "Some army totals could not be placed on a country because who holds a tag is not known at this hour";
pub const NO_PARTS: &str = "No part split was asked for";
const UNREAD_EQUIPMENT: &str = "Divisions whose equipment was not read were not counted at this hour";
const UNLINKED: &str = "A division's country is not known, so its equipment is not counted for any country";
const NO_DESIGN: &str = "A division holds equipment whose design is not recorded";
const NOT_HELD: &str = "The items a division holds of a design were not recorded at this hour";
const TOO_LARGE: &str = "This equipment value is too large to show";
const UNCLASSIFIED_KEY: &str = ":unclassified";
const UNCLASSIFIED_LABEL: &str = "Unclassified Equipment";

fn part_words(key: &str) -> Option<String> {
    (key.strip_prefix(PART)? == UNCLASSIFIED_KEY).then(|| UNCLASSIFIED_LABEL.to_owned())
}
const TYPE_UNNAMED: &str = "Equipment type name unavailable";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Split {
    Line,
    Support,
    Equipment,
    Groups(usize),
    Without(&'static str),
}

impl Split {
    fn of(parts: &str) -> Split {
        match parts {
            "support" => Split::Support,
            "equipment" => Split::Equipment,
            "line" => Split::Line,
            "group-divisions" => Split::Groups(0),
            "group-manpower" => Split::Groups(1),
            "group-strength" => Split::Groups(2),
            _ => Split::Without(NO_PARTS),
        }
    }

    fn decimals(self) -> u8 {
        match self {
            Split::Equipment => EQUIPMENT_DECIMALS,
            Split::Groups(2) => 5,
            _ => 0,
        }
    }
}

fn unread(divisions: i64) -> Arc<str> {
    Arc::from(format!("{} equipment was not read at this hour", widget_data::format::counted(divisions, "division's", "divisions'")))
}

fn unpriced(variant: u32) -> Arc<str> {
    Arc::from(format!("The IC cost of design {variant} is not recorded at this hour"))
}

fn count_key(slot: u32, side: u8) -> u128 {
    u128::from(slot) << 8 | u128::from(side)
}

fn absent_or(bits: u128) -> Option<u32> {
    (bits >> 32 & 1 == 1).then_some(bits as u32)
}

fn design_slot(key: u128) -> (u32, u8) {
    ((key >> 74) as u32, (key >> 66) as u8)
}

fn design_of(key: u128) -> (Option<u32>, Option<u32>) {
    (absent_or((key >> 33) & ((1 << 33) - 1)), absent_or(key & ((1 << 33) - 1)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece {
    key: String,
    label: String,
    paint: Paint,
}

struct Figures {
    line: Result<i64, Arc<str>>,
    support: Result<i64, Arc<str>>,
    equipment: Result<i128, Arc<str>>,
    pieces: Result<Vec<(String, Option<i128>)>, Arc<str>>,
}

struct Inputs<'a> {
    tokens: In<'a>,
    counts: In<'a>,
    designs: In<'a>,
    stats: In<'a>,
    orders: In<'a>,
}

const FLAG_ARCH: u8 = 1;
const FLAG_VAR: u8 = 2;
const FLAG_HELD: u8 = 4;

#[derive(Clone, Copy)]
struct DesignEntry {
    held: i64,
    arch: u32,
    var: u32,
    flags: u8,
}

impl DesignEntry {
    #[inline]
    fn key(&self) -> (Option<u32>, Option<u32>) {
        (
            (self.flags & FLAG_ARCH != 0).then_some(self.arch),
            (self.flags & FLAG_VAR != 0).then_some(self.var),
        )
    }

    #[inline]
    fn held(&self) -> Option<i64> {
        (self.flags & FLAG_HELD != 0).then_some(self.held)
    }

    #[inline]
    fn set_held(&mut self, held: Option<i64>) {
        match held {
            Some(v) => {
                self.held = v;
                self.flags |= FLAG_HELD;
            }
            None => {
                self.held = 0;
                self.flags &= !FLAG_HELD;
            }
        }
    }

    #[inline]
    fn new(arch: Option<u32>, var: Option<u32>, held: Option<i64>) -> Self {
        let mut flags = 0u8;
        if arch.is_some() {
            flags |= FLAG_ARCH;
        }
        if var.is_some() {
            flags |= FLAG_VAR;
        }
        if held.is_some() {
            flags |= FLAG_HELD;
        }
        Self { held: held.unwrap_or(0), arch: arch.unwrap_or(0), var: var.unwrap_or(0), flags }
    }
}

struct CachedEquip {
    total: i128,
    by_type: BTreeMap<Option<u32>, i128>,
}

#[derive(Default)]
struct SlotDesigns {
    entries: Vec<DesignEntry>,
    cached: Option<CachedEquip>,
}

pub struct Army {
    groups: Arc<Groups>,
    names: Arc<Names>,
    host: bool,
    measure: Split,
    seen: u64,
    shown: Shown<u32>,
    totals: HashMap<u32, [Option<i64>; 4]>,
    mix: HashMap<u32, BTreeMap<u32, Option<i64>>>,
    designs: HashMap<u32, SlotDesigns>,
    prices: HashMap<u32, i64>,
    literals: HashMap<u32, Arc<str>>,
    named: HashMap<Arc<str>, Arc<Part>>,
    unresolved: bool,
    pieces: Vec<Piece>,
    index: HashMap<String, usize>,
    total_fields: [usize; 4],
    battalions: usize,
    literal: usize,
    unpooled: usize,
    unlinked: usize,
    held: usize,
    cost: usize,
    refused: bool,
    mix_refused: Option<Missing>,
    equipment_refused: Option<Arc<str>>,
    unplaced: Option<(u32, Option<Reason>)>,
    incomplete: BTreeMap<u32, Arc<str>>,
    series: crate::stream_out::SeriesOut,
    group_totals: HashMap<u32, BTreeMap<u64, [Option<i64>; 3]>>,
    group_labels: HashMap<u64, (String, String)>,
    group_fields: [usize; 3],
    group_name: usize,
    groups_refused: Option<Missing>,
    series_only: bool,
}

const FIGURES: usize = 4;

fn natural(label: &str) -> Vec<(u8, u64, String)> {
    let mut out = Vec::new();
    let mut rest = label;
    while let Some(first) = rest.chars().next() {
        let digits = first.is_ascii_digit();
        let end = rest.find(|c: char| c.is_ascii_digit() != digits).unwrap_or(rest.len());
        let (run, tail) = rest.split_at(end);
        out.push(match run.parse::<u64>() {
            Ok(number) if digits => (0, number, String::new()),
            _ => (1, 0, run.to_lowercase()),
        });
        rest = tail;
    }
    out
}

fn stored_name(bytes: &[u8]) -> Option<String> {
    let raw = std::str::from_utf8(bytes.split(|&b| b == 0).next().unwrap_or_default()).ok()?;
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub const ABSENT: &str = "Army figures were not recorded for this country at this hour";

fn series_reading(value: Result<i64, Arc<str>>) -> crate::stream::Reading {
    match value {
        Ok(value) => crate::stream::Reading::Value(value),
        Err(why) => crate::stream::Reading::Missing(why),
    }
}

fn total(value: Option<i64>, missing: &'static str) -> Result<i64, Arc<str>> {
    value.ok_or_else(|| Arc::from(missing))
}

fn strength_cell(value: Option<i64>) -> Cell {
    Cell::Value(match value {
        Some(raw) => Fixed::new(i128::from(raw), 5).map_or_else(|_| Value::NotRecorded(reason(UNSCALED_STRENGTH)), Value::known),
        None => Value::NotRecorded(reason(NO_STRENGTH)),
    })
}

fn counted(value: &Result<i64, Arc<str>>) -> Cell {
    match value {
        Ok(value) => count(Some(*value), None, None),
        Err(why) => count(None, Some(&**why), None),
    }
}

fn hundred_thousandths_of_ic(items_times_cost: i128) -> i128 {
    (items_times_cost + 50_000) / 100_000
}

fn valued(value: &Result<i128, Arc<str>>) -> Cell {
    Cell::Value(match value {
        Ok(raw) => Fixed::new(*raw, EQUIPMENT_DECIMALS).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
        Err(why) => Value::NotRecorded(reason(why)),
    })
}

fn base_columns() -> Vec<Column> {
    let mut out = columns(&ARMY);
    if let Some(equipment) = out.iter_mut().find(|column| &*column.key == "equipment") {
        equipment.format = Format::Integer;
    }
    out
}

impl Army {
    fn new(facts: &Facts, host: bool, measure: Split) -> Self {
        let names = if host {
            ["host_battalions", "host_divisions", "host_manpower", "host_strength_raw"]
        } else {
            ["owner_battalions", "owner_divisions", "owner_manpower", "owner_strength_raw"]
        };
        Self {
            groups: Arc::clone(&facts.groups),
            names: Arc::clone(&facts.names),
            host,
            measure,
            seen: u64::MAX,
            shown: Shown::compact(base_columns()),
            totals: HashMap::new(),
            mix: HashMap::new(),
            designs: HashMap::new(),
            prices: HashMap::new(),
            literals: HashMap::new(),
            named: HashMap::new(),
            unresolved: false,
            pieces: Vec::new(),
            index: HashMap::new(),
            total_fields: names.map(|name| fold::column(TableId::ArmyTotals, name)),
            battalions: fold::column(TableId::ArmyMix, "battalions"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            unpooled: fold::column(TableId::DivisionEquipmentCounts, "unpooled"),
            unlinked: fold::column(TableId::DivisionEquipmentCounts, "unresolved"),
            held: fold::column(TableId::DivisionEquipmentByDesign, "held"),
            cost: fold::column(TableId::VariantStats, COST),
            refused: false,
            mix_refused: None,
            equipment_refused: None,
            unplaced: None,
            incomplete: BTreeMap::new(),
            series: crate::stream_out::SeriesOut::new(ABSENT),
            group_totals: HashMap::new(),
            group_labels: HashMap::new(),
            group_fields: GROUP_COLUMNS.map(|name| fold::column(TableId::ArmyGroupTotals, name)),
            group_name: fold::column(TableId::OrdersGroups, "name"),
            groups_refused: None,
            series_only: false,
        }
    }

    fn group_piece(&mut self, group: u64, orders: &In<'_>) -> (String, String) {
        if group == 0 {
            return (OUTSIDE_GROUPS_KEY.to_owned(), OUTSIDE_GROUPS_LABEL.to_owned());
        }
        if let Some(piece) = self.group_labels.get(&group) {
            return piece.clone();
        }
        let stored = orders
            .find(u128::from(group))
            .and_then(|row| orders.opaque::<Option<Vec<u8>>>(self.group_name, row))
            .and_then(Result::ok)
            .flatten()
            .as_deref()
            .and_then(stored_name);
        let piece = match stored {
            Some(name) => {
                let label = match self.names.text(&name) {
                    TextValue::Known(text) => text.as_str().to_owned(),
                    _ => name.clone(),
                };
                (format!("n:{name}"), label)
            }
            None => (UNNAMED_GROUPS_KEY.to_owned(), UNNAMED_GROUP.to_owned()),
        };
        self.group_labels.insert(group, piece.clone());
        piece
    }

    fn update_groups(&mut self, rows: &In<'_>, touched: &mut BTreeSet<u32>) -> bool {
        let side = u128::from(self.side());
        let ours = |key: u128| (key >> 64) & 0xff == side;
        let read = |fields: &[usize; 3], slot: u32| fields.map(|field| rows.number(field, slot));
        if rows.whole {
            self.group_totals.clear();
            for (slot, key) in rows.rows().into_iter().filter(|&(_, key)| ours(key)) {
                self.group_totals.entry((key >> 72) as u32).or_default().insert(key as u64, read(&self.group_fields, slot));
            }
            return true;
        }
        let mut shape = false;
        for &(_, key) in rows.deleted().iter().filter(|&&(_, key)| ours(key)) {
            let owner = (key >> 72) as u32;
            if let Some(groups) = self.group_totals.get_mut(&owner) {
                groups.remove(&(key as u64));
                if groups.is_empty() {
                    self.group_totals.remove(&owner);
                }
            }
            touched.insert(owner);
            shape = true;
        }
        for (slot, key) in rows.touched().into_iter().filter(|&(_, key)| ours(key)) {
            let owner = (key >> 72) as u32;
            let value = read(&self.group_fields, slot);
            match self.group_totals.entry(owner).or_default().insert(key as u64, value) {
                Some(old) if old == value => continue,
                None => shape = true,
                Some(_) => {}
            }
            touched.insert(owner);
        }
        shape
    }

    fn side(&self) -> u8 {
        u8::from(self.host)
    }

    fn read_totals(&self, table: &In<'_>, slot: u32) -> [Option<i64>; 4] {
        self.total_fields.map(|field| table.number(field, slot))
    }

    fn literal(&mut self, token: u32, tokens: &In<'_>) -> Option<Arc<str>> {
        if let Some(literal) = self.literals.get(&token) {
            return Some(Arc::clone(literal));
        }
        let slot = tokens.find(u128::from(token)).filter(|&slot| tokens.witnessed(slot))?;
        let literal: Arc<str> = Arc::from(std::str::from_utf8(tokens.text(self.literal, slot)?).ok()?);
        self.literals.insert(token, Arc::clone(&literal));
        Some(literal)
    }

    fn part(&mut self, token: u32, tokens: &In<'_>) -> Arc<Part> {
        let name = self.literal(token, tokens).unwrap_or_else(|| {
            self.unresolved = true;
            Arc::from(format!("Unresolved sub-unit token {token}"))
        });
        let groups = &self.groups;
        Arc::clone(self.named.entry(Arc::clone(&name)).or_insert_with(|| Arc::new(groups.part(&name))))
    }

    fn equipment_type(&mut self, archetype: Option<u32>, tokens: &In<'_>) -> (String, String) {
        let Some(token) = archetype else { return (UNCLASSIFIED_KEY.to_owned(), UNCLASSIFIED_LABEL.to_owned()) };
        match self.literal(token, tokens) {
            Some(literal) => {
                let label = match self.names.text(&literal) {
                    TextValue::Known(name) => name.as_str().to_owned(),
                    _ => TYPE_UNNAMED.to_owned(),
                };
                (literal.to_string(), label)
            }
            None => {
                self.unresolved = true;
                (format!(":type/{token}"), TYPE_UNNAMED.to_owned())
            }
        }
    }

    fn sub_units(&mut self, slot: u32, tokens: &In<'_>) -> (Result<i64, Unsplit>, Result<i64, Unsplit>, Vec<(Arc<Part>, Option<i64>)>) {
        let refused = |why: &str| (Err(Unsplit::Refused(Arc::from(why))), Err(Unsplit::Refused(Arc::from(why))));
        if let Some(why) = &self.mix_refused {
            let (line, support) = refused(&format!("{NO_SUB_UNITS}: {why}"));
            return (line, support, Vec::new());
        }
        let Some(total) = self.totals.get(&slot).and_then(|totals| totals[0]) else {
            let (line, support) = refused(NO_TOTAL);
            return (line, support, Vec::new());
        };
        let mix: Vec<(u32, Option<i64>)> = self.mix.get(&slot).into_iter().flatten().map(|(&token, &value)| (token, value)).collect();
        let held: Vec<(Arc<Part>, Option<i64>)> = mix.into_iter().map(|(token, value)| (self.part(token, tokens), value)).collect();
        if held.is_empty() && total != 0 {
            let (line, support) = refused(NOT_SPLIT);
            return (line, support, held);
        }
        if let Some(_) = held.iter().find_map(|(part, _)| part.support.as_ref().err()) {
            let (line, support) = refused("Line battalions and support companies cannot be told apart at this hour");
            return (line, support, held);
        }
        let sum = |support: bool| held.iter().filter(|(part, _)| part.support == Ok(support)).try_fold(0i64, |sum, (_, value)| sum.checked_add((*value)?)).ok_or(Unsplit::Uncounted);
        let (line, support) = (sum(false), sum(true));
        if let (Ok(line), Ok(support)) = (&line, &support)
            && i128::from(*line) + i128::from(*support) != i128::from(total)
        {
            let (line, support) = refused(NOT_RECONCILED);
            return (line, support, held);
        }
        (line, support, held)
    }

    fn equipment(&mut self, slot: u32, inputs: &Inputs<'_>, by_type: bool) -> (Result<i128, Arc<str>>, Vec<(String, Option<i128>)>) {
        if let Some(why) = &self.equipment_refused {
            return (Err(Arc::clone(why)), Vec::new());
        }
        let side = self.side();
        if let Some(row) = inputs.counts.find(count_key(slot, side)) {
            if inputs.counts.number(self.unlinked, row).unwrap_or(0) != 0 {
                return (Err(Arc::from(UNLINKED)), Vec::new());
            }
            match inputs.counts.number(self.unpooled, row) {
                None => return (Err(Arc::from(UNREAD_EQUIPMENT)), Vec::new()),
                Some(0) => {}
                Some(divisions) => return (Err(unread(divisions)), Vec::new()),
            }
        }
        let Some(sd) = self.designs.get_mut(&slot) else {
            return (Ok(0), Vec::new());
        };
        if let Some(cached) = &sd.cached {
            let total = hundred_thousandths_of_ic(cached.total);
            let raw_types: Vec<(Option<u32>, i128)> = if by_type {
                cached.by_type.iter().map(|(&archetype, &value)| (archetype, value)).collect()
            } else {
                Vec::new()
            };
            let pieces = if by_type {
                raw_types.into_iter().map(|(archetype, value)| (self.equipment_type(archetype, &inputs.tokens).0, Some(hundred_thousandths_of_ic(value)))).collect()
            } else {
                Vec::new()
            };
            return (Ok(total), pieces);
        }
        let mut total: i128 = 0;
        let mut types: BTreeMap<Option<u32>, i128> = BTreeMap::new();
        for entry in &sd.entries {
            let (archetype, variant) = entry.key();
            let Some(variant) = variant else { return (Err(Arc::from(NO_DESIGN)), Vec::new()) };
            let Some(items) = entry.held() else { return (Err(Arc::from(NOT_HELD)), Vec::new()) };
            let Some(&price) = self.prices.get(&variant) else { return (Err(unpriced(variant)), Vec::new()) };
            let Some(value) = i128::from(items).checked_mul(i128::from(price)) else { return (Err(Arc::from(TOO_LARGE)), Vec::new()) };
            let Some(sum) = total.checked_add(value) else { return (Err(Arc::from(TOO_LARGE)), Vec::new()) };
            total = sum;
            if by_type {
                *types.entry(archetype).or_default() += value;
            }
        }
        let raw_types: Vec<(Option<u32>, i128)> = if by_type {
            types.iter().map(|(&archetype, &value)| (archetype, value)).collect()
        } else {
            Vec::new()
        };
        sd.cached = Some(CachedEquip { total, by_type: types });
        let pieces = if by_type {
            raw_types.into_iter().map(|(archetype, value)| (self.equipment_type(archetype, &inputs.tokens).0, Some(hundred_thousandths_of_ic(value)))).collect()
        } else {
            Vec::new()
        };
        (Ok(hundred_thousandths_of_ic(total)), pieces)
    }

    fn figures(&mut self, slot: u32, inputs: &Inputs<'_>) -> Figures {
        let (line, support, held) = self.sub_units(slot, &inputs.tokens);
        let (equipment, by_type) = self.equipment(slot, inputs, self.measure == Split::Equipment);
        let pieces = match self.measure {
            Split::Without(why) => Err(Arc::from(why)),
            Split::Groups(measure) => match &self.groups_refused {
                Some(why) => Err(Arc::from(why.as_str())),
                None => {
                    let held: Vec<(u64, Option<i64>)> = self.group_totals.get(&slot).into_iter().flatten().map(|(&group, values)| (group, values[measure])).collect();
                    let mut pieces: BTreeMap<String, Option<i128>> = BTreeMap::new();
                    for (group, value) in held {
                        let (key, _) = self.group_piece(group, &inputs.orders);
                        let entry = pieces.entry(key).or_insert(Some(0));
                        *entry = entry.zip(value).map(|(sum, value)| sum + i128::from(value));
                    }
                    Ok(pieces.into_iter().collect())
                }
            },
            Split::Equipment => equipment.as_ref().map(|_| by_type).map_err(Arc::clone),
            Split::Line | Split::Support => {
                let wanted = self.measure == Split::Support;
                match if wanted { &support } else { &line } {
                    Err(Unsplit::Refused(why)) => Err(Arc::clone(why)),
                    _ => {
                        let mut pieces: BTreeMap<String, Option<i128>> = BTreeMap::new();
                        for (part, value) in held.iter().filter(|(part, _)| part.support == Ok(wanted)) {
                            let entry = pieces.entry(part.key.clone()).or_insert(Some(0));
                            *entry = entry.zip(*value).map(|(sum, value)| sum + i128::from(value));
                        }
                        Ok(pieces.into_iter().collect())
                    }
                }
            }
        };
        Figures { line: line.map_err(Unsplit::why), support: support.map_err(Unsplit::why), equipment, pieces }
    }

    fn series_slot(&mut self, slot: u32, figures: &Figures) {
        let Some(&totals) = self.totals.get(&slot) else {
            for part in [PART_BATTALIONS, PART_DIVISIONS, PART_MANPOWER, PART_STRENGTH, PART_SUPPORT, PART_EQUIPMENT] {
                self.series.gone(part_key(slot, part));
            }
            self.series.parts(slot, Ok(Vec::new()));
            return;
        };
        let equipment = figures.equipment.clone().and_then(|raw| i64::try_from(raw).map_err(|_| Arc::from(TOO_LARGE)));
        let readings = [
            (PART_BATTALIONS, figures.line.clone()),
            (PART_DIVISIONS, total(totals[1], NO_DIVISIONS)),
            (PART_MANPOWER, total(totals[2], NO_MANPOWER)),
            (PART_STRENGTH, total(totals[3], NO_STRENGTH)),
            (PART_SUPPORT, figures.support.clone()),
            (PART_EQUIPMENT, equipment),
        ];
        for (part, reading) in readings {
            self.series.set(part_key(slot, part), series_reading(reading));
        }
        if matches!(self.measure, Split::Without(_)) {
            return;
        }
        let parts = figures.pieces.as_ref().map_err(Arc::clone).map(|pieces| {
            pieces
                .iter()
                .map(|(key, value)| {
                    let reading = match value {
                        Some(raw) => i64::try_from(*raw).map_or_else(|_| crate::stream::Reading::Missing(Arc::from(TOO_LARGE)), crate::stream::Reading::Value),
                        None => crate::stream::Reading::Missing(Arc::from(NOT_COUNTED)),
                    };
                    (key.as_str(), reading)
                })
                .collect()
        });
        self.series.parts(slot, parts);
    }

    fn piece_set(&mut self, holders: &Holders, inputs: &Inputs<'_>) -> Vec<Piece> {
        let slots: Vec<u32> = self.totals.keys().copied().filter(|&slot| holders.holding().held(slot)).collect();
        let mut keys: BTreeMap<String, Piece> = BTreeMap::new();
        match self.measure {
            Split::Without(_) => {}
            Split::Groups(_) => {
                if self.groups_refused.is_none() {
                    let groups: BTreeSet<u64> = slots.iter().flat_map(|slot| self.group_totals.get(slot).into_iter().flat_map(|groups| groups.keys().copied())).collect();
                    let mut named: BTreeMap<String, String> = BTreeMap::new();
                    for group in groups {
                        let (key, label) = self.group_piece(group, &inputs.orders);
                        named.entry(key).or_insert(label);
                    }
                    let mut listed: Vec<Piece> = named.into_iter().map(|(key, label)| Piece { key, label, paint: UNORDERED }).collect();
                    listed.sort_by_cached_key(|piece| (piece.key != OUTSIDE_GROUPS_KEY, natural(&piece.label), piece.key.clone()));
                    for (at, piece) in listed.iter_mut().enumerate() {
                        piece.paint = Paint::Series(u8::try_from(at % 256).unwrap_or(0));
                    }
                    return listed;
                }
            }
            Split::Equipment => {
                if self.equipment_refused.is_none() {
                    let archetypes: BTreeSet<Option<u32>> = slots.iter().flat_map(|slot| self.designs.get(slot).into_iter().flat_map(|sd| sd.entries.iter())).map(|entry| entry.key().0).collect();
                    for archetype in archetypes {
                        let (key, label) = self.equipment_type(archetype, &inputs.tokens);
                        keys.entry(key.clone()).or_insert(Piece { key, label, paint: UNORDERED });
                    }
                    let mut listed: Vec<&mut Piece> = keys.values_mut().collect();
                    listed.sort_by(|a, b| (a.key.starts_with(':'), &a.key).cmp(&(b.key.starts_with(':'), &b.key)));
                    for (at, piece) in listed.into_iter().enumerate() {
                        piece.paint = Paint::Series(u8::try_from(at % 256).unwrap_or(0));
                    }
                }
            }
            Split::Line | Split::Support => {
                if self.mix_refused.is_none() {
                    let wanted = self.measure == Split::Support;
                    let tokens: Vec<u32> = slots.iter().flat_map(|slot| self.mix.get(slot).into_iter().flat_map(|held| held.keys().copied())).collect();
                    for token in tokens {
                        let part = self.part(token, &inputs.tokens);
                        if part.support != Ok(wanted) {
                            continue;
                        }
                        let paint = self.groups.ordinal(&part.key).map_or(UNORDERED, |slot| Paint::Series(u8::try_from(slot % 256).unwrap_or(0)));
                        let label = if part.missing.is_some() || part.label.trim().is_empty() { UNIT_GROUP_NOT_RECORDED.to_owned() } else { part.label.clone() };
                        keys.entry(part.key.clone()).or_insert(Piece { key: part.key.clone(), label, paint });
                    }
                }
            }
        }
        keys.into_values().collect()
    }

    fn columns(&self) -> Vec<Column> {
        let mut out = base_columns();
        for piece in &self.pieces {
            let format = if self.measure == Split::Groups(2) { Format::Number(widget_data::NumberFormat::new(2)) } else { Format::Integer };
            out.push(Column::new(format!("{PART}{}", piece.key), piece.label.as_str()).format(format).paint(piece.paint));
        }
        out
    }

    fn unplaced(&self, holders: &Holders) -> (u32, Option<Reason>) {
        let count = u32::try_from(self.totals.keys().filter(|&&slot| !holders.holding().held(slot)).count()).unwrap_or(u32::MAX);
        (count, holders.holding().unresolved().map(|_| reason(UNPLACED_WHY)))
    }

    fn population(&self) -> Population {
        let (unplaced, refused) = self.unplaced.clone().unwrap_or_default();
        let split_refused = match self.measure {
            Split::Without(why) => Some(Arc::from(why)),
            Split::Equipment => self.equipment_refused.clone(),
            Split::Groups(_) => self.groups_refused.as_ref().map(|why| Arc::from(why.as_str())),
            Split::Line | Split::Support => self.mix_refused.as_ref().map(|why| Arc::from(why.as_str())),
        };
        let breakdown = match (split_refused, self.pieces.is_empty()) {
            (Some(why), _) => Some(reason(&why)),
            (None, true) => self.incomplete.values().next().map(|why| reason(why)),
            (None, false) => None,
        };
        Population { refused, unplaced, breakdown }
    }

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders, figures: &Figures) {
        let totals = self.totals.get(&slot).copied();
        let (Some(totals), Some(country)) = (totals, holders.country(slot)) else {
            self.shown.remove(slot);
            self.incomplete.remove(&slot);
            return;
        };
        let decimals = self.measure.decimals();
        let mut cells: Vec<Cell> = Vec::with_capacity(FIGURES + 7 + self.pieces.len());
        cells.push(counted(&figures.line));
        cells.push(counted(&figures.support));
        cells.push(count(totals[1], totals[1].is_none().then_some(NO_DIVISIONS), None));
        cells.push(count(totals[2], totals[2].is_none().then_some(NO_MANPOWER), None));
        cells.push(strength_cell(totals[3]));
        cells.push(valued(&figures.equipment));
        let columns = self.pieces.len();
        let (values, missing): (Vec<Option<i128>>, Option<Arc<str>>) = match &figures.pieces {
            Err(why) => (vec![None; columns], Some(Arc::clone(why))),
            Ok(pieces) => {
                let mut values = vec![Some(0); columns];
                let mut unplaced = false;
                for (key, value) in pieces {
                    match self.index.get(key) {
                        Some(&at) => values[at] = *value,
                        None => unplaced = true,
                    }
                }
                if unplaced {
                    (vec![None; columns], Some(Arc::from(NOT_RECONCILED)))
                } else {
                    let missing = pieces.iter().any(|(_, value)| value.is_none()).then(|| Arc::from(NOT_COUNTED));
                    (values, missing)
                }
            }
        };
        let partless = matches!(self.measure, Split::Without(_));
        cells.push(missing.as_ref().map_or(Cell::Empty, |why| Cell::Text(if partless { TextValue::NotApplicable(reason(why)) } else { TextValue::NotRecorded(reason(why)) })));
        for value in values {
            let cell = match value {
                Some(raw) => Fixed::new(raw, decimals).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
                None => Value::NotRecorded(reason(missing.as_deref().unwrap_or(NOT_SPLIT))),
            };
            cells.push(Cell::Value(cell));
        }
        match missing {
            Some(why) => {
                self.incomplete.insert(slot, why);
            }
            None => {
                self.incomplete.remove(&slot);
            }
        }
        if whole || !self.shown.has(slot) {
            cells.splice(0..0, country.cells.iter().cloned());
            self.shown.set(slot, country.key.clone(), cells);
        } else {
            for (column, cell) in (FIGURES..).zip(cells) {
                self.shown.set_cell(slot, column, cell);
            }
        }
    }

    fn index_prices(&mut self, stats: &In<'_>) -> bool {
        if stats.whole || stats.moved {
            self.prices.clear();
            for (row, key) in stats.rows() {
                if key <= u128::from(u64::MAX) && (key as u32) == COMBAT_LOG_VARIANT_TYPE
                    && let Some(price) = stats.number(self.cost, row)
                {
                    self.prices.insert((key >> 32) as u32, price);
                }
            }
            for sd in self.designs.values_mut() {
                sd.cached = None;
            }
            return true;
        }
        if stats.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in stats.deleted() {
            if key <= u128::from(u64::MAX) && (key as u32) == COMBAT_LOG_VARIANT_TYPE {
                changed |= self.prices.remove(&((key >> 32) as u32)).is_some();
            }
        }
        for (row, key) in stats.touched() {
            if key <= u128::from(u64::MAX) && (key as u32) == COMBAT_LOG_VARIANT_TYPE {
                let variant = (key >> 32) as u32;
                let next = stats.number(self.cost, row);
                let prev = self.prices.get(&variant).copied();
                if prev != next {
                    match next {
                        Some(price) => {
                            self.prices.insert(variant, price);
                        }
                        None => {
                            self.prices.remove(&variant);
                        }
                    }
                    changed = true;
                }
            }
        }
        if changed {
            for sd in self.designs.values_mut() {
                sd.cached = None;
            }
        }
        changed
    }

    fn index_designs(&mut self, designs: &In<'_>, touched: &mut BTreeSet<u32>) -> bool {
        let side = self.side();
        let track_types = self.measure == Split::Equipment;
        let mut shape = false;
        if designs.whole || designs.moved {
            self.designs.clear();
            for (row, key) in designs.rows() {
                let (slot, at) = design_slot(key);
                if at == side {
                    let (arch, var) = design_of(key);
                    let held = designs.number(self.held, row);
                    self.designs.entry(slot).or_default().entries.push(DesignEntry::new(arch, var, held));
                }
            }
            for sd in self.designs.values_mut() {
                sd.entries.sort_unstable_by_key(DesignEntry::key);
                sd.entries.shrink_to_fit();
            }
            return true;
        }
        for &(_, key) in designs.deleted() {
            let (slot, at) = design_slot(key);
            if at != side {
                continue;
            }
            if let Some(sd) = self.designs.get_mut(&slot) {
                let dkey = design_of(key);
                if let Ok(idx) = sd.entries.binary_search_by_key(&dkey, DesignEntry::key) {
                    sd.entries.remove(idx);
                    sd.cached = None;
                }
                if sd.entries.is_empty() {
                    self.designs.remove(&slot);
                }
            }
            touched.insert(slot);
            shape = true;
        }
        for (row, key) in designs.touched() {
            let (slot, at) = design_slot(key);
            if at != side {
                continue;
            }
            let next_held = designs.number(self.held, row);
            let dkey = design_of(key);
            let sd = self.designs.entry(slot).or_default();
            match sd.entries.binary_search_by_key(&dkey, DesignEntry::key) {
                Err(idx) => {
                    sd.entries.insert(idx, DesignEntry::new(dkey.0, dkey.1, next_held));
                    sd.cached = None;
                    shape = true;
                    touched.insert(slot);
                }
                Ok(idx) => {
                    let prev_held = sd.entries[idx].held();
                    if prev_held == next_held {
                        continue;
                    }
                    sd.entries[idx].set_held(next_held);
                    touched.insert(slot);
                    if let Some(cached) = &mut sd.cached {
                        let (archetype, variant) = dkey;
                        let updated = (|| {
                            let variant = variant?;
                            let old = prev_held?;
                            let new = next_held?;
                            let &price = self.prices.get(&variant)?;
                            if old < 0 || new < 0 || price < 0 {
                                return None;
                            }
                            let _ = i128::from(new).checked_mul(i128::from(price))?;
                            let delta = (i128::from(new) - i128::from(old)).checked_mul(i128::from(price))?;
                            let next_total = cached.total.checked_add(delta)?;
                            cached.total = next_total;
                            if track_types {
                                let entry = cached.by_type.get_mut(&archetype)?;
                                *entry = entry.checked_add(delta)?;
                            }
                            Some(())
                        })();
                        if updated.is_none() {
                            sd.cached = None;
                        }
                    }
                }
            }
        }
        shape
    }
}

impl Fold for Army {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let held = at.holders();
        let (holders, totals, mix) = (at.input(0), at.input(2), at.input(3));
        let inputs = Inputs { tokens: at.input(4), counts: at.input(5), designs: at.input(6), stats: at.input(7), orders: at.input(9) };
        if held.whole() {
            self.literals.clear();
            self.named.clear();
        }
        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let holders_moved = held.holding().version() != self.seen;
        self.seen = held.holding().version();
        let mut all = totals.whole || mix.whole || totals.moved || mix.moved || held.renamed();
        let mut shape = holders_moved || totals.whole || mix.whole;
        if totals.whole {
            self.totals = totals.rows().into_iter().map(|(slot, key)| (key as u32, self.read_totals(&totals, slot))).collect();
        } else {
            for &(_, key) in totals.deleted() {
                self.totals.remove(&(key as u32));
                touched.insert(key as u32);
                shape = true;
            }
            for (slot, key) in totals.touched() {
                let value = self.read_totals(&totals, slot);
                match self.totals.insert(key as u32, value) {
                    Some(old) if old == value => continue,
                    None => shape = true,
                    Some(_) => {}
                }
                touched.insert(key as u32);
            }
        }
        let code = u128::from(self.host);
        let ours = |key: u128| (key >> 32) & 0xff == code;
        if mix.whole {
            self.mix.clear();
            for (slot, key) in mix.rows().into_iter().filter(|&(_, key)| ours(key)) {
                let value = mix.number(self.battalions, slot);
                self.mix.entry((key >> 40) as u32).or_default().insert(key as u32, value);
            }
        } else {
            for &(_, key) in mix.deleted().iter().filter(|&&(_, key)| ours(key)) {
                let owner = (key >> 40) as u32;
                if let Some(held) = self.mix.get_mut(&owner) {
                    held.remove(&(key as u32));
                    if held.is_empty() {
                        self.mix.remove(&owner);
                    }
                }
                touched.insert(owner);
                shape = true;
            }
            for (slot, key) in mix.touched().into_iter().filter(|&(_, key)| ours(key)) {
                let owner = (key >> 40) as u32;
                let value = mix.number(self.battalions, slot);
                match self.mix.entry(owner).or_default().insert(key as u32, value) {
                    Some(old) if old == value => continue,
                    None => shape = true,
                    Some(_) => {}
                }
                touched.insert(owner);
            }
        }
        if self.index_prices(&inputs.stats) {
            all = true;
        }
        shape |= self.index_designs(&inputs.designs, &mut touched);
        all |= inputs.designs.whole || inputs.designs.moved;
        let side = self.side();
        if inputs.counts.whole || inputs.counts.moved {
            all = true;
        } else {
            let keys = inputs.counts.deleted().iter().copied().chain(inputs.counts.touched());
            touched.extend(keys.map(|(_, key)| ((key >> 8) as u32, key as u8)).filter(|&(_, at)| at == side).map(|(slot, _)| slot));
        }
        let tokens = &inputs.tokens;
        let respelled = || tokens.deleted().iter().map(|&(_, key)| key as u32).chain(tokens.touched().into_iter().map(|(_, key)| key as u32)).any(|token| self.literals.contains_key(&token));
        if tokens.whole || tokens.moved || tokens.rewitnessed() || (!tokens.quiet() && (self.unresolved || respelled())) {
            self.literals.clear();
            self.named.clear();
            self.unresolved = false;
            shape = true;
            all = true;
        }
        if matches!(self.measure, Split::Groups(_)) {
            let group_rows = at.input(8);
            shape |= self.update_groups(&group_rows, &mut touched);
            all |= group_rows.whole || group_rows.moved;
            let orders = &inputs.orders;
            if orders.whole || orders.moved {
                self.group_labels.clear();
                shape = true;
                all = true;
            } else if !orders.quiet() {
                let mut changed_groups: Vec<u64> = Vec::new();
                for &(_, key) in orders.deleted() {
                    let g = key as u64;
                    if self.group_labels.remove(&g).is_some() {
                        changed_groups.push(g);
                    }
                }
                for (_, key) in orders.touched() {
                    let g = key as u64;
                    if self.group_labels.remove(&g).is_some() {
                        changed_groups.push(g);
                    }
                }
                if !changed_groups.is_empty() {
                    changed_groups.sort_unstable();
                    changed_groups.dedup();
                    shape = true;
                    for (&slot, groups) in &self.group_totals {
                        if changed_groups.iter().any(|g| groups.contains_key(g)) {
                            touched.insert(slot);
                        }
                    }
                }
            }
            let groups_refused = (!group_rows.complete()).then(|| group_rows.refusal());
            if groups_refused != self.groups_refused {
                self.groups_refused = groups_refused;
                all = true;
                shape = true;
            }
        }
        let mix_refused = (!mix.complete()).then(|| mix.refusal());
        if mix_refused != self.mix_refused {
            self.mix_refused = mix_refused;
            all = true;
            shape = true;
        }
        let equipment_refused = [(&inputs.counts, "Division equipment was"), (&inputs.designs, "The designs divisions hold were"), (&inputs.stats, "Design costs were")]
            .into_iter()
            .find(|(table, _)| !table.complete())
            .map(|(table, what)| Arc::from(&*table.refused(what)));
        if equipment_refused != self.equipment_refused {
            self.equipment_refused = equipment_refused;
            all = true;
            shape = true;
        }
        let why = held.holding().refused().cloned().or_else(|| (!totals.complete()).then(|| totals.refusal()));
        let reopened = why.is_none() && self.refused;
        all |= reopened;
        shape |= reopened;
        let mut figured: HashMap<u32, Figures> = HashMap::new();
        if !totals.complete() {
            self.series.dark(crate::stream::Dark::Blind(Arc::from(&*totals.refusal())));
        } else {
            let relist = self.series.lit() || all;
            if relist {
                let present: BTreeSet<u32> = self.totals.keys().copied().collect();
                let gone: Vec<u64> = self.series.keys().filter(|key| !present.contains(&((*key >> 32) as u32))).collect();
                for key in gone {
                    self.series.gone(key);
                }
            }
            let slots: BTreeSet<u32> = if relist { self.totals.keys().copied().collect() } else { touched.clone() };
            for slot in slots {
                let figures = self.figures(slot, &inputs);
                self.series_slot(slot, &figures);
                if !self.series_only {
                    figured.insert(slot, figures);
                }
            }
        }
        if self.series_only {
            return;
        }
        if let Some(why) = why {
            if !self.refused || totals.moved || holders.moved {
                self.shown.clear();
                self.shown.reset(base_columns());
                self.shown.populate(Population::default());
                self.pieces.clear();
                self.index.clear();
                self.incomplete.clear();
                self.unplaced = None;
                self.shown.refuse(Some(why));
                self.refused = true;
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if shape {
            let pieces = self.piece_set(held, &inputs);
            if pieces != self.pieces {
                self.index = pieces.iter().enumerate().map(|(i, piece)| (piece.key.clone(), i)).collect();
                self.pieces = pieces;
                self.shown.reset(self.columns());
                all = true;
            }
        }
        if shape || holders_moved || self.unplaced.is_none() {
            self.unplaced = Some(self.unplaced(held));
        }
        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.totals.keys().copied());
        }
        touched.extend(rekeyed);
        for slot in touched {
            let figures = match figured.remove(&slot) {
                Some(figures) => figures,
                None => self.figures(slot, &inputs),
            };
            self.row(slot, all || rekeyed.contains(&slot), held, &figures);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        let mut series = std::mem::replace(&mut self.series, crate::stream_out::SeriesOut::new(ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(crate::stream::Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn series(&mut self) -> Option<&mut crate::stream_out::SeriesOut> {
        Some(&mut self.series)
    }

    fn gap(&mut self, why: &str) {
        let series_only = self.series_only;
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Army::new(&Facts { groups: Arc::clone(&self.groups), names: Arc::clone(&self.names), ..Facts::default() }, self.host, self.measure);
        self.series_only = series_only;
        shown.clear();
        shown.reset(base_columns());
        shown.populate(Population::default());
        shown.refuse(Some(why.into()));
        self.shown = shown;
        self.refused = true;
    }

    fn series_only(&mut self) {
        self.series_only = true;
    }

    fn table(&self) -> &dyn crate::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn crate::ShownOut {
        &mut self.shown
    }

    fn pure_snapshot(&self) -> bool {
        true
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}
