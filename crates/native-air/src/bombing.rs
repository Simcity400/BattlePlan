use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::handover::{self, Kept, Scalars, StateKey};
use dataset::parts::{self, Row};
use dataset::rows::{Population, reason};
use dataset::uncounted::Uncounted;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use replay_data::rows::{BuildingBombingDamageCause, TableId};
use widget_data::model::{Cell, CodecError, Column, Paint, Reader, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const DIRECTION: ParamSpec = ParamSpec {
    name: "direction",
    choices: &["taken", "dealt"],
    default: "taken",
    meaning: "Whether to accumulate bombing damage suffered by each country (taken) or inflicted by it (dealt)",
};

const VALUE_SPEC: ColumnSpec = ColumnSpec::new(
    parts::VALUE,
    CellKind::Value,
    "Cumulative applied aircraft bombing damage since the branch began, across loads, in ten-millionths of a building level",
)
.label("Bombing Damage")
.unit("Building Levels")
.decimals(7);

const COLUMNS: [ColumnSpec; 8] = parts::columns(VALUE_SPEC);

pub static BOMBING: Descriptor = Descriptor {
    name: "air.bombing",
    version: 7,
    title: "Bombing damage breakdown",
    shape: Shape::Table,
    key: "A parts table keyed by owner (TAG#slot), building type (TAG#slot/building:<token_or_id>) and state (TAG#slot/building:<token_or_id>/state:<id>) for cumulative aircraft bombing damage since the branch began",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[DIRECTION],
    missing: "The hour is refused while TagHolders, CountryLinks or BuildingBombingDamage is not complete; after any unread or incomplete hour in the branch, a gap or the hours a load missed among them, an unsupported building damage cause for this country, or an event with no resolved victim (taken) or attacker (dealt), totals become at-least lower bounds with their named reason (hours it could not count are named with their cause and date: a load whose run starts at its parent's last hour (the pause there alone when the run is handed the parent's reading of that hour, ADR 0904), hours not recorded, or hours read only in part) (at least zero when no attributed damage was witnessed); a building type LexicalTokens do not spell is keyed by its id and its name is not recorded, naming why, and from the hour they spell it every country's row for it is keyed by its spelling; states without recorded custom_name or owner_name resolve through the recording's state definitions and names, showing State <id> as partial with why when missing",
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
    seed: Seed::BranchStart,
    series: false,
    open: |instance, facts| {
        let dealt = instance.params.get(DIRECTION.name) == Some("dealt");
        fold::lent(Bombing::new(dealt, Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs)
    },
};

pub const MISSED_HOURS: &str = "Bombing in hours not recorded or only partly recorded is not counted";
pub const UNSUPPORTED_CAUSE: &str = "Some of this country's building damage has an unsupported cause; whether it was aircraft bombing is not known";
pub const UNATTRIBUTED_TAKEN: &str = "Some bombing damage had no resolved victim";
pub const UNATTRIBUTED_DEALT: &str = "Some bombing damage had no recorded attacker";
pub const BUILDING_UNSPELLED: &str = "Building type is not spelled by the recorded lexical dictionary";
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
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("This text is blank in the recording")), TextValue::Known)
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
            Some(why) => Value::partial(fixed, reason(why), Bound::AtLeast),
            None => Value::known(fixed),
        },
        Err(_) => Value::NotRecorded(reason(DAMAGE_OUT_OF_RANGE)),
    }
}

pub use dataset::definitions::{state_name, state_template_name};

const BUILDING_KEY: u8 = 0;
const STATE_KEY: u8 = 1;
const UNSPELLED_KEY: u8 = 2;
const NONE_KEY: u8 = 3;
const UNRECORDED_STATE: &str = "The bombed state was not recorded.";

fn building_key(token: Option<&str>, ordinal: usize) -> NameKey {
    let paint = u64::try_from(ordinal % 10).unwrap_or(0);
    NameKey::List(vec![NameKey::Code(BUILDING_KEY), token.map_or(NameKey::Code(UNSPELLED_KEY), |token| NameKey::Spelling(Arc::from(token))), NameKey::Id(paint)])
}

fn building_text(names: &Names, definitions: &Definitions, token: Option<&str>) -> TextValue {
    let Some(token) = token else { return TextValue::NotRecorded(reason(BUILDING_UNSPELLED)) };
    match definitions.building(token) {
        Ok(Some(building)) => names.text(&building.name_key),
        _ => names.text(token),
    }
}

struct StatePlace<'a> {
    state: u32,
    custom: Option<&'a [u8]>,
    owner: Option<&'a [u8]>,
    unread: Option<&'a str>,
}

fn bytes_or_none(bytes: Option<&[u8]>) -> NameKey {
    bytes.map_or(NameKey::Code(NONE_KEY), |bytes| NameKey::Bytes(Arc::from(bytes)))
}

