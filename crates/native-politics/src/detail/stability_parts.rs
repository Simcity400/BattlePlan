use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holder, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

use crate::stability_names::{self as naming, Country, Key};

pub const DECIMALS: u32 = 5;
pub const SCALE: i128 = 10_i128.pow(DECIMALS);

pub const MEASURE: &str = "measure";
pub const KIND: &str = "kind";
pub const PART: &str = "part";
pub const VALUE: &str = "value";

pub const LINE: i64 = 0;
pub const TERM: i64 = 1;
pub const REMAINDER: i64 = 2;
pub const CLAMP: i64 = 3;
pub const TOTAL: i64 = 4;

pub const UNRECORDED: &str = "The measure's terms were not recorded at this read, so its parts are not known";
pub const NO_KEY: &str = "StabilityPartKeys holds no entry for this part";
const OUT_OF_RANGE: &str = "The recorded part is out of range";
const UNHELD: &str = "Some stability parts belong to a country that holds no tag at this hour; they are left out";

pub static STABILITY_PARTS: Descriptor = Descriptor {
    name: "politics.stability-parts",
    version: 1,
    title: "What makes up a country's stability and war support at the hour",
    shape: Shape::Table,
    key: "<slot>/<measure>/<part>: measure 0 stability, 1 war support; part the source's id (term:<term>, line:<kind>:<identity>:<id>:<secondary>[:<script>:<saved>], unpaired:<text>, unpaired-refused:<bytes>, remainder, clamp, total); parts of one source are summed",
    columns: &[
        ColumnSpec::new(NAME.key, CellKind::Text, "The part's name by the old app's rule: a line through the recording's content and localisation (a key with no entry shows itself), a term by its label, the clamp and remainder by theirs").label("Source"),
        ColumnSpec::new(MEASURE, CellKind::Value, "0 stability; 1 war support").label("Measure"),
        ColumnSpec::new(KIND, CellKind::Value, "0 line; 1 formula term; 2 remainder of the modifier total; 3 clamp; 4 the displayed total").label("Kind"),
        ColumnSpec::new(PART, CellKind::Text, "The source's id, as the row key names it").label("Part"),
        ColumnSpec::new(VALUE, CellKind::Value, "StabilityParts.value over 100,000: the part's effect, or the displayed value on the total row; not recorded where the measure's terms were not").label("Effect"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, StabilityParts or StabilityPartKeys is not complete; a measure whose terms were not recorded has only its total, not recorded; a part with no key entry keeps its reason; rows of a country no tag holds are left out and counted",
};

const PARTS_IN: usize = HOLDER_TABLES.len();
const KEYS_IN: usize = PARTS_IN + 1;
const APPEARANCE_IN: usize = PARTS_IN + 2;
const KEY_FIELDS: [&str; 6] = ["kind", "identity", "identity_id", "secondary", "script", "saved"];
const APPEARANCE_FIELDS: [&str; 3] = ["cosmetic_tag", "name_tag", "original_tag"];

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::StabilityParts, columns: &["value"], keyed: false },
    Input { table: TableId::StabilityPartKeys, columns: &KEY_FIELDS, keyed: false },
    Input { table: TableId::CountryAppearance, columns: &APPEARANCE_FIELDS, keyed: false },
];

pub static QUERY: Dataset = Dataset {
    descriptor: &STABILITY_PARTS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(StabilityParts::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, QUERY.inputs),
};

pub fn row_key(slot: u32, measure: u8, part: &str) -> RowKey {
    RowKey::new(format!("{slot}/{measure}/{part}"))
}

pub fn prefix(slot: u32, measure: u8) -> String {
    format!("{slot}/{measure}/")
}

pub fn kind_of(key_kind: u8) -> i64 {
    match key_kind {
        naming::TERM => TERM,
        naming::REMAINDER => REMAINDER,
        naming::CLAMP => CLAMP,
        naming::TOTAL => TOTAL,
        _ => LINE,
    }
}

fn whole(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::integer(i128::from(n))))
}

fn effect(raw: Option<i64>, why: &str) -> Value {
    match raw {
        Some(raw) => Fixed::from_ratio(i128::from(raw), SCALE).map_or_else(|| Value::NotRecorded(reason(OUT_OF_RANGE)), Value::known),
        None => Value::NotRecorded(reason(why)),
    }
}

struct Fields {
    value: usize,
    key: [usize; 6],
    appearance: [usize; 3],
}

struct Part {
    measure: u8,
    kind: i64,
    id: String,
    name: TextValue,
    raw: Option<i64>,
    why: &'static str,
}

pub struct StabilityParts {
    shown: Shown<(u32, u128)>,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    fields: Fields,
    refused: Option<String>,
}

fn utf8(bytes: Option<&[u8]>) -> String {
    bytes.and_then(|bytes| std::str::from_utf8(bytes).ok()).unwrap_or_default().to_owned()
}

