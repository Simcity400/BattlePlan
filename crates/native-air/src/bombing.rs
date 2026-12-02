use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::parts::{self, Row};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use replay_data::rows::{BuildingBombingDamageCause, TableId};
use widget_core::model::{Cell, Column, Paint};
use widget_core::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const DIRECTION: ParamSpec = ParamSpec {
    name: "direction",
    choices: &["taken", "dealt"],
    default: "taken",
    meaning: "Whether to accumulate bombing damage suffered by each country (taken) or inflicted by it (dealt)",
};

const VALUE_SPEC: ColumnSpec = ColumnSpec::new(
    parts::VALUE,
    CellKind::Value,
    "Cumulative applied aircraft bombing damage in this stretch, in ten-millionths of a building level",
)
.label("Bombing damage")
.unit("building levels")
.decimals(7);

const COLUMNS: [ColumnSpec; 8] = parts::columns(VALUE_SPEC);

pub static BOMBING: Descriptor = Descriptor {
    name: "air.bombing",
    version: 2,
    title: "Bombing damage breakdown",
    shape: Shape::Table,
    key: "A parts table keyed by owner (TAG#slot), building type (TAG#slot/building:<token_or_id>) and state (TAG#slot/building:<token_or_id>/state:<id>) for cumulative aircraft bombing damage in this stretch",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[DIRECTION],
    missing: "The hour is refused while TagHolders, CountryLinks or BuildingBombingDamage is not complete; after any unread or incomplete hour in this stretch, an unsupported building damage cause for this country, or an event with no resolved victim (taken) or attacker (dealt), totals become partial with their named reason (or not recorded when no attributed damage was witnessed); building tokens missing from LexicalTokens show Building <id> as partial; states without recorded custom_name or owner_name resolve through the recording's state definitions and names, showing State <id> as partial with why when missing",
};

const BOMBING_FIELDS: [&str; 6] = ["attacker", "victim", "state", "building_type", "cause", "amount_raw"];
const BOMBING_IN: usize = 2;
const LINKS_IN: usize = 3;
const LEXICAL_IN: usize = 4;
const STATES_IN: usize = 5;