impl StatePlace<'_> {
    fn key(&self) -> NameKey {
        NameKey::List(vec![
            NameKey::Code(STATE_KEY),
            NameKey::Id(u64::from(self.state)),
            bytes_or_none(self.custom),
            bytes_or_none(self.owner),
            self.unread.map_or(NameKey::Code(NONE_KEY), |why| NameKey::Recorded(Arc::from(why))),
        ])
    }

    fn text(&self, names: &Names, definitions: &Definitions, template: impl FnOnce(u32) -> TextValue) -> TextValue {
        if self.state == 0 {
            return TextValue::NotRecorded(reason(UNRECORDED_STATE));
        }
        if self.custom.is_some_and(|n| !n.is_empty()) || self.owner.is_some_and(|n| !n.is_empty()) {
            return state_name(self.state, self.custom, self.owner, names, definitions);
        }
        match (template(self.state), self.unread) {
            (TextValue::Known(name), Some(_)) => partial_text(name.as_str(), "A custom name the state may carry is not known"),
            (other, _) => other,
        }
    }
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let (names, definitions) = (&facts.names, &facts.definitions);
    match key?.list() {
        [NameKey::Code(BUILDING_KEY), token, NameKey::Id(paint)] => {
            let paint = Paint::Series(u8::try_from(*paint).ok()?);
            Some(Named::Cells(vec![Cell::Text(building_text(names, definitions, token.text())), Cell::Paint(paint), Cell::Empty]))
        }
        [NameKey::Code(STATE_KEY), NameKey::Id(state), custom, owner, unread] => {
            let place = StatePlace { state: u32::try_from(*state).ok()?, custom: custom.bytes_of(), owner: owner.bytes_of(), unread: unread.text() };
            Some(Named::Cells(vec![Cell::Text(place.text(names, definitions, |state| state_template_name(state, names, definitions))), Cell::Empty, Cell::Empty]))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RowId {
    Whole(u32),
    Building(u32, u32),
    State(u32, u32, u32),
}

impl StateKey for RowId {
    fn put(self, w: &mut Writer) {
        match self {
            RowId::Whole(slot) => {
                w.u8(0);
                slot.put(w);
            }
            RowId::Building(slot, building) => {
                w.u8(1);
                (slot, building).put(w);
            }
            RowId::State(slot, building, state) => {
                w.u8(2);
                (slot, building, state).put(w);
            }
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => RowId::Whole(<u32 as StateKey>::take(r)?),
            1 => {
                let (slot, building) = <(u32, u32) as StateKey>::take(r)?;
                RowId::Building(slot, building)
            }
            2 => {
                let (slot, building, state) = <(u32, u32, u32) as StateKey>::take(r)?;
                RowId::State(slot, building, state)
            }
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
    damage: Kept<u32, CountryDamage>,
    tokens: Kept<u32, String>,
    emitted: Kept<u32, Vec<RowId>>,
    seen_observed: bool,
    uncounted: Uncounted,
    missed: Option<String>,
    unattributed: bool,
    unsupported_all: bool,
    unsupported_slots: Kept<u32, ()>,
    seen_holders: u64,
    refused: bool,
    told: Scalars,
    keyed: Keyed,
}

const SCALARS: u8 = handover::OWN;
const DAMAGE: u8 = handover::OWN + 1;
const TOKENS: u8 = handover::OWN + 2;
const EMITTED: u8 = handover::OWN + 3;
const UNSUPPORTED: u8 = handover::OWN + 4;
const UNCOUNTED: u8 = handover::OWN + 5;

fn put_damage(damage: &CountryDamage, w: &mut Writer) {
    let buildings: Vec<(u32, &BTreeMap<u32, i128>)> = damage.by_building.iter().map(|(&building, states)| (building, states)).collect();
    w.list(&buildings, |w, &(building, states)| {
        building.put(w);
        let states: Vec<(u32, i128)> = states.iter().map(|(&state, &amount)| (state, amount)).collect();
        w.list(&states, |w, &(state, amount)| {
            state.put(w);
            w.i128(amount);
        });
    });
}

fn damage_of(r: &mut Reader<'_>) -> Result<CountryDamage, CodecError> {
    let buildings = r.list(|r| {
        let building = <u32 as StateKey>::take(r)?;
        let states = r.list(|r| Ok((<u32 as StateKey>::take(r)?, r.i128()?)))?;
        Ok((building, states.into_iter().collect::<BTreeMap<u32, i128>>()))
    })?;
    Ok(CountryDamage { by_building: buildings.into_iter().collect() })
}

fn put_token(token: &String, w: &mut Writer) {
    w.str(token);
}

fn token_of(r: &mut Reader<'_>) -> Result<String, CodecError> {
    Ok(r.str()?.to_string())
}

fn put_ids(ids: &Vec<RowId>, w: &mut Writer) {
    w.list(ids, |w, &id| id.put(w));
}

fn ids_of(r: &mut Reader<'_>) -> Result<Vec<RowId>, CodecError> {
    r.list(<RowId as StateKey>::take)
}

fn put_unit(_: &(), _: &mut Writer) {}

fn unit_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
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
            damage: Kept::new(),
            tokens: Kept::new(),
            emitted: Kept::new(),
            seen_observed: false,
            uncounted: Uncounted::new(),
            missed: None,
            unattributed: false,
            unsupported_all: false,
            unsupported_slots: Kept::new(),
            seen_holders: u64::MAX,
            refused: false,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.bool(self.seen_observed);
            w.bool(self.unattributed);
            w.bool(self.unsupported_all);
            w.bool(self.refused);
        })
    }

    fn prune(&mut self) {
        let shown: HashSet<&str> = self.shown.shown().table.rows().iter().map(|row| row.key.as_str()).collect();
        self.keyed.retain(|row| shown.contains(row));
    }

    fn settle_kept(&mut self) {
        self.damage.settle();
        self.tokens.settle();
        self.emitted.settle();
        self.unsupported_slots.settle();
        self.uncounted.settle();
        self.keyed.settle();
    }

    fn note(&mut self, noted: bool) {
        if noted {
            self.missed = self.uncounted.reason();
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.emitted.clear();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
        self.keyed.clear();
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
        let mut reasons: Vec<&str> = Vec::new();
        if let Some(missed) = &self.missed {
            reasons.push(missed);
        }
        if self.unsupported_all || self.unsupported_slots.contains_key(&slot) {
            reasons.push(UNSUPPORTED_CAUSE);
        }
        if self.unattributed {
            reasons.push(if self.dealt { UNATTRIBUTED_DEALT } else { UNATTRIBUTED_TAKEN });
        }
        (!reasons.is_empty()).then(|| reasons.join("; "))
    }

    fn resolve_state_name(&mut self, states: &In<'_>, state: u32) -> (TextValue, NameKey) {
        let read = state != 0 && states.complete();
        let refusal = (state != 0 && !states.complete()).then(|| states.refusal());
        let row = read.then(|| states.find(u128::from(state))).flatten();
        let missing = (read && row.is_none()).then(|| format!("Not in this recording: state {state} at this hour"));
        let place = StatePlace {
            state,
            custom: row.and_then(|slot| states.text(self.fields.custom_name, slot)),
            owner: row.and_then(|slot| states.text(self.fields.owner_name, slot)),
            unread: refusal.as_deref().or(missing.as_deref()),
        };
        let (names, definitions, memo) = (&self.names, &self.definitions, &mut self.state_names);
        let text = place.text(names, definitions, |state| memo.entry(state).or_insert_with(|| state_template_name(state, names, definitions)).clone());
        (text, place.key())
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
        let mut spelled: Vec<(u32, BTreeMap<u32, i128>)> = Vec::new();
        for (&building, by_state) in self.damage.get(&slot).map(|damage| &damage.by_building).into_iter().flatten() {
            let token = self.tokens.get(&building);
            let same = spelled.iter().position(|(held, _)| token.is_some() && self.tokens.get(held) == token);
            let states = match same {
                Some(at) => &mut spelled[at].1,
                None => {
                    spelled.push((building, BTreeMap::new()));
                    &mut spelled.last_mut().expect("just pushed").1
                }
            };
            for (&state, &amount) in by_state {
                let held = states.entry(state).or_default();
                *held = held.saturating_add(amount);
            }
        }
        let buildings: Vec<(u32, i128, Vec<(u32, i128)>)> = spelled
            .into_iter()
            .filter_map(|(building, by_state)| {
                let states: Vec<(u32, i128)> = by_state.into_iter().filter(|&(_, amount)| amount != 0).collect();
                let sum: i128 = states.iter().map(|&(_, a)| a).fold(0, i128::saturating_add);
                (sum != 0).then_some((building, sum, states))
            })
            .collect();

        let total = self.damage.get(&slot).map_or(0, CountryDamage::total);
        let (whole_value, whole_comp) = if buildings.is_empty() {
            match partial.as_deref() {
                Some(why) => (fixed7(0, Some(why)), Some(known_text(why))),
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
            let token = self.tokens.get(&building_id).map(String::as_str);
            let part_key = token.map_or_else(|| format!("building:{building_id}"), |token| format!("building:{token}"));
            let building_name = building_text(&self.names, &self.definitions, token);
            let building_named = building_key(token, ordinal);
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
            self.keyed.set(&b_row.key(), building_named);
            self.shown.set(b_id, b_row.key(), b_row.cells());
            next_ids.push(b_id);

            for (state_id, state_sum) in state_rows {
                let s_key = format!("state:{state_id}");
                let (s_name, s_named) = self.resolve_state_name(states, state_id);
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
                self.keyed.set(&s_row.key(), s_named);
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
        if self.emitted.get(&slot) != Some(&next_ids) {
            self.emitted.insert(slot, next_ids);
        }
    }
}

impl Fold for Bombing {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.seen_holders = u64::MAX;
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
            .cloned()
            .or_else(|| (!links.complete()).then(|| links.refused("Countries are")))
            .or_else(|| (!bombing.complete()).then(|| bombing.refused("Bombing damage is")));
        if let Some(why) = refusal {
            if self.seen_observed && !self.uncounted.paused_at_a_taken_up_load(at.hour) {
                let noted = self.uncounted.missed(at.hour);
                self.note(noted);
            }
            if !self.refused || bombing.moved || links.moved || holders_in.moved {
                self.refuse(&why);
            }
            return;
        }

        let back = self.refused;
        let mut all = back || held.renamed() || held.whole();
        if back {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.seen_observed = true;

        let holders_changed = holding.version() != self.seen_holders;
        self.seen_holders = holding.version();
        let mut dirty: BTreeSet<u32> = held.changed().iter().copied().collect();
        let mut respelled: BTreeSet<u32> = BTreeSet::new();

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
                    if self.spell(&lexical, building) {
                        respelled.insert(building);
                    }
                    match self.resolve_slot(&links, held, raw_country) {
                        Some(slot) => {
                            self.damage.get_or_insert_with(slot, CountryDamage::default).add(building, state, i128::from(amount));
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
                            if !self.unsupported_slots.contains_key(&slot) {
                                self.unsupported_slots.insert(slot, ());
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

        if lexical.complete() && (back || lexical.whole || lexical.moved || !lexical.quiet()) {
            let building_ids: BTreeSet<u32> = self.damage.iter().flat_map(|(_, d)| d.by_building.keys().copied()).collect();
            for building_id in building_ids {
                if self.spell(&lexical, building_id) {
                    respelled.insert(building_id);
                }
            }
        }

        if !respelled.is_empty() {
            dirty.extend(self.damage.iter().filter(|(_, damage)| damage.by_building.keys().any(|building| respelled.contains(building))).map(|(&slot, _)| slot));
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

    fn gap_at(&mut self, hour: i32, why: &str) {
        if self.seen_observed {
            let noted = self.uncounted.gap(hour);
            self.note(noted);
        }
        self.gap(why);
    }

    fn gap(&mut self, why: &str) {
        self.seen_holders = u64::MAX;
        self.refuse(why);
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.uncounted.joined(seam);
        if self.seen_observed {
            for hour in seam.last.saturating_add(1)..seam.first {
                let noted = self.uncounted.gap(hour);
                self.note(noted);
            }
        }
        self.seen_holders = u64::MAX;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let taken = self.shown.take(out);
        self.prune();
        self.settle_kept();
        taken
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        let taken = self.shown.take_changed(out);
        self.prune();
        self.settle_kept();
        taken
    }


    fn settle(&mut self) -> bool {

        let settled = self.shown.settle();
        self.prune();
        self.settle_kept();
        settled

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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out)
            && self.damage.export(DAMAGE, out, put_damage)
            && self.tokens.export(TOKENS, out, put_token)
            && self.emitted.export(EMITTED, out, put_ids)
            && self.unsupported_slots.export(UNSUPPORTED, out, put_unit)
            && self.uncounted.export(UNCOUNTED, out)
            && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, DAMAGE, TOKENS, EMITTED, UNSUPPORTED, UNCOUNTED, UNCOUNTED + 1, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the bombing damage's loose fields are not one record".to_owned());
        };
        let flags = handover::read("bombing damage's fields", bytes, |r| Ok([r.bool()?, r.bool()?, r.bool()?, r.bool()?]))?;
        [self.seen_observed, self.unattributed, self.unsupported_all, self.refused] = flags;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.damage.import(DAMAGE, records, damage_of)?;
        self.tokens.import(TOKENS, records, token_of)?;
        self.emitted.import(EMITTED, records, ids_of)?;
        self.unsupported_slots.import(UNSUPPORTED, records, unit_of)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.missed = self.uncounted.reason();
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let damage = self.damage.changed(DAMAGE, out, put_damage);
        let tokens = self.tokens.changed(TOKENS, out, put_token);
        let emitted = self.emitted.changed(EMITTED, out, put_ids);
        let unsupported = self.unsupported_slots.changed(UNSUPPORTED, out, put_unit);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        let keyed = self.keyed.changed(out);
        scalars && shown && damage && tokens && emitted && unsupported && uncounted && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
