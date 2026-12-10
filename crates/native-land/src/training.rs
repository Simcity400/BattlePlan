use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Holding, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{LocalSubunitRequirement, TableId, TemplateSettings, TemplateSubunit};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

use crate::division_log::{PlaceTables, resolve_place};
use crate::division_name;
use crate::template::{self, share};

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country training the divisions, as world.countries shows it").label("Country");
pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a training order's row; on a division's row, the key of the order it trains under");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "On an order's row, its template's name; on a division's row, the division's own recorded or generated name from its template's name group, or else its place in the order marked partial with the reason").label("Division");
pub const COUNTER: ColumnSpec = ColumnSpec::new("counter", CellKind::Art, "On an order's row, its template's counter, drawn from the installed game; empty on a division's row");
pub const DIVISIONS: ColumnSpec = ColumnSpec::new("divisions", CellKind::Value, "On an order's row, the divisions training in parallel under it; not applicable on a division's row").label("Divisions").unit("Divisions");
pub const TRAINING: ColumnSpec = ColumnSpec::new("training", CellKind::Value, "On a division's row, its training as a share of its maximum, in percentage points, five decimals; not applicable on an order's row").label("Training").unit("%").decimals(5);
pub const EQUIPMENT: ColumnSpec = ColumnSpec::new("equipment", CellKind::Value, "On a division's row, held equipment capped at the template's need per archetype as a share of the template's total need, in percentage points, five decimals; not applicable on an order's row or when the template needs no equipment").label("Equipment").unit("%").decimals(5);
pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "Manpower the division holds, the sum of its recorded available entries as the game adds them; on an order's row, the sum over its divisions").label("Manpower").unit("Manpower");
pub const NEEDED: ColumnSpec = ColumnSpec::new("needed", CellKind::Value, "Manpower the division still needs, the sum of its recorded needed entries; on an order's row, the sum over its divisions").label("Manpower Needed").unit("Manpower");
pub const PRIORITY: ColumnSpec = ColumnSpec::new("priority", CellKind::Text, "On an order's row, its recorded deployment priority named through the recording's interface definitions and localisation; not applicable on a division's row").label("Priority");
pub const ORDINAL: ColumnSpec = ColumnSpec::new("ordinal", CellKind::Value, "The order's place in its country's training queue, or the division's place in its order, as the game orders them").label("Order");

pub const WAVES: ColumnSpec = ColumnSpec::new("waves", CellKind::Value, "On an order's row, the serial waves it still has to train as recorded, negative when the order repeats without end; not applicable on a division's row").label("Serial Waves Remaining");
pub const CLOSED: ColumnSpec = ColumnSpec::new("closed", CellKind::Value, "On an order's row, one when the order is recorded as closed, zero when it is not; not applicable on a division's row").label("Closed");
pub const EXILE: ColumnSpec = ColumnSpec::new("exile", CellKind::Text, "On an order's row, the tag of the government in exile it trains for, as world.countries shows it; empty when it trains for none; not applicable on a division's row").label("Government In Exile");

pub const LOCATION: ColumnSpec = ColumnSpec::new("location", CellKind::Text, "On an order's row, the province its divisions deploy to, named from the recording's place tables and definitions as the game names it at the hour; not applicable when the game holds none for the order, and on a division's row").label("Location");
pub const HELD: ColumnSpec = ColumnSpec::new("held", CellKind::Value, "On an equipment type's row under a division, the items of the type the division holds, five decimals; not recorded with the reason while the held equipment cannot be compared with the need; not applicable on an order's or a division's row").label("Held").unit("Items").decimals(5);
pub const NEED: ColumnSpec = ColumnSpec::new("need", CellKind::Value, "On an equipment type's row under a division, the items of the type its template needs, five decimals; not applicable on an order's or a division's row").label("Need").unit("Items").decimals(5);
pub const COLUMNS: [ColumnSpec; 17] = [COUNTRY, PARENT, NAME, COUNTER, DIVISIONS, TRAINING, EQUIPMENT, MANPOWER, NEEDED, PRIORITY, ORDINAL, WAVES, CLOSED, EXILE, LOCATION, HELD, NEED];

pub static TRAINING_QUEUE: Descriptor = Descriptor {
    name: "land.training",
    version: 1,
    title: "Training queue",
    shape: Shape::Table,
    key: "o<order handle> for each training order of a country a slot holds, o<order>/l<line handle> for each division training under it, and o<order>/l<line>/e<equipment type> for each equipment type the division's template needs, in the type's order",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A figure the recording does not hold is not recorded with its reason, never zero: manpower while DeploymentManpower is not complete, equipment while DeploymentEquipment, DivisionTemplateIcons, VariantDefinitions, LexicalTokens, local sub-unit requirements or the recording's sub-unit definitions are incomplete, training while a division's maximum is not recorded (a maximum the game holds at zero is not applicable, not missing), priority while the recording's interface definitions do not name it. A division whose generated name cannot be resolved from its template's name group is shown by its place in the order, partial with that reason. An order whose country has no recorded link, or no slot holds, is counted as not placed; the hour is refused, naming why, while DeploymentConveyors, DeploymentLines or CountryLinks is not complete or who holds each tag is not known",
};