pub static DATASET: Dataset = Dataset {
    descriptor: &BOMBING,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::BuildingBombingDamage, columns: &BOMBING_FIELDS, keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        Input { table: TableId::States, columns: &["custom_name", "owner_name"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |instance, facts| {
        let dealt = instance.params.get(DIRECTION.name) == Some("dealt");
        fold::lent(Bombing::new(dealt, Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs)
    },
};

pub const GAP_BEFORE: &str = "Bombing damage or country links had an unread gap before this hour";
pub const UNSUPPORTED_CAUSE: &str = "Some of this country's building damage has an unsupported cause; whether it was aircraft bombing is not known";
pub const UNATTRIBUTED_TAKEN: &str = "Some bombing damage had no resolved victim";
pub const UNATTRIBUTED_DEALT: &str = "Some bombing damage had no recorded attacker";
pub const BUILDING_UNSPELLED: &str = "Building type is not spelled by the recorded lexical dictionary";
const STATE_NOT_TEXT: &str = "State name is not valid UTF-8 text";
const DAMAGE_OUT_OF_RANGE: &str = "Bombing damage could not be represented as a fixed-point number";

fn state_columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn known_text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds blank text here")), TextValue::Known)
}

fn partial_text(value: &str, why: &str) -> TextValue {
    let r = reason(why);
    match Text::new(value) {
        Ok(text) => TextValue::Partial { text, reason: r, bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(r),
    }
}

fn fixed7(raw: i128, partial: Option<&str>) -> Value {
    match Fixed::new(raw, 7) {
        Ok(fixed) => match partial {
            Some(why) => Value::partial(fixed, reason(why), Bound::Partial),
            None => Value::known(fixed),
        },
        Err(_) => Value::NotRecorded(reason(DAMAGE_OUT_OF_RANGE)),
    }
}

pub fn state_template_name(state: u32, names: &Names, definitions: &Definitions) -> TextValue {
    let fallback = |why: &str| partial_text(&format!("State {state}"), why);
    match definitions.state(state) {
        Ok(Some(def)) => match def.name_key {
            Ok(key) => match names.text(&key) {
                TextValue::Known(text) => TextValue::Known(text),
                TextValue::Partial { reason, .. }
                | TextValue::NotRecorded(reason)
                | TextValue::NotApplicable(reason)
                | TextValue::Pending(reason) => fallback(reason.as_str()),
            },
            Err(why) => fallback(&why),
        },
        Ok(None) => fallback(&format!("State {state} is absent from the recording's content definitions")),
        Err(why) => fallback(&why),
    }
}

pub fn state_name(state: u32, custom: Option<&[u8]>, owner: Option<&[u8]>, names: &Names, definitions: &Definitions) -> TextValue {
    match [custom, owner].into_iter().flatten().find(|name| !name.is_empty()) {
        Some(name) => std::str::from_utf8(name)
            .ok()
            .filter(|text| !text.chars().any(char::is_control))
            .and_then(|text| Text::new(text.trim()).ok())
            .map_or_else(|| partial_text(&format!("State {state}"), STATE_NOT_TEXT), TextValue::Known),
        None => state_template_name(state, names, definitions),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RowId {
    Whole(u32),
    Building(u32, u32),
    State(u32, u32, u32),
}

#[derive(Clone, Debug, Default)]
struct CountryDamage {
    by_building: BTreeMap<u32, BTreeMap<u32, i128>>,
}

impl CountryDamage {
    fn add(&mut self, building: u32, state: u32, amount: i128) {
        let entry = self.by_building.entry(building).or_default().entry(state).or_default();
        *entry = entry.saturating_add(amount);
    }

    fn total(&self) -> i128 {
        self.by_building
            .values()
            .flat_map(|states| states.values())
            .copied()
            .fold(0_i128, i128::saturating_add)
    }
}

struct Fields {
    bombing: [usize; 6],
    link: usize,
    literal: usize,
    custom_name: usize,
    owner_name: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            bombing: BOMBING_FIELDS.map(|name| fold::column(TableId::BuildingBombingDamage, name)),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            custom_name: fold::column(TableId::States, "custom_name"),
            owner_name: fold::column(TableId::States, "owner_name"),
        }
    }
}

pub struct Bombing {
    dealt: bool,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    state_names: HashMap<u32, TextValue>,
    shown: Shown<RowId>,
    fields: Fields,
    damage: HashMap<u32, CountryDamage>,
    tokens: HashMap<u32, String>,
    emitted: HashMap<u32, Vec<RowId>>,
    seen_observed: bool,
    had_gap_before: bool,
    unattributed: bool,
    unsupported_all: bool,
    unsupported_slots: BTreeSet<u32>,
    seen_holders: u64,
    refused: bool,
}

impl Bombing {
    pub fn new(dealt: bool, names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            dealt,
            names,
            definitions,
            state_names: HashMap::new(),
            shown: Shown::new(state_columns()),
            fields: Fields::new(),
            damage: HashMap::new(),
            tokens: HashMap::new(),
            emitted: HashMap::new(),
            seen_observed: false,
            had_gap_before: false,
            unattributed: false,
            unsupported_all: false,
            unsupported_slots: BTreeSet::new(),
            seen_holders: u64::MAX,
            refused: false,
        }
    }

    fn reset_stretch(&mut self) {
        self.damage.clear();
        self.tokens.clear();
        self.emitted.clear();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(None);
        self.seen_observed = false;
        self.had_gap_before = false;
        self.unattributed = false;
        self.unsupported_all = false;
        self.unsupported_slots.clear();
        self.seen_holders = u64::MAX;
        self.refused = false;
    }

    fn refuse(&mut self, why: &str) {
        self.emitted.clear();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }

    fn spell(&mut self, lexical: &In<'_>, building: u32) -> bool {
        if !lexical.complete() {
            return false;
        }
        let Some(slot) = lexical.find(u128::from(building)) else {
            return false;
        };
        let Some(bytes) = lexical.text(self.fields.literal, slot) else {
            return false;
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return false;
        };
        if text.is_empty() {
            return false;
        }
        if self.tokens.get(&building).map(String::as_str) == Some(text) {
            return false;
        }
        self.tokens.insert(building, text.to_owned());
        true
    }

    fn resolve_slot(&self, links: &In<'_>, holders: &Holders, raw: Option<u32>) -> Option<u32> {
        let raw = raw.filter(|&id| id != 0)?;
        let link_slot = links.find(u128::from(raw))?;
        let canonical = links.number(self.fields.link, link_slot).and_then(|s| u32::try_from(s).ok())?;
        holders.holding().held(canonical).then_some(canonical)
    }

    fn partial_reason(&self, slot: u32) -> Option<String> {
        let mut reasons: Vec<&'static str> = Vec::new();
        if self.had_gap_before {
            reasons.push(GAP_BEFORE);
        }
        if self.unsupported_all || self.unsupported_slots.contains(&slot) {
            reasons.push(UNSUPPORTED_CAUSE);
        }
        if self.unattributed {
            reasons.push(if self.dealt { UNATTRIBUTED_DEALT } else { UNATTRIBUTED_TAKEN });
        }
        (!reasons.is_empty()).then(|| reasons.join("; "))
    }

    fn resolve_state_name(&mut self, states: &In<'_>, state: u32) -> TextValue {
        if state == 0 {
            return known_text("State unknown");
        }
        if !states.complete() {
            return partial_text(&format!("State {state}"), &states.refusal(TableId::States));
        }
        let Some(row_slot) = states.find(u128::from(state)) else {
            return partial_text(&format!("State {state}"), &format!("Not in this recording: state {state} at this hour"));
        };
        let custom = states.text(self.fields.custom_name, row_slot);
        let owner = states.text(self.fields.owner_name, row_slot);
        if custom.is_some_and(|n| !n.is_empty()) || owner.is_some_and(|n| !n.is_empty()) {
            return state_name(state, custom, owner, &self.names, &self.definitions);
        }
        if let Some(cached) = self.state_names.get(&state) {
            return cached.clone();
        }
        let resolved = state_template_name(state, &self.names, &self.definitions);
        self.state_names.insert(state, resolved.clone());
        resolved
    }

    fn building_name(&self, token: &str) -> TextValue {
        match self.definitions.building(token) {
            Ok(Some(building)) => self.names.text(&building.name_key),
            _ => self.names.text(token),
        }
    }

    fn emit_slot(&mut self, slot: u32, holders: &Holders, states: &In<'_>) {
        let Some(country) = holders.country(slot) else {
            if let Some(old) = self.emitted.remove(&slot) {
                for id in old {
                    self.shown.remove(id);
                }
            }
            return;
        };
        let owner = country.key.as_str();
        let owner_name = match &country.cells[0] {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason("The recording holds no name for this country")),
        };
        let owner_paint = match &country.cells[1] {
            Cell::Paint(paint) => Some(*paint),
            _ => None,
        };
        let owner_art = match &country.cells[2] {
            Cell::Art(art) => Some(art.clone()),
            _ => None,
        };

        let partial = self.partial_reason(slot);
        let buildings: Vec<(u32, i128, Vec<(u32, i128)>)> = self
            .damage
            .get(&slot)
            .map(|damage| {
                damage
                    .by_building
                    .iter()
                    .filter_map(|(&building, by_state)| {
                        let states: Vec<(u32, i128)> = by_state.iter().filter(|&(_, &amt)| amt != 0).map(|(&s, &a)| (s, a)).collect();
                        let sum: i128 = states.iter().map(|&(_, a)| a).fold(0, i128::saturating_add);
                        (sum != 0).then_some((building, sum, states))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let total = self.damage.get(&slot).map_or(0, CountryDamage::total);
        let (whole_value, whole_comp) = if buildings.is_empty() {
            match partial.as_deref() {
                Some(why) => (Value::NotRecorded(reason(why)), Some(known_text(why))),
                None => (Value::Zero, None),
            }
        } else {
            (fixed7(total, partial.as_deref()), partial.as_deref().map(known_text))
        };

        let mut next_ids: Vec<RowId> = Vec::with_capacity(1 + buildings.len());
        let whole_row = Row {
            owner,
            parent: None,
            part: None,
            name: owner_name,
            paint: owner_paint,
            art: owner_art,
            value: whole_value,
            composition: whole_comp,
        };
        let whole_id = RowId::Whole(slot);
        self.shown.set(whole_id, whole_row.key(), whole_row.cells());
        next_ids.push(whole_id);

        for (ordinal, (building_id, building_sum, state_rows)) in buildings.into_iter().enumerate() {
            let (part_key, building_name) = match self.tokens.get(&building_id) {
                Some(token) => (format!("building:{token}"), self.building_name(token)),
                None => (format!("building:{building_id}"), partial_text(&format!("Building {building_id}"), BUILDING_UNSPELLED)),
            };
            let paint = Paint::Series(u8::try_from(ordinal % 10).unwrap_or(0));
            let b_row = Row {
                owner,
                parent: None,
                part: Some(part_key.as_str()),
                name: building_name,
                paint: Some(paint),
                art: None,
                value: fixed7(building_sum, partial.as_deref()),
                composition: None,
            };
            let b_id = RowId::Building(slot, building_id);
            self.shown.set(b_id, b_row.key(), b_row.cells());
            next_ids.push(b_id);

            for (state_id, state_sum) in state_rows {
                let s_key = format!("state:{state_id}");
                let s_name = self.resolve_state_name(states, state_id);
                let s_row = Row {
                    owner,
                    parent: Some(part_key.as_str()),
                    part: Some(s_key.as_str()),
                    name: s_name,
                    paint: None,
                    art: None,
                    value: fixed7(state_sum, partial.as_deref()),
                    composition: None,
                };
                let s_id = RowId::State(slot, building_id, state_id);
                self.shown.set(s_id, s_row.key(), s_row.cells());
                next_ids.push(s_id);
            }
        }

        if let Some(old) = self.emitted.get(&slot) {
            for &id in old {
                if !next_ids.contains(&id) {
                    self.shown.remove(id);
                }
            }
        }
        self.emitted.insert(slot, next_ids);
    }
}

impl Fold for Bombing {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.reset_stretch();
        }
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let bombing = at.input(BOMBING_IN);
        let links = at.input(LINKS_IN);
        let lexical = at.input(LEXICAL_IN);
        let states = at.input(STATES_IN);

        let refusal = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!links.complete()).then(|| format!("Country links are not known at this hour: {}", links.refusal(TableId::CountryLinks))))
            .or_else(|| (!bombing.complete()).then(|| format!("Bombing damage is not known at this hour: {}", bombing.refusal(TableId::BuildingBombingDamage))));
        if let Some(why) = refusal {
            if self.seen_observed {
                self.had_gap_before = true;
            }
            if !self.refused || bombing.moved || links.moved || holders_in.moved {
                self.refuse(&why);
            }
            return;
        }

        let mut all = self.refused || held.renamed() || held.whole();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.seen_observed = true;

        let holders_changed = holding.version() != self.seen_holders;
        self.seen_holders = holding.version();
        let mut dirty: BTreeSet<u32> = held.changed().iter().copied().collect();

        let events = if bombing.whole { bombing.rows() } else { bombing.touched() };
        let f = self.fields.bombing;
        for (row_slot, _) in events {
            let cause_byte = bombing.number(f[4], row_slot).and_then(|v| u8::try_from(v).ok());
            let cause = cause_byte.and_then(|b| BuildingBombingDamageCause::try_from(b).ok());
            let raw_country = if self.dealt {
                bombing.number(f[0], row_slot).map(|v| v as u32)
            } else {
                bombing.number(f[1], row_slot).map(|v| v as u32)
            };
            match cause {
                Some(BuildingBombingDamageCause::AirMission | BuildingBombingDamageCause::AirNaval) => {
                    let amount = bombing.number(f[5], row_slot).unwrap_or(0);
                    if amount == 0 {
                        continue;
                    }
                    let state = bombing.number(f[2], row_slot).unwrap_or(0) as u32;
                    let building = bombing.number(f[3], row_slot).unwrap_or(0) as u32;
                    self.spell(&lexical, building);
                    match self.resolve_slot(&links, held, raw_country) {
                        Some(slot) => {
                            self.damage.entry(slot).or_default().add(building, state, i128::from(amount));
                            dirty.insert(slot);
                        }
                        None => {
                            if !self.unattributed {
                                self.unattributed = true;
                                all = true;
                            }
                        }
                    }
                }
                Some(BuildingBombingDamageCause::Unknown) | None => {
                    match self.resolve_slot(&links, held, raw_country) {
                        Some(slot) => {
                            if self.unsupported_slots.insert(slot) {
                                dirty.insert(slot);
                            }
                        }
                        None => {
                            if !self.unsupported_all {
                                self.unsupported_all = true;
                                all = true;
                            }
                        }
                    }
                }
                Some(_) => {}
            }
        }

        if lexical.complete() && (lexical.whole || lexical.moved || !lexical.quiet()) {
            let building_ids: Vec<u32> = self.damage.values().flat_map(|d| d.by_building.keys().copied()).collect();
            for building_id in building_ids {
                if self.spell(&lexical, building_id) {
                    all = true;
                }
            }
        }

        if states.whole || states.moved || !states.quiet() {
            for &slot in self.damage.keys() {
                dirty.insert(slot);
            }
        }

        if all || holders_changed {
            dirty.extend(held.slots());
            dirty.extend(self.emitted.keys().copied());
        }

        if dirty.is_empty() {
            return;
        }

        for slot in dirty {
            self.emit_slot(slot, held, &states);
        }
    }

    fn gap(&mut self, why: &str) {
        self.reset_stretch();
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}