fn appearance(rows: &In<'_>, fields: [usize; 3], id: u32, tag: &str) -> Result<(String, String, String), String> {
    if !rows.complete() {
        return Err(rows.refusal(TableId::CountryAppearance));
    }
    let Some(row) = rows.find(u128::from(id)) else { return Ok((String::new(), String::new(), tag.to_owned())) };
    let original = rows.opaque::<Option<Vec<u8>>>(fields[2], row).and_then(Result::ok).flatten().and_then(|bytes| String::from_utf8(bytes).ok()).filter(|text| !text.is_empty()).unwrap_or_else(|| tag.to_owned());
    Ok((utf8(rows.text(fields[0], row)), utf8(rows.text(fields[1], row)), original))
}

impl StabilityParts {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let c = fold::column;
        Self {
            shown: Shown::new(STABILITY_PARTS.columns.iter().map(|spec| Column::new(spec.key, spec.label)).collect()),
            names,
            definitions,
            fields: Fields { value: c(TableId::StabilityParts, "value"), key: KEY_FIELDS.map(|f| c(TableId::StabilityPartKeys, f)), appearance: APPEARANCE_FIELDS.map(|f| c(TableId::CountryAppearance, f)) },
            refused: None,
        }
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn part(&self, keys: &In<'_>, handle: u32, measure: u8, raw: Option<i64>, country: &Country<'_>) -> Part {
        let Some(row) = keys.find(u128::from(handle)) else {
            return Part { measure, kind: LINE, id: format!("part:{handle}"), name: TextValue::NotRecorded(reason(NO_KEY)), raw, why: UNRECORDED };
        };
        let f = &self.fields.key;
        let recorded = |at: usize| keys.recorded(f[at], row).then(|| keys.text(f[at], row).unwrap_or_default());
        let key = Key {
            kind: keys.number(f[0], row).and_then(|kind| u8::try_from(kind).ok()).unwrap_or(naming::UNPAIRED),
            identity: keys.text(f[1], row).unwrap_or_default(),
            identity_id: keys.number(f[2], row).and_then(|id| u32::try_from(id).ok()).unwrap_or(0),
            secondary: keys.number(f[3], row).unwrap_or(0),
            script: recorded(4),
            saved: recorded(5),
        };
        Part { measure, kind: kind_of(key.kind), id: naming::part_id(&key), name: naming::part_name(&self.names, &self.definitions, measure, &key, country), raw, why: UNRECORDED }
    }

    fn cells(part: &Part) -> Vec<Cell> {
        let mut cells = vec![Cell::Empty; STABILITY_PARTS.columns.len()];
        cells[0] = Cell::Text(part.name.clone());
        cells[1] = whole(i64::from(part.measure));
        cells[2] = whole(part.kind);
        cells[3] = Cell::Text(Text::new(part.id.as_str()).map_or_else(|_| TextValue::NotRecorded(reason(NO_KEY)), TextValue::Known));
        cells[4] = Cell::Value(effect(part.raw, part.why));
        cells
    }
}

impl Fold for StabilityParts {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (parts, keys, looks) = (at.input(PARTS_IN), at.input(KEYS_IN), at.input(APPEARANCE_IN));
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!parts.complete()).then(|| parts.refusal(TableId::StabilityParts)))
            .or_else(|| (!keys.complete()).then(|| keys.refusal(TableId::StabilityPartKeys)));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        self.refused = None;
        self.shown.refuse(None);
        let mut merged: BTreeMap<(u32, u8, String), Part> = BTreeMap::new();
        let mut unheld = 0_u32;
        for (row, key) in parts.rows() {
            let (id, measure, handle) = ((key >> 40) as u32, (key >> 32) as u8, key as u32);
            let slots: Vec<u32> = holding.slots_of_id(id).filter(|&slot| holding.held(slot)).collect();
            if slots.is_empty() {
                unheld += 1;
                continue;
            }
            let raw = parts.recorded(self.fields.value, row).then(|| parts.number(self.fields.value, row)).flatten();
            for slot in slots {
                let tag = match holding.holder(slot) {
                    Some(Holder::One { tag, .. }) => tag.to_owned(),
                    _ => String::new(),
                };
                let country = Country { tag: &tag, slot, appearance: appearance(&looks, self.fields.appearance, id, &tag) };
                let part = self.part(&keys, handle, measure, raw, &country);
                match merged.entry((slot, measure, part.id.clone())) {
                    std::collections::btree_map::Entry::Occupied(mut held) => {
                        let held = held.get_mut();
                        held.raw = held.raw.zip(part.raw).map(|(a, b)| a.wrapping_add(b));
                    }
                    std::collections::btree_map::Entry::Vacant(free) => {
                        free.insert(part);
                    }
                }
            }
        }
        let mut rows: BTreeMap<(u32, u128), (RowKey, Vec<Cell>)> = BTreeMap::new();
        for (position, ((slot, measure, id), part)) in (0_u128..).zip(&merged) {
            rows.insert((*slot, u128::from(*measure) << 64 | position), (row_key(*slot, *measure, id), Self::cells(part)));
        }
        let gone: Vec<(u32, u128)> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
        let refused = (unheld > 0).then(|| reason(UNHELD)).or_else(|| (!looks.complete()).then(|| reason(&looks.refusal(TableId::CountryAppearance)))).or_else(|| holding.unresolved().map(|why| reason(&why)));
        self.shown.populate(Population { refused, unplaced: unheld, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.refused = None;
        self.refuse(why.to_owned());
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
