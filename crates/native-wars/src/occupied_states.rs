use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, Text, TextValue, Value};

const fn percent(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, meaning).label(label).unit("%").decimals(5)
}

pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The state's name: the custom name the game stored for it, else the name its owner gave it, else the localised template name from the recording's state definitions; otherwise shown by its recorded id, marked as partial with why");
pub const OWNER: ColumnSpec = ColumnSpec::new("owner", CellKind::Text, "The name of the country that owns the state at the hour, from the recording's own content and identities").label("Owner");
pub const OWNER_ART: ColumnSpec = ColumnSpec::new("owner-art", CellKind::Art, "The owner's recorded flag chain at the hour");
pub const RESISTANCE: ColumnSpec = percent("resistance", "Resistance", "The state's resistance in percent; the recording holds hundred-thousandths of a percent");
pub const COMPLIANCE: ColumnSpec = percent("compliance", "Compliance", "The state's compliance in percent; the recording holds hundred-thousandths of a percent");
pub const OCCUPIER: ColumnSpec = ColumnSpec::new("occupier", CellKind::Text, "The name of the country that controls the state at the hour, from the recording's own content and identities").label("Occupier");
pub const OCCUPIER_ART: ColumnSpec = ColumnSpec::new("occupier-art", CellKind::Art, "The occupier's recorded flag chain at the hour");