const LINKS: usize = 2;
const ORDERS: usize = 3;
const LINES: usize = 4;
const MANPOWER_ROWS: usize = 5;
const ROSTER: usize = 6;
const ICONS: usize = 7;
const EQUIPMENT_ROWS: usize = 8;
const LOCAL_SUBUNITS: usize = 9;
const VARIANTS: usize = 10;
const LEXICAL: usize = 11;
const PROVINCES: usize = 12;
const PROVINCE_NAMES: usize = 13;
const STATES: usize = 14;

const ORDER_FIELDS: [&str; 8] = ["country", "template", "ordinal", "priority", "amount", "closed", "exile_country", "location"];
const LINE_FIELDS: [&str; 8] = ["conveyor", "ordinal", "name_order", "training_raw", "max_training_raw", "custom_name", "custom_flag_a", "custom_flag_b"];
const ICON_FIELDS: [&str; 7] = ["priority_unit", "priority_unit_name", "custom_icon", "subunits", "country", "model_unreadable", "settings"];
const EQUIPMENT_FIELDS: [&str; 2] = ["variant_handle", "amount_raw"];

const CONVEYOR_VIEW: &str = "military_deployment_conveyor_view";
const PRIORITY_BUTTONS: [&str; 3] = ["low_prio", "medium_prio", "high_prio"];

