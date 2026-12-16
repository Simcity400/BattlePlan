use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use replay_data::rows::{DivisionEquipmentCountRow, TableId, TemplateGrids, TemplateSettings, TemplateSubunit};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

use crate::{template, template_stats};

const NULL_DATE: i32 = game_model::calendar::HOUR_EPOCH + game_model::calendar::DAYS_PER_YEAR * game_model::calendar::HOURS_PER_DAY;
const NOT_OBSOLETE: &str = "The template is not obsolete";
pub const UNDATED_OBSOLETE: &str = "The game holds no date for this template's obsolete mark";
const NONE_OF_PART: &str = "The template has none";

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country that owns the template, as world.countries shows it (TAG, or TAG#slot where a tag is held by more than one slot)").label("Country");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The template's name: its recorded name, or else its localisation key named through the recording's localisation, the owner's own key first, and the key itself where the localisation has no entry for it; not recorded when the recording holds neither").label("Template");
pub const COUNTER: ColumnSpec = ColumnSpec::new("counter", CellKind::Art, "The template's counter: its custom icon, or else its priority unit's icon, drawn from the installed game; empty when the recording names neither");
pub const FIELDED: ColumnSpec = ColumnSpec::new("fielded", CellKind::Value, "Divisions of the template the recorder counted for its owner (DivisionEquipmentByTemplate.divisions), expeditionary divisions counting for the country that sent them or, with count=host, for the one hosting them; zero when it counted none").label("Fielded").unit("Divisions");
pub const BATTALIONS: ColumnSpec = ColumnSpec::new("battalions", CellKind::Text, "The template's line battalions with their counts, then its support companies, named through the recording's localisation; partial with the reason when a sub-unit is not named").label("Battalions");
pub const WIDTH: ColumnSpec = ColumnSpec::new("width", CellKind::Value, "The template's base combat width as the game holds it, five decimals").label("Base Combat Width").decimals(5);
pub const PRIORITY: ColumnSpec = ColumnSpec::new("priority", CellKind::Text, "The template's reinforcement priority as the recording's localisation names it").label("Priority");
pub const ORDINAL: ColumnSpec = ColumnSpec::new("ordinal", CellKind::Value, "The template's place in its country's roster, as the game orders the roster").label("Roster Order");
pub const OBSOLETE: ColumnSpec = ColumnSpec::new("obsolete", CellKind::Value, "One when the template is marked obsolete, zero when it is not").label("Obsolete");

pub const LINE: ColumnSpec = ColumnSpec::new("line", CellKind::Text, "The template's line battalions with their counts, named through the recording's localisation; not applicable when it has none").label("Line Battalions");
pub const SUPPORT: ColumnSpec = ColumnSpec::new("support", CellKind::Text, "The template's support companies with their counts, named through the recording's localisation; not applicable when it has none").label("Support Companies");
pub const LOCKED: ColumnSpec = ColumnSpec::new("locked", CellKind::Value, "One when the template is locked, zero when it is not").label("Locked");
pub const RECRUITS: ColumnSpec = ColumnSpec::new("recruits", CellKind::Value, "One when the template recruits regardless of manpower, zero when it does not").label("Recruits Regardless Of Manpower");
pub const NEW_EQUIPMENT: ColumnSpec = ColumnSpec::new("new-equipment", CellKind::Value, "One when the template accepts new equipment, zero when it does not").label("Accepts New Equipment");
pub const FOREIGN_EQUIPMENT: ColumnSpec = ColumnSpec::new("foreign-equipment", CellKind::Value, "One when the template accepts foreign equipment, zero when it does not").label("Accepts Foreign Equipment");
pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "The manpower one division of the template needs, in whole people, as the game holds it").label("Manpower").unit("Manpower");
pub const OBSOLETE_SINCE: ColumnSpec = ColumnSpec::new("obsolete-since", CellKind::Value, "The hour the template was marked obsolete, as the game holds it; not applicable while it is not obsolete, or when the game holds it obsolete with no date").label("Obsolete Since");

pub const PRIORITY_LEVEL: ColumnSpec = ColumnSpec::new("priority-level", CellKind::Value, "The template's reinforcement priority as the game holds it: 0 reserves, 1 default, 2 elite").label("Priority Level");
pub const TRAINING_TIME: ColumnSpec = ColumnSpec::new("training-time", CellKind::Value, "The days one division of the template takes to train, as the game holds it").label("Training Time").unit("Days");