pub static OCCUPIED_STATES: Descriptor = Descriptor {
    name: "wars.occupied-states",
    version: 2,
    title: "Occupied states",
    shape: Shape::Table,
    key: "The state's recorded id (state#id); one row for every state whose resistance is active against an occupied country at the hour",
    columns: &[NAME, OWNER, OWNER_ART, RESISTANCE, COMPLIANCE, OCCUPIER, OCCUPIER_ART],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An owner or occupier the recording cannot name is not recorded with why (no country link, no holder, or who holds each tag not known); a state without recorded custom_name or owner_name resolves through the recording's state definitions and names, showing State <id> as partial with why when missing; a state that States does not hold is not shown and is counted, and the table says so; the hour is refused, naming why, while StateResistance, States or CountryLinks is not complete",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &OCCUPIED_STATES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::StateResistance, columns: &["country", "level", "compliance", "active"], keyed: true },
        Input { table: TableId::States, columns: &["owner", "controller", "custom_name", "owner_name"], keyed: true },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(OccupiedStates::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const RESISTANCE_AT: usize = 2;
const STATES_AT: usize = 3;
const LINKS_AT: usize = 4;
const NOT_TEXT: &str = "The state's recorded name is not text";
const UNSCALED: &str = "The recorded figure does not fit a number the table can show";

pub fn occupied(country: Option<i64>, active: Option<i64>) -> bool {
    active.is_some_and(|active| active != 0) && country.is_some_and(|country| i32::try_from(country).is_ok_and(|country| country > 0))
}

fn partial_state_name(state: u32, why: &str) -> TextValue {
    match Text::new(format!("State {state}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

pub fn state_template_name(state: u32, names: &Names, definitions: &Definitions) -> TextValue {
    match definitions.state(state) {
        Ok(Some(def)) => match def.name_key {
            Ok(key) => match names.text(&key) {
                TextValue::Known(text) => TextValue::Known(text),
                TextValue::Partial { reason, .. }
                | TextValue::NotRecorded(reason)
                | TextValue::NotApplicable(reason)
                | TextValue::Pending(reason) => partial_state_name(state, reason.as_str()),
            },
            Err(why) => partial_state_name(state, &why),
        },
        Ok(None) => partial_state_name(state, &format!("State {state} is absent from the recording's content definitions")),
        Err(why) => partial_state_name(state, &why),
    }
}

pub fn state_name(state: u32, custom: Option<&[u8]>, owner: Option<&[u8]>, names: &Names, definitions: &Definitions) -> TextValue {
    match [custom, owner].into_iter().flatten().find(|name| !name.is_empty()) {
        Some(name) => std::str::from_utf8(name).ok().and_then(|name| Text::new(name).ok()).map_or_else(|| partial_state_name(state, NOT_TEXT), TextValue::Known),
        None => state_template_name(state, names, definitions),
    }
}

pub fn percent_cell(raw: Option<i64>, missing: &str) -> Cell {
    Cell::Value(match raw {
        Some(raw) => Fixed::new(i128::from(raw), RESISTANCE.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        None => Value::NotRecorded(reason(missing)),
    })
}

pub fn unplaced(count: usize) -> Population {
    let refused = match count {
        0 => None,
        1 => Some(reason("1 occupied state is not shown: States holds no row for it at this hour")),
        n => Some(reason(&format!("{n} occupied states are not shown: States holds no row for them at this hour"))),
    };
    Population { refused, unplaced: 0, breakdown: None }
}

#[derive(Clone, Copy)]
struct Fields {
    country: usize,
    level: usize,
    compliance: usize,
    active: usize,
    owner: usize,
    controller: usize,
    custom: usize,
    named: usize,
    canonical: usize,
}

pub struct OccupiedStates {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    state_names: HashMap<u32, TextValue>,
    shown: Shown<u32>,
    fields: Fields,
    unplaced: BTreeSet<u32>,
    unheld: Option<String>,
    refused: bool,
}

impl Default for OccupiedStates {
    fn default() -> Self {
        Self::new(Arc::new(Names::default()), Arc::new(Definitions::default()))
    }
}

impl OccupiedStates {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let columns = OCCUPIED_STATES.columns.iter().map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Percent2),
            _ => Column::new(c.key, c.label),
        });
        let (resistance, states) = (TableId::StateResistance, TableId::States);
        let fields = Fields {
            country: fold::column(resistance, "country"),
            level: fold::column(resistance, "level"),
            compliance: fold::column(resistance, "compliance"),
            active: fold::column(resistance, "active"),
            owner: fold::column(states, "owner"),
            controller: fold::column(states, "controller"),
            custom: fold::column(states, "custom_name"),
            named: fold::column(states, "owner_name"),
            canonical: fold::column(TableId::CountryLinks, "canonical_slot"),
        };
        Self {
            names,
            definitions,
            state_names: HashMap::new(),
            shown: Shown::new(columns.collect()),
            fields,
            unplaced: BTreeSet::new(),
            unheld: None,
            refused: false,
        }
    }

    fn resolve_state_name(&mut self, state: u32, custom: Option<&[u8]>, owner: Option<&[u8]>) -> TextValue {
        if custom.is_some_and(|name| !name.is_empty()) || owner.is_some_and(|name| !name.is_empty()) {
            return state_name(state, custom, owner, &self.names, &self.definitions);
        }
        if let Some(cached) = self.state_names.get(&state) {
            return cached.clone();
        }
        let resolved = state_template_name(state, &self.names, &self.definitions);
        self.state_names.insert(state, resolved.clone());
        resolved
    }

    fn who(&self, raw: Option<i64>, links: &In<'_>, held: &Holders, role: &str) -> [Cell; 2] {
        let missing = |why: &str| [Cell::Text(TextValue::NotRecorded(reason(why))), Cell::Empty];
        if let Some(why) = &self.unheld {
            return missing(why);
        }
        let link = raw.filter(|&raw| raw != 0).and_then(|raw| links.find(u128::try_from(raw).ok()?));
        let Some(slot) = link.and_then(|row| links.number(self.fields.canonical, row)).and_then(|slot| u32::try_from(slot).ok()) else {
            return missing(&format!("The {role} names no recorded country link"));
        };
        match held.country(slot) {
            Some(country) => [country.cells[0].clone(), country.cells[2].clone()],
            None => missing(&format!("No country holds the {role}'s slot at this hour")),
        }
    }

    fn row(&mut self, state: u32, resistance: &In<'_>, states: &In<'_>, links: &In<'_>, held: &Holders) {
        let f = self.fields;
        let at = resistance.find(u128::from(state)).filter(|&row| occupied(resistance.number(f.country, row), resistance.number(f.active, row)));
        let Some(row) = at else {
            self.unplaced.remove(&state);
            self.shown.remove(state);
            return;
        };
        let Some(place) = states.find(u128::from(state)) else {
            self.unplaced.insert(state);
            self.shown.remove(state);
            return;
        };
        self.unplaced.remove(&state);
        let (owner, controller) = (states.number(f.owner, place), states.number(f.controller, place));
        let name = self.resolve_state_name(state, states.text(f.custom, place), states.text(f.named, place));
        let (level, compliance) = (resistance.number(f.level, row), resistance.number(f.compliance, row));
        let [owner_name, owner_art] = self.who(owner, links, held, "owner");
        let [occupier_name, occupier_art] = self.who(controller, links, held, "occupier");
        let cells = vec![
            Cell::Text(name),
            owner_name,
            owner_art,
            percent_cell(level, "The state's resistance was not recorded at this hour"),
            percent_cell(compliance, "The state's compliance was not recorded at this hour"),
            occupier_name,
            occupier_art,
        ];
        self.shown.set(state, RowKey::new(format!("state#{state}")), cells);
    }

    fn refuse(&mut self, why: &str) {
        self.unplaced.clear();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

fn changed(table: &In<'_>, into: &mut BTreeSet<u32>) {
    into.extend(table.deleted().iter().map(|&(_, key)| key as u32));
    into.extend(table.touched().into_iter().map(|(_, key)| key as u32));
}

impl Fold for OccupiedStates {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (resistance, states, links) = (at.input(RESISTANCE_AT), at.input(STATES_AT), at.input(LINKS_AT));
        let inputs = [(&resistance, TableId::StateResistance), (&states, TableId::States), (&links, TableId::CountryLinks)];
        if let Some((table, id)) = inputs.iter().find(|(table, _)| !table.complete()) {
            if !self.refused || inputs.iter().any(|(table, _)| table.moved) {
                self.refuse(&format!("Occupied states are not known at this hour: {}", table.refusal(*id)));
            }
            return;
        }
        let unheld = held.holding().refused().map(str::to_owned);
        let mut all = self.refused || unheld != self.unheld || held.whole() || held.renamed() || !held.changed().is_empty();
        all |= inputs.iter().any(|(table, _)| table.whole || table.moved) || !links.quiet();
        self.unheld = unheld;
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        if all {
            ids.extend(resistance.rows().into_iter().map(|(_, key)| key as u32));
            ids.extend(self.shown.ids());
            ids.extend(self.unplaced.iter().copied());
        } else {
            changed(&resistance, &mut ids);
            changed(&states, &mut ids);
        }
        let before = self.unplaced.len();
        for state in ids {
            self.row(state, &resistance, &states, &links, held);
        }
        if all || before != self.unplaced.len() {
            self.shown.populate(unplaced(self.unplaced.len()));
        }
    }

    fn gap(&mut self, why: &str) {
        self.unheld = None;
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