pub static DATASET: Dataset = Dataset {
    descriptor: &TRAINING_QUEUE,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::DeploymentConveyors, columns: &ORDER_FIELDS, keyed: true },
        Input { table: TableId::DeploymentLines, columns: &LINE_FIELDS, keyed: true },
        Input { table: TableId::DeploymentManpower, columns: &["amount"], keyed: false },
        Input { table: TableId::DivisionTemplates, columns: &template::NAME_FIELDS, keyed: true },
        Input { table: TableId::DivisionTemplateIcons, columns: &ICON_FIELDS, keyed: true },
        Input { table: TableId::DeploymentEquipment, columns: &EQUIPMENT_FIELDS, keyed: false },
        Input { table: TableId::CountryLocalSubunits, columns: &["requirements"], keyed: true },
        Input { table: TableId::VariantDefinitions, columns: &["equipment_token"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        Input { table: TableId::Provinces, columns: &["state"], keyed: true },
        Input { table: TableId::ProvinceNames, columns: &["name"], keyed: true },
        Input { table: TableId::States, columns: &["owner", "custom_name", "owner_name"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Training::with_definitions(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some training orders are not listed: their country has no recorded link, or no slot holds it, at this hour";
const NO_MAXIMUM: &str = "Maximum training not recorded";
pub const ZERO_MAXIMUM: &str = "The game holds this division's maximum training at zero at this hour";
pub const NO_LOCATION: &str = "The game holds no deployment province for this order";
const NO_EQUIPMENT_NEED: &str = "This template needs no equipment";
const UNRESOLVED_DESIGN: &str = "A held design's equipment type is unresolved";
const ON_DIVISION: &str = "Shown on each division";
const ON_ORDER: &str = "Shown on the order";
const ON_EQUIPMENT: &str = "Shown on each equipment type of a division";

type Id = (u64, u64, u32);

type Amounts = BTreeMap<String, i128>;

pub fn division_name(
    custom: &[u8],
    programmatic: bool,
    group: Result<Option<&[u8]>, &str>,
    name_order: i32,
    historical: bool,
    ordinal: i64,
    definitions: &Definitions,
) -> TextValue {
    let resolved = division_name::resolve_training_name(custom, programmatic, group, name_order, historical, definitions);
    let kept = std::str::from_utf8(custom).ok().filter(|text| !text.trim().is_empty()).map(str::to_owned);
    division_name::text_or_partial(resolved, || kept.or_else(|| Some(format!("Division {} in training", ordinal.saturating_add(1)))))
}

pub struct Training {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<Id>,
    line_order: HashMap<u64, u64>,
    lines: HashMap<u64, BTreeSet<u64>>,
    manpower: HashMap<u64, BTreeMap<(u8, u32), i32>>,
    equipment: HashMap<u64, BTreeMap<u32, (u64, i64)>>,
    by_template: HashMap<u64, BTreeSet<u64>>,
    templates: HashMap<u64, u64>,
    rows: HashMap<u64, BTreeSet<Id>>,
    unplaced: BTreeSet<u64>,
    locations: HashMap<u64, u32>,
    look: template::Look,
    link: usize,
    place: [usize; 5],
    order: [usize; 8],
    line: [usize; 8],
    amount: usize,
    icon_subunits: usize,
    icon_country: usize,
    icon_unreadable: usize,
    icon_settings: usize,
    equipment_cols: [usize; 2],
    local_requirements: usize,
    variant_equipment: usize,
    literal: usize,
    refused: bool,
    seen: u64,
}

fn manpower_key(key: u128) -> (u64, u8, u32) {
    ((key >> 33) as u64, ((key >> 32) & 1) as u8, key as u32)
}

fn equipment_key(key: u128) -> (u64, u32) {
    ((key >> 32) as u64, key as u32)
}

fn sum(mut values: impl Iterator<Item = Option<i64>>) -> Option<i64> {
    values.try_fold(0i64, |sum, value| value.map(|v| sum.saturating_add(v)))
}

impl Training {
    pub fn new(names: Arc<Names>) -> Self {
        Self::with_definitions(names, Arc::new(Definitions::default()))
    }

    pub fn with_definitions(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let columns = COLUMNS.iter().map(|c| match c.key {
            "training" | "equipment" => Column::new(c.key, c.label).format(Format::Progress),
            _ if matches!(c.kind, CellKind::Value) => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self {
            names,
            definitions,
            shown: Shown::new(columns.collect()),
            line_order: HashMap::new(),
            lines: HashMap::new(),
            manpower: HashMap::new(),
            equipment: HashMap::new(),
            by_template: HashMap::new(),
            templates: HashMap::new(),
            rows: HashMap::new(),
            unplaced: BTreeSet::new(),
            locations: HashMap::new(),
            look: template::Look::default(),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            place: [
                fold::column(TableId::Provinces, "state"),
                fold::column(TableId::ProvinceNames, "name"),
                fold::column(TableId::States, "owner"),
                fold::column(TableId::States, "custom_name"),
                fold::column(TableId::States, "owner_name"),
            ],
            order: ORDER_FIELDS.map(|f| fold::column(TableId::DeploymentConveyors, f)),
            line: LINE_FIELDS.map(|f| fold::column(TableId::DeploymentLines, f)),
            amount: fold::column(TableId::DeploymentManpower, "amount"),
            icon_subunits: fold::column(TableId::DivisionTemplateIcons, "subunits"),
            icon_country: fold::column(TableId::DivisionTemplateIcons, "country"),
            icon_unreadable: fold::column(TableId::DivisionTemplateIcons, "model_unreadable"),
            icon_settings: fold::column(TableId::DivisionTemplateIcons, "settings"),
            equipment_cols: EQUIPMENT_FIELDS.map(|f| fold::column(TableId::DeploymentEquipment, f)),
            local_requirements: fold::column(TableId::CountryLocalSubunits, "requirements"),
            variant_equipment: fold::column(TableId::VariantDefinitions, "equipment_token"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            refused: false,
            seen: u64::MAX,
        }
    }

    fn place(&mut self, line: u64, order: Option<u64>, dirty: &mut BTreeSet<u64>) {
        let old = match order {
            Some(order) => self.line_order.insert(line, order),
            None => self.line_order.remove(&line),
        };
        if let Some(old) = old {
            dirty.insert(old);
            if let Some(set) = self.lines.get_mut(&old) {
                set.remove(&line);
                if set.is_empty() {
                    self.lines.remove(&old);
                }
            }
        }
        if let Some(order) = order {
            dirty.insert(order);
            self.lines.entry(order).or_default().insert(line);
        }
    }

    fn follow(&mut self, at: &Hour<'_>, dirty: &mut BTreeSet<u64>) {
        let (lines, manpower) = (at.input(LINES), at.input(MANPOWER_ROWS));
        if lines.whole {
            self.line_order.clear();
            self.lines.clear();
            for (slot, key) in lines.rows() {
                let order = lines.number(self.line[0], slot).map(|order| order as u64);
                self.place(key as u64, order, dirty);
            }
        } else {
            for &(_, key) in lines.deleted() {
                self.place(key as u64, None, dirty);
            }
            for (slot, key) in lines.touched() {
                let order = lines.number(self.line[0], slot).map(|order| order as u64);
                self.place(key as u64, order, dirty);
            }
        }
        let column = self.amount;
        let amount_of = |slot: u32| i32::try_from(manpower.number(column, slot).unwrap_or(0)).unwrap_or(0);
        let mut put = |this: &mut Self, key: u128, amount: Option<i32>| {
            let (line, side, ordinal) = manpower_key(key);
            match amount {
                Some(amount) => {
                    this.manpower.entry(line).or_default().insert((side, ordinal), amount);
                }
                None => {
                    if let Some(entries) = this.manpower.get_mut(&line) {
                        entries.remove(&(side, ordinal));
                        if entries.is_empty() {
                            this.manpower.remove(&line);
                        }
                    }
                }
            }
            if let Some(&order) = this.line_order.get(&line) {
                dirty.insert(order);
            }
        };
        if manpower.whole {
            self.manpower.clear();
            for (slot, key) in manpower.rows() {
                put(self, key, Some(amount_of(slot)));
            }
        } else {
            for &(_, key) in manpower.deleted() {
                put(self, key, None);
            }
            for (slot, key) in manpower.touched() {
                put(self, key, Some(amount_of(slot)));
            }
        }
        let equip = at.input(EQUIPMENT_ROWS);
        let equip_cols = self.equipment_cols;
        let equip_of = |slot: u32| {
            (
                equip.number(equip_cols[0], slot).unwrap_or(0) as u64,
                equip.number(equip_cols[1], slot).unwrap_or(0),
            )
        };
        let mut put_equip = |this: &mut Self, key: u128, entry: Option<(u64, i64)>| {
            let (line, ordinal) = equipment_key(key);
            match entry {
                Some(entry) => {
                    this.equipment.entry(line).or_default().insert(ordinal, entry);
                }
                None => {
                    if let Some(entries) = this.equipment.get_mut(&line) {
                        entries.remove(&ordinal);
                        if entries.is_empty() {
                            this.equipment.remove(&line);
                        }
                    }
                }
            }
            if let Some(&order) = this.line_order.get(&line) {
                dirty.insert(order);
            }
        };
        if equip.whole {
            self.equipment.clear();
            for (slot, key) in equip.rows() {
                put_equip(self, key, Some(equip_of(slot)));
            }
        } else {
            for &(_, key) in equip.deleted() {
                put_equip(self, key, None);
            }
            for (slot, key) in equip.touched() {
                put_equip(self, key, Some(equip_of(slot)));
            }
        }
    }

    fn template_of(&mut self, order: u64, template: Option<u64>) {
        let old = match template {
            Some(template) => self.templates.insert(order, template),
            None => self.templates.remove(&order),
        };
        if old == template {
            return;
        }
        if let Some(old) = old
            && let Some(set) = self.by_template.get_mut(&old)
        {
            set.remove(&order);
            if set.is_empty() {
                self.by_template.remove(&old);
            }
        }
        if let Some(template) = template {
            self.by_template.entry(template).or_default().insert(order);
        }
    }

    fn manpower_of(&self, manpower: &In<'_>, line: u64) -> (Value, Value) {
        if !manpower.complete() {
            let why = format!("Training manpower was not read whole: {}", manpower.refusal(TableId::DeploymentManpower));
            return (Value::NotRecorded(reason(&why)), Value::NotRecorded(reason(&why)));
        }
        let entries = self.manpower.get(&line);
        let side = |wanted: u8| entries.into_iter().flatten().filter(|((side, _), _)| *side == wanted).fold(0i32, |sum, (_, &amount)| sum.wrapping_add(amount));
        (Value::known(Fixed::integer(i128::from(side(0)))), Value::known(Fixed::integer(i128::from(side(1)))))
    }

    fn link_slot(&self, links: &In<'_>, raw: u32) -> Option<u32> {
        links.find(u128::from(raw)).and_then(|row| links.number(self.link, row)).and_then(|slot| u32::try_from(slot).ok())
    }

    fn local_requirements(&self, links: &In<'_>, local: &In<'_>, country_raw: u32, canonical_slot: u32, token: u32) -> Option<std::io::Result<Vec<LocalSubunitRequirement>>> {
        if let Some(row) = local.find((u128::from(country_raw) << 32) | u128::from(token)) {
            return local.opaque::<Vec<LocalSubunitRequirement>>(self.local_requirements, row);
        }
        for (row, key) in local.rows() {
            if key as u32 != token {
                continue;
            }
            if self.link_slot(links, (key >> 32) as u32) == Some(canonical_slot) {
                return local.opaque::<Vec<LocalSubunitRequirement>>(self.local_requirements, row);
            }
        }
        None
    }

    fn template_need(&self, at: &Hour<'_>, template: u64) -> Result<BTreeMap<String, i128>, String> {
        let (links, icons, local, lexical) = (at.input(LINKS), at.input(ICONS), at.input(LOCAL_SUBUNITS), at.input(LEXICAL));
        if !icons.complete() {
            return Err(format!("Template composition was not read: {}", icons.refusal(TableId::DivisionTemplateIcons)));
        }
        let Some(row) = icons.find(u128::from(template)) else {
            return Err(format!("Template {template} composition was not recorded"));
        };
        if icons.number(self.icon_unreadable, row).unwrap_or(0) != 0 {
            return Err(crate::templates::MODEL_UNREADABLE.to_owned());
        }
        let subunits = match icons.opaque::<Vec<TemplateSubunit>>(self.icon_subunits, row) {
            Some(Ok(subunits)) => subunits,
            Some(Err(why)) => return Err(format!("Template sub-units are unreadable: {why}")),
            None => return Err("Template sub-units were not recorded".to_owned()),
        };
        let mut need: BTreeMap<String, i128> = BTreeMap::new();
        for entry in subunits {
            if entry.count <= 0 {
                continue;
            }
            let spelling = template::literal(&lexical, self.literal, entry.token)?;
            let requirements: Vec<(String, i64)> = if entry.local != 0 {
                let country_raw = icons
                    .number(self.icon_country, row)
                    .and_then(|raw| u32::try_from(raw).ok())
                    .ok_or_else(|| format!("Template {template} country was not recorded for its local sub-units"))?;
                let canonical_slot = self
                    .link_slot(&links, country_raw)
                    .ok_or_else(|| format!("Template {template} country {country_raw} names no country for its local sub-units"))?;
                if let Some(entries) = self.local_requirements(&links, &local, country_raw, canonical_slot, entry.token) {
                    let entries = entries.map_err(|why| format!("Local sub-unit {spelling} requirements are unreadable: {why}"))?;
                    let mut out = Vec::with_capacity(entries.len());
                    for req in entries {
                        let req_spelling = template::literal(&lexical, self.literal, req.archetype_token)?;
                        let archetype = self
                            .definitions
                            .equipment_archetype(&req_spelling)?
                            .ok_or_else(|| format!("Local sub-unit {spelling} requirement {req_spelling} is not authored equipment"))?;
                        out.push((archetype, req.amount_raw));
                    }
                    out
                } else if local.complete() {
                    self.definitions
                        .sub_unit(&spelling)?
                        .ok_or_else(|| format!("Sub-unit {spelling} is not defined in the recording's content"))?
                        .requirements
                } else {
                    return Err(format!("Local sub-unit requirements were not read whole: {}", local.refusal(TableId::CountryLocalSubunits)));
                }
            } else {
                self.definitions
                    .sub_unit(&spelling)?
                    .ok_or_else(|| format!("Sub-unit {spelling} is not defined in the recording's content"))?
                    .requirements
            };
            let count = i128::from(entry.count);
            for (archetype, amount_raw) in requirements {
                *need.entry(archetype).or_insert(0) += i128::from(amount_raw) * count;
            }
        }
        Ok(need)
    }

    fn held_of(&self, at: &Hour<'_>, line: u64) -> Result<Amounts, String> {
        let (equip, variants, lexical) = (at.input(EQUIPMENT_ROWS), at.input(VARIANTS), at.input(LEXICAL));
        if !equip.complete() {
            return Err(format!("Held equipment was not read whole: {}", equip.refusal(TableId::DeploymentEquipment)));
        }
        let mut held = Amounts::new();
        if let Some(entries) = self.equipment.get(&line) {
            if !variants.complete() {
                return Err(format!("Equipment designs were not read whole: {}", variants.refusal(TableId::VariantDefinitions)));
            }
            if !lexical.complete() {
                return Err(format!("Equipment tokens were not read whole: {}", lexical.refusal(TableId::LexicalTokens)));
            }
            for &(variant, amount_raw) in entries.values() {
                let token = variants.find(u128::from(variant)).and_then(|row| variants.number(self.variant_equipment, row)).and_then(|v| u32::try_from(v).ok()).ok_or(UNRESOLVED_DESIGN)?;
                let spelling = template::literal(&lexical, self.literal, token).map_err(|_| UNRESOLVED_DESIGN)?;
                let archetype = self.definitions.equipment_archetype(&spelling)?.ok_or(UNRESOLVED_DESIGN)?;
                *held.entry(archetype).or_insert(0) += i128::from(amount_raw);
            }
        }
        Ok(held)
    }

    fn equipment_name(&self, archetype: &str) -> TextValue {
        match self.names.get(archetype) {
            Ok(Some(name)) => Text::new(name).map_or_else(|_| template::known(archetype), TextValue::Known),
            Ok(None) => template::known(archetype),
            Err(why) => TextValue::Partial { text: Text::new(archetype).unwrap_or_else(|_| Text::new("?").expect("fixed text")), reason: reason(&why), bound: Bound::Partial },
        }
    }

    fn equipment_of(need: &Result<Amounts, String>, held: &Result<Amounts, String>) -> Value {
        let need = match need {
            Ok(need) => need,
            Err(why) => return Value::NotRecorded(reason(why)),
        };
        let held = match held {
            Ok(held) => held,
            Err(why) => return Value::NotRecorded(reason(why)),
        };
        let mut needed_total = 0i128;
        let mut filled_total = 0i128;
        for (archetype, &amount) in need {
            if amount <= 0 {
                continue;
            }
            needed_total += amount;
            let have = held.get(archetype).copied().unwrap_or(0);
            filled_total += have.clamp(0, amount);
        }
        if needed_total <= 0 {
            return Value::NotApplicable(reason(NO_EQUIPMENT_NEED));
        }
        Fixed::new(filled_total * 10_000_000 / needed_total, 5)
            .map_or_else(|_| Value::NotRecorded(reason("Equipment fill is out of range")), Value::known)
    }

    fn priority_of(&self, raw: Option<i64>) -> TextValue {
        let Some(priority) = raw.and_then(|v| u32::try_from(v).ok()) else {
            return TextValue::NotRecorded(reason("Deployment priority was not recorded"));
        };
        let Some(&button) = PRIORITY_BUTTONS.get(priority as usize) else {
            return TextValue::NotRecorded(reason(&format!("Deployment priority {priority} has no proved name")));
        };
        match self.definitions.gui_button_tooltip(CONVEYOR_VIEW, button) {
            Ok(Some(key)) => self.names.text(&key),
            Ok(None) => TextValue::NotRecorded(reason(&format!("Deployment priority {button} has no tooltip in {CONVEYOR_VIEW}"))),
            Err(why) => TextValue::NotRecorded(reason(&format!("Deployment priority name unavailable: {why}"))),
        }
    }

    fn location_of(&self, province: Option<u32>, holding: &Holding, at: &Hour<'_>) -> TextValue {
        let (links, provinces, province_names, states) = (at.input(LINKS), at.input(PROVINCES), at.input(PROVINCE_NAMES), at.input(STATES));
        let tables = PlaceTables {
            holding,
            links: &links,
            link_col: self.link,
            provinces: &provinces,
            province_state_col: self.place[0],
            province_names: &province_names,
            province_name_col: self.place[1],
            states: &states,
            state_owner_country_col: self.place[2],
            state_custom_col: self.place[3],
            state_owner_col: self.place[4],
        };
        resolve_place(province, &tables, &self.names, &self.definitions)
    }

    fn placed(&self, at: &Hour<'_>) -> BTreeSet<u64> {
        let (provinces, province_names, states) = (at.input(PROVINCES), at.input(PROVINCE_NAMES), at.input(STATES));
        if [&provinces, &province_names, &states].iter().any(|table| table.whole || table.moved) {
            return self.locations.keys().copied().collect();
        }
        let touched: BTreeSet<u32> = keys(&provinces).chain(keys(&province_names)).map(|key| key as u32).collect();
        let touched_states: BTreeSet<u32> = keys(&states).map(|key| key as u32).collect();
        let state_of = |province: u32| provinces.find(u128::from(province)).and_then(|row| provinces.number(self.place[0], row)).and_then(|state| u32::try_from(state).ok());
        self.locations
            .iter()
            .filter(|&(_, &province)| touched.contains(&province) || (!touched_states.is_empty() && state_of(province).is_some_and(|state| touched_states.contains(&state))))
            .map(|(&order, _)| order)
            .collect()
    }

    fn order(&mut self, order: u64, held: &Holders, at: &Hour<'_>) {
        let mut rows: BTreeMap<Id, (RowKey, Vec<Cell>)> = BTreeMap::new();
        let (links, orders, lines, manpower, roster, icons) = (at.input(LINKS), at.input(ORDERS), at.input(LINES), at.input(MANPOWER_ROWS), at.input(ROSTER), at.input(ICONS));
        match orders.find(u128::from(order)) {
            None => {
                self.unplaced.remove(&order);
                self.locations.remove(&order);
                self.template_of(order, None);
            }
            Some(found) => {
                let fields = self.order;
                let number = |at: usize| orders.number(fields[at], found);
                let template = number(1).map_or(0, |t| t as u64);
                self.template_of(order, Some(template));
                let slot = number(0).and_then(|raw| links.find(u128::from(raw as u64))).and_then(|row| links.number(self.link, row)).and_then(|slot| u32::try_from(slot).ok());
                match slot.filter(|&slot| held.holding().held(slot)).and_then(|slot| Some((slot, held.country(slot)?))) {
                    None => {
                        self.unplaced.insert(order);
                    }
                    Some((slot, country)) => {
                        self.unplaced.remove(&order);
                        let tag = country.cells[3].clone();
                        let key = format!("o{order}");
                        let mut members: Vec<(i64, u64, u32)> = self.lines.get(&order).into_iter().flatten().filter_map(|&line| Some((line, lines.find(u128::from(line))?))).map(|(line, row)| (lines.number(self.line[1], row).unwrap_or(0), line, row)).collect();
                        members.sort_unstable();
                        let template_need = (!members.is_empty()).then(|| self.template_need(at, template));
                        let name_group: Result<Option<Vec<u8>>, String> = if !icons.complete() {
                            Err(format!("Template settings were not read: {}", icons.refusal(TableId::DivisionTemplateIcons)))
                        } else if let Some(icon_row) = icons.find(u128::from(template)) {
                            match icons.opaque::<Option<Arc<TemplateSettings>>>(self.icon_settings, icon_row) {
                                Some(Ok(Some(settings))) => Ok(settings.names_group.clone()),
                                Some(Ok(None)) | None => Ok(None),
                                Some(Err(why)) => Err(format!("Template settings are unreadable: {why}")),
                            }
                        } else {
                            Ok(None)
                        };
                        let mut totals = (Vec::new(), Vec::new());
                        for &(ordinal, line, row) in &members {
                            let custom = lines.text(self.line[5], row).unwrap_or_default();
                            let name_order = lines.number(self.line[2], row).and_then(|v| i32::try_from(v).ok()).unwrap_or(0);
                            let historical = lines.number(self.line[6], row).unwrap_or(0) != 0;
                            let programmatic = lines.number(self.line[7], row).unwrap_or(0) != 0;
                            let group_ref = match &name_group {
                                Ok(group) => Ok(group.as_deref()),
                                Err(why) => Err(why.as_str()),
                            };
                            let name = division_name(custom, programmatic, group_ref, name_order, historical, ordinal, &self.definitions);
                            let training = match lines.number(self.line[4], row) {
                                Some(0) => Value::NotApplicable(reason(ZERO_MAXIMUM)),
                                max => share(lines.number(self.line[3], row), max.filter(|&max| max > 0), NO_MAXIMUM),
                            };
                            let needs = template_need.as_ref().expect("computed for members");
                            let held_now = self.held_of(at, line);
                            let equipment = Self::equipment_of(needs, &held_now);
                            let (have, need) = self.manpower_of(&manpower, line);
                            totals.0.push(have.measured().map(|v| v.trunc() as i64));
                            totals.1.push(need.measured().map(|v| v.trunc() as i64));
                            let cells = vec![
                                tag.clone(),
                                Cell::Text(template::known(&key)),
                                Cell::Text(name),
                                Cell::Empty,
                                Cell::Value(Value::NotApplicable(reason(ON_ORDER))),
                                Cell::Value(training),
                                Cell::Value(equipment),
                                Cell::Value(have),
                                Cell::Value(need),
                                Cell::Text(TextValue::NotApplicable(reason(ON_ORDER))),
                                Cell::Value(Value::known(Fixed::integer(i128::from(ordinal)))),
                                Cell::Value(Value::NotApplicable(reason(ON_ORDER))),
                                Cell::Value(Value::NotApplicable(reason(ON_ORDER))),
                                Cell::Text(TextValue::NotApplicable(reason(ON_ORDER))),
                                Cell::Text(TextValue::NotApplicable(reason(ON_ORDER))),
                                Cell::Value(Value::NotApplicable(reason(ON_EQUIPMENT))),
                                Cell::Value(Value::NotApplicable(reason(ON_EQUIPMENT))),
                            ];
                            let division = format!("{key}/l{line}");
                            if let Ok(needs) = needs {
                                for (at, (archetype, &amount)) in needs.iter().filter(|(_, amount)| **amount > 0).enumerate() {
                                    let held = match &held_now {
                                        Ok(held) => Fixed::new(held.get(archetype).copied().unwrap_or(0), 5).map_or_else(|_| Value::NotRecorded(reason("Held equipment is out of range")), Value::known),
                                        Err(why) => Value::NotRecorded(reason(why)),
                                    };
                                    let need = Fixed::new(amount, 5).map_or_else(|_| Value::NotRecorded(reason("Equipment need is out of range")), Value::known);
                                    let on_division = || Cell::Value(Value::NotApplicable(reason(ON_DIVISION)));
                                    let cells = vec![
                                        tag.clone(),
                                        Cell::Text(template::known(&division)),
                                        Cell::Text(self.equipment_name(archetype)),
                                        Cell::Empty,
                                        on_division(),
                                        on_division(),
                                        on_division(),
                                        on_division(),
                                        on_division(),
                                        Cell::Text(TextValue::NotApplicable(reason(ON_DIVISION))),
                                        Cell::Value(Value::known(Fixed::integer(at as i128))),
                                        on_division(),
                                        on_division(),
                                        Cell::Text(TextValue::NotApplicable(reason(ON_DIVISION))),
                                        Cell::Text(TextValue::NotApplicable(reason(ON_DIVISION))),
                                        Cell::Value(held),
                                        Cell::Value(need),
                                    ];
                                    let id = u32::try_from(at + 1).unwrap_or(u32::MAX);
                                    rows.insert((order, line, id), (RowKey::new(format!("{division}/e{archetype}")), cells));
                                }
                            }
                            rows.insert((order, line, 0), (RowKey::new(division), cells));
                        }
                        let total = |values: &[Option<i64>]| match sum(values.iter().copied()) {
                            Some(total) => Value::known(Fixed::integer(i128::from(total))),
                            None => Value::NotRecorded(reason("A division's manpower was not read whole")),
                        };
                        let name = self.look.name(&self.names, template::tag(held, slot), &roster, template);
                        let priority = self.priority_of(number(3));
                        let waves = number(4).map_or_else(|| Value::NotRecorded(reason("The order's remaining waves were not recorded")), |waves| Value::known(Fixed::integer(i128::from(waves))));
                        let closed = number(5).map_or_else(|| Value::NotRecorded(reason("Whether the order is closed was not recorded")), |closed| Value::known(Fixed::integer(i128::from(closed != 0))));
                        let exile = match number(6) {
                            None => Cell::Empty,
                            Some(raw) => links
                                .find(u128::from(raw as u64))
                                .and_then(|row| links.number(self.link, row))
                                .and_then(|slot| u32::try_from(slot).ok())
                                .filter(|&slot| held.holding().held(slot))
                                .and_then(|slot| held.country(slot))
                                .map_or_else(|| Cell::Text(TextValue::NotRecorded(reason("The government in exile's country is held by no slot at this hour"))), |exiled| exiled.cells[3].clone()),
                        };
                        let province = number(7).and_then(|raw| u32::try_from(raw).ok()).filter(|&province| province != 0);
                        match province {
                            Some(province) => self.locations.insert(order, province),
                            None => self.locations.remove(&order),
                        };
                        let location = match number(7) {
                            Some(0) => TextValue::NotApplicable(reason(NO_LOCATION)),
                            _ => self.location_of(province, held.holding(), at),
                        };
                        let cells = vec![
                            tag,
                            Cell::Empty,
                            Cell::Text(name),
                            self.look.counter(&icons, template).map_or(Cell::Empty, Cell::Art),
                            Cell::Value(Value::known(Fixed::integer(members.len() as i128))),
                            Cell::Value(Value::NotApplicable(reason(ON_DIVISION))),
                            Cell::Value(Value::NotApplicable(reason(ON_DIVISION))),
                            Cell::Value(total(&totals.0)),
                            Cell::Value(total(&totals.1)),
                            Cell::Text(priority),
                            Cell::Value(template::count(number(2), "The order's place in the queue was not recorded")),
                            Cell::Value(waves),
                            Cell::Value(closed),
                            exile,
                            Cell::Text(location),
                            Cell::Value(Value::NotApplicable(reason(ON_EQUIPMENT))),
                            Cell::Value(Value::NotApplicable(reason(ON_EQUIPMENT))),
                        ];
                        rows.insert((order, 0, 0), (RowKey::new(key), cells));
                    }
                }
            }
        }
        let old = self.rows.remove(&order).unwrap_or_default();
        for id in old.iter().filter(|id| !rows.contains_key(id)) {
            self.shown.remove(*id);
        }
        if !rows.is_empty() {
            self.rows.insert(order, rows.keys().copied().collect());
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
    }

    fn population(&self) -> Population {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        Population { refused: (unplaced > 0).then(|| reason(UNPLACED)), unplaced, breakdown: None }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.rows.clear();
        self.unplaced.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

fn keys(input: &In<'_>) -> impl Iterator<Item = u128> {
    input.touched().into_iter().chain(input.deleted().iter().copied()).map(|(_, key)| key)
}

impl Fold for Training {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, links, orders, lines) = (at.input(0), at.input(LINKS), at.input(ORDERS), at.input(LINES));
        let mut dirty: BTreeSet<u64> = BTreeSet::new();
        self.follow(at, &mut dirty);
        let why = holding.refused().map(str::to_owned).or_else(|| {
            [(links, TableId::CountryLinks), (orders, TableId::DeploymentConveyors), (lines, TableId::DeploymentLines)]
                .into_iter()
                .find(|(table, _)| !table.complete())
                .map(|(table, id)| format!("The training queue is not known at this hour: {}", table.refusal(id)))
        });
        if let Some(why) = why {
            if !self.refused || links.moved || orders.moved || lines.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }
        let moved = |input: usize| {
            let table = at.input(input);
            table.whole || table.moved
        };
        let changed = |input: usize| {
            let table = at.input(input);
            table.whole || table.moved || !table.quiet()
        };
        let all = self.refused
            || !links.quiet()
            || [LINKS, ORDERS, LINES, MANPOWER_ROWS, ROSTER, ICONS, EQUIPMENT_ROWS].into_iter().any(moved)
            || [LOCAL_SUBUNITS, VARIANTS, LEXICAL].into_iter().any(changed)
            || held.renamed()
            || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            dirty.extend(orders.rows().into_iter().map(|(_, key)| key as u64));
            dirty.extend(self.rows.keys().copied());
            dirty.extend(self.unplaced.iter().copied());
        } else {
            dirty.extend(keys(&orders).map(|key| key as u64));
            dirty.extend(self.placed(at));
            for template in keys(&at.input(ROSTER)).chain(keys(&at.input(ICONS))) {
                dirty.extend(self.by_template.get(&(template as u64)).into_iter().flatten().copied());
            }
        }
        for order in dirty {
            self.order(order, held, at);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.seen = u64::MAX;
        self.line_order.clear();
        self.lines.clear();
        self.manpower.clear();
        self.equipment.clear();
        self.by_template.clear();
        self.templates.clear();
        self.locations.clear();
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