const OWN_COLUMNS: [ColumnSpec; 19] = [COUNTRY, NAME, COUNTER, FIELDED, BATTALIONS, WIDTH, PRIORITY, ORDINAL, OBSOLETE, LINE, SUPPORT, LOCKED, RECRUITS, NEW_EQUIPMENT, FOREIGN_EQUIPMENT, MANPOWER, OBSOLETE_SINCE, PRIORITY_LEVEL, TRAINING_TIME];

pub const COLUMNS: [ColumnSpec; OWN_COLUMNS.len() + template_stats::COLUMNS.len()] = {
    let mut all = [COUNTRY; OWN_COLUMNS.len() + template_stats::COLUMNS.len()];
    let mut at = 0;
    while at < OWN_COLUMNS.len() {
        all[at] = OWN_COLUMNS[at];
        at += 1;
    }
    while at < all.len() {
        all[at] = template_stats::COLUMNS[at - OWN_COLUMNS.len()];
        at += 1;
    }
    all
};

pub static TEMPLATES: Descriptor = Descriptor {
    name: "land.templates",
    version: 5,
    title: "Division templates",
    shape: Shape::Table,
    key: "The template's recorded id; one row for every division template whose owner a slot holds",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[ParamSpec { name: "count", choices: &["owner", "host"], default: "owner", meaning: "Whether expeditionary divisions count for the country that owns them or the one hosting them" }],
    missing: "A reading the recording does not hold is not recorded with its reason, never zero: fielded divisions while the division counts are not complete or some division's country has no recorded link, composition, width, priority, roster order and obsolete mark while the template's composition or settings were not read, and designer stats while SubunitDesigns or the designs, rosters and DLC mask they combine with are not complete or a sub-unit's stat block cannot be resolved. A template whose owner has no recorded link, or no slot holds, is counted as not placed; the hour is refused, naming why, while DivisionTemplates or CountryLinks is not complete or who holds each tag is not known",
};

const OWNER_FIELDS: [&str; 3] = ["owner", "name", "name_key"];
const ICON_FIELDS: [&str; 10] = ["priority_unit", "priority_unit_name", "custom_icon", "base_width", "grids", "model_unreadable", "settings", template_stats::ICON_FIELDS[0], template_stats::ICON_FIELDS[1], template_stats::ICON_FIELDS[2]];

const LINKS: usize = 2;
const ROSTER: usize = 3;
const ICONS: usize = 4;
const COUNTS: usize = 5;
const BY_TEMPLATE: usize = 6;
const LEXICAL: usize = 7;
const DESIGNER: usize = 8;

pub static DATASET: Dataset = Dataset {
    descriptor: &TEMPLATES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::DivisionTemplates, columns: &OWNER_FIELDS, keyed: true },
        Input { table: TableId::DivisionTemplateIcons, columns: &ICON_FIELDS, keyed: true },
        Input { table: TableId::DivisionEquipmentCounts, columns: &["unresolved"], keyed: true },
        Input { table: TableId::DivisionEquipmentByTemplate, columns: &["divisions"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        template_stats::INPUTS[0],
        template_stats::INPUTS[1],
        template_stats::INPUTS[2],
        template_stats::INPUTS[3],
        template_stats::INPUTS[4],
        template_stats::INPUTS[5],
        template_stats::INPUTS[6],
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |instance, facts| {
        let side = if instance.params.get("count") == Some("host") { DivisionEquipmentCountRow::HOST } else { DivisionEquipmentCountRow::OWNER };
        fold::lent(Templates::counting(side, Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs)
    },
};

pub const UNPLACED: &str = "Some templates are not listed because their country is not known at this hour";
pub const UNLINKED_DIVISION: &str = "Fielded counts are not known because a division's country is not known at this hour";
pub const MODEL_UNREADABLE: &str = "Template composition could not be read at capture";
const NOT_COUNTED: &str = "The template's division count was not recorded at this hour";
const NOT_READ: &str = "The template's composition and settings were not read at this hour";
const NO_WIDTH: &str = "The template's base combat width was not recorded at this hour";
const NO_SETTINGS: &str = "The template's settings were not recorded at this hour";
const REFUSED_SETTINGS: &str = "The template's settings were refused at capture";
const UNNAMED_UNIT: &str = "A sub-unit's name was not recorded";

pub fn count_key(slot: u32, side: u8) -> u128 {
    (u128::from(slot) << 8) | u128::from(side)
}

pub fn template_key(slot: u32, side: u8, template: u64) -> u128 {
    (u128::from(slot) << 72) | (u128::from(side) << 64) | u128::from(template)
}

fn counted_template(key: u128, side: u8) -> Option<(u32, u64)> {
    (((key >> 64) & 0xff) as u8 == side).then_some(((key >> 72) as u32, key as u64))
}

pub struct Unit {
    pub name: TextValue,
    pub count: i32,
    pub support: bool,
}

fn part(units: &[Unit]) -> TextValue {
    if units.is_empty() { TextValue::NotApplicable(reason(NONE_OF_PART)) } else { composition(units) }
}

pub fn composition(units: &[Unit]) -> TextValue {
    if units.is_empty() {
        return template::known("Empty");
    }
    let (mut line, mut support, mut missing) = (Vec::new(), Vec::new(), Vec::new());
    for unit in units {
        let name = match &unit.name {
            TextValue::Known(text) => text.as_str().trim().to_owned(),
            other => {
                let why = match other {
                    TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => reason.as_str().to_owned(),
                    TextValue::Known(_) => UNNAMED_UNIT.to_owned(),
                };
                if !missing.contains(&why) {
                    missing.push(why);
                }
                continue;
            }
        };
        match unit.support {
            true if unit.count == 1 => support.push(name),
            true => support.push(format!("{name} \u{d7}{}", unit.count)),
            false => line.push(format!("{name} \u{d7}{}", unit.count)),
        }
    }
    let text = [line.join(", "), support.join(", ")].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
    match (Text::new(text.as_str()), missing.is_empty()) {
        (Ok(text), true) => TextValue::Known(text),
        (Err(_), true) => template::known("Empty"),
        (Ok(text), false) => TextValue::Partial { text, reason: reason(&missing.join("; ")), bound: Bound::Partial },
        (Err(_), false) => TextValue::NotRecorded(reason(&missing.join("; "))),
    }
}

pub fn priority(names: &Names, priority: i32) -> TextValue {
    if (0..=2).contains(&priority) {
        names.text(&format!("TEMPLATE_PRIO_{priority}"))
    } else {
        TextValue::NotRecorded(reason(&format!("Template priority {priority} has no proved name")))
    }
}

pub struct Templates {
    side: u8,
    names: Arc<Names>,
    shown: Shown<u64>,
    owners: HashMap<u64, u32>,
    by_slot: HashMap<u32, BTreeSet<u64>>,
    unplaced: BTreeSet<u64>,
    link: usize,
    owner: usize,
    icon: [usize; 10],
    designer: template_stats::Designer,
    unresolved: usize,
    divisions: usize,
    literal: usize,
    look: template::Look,
    refused: bool,
    seen: u64,
}

impl Templates {
    pub fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        Self::counting(DivisionEquipmentCountRow::OWNER, names, definitions)
    }

    pub fn counting(side: u8, names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        let designer: Vec<(&str, Format)> = template_stats::formats().collect();
        let columns = COLUMNS.iter().map(|c| match c.key {
            "width" => Column::new(c.key, c.label).format(Format::Width),
            key if designer.iter().any(|(shown, _)| *shown == key) => Column::new(c.key, c.label).format(designer.iter().find(|(shown, _)| *shown == key).map(|(_, format)| format.clone()).unwrap_or_default()),
            _ if matches!(c.kind, CellKind::Value) => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self {
            side,
            names,
            shown: Shown::new(columns.collect()),
            owners: HashMap::new(),
            by_slot: HashMap::new(),
            unplaced: BTreeSet::new(),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            owner: fold::column(TableId::DivisionTemplates, "owner"),
            icon: ICON_FIELDS.map(|f| fold::column(TableId::DivisionTemplateIcons, f)),
            designer: template_stats::Designer::new(definitions),
            unresolved: fold::column(TableId::DivisionEquipmentCounts, "unresolved"),
            divisions: fold::column(TableId::DivisionEquipmentByTemplate, "divisions"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            look: template::Look::default(),
            refused: false,
            seen: u64::MAX,
        }
    }

    fn index(&mut self, template: u64, slot: Option<u32>) {
        let old = match slot {
            Some(slot) => self.owners.insert(template, slot),
            None => self.owners.remove(&template),
        };
        if old == slot {
            return;
        }
        if let Some(old) = old
            && let Some(set) = self.by_slot.get_mut(&old)
        {
            set.remove(&template);
            if set.is_empty() {
                self.by_slot.remove(&old);
            }
        }
        if let Some(slot) = slot {
            self.by_slot.entry(slot).or_default().insert(template);
        }
    }

    fn drop_row(&mut self, template: u64, unplaced: bool) {
        if unplaced {
            self.unplaced.insert(template);
        } else {
            self.unplaced.remove(&template);
        }
        self.index(template, None);
        self.shown.remove(template);
    }

    fn fielded(&self, at: &Hour<'_>, slot: u32, template: u64) -> Value {
        let (counts, by) = (at.input(COUNTS), at.input(BY_TEMPLATE));
        for table in [&counts, &by] {
            if !table.complete() {
                return Value::NotRecorded(reason(&String::from("Divisions were not counted at this hour")));
            }
        }
        if counts.find(count_key(slot, self.side)).is_some_and(|row| counts.number(self.unresolved, row).unwrap_or(0) != 0) {
            return Value::NotRecorded(reason(UNLINKED_DIVISION));
        }
        match by.find(template_key(slot, self.side, template)) {
            None => Value::Zero,
            Some(row) => template::count(by.number(self.divisions, row), reason(NOT_COUNTED)),
        }
    }

    fn units(&self, lexical: &In<'_>, grids: &TemplateGrids) -> Vec<Unit> {
        let unit = |cell: &TemplateSubunit, support: bool| {
            let name = match template::literal(lexical, self.literal, cell.token) {
                Ok(key) => self.names.text(&key),
                Err(_) => TextValue::NotRecorded(reason("Sub-unit names are not known")),
            };
            Unit { name, count: cell.count, support }
        };
        let line = grids.regiments.iter().chain(&grids.regimental_support).filter(|cell| cell.token != 0).map(|cell| unit(cell, false));
        let support = grids.support.iter().filter(|cell| cell.token != 0).map(|cell| unit(cell, true));
        line.chain(support).collect()
    }

    fn row(&mut self, template: u64, held: &Holders, at: &Hour<'_>) {
        let (links, roster, icons, lexical) = (at.input(LINKS), at.input(ROSTER), at.input(ICONS), at.input(LEXICAL));
        let Some(raw) = roster.find(u128::from(template)).and_then(|slot| roster.number(self.owner, slot)) else {
            return self.drop_row(template, false);
        };
        if raw == 0 {
            return self.drop_row(template, false);
        }
        let slot = links.find(u128::from(raw as u64)).and_then(|row| links.number(self.link, row)).and_then(|slot| u32::try_from(slot).ok());
        let Some((slot, country)) = slot.filter(|&slot| held.holding().held(slot)).and_then(|slot| Some((slot, held.country(slot)?))) else {
            return self.drop_row(template, true);
        };
        self.unplaced.remove(&template);
        self.index(template, Some(slot));
        let tag = template::tag(held, slot);
        let name = self.look.name(&self.names, tag, &roster, template);
        let counter = self.look.counter(&icons, template);
        let fielded = self.fielded(at, slot, template);
        let not = |why: &str| (TextValue::NotRecorded(reason(why)), Value::NotRecorded(reason(why)));
        let read = icons.find(u128::from(template)).filter(|_| icons.complete());
        let model_unreadable = read.is_some_and(|row| icons.number(self.icon[5], row).unwrap_or(0) != 0);
        let unread = if icons.complete() { NOT_READ.to_owned() } else { format!("{NOT_READ}: {}", icons.refusal()) };
        let unread_parts = |why: &str| [TextValue::NotRecorded(reason(why)), TextValue::NotRecorded(reason(why)), TextValue::NotRecorded(reason(why))];
        let (battalions, width, settings) = match read {
            None => (unread_parts(&unread), Value::NotRecorded(reason(&unread)), Err(unread.clone())),
            Some(row) => {
                let battalions = if model_unreadable {
                    unread_parts(MODEL_UNREADABLE)
                } else {
                    match icons.opaque::<TemplateGrids>(self.icon[4], row) {
                        None => unread_parts("The template's composition was not recorded at this hour"),
                        Some(Err(_)) => unread_parts("The template's composition could not be read from the recording"),
                        Some(Ok(grids)) => {
                            let units = self.units(&lexical, &grids);
                            let whole = composition(&units);
                            let (support, line): (Vec<Unit>, Vec<Unit>) = units.into_iter().partition(|unit| unit.support);
                            [whole, part(&line), part(&support)]
                        }
                    }
                };
                let width = icons.number(self.icon[3], row).and_then(|raw| Fixed::from_i64(raw, 5).ok()).map_or_else(|| Value::NotRecorded(reason(NO_WIDTH)), Value::known);
                let settings = match icons.opaque::<Option<Arc<TemplateSettings>>>(self.icon[6], row) {
                    None => Err(NO_SETTINGS.to_owned()),
                    Some(Err(_)) => Err("The template's settings could not be read from the recording".to_owned()),
                    Some(Ok(None)) => Err(REFUSED_SETTINGS.to_owned()),
                    Some(Ok(Some(settings))) => Ok(settings),
                };
                (battalions, width, settings)
            }
        };
        let flag = |on: u8| Cell::Value(Value::known(Fixed::integer(i128::from(on != 0))));
        let (priority, ordinal, obsolete, kept) = match settings {
            Ok(s) => {
                let since = match (s.obsolete != 0, s.obsolete_change_date) {
                    (false, _) => Value::NotApplicable(reason(NOT_OBSOLETE)),
                    (true, NULL_DATE) => Value::NotApplicable(reason(UNDATED_OBSOLETE)),
                    (true, hour) => Value::known(Fixed::integer(i128::from(hour))),
                };
                let whole = |n: i32| Cell::Value(Value::known(Fixed::integer(i128::from(n))));
                let kept = [flag(s.locked), flag(s.force_allow_recruiting), flag(s.allow_new_equipment), flag(s.allow_foreign_equipment), whole(s.total_manpower), Cell::Value(since), whole(s.priority), whole(s.training_time)];
                (priority(&self.names, s.priority), Value::known(Fixed::integer(i128::from(s.roster_ordinal))), Value::known(Fixed::integer(i128::from(s.obsolete != 0))), kept)
            }
            Err(why) => {
                let (text, value) = not(&why);
                let kept: [Cell; 8] = std::array::from_fn(|_| Cell::Value(value.clone()));
                (text, value.clone(), value, kept)
            }
        };
        let [_, _, _, tag_cell] = country.cells.clone();
        let [battalions, line, support] = battalions;
        let mut cells = vec![tag_cell, Cell::Text(name), counter.map_or(Cell::Empty, Cell::Art), Cell::Value(fielded), Cell::Text(battalions), Cell::Value(width), Cell::Text(priority), Cell::Value(ordinal), Cell::Value(obsolete), Cell::Text(line), Cell::Text(support)];
        cells.extend(kept);
        let designer = template_stats::Inputs::of(at, DESIGNER, LINKS, LEXICAL);
        cells.extend(match read {
            Some(_) if model_unreadable => template_stats::refused(MODEL_UNREADABLE),
            Some(row) => self.designer.stats(&designer, &icons, row, raw as u32),
            None => template_stats::refused(&unread),
        });
        self.shown.set(template, RowKey::new(template.to_string()), cells);
    }

    fn population(&self) -> Population {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        Population { refused: (unplaced > 0).then(|| reason(UNPLACED)), unplaced, breakdown: None }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.designer.forget();
        self.shown.clear();
        self.unplaced.clear();
        self.owners.clear();
        self.by_slot.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

fn changed(input: &In<'_>) -> bool {
    input.whole || input.moved || !input.quiet()
}

fn keys(input: &In<'_>) -> impl Iterator<Item = u128> {
    input.touched().into_iter().chain(input.deleted().iter().copied()).map(|(_, key)| key)
}

impl Fold for Templates {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, links, roster) = (at.input(0), at.input(LINKS), at.input(ROSTER));
        let why = holding.refused().cloned().or_else(|| {
            [(links, TableId::CountryLinks), (roster, TableId::DivisionTemplates)].into_iter().find(|(table, _)| !table.complete()).map(|(table, _)| table.refused("Division templates are"))
        });
        if let Some(why) = why {
            if !self.refused || links.moved || roster.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }
        let whole = |input: usize| {
            let table = at.input(input);
            table.whole || table.moved
        };
        let designer = template_stats::Inputs::of(at, DESIGNER, LINKS, LEXICAL);
        let designer_moved = designer.moved();
        self.designer.refresh(&designer);
        let all = designer_moved || self.refused || changed(&links) || changed(&at.input(LEXICAL)) || [ROSTER, ICONS, COUNTS, BY_TEMPLATE].into_iter().any(whole) || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut dirty: BTreeSet<u64> = BTreeSet::new();
        if all {
            dirty.extend(roster.rows().into_iter().map(|(_, key)| key as u64));
            dirty.extend(self.shown.ids());
            dirty.extend(self.unplaced.iter().copied());
        } else {
            dirty.extend(keys(&roster).chain(keys(&at.input(ICONS))).map(|key| key as u64));
            dirty.extend(keys(&at.input(BY_TEMPLATE)).filter_map(|key| counted_template(key, self.side)).map(|(_, template)| template));
            for key in keys(&at.input(COUNTS)) {
                if (key & 0xff) as u8 == self.side {
                    dirty.extend(self.by_slot.get(&((key >> 8) as u32)).into_iter().flatten().copied());
                }
            }
        }
        for template in dirty {
            self.row(template, held, at);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.seen = u64::MAX;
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
