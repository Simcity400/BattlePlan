use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::art::{EquipmentIcon, equipment, equipment_type};
use dataset::banked::Banked;
use dataset::categories::{self, Category};
use dataset::fold::{self, Dataset, Facts, Fold, Hour, In, Input, Seed, Stored};
use dataset::handover;
use dataset::keyed::{Keyed, NameKey, Named, Spelled};
use dataset::rows::reason;
use dataset::uncounted::Uncounted;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::{ProducedValueRow, ProductionTypeTotalRow, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, TextValue, Value};

use crate::organisations::{known_text, spell_token, stirred};
use crate::produced::{REFITS, UNIT_SCALE};

pub const TOKEN: ColumnSpec = ColumnSpec::new("token", CellKind::Text, "The recorded token of the equipment type's name, as decimal text; the part of production.produced's series keys that names the type").label("Type");
pub const UNITS: ColumnSpec = ColumnSpec::new(
    "units",
    CellKind::Value,
    "Units of the type delivered since the branch began, across loads, every country together (sum of ProducedValues.units or units_without_refits over the countries and the runs of the branch), five decimals",
)
.label("Units Delivered")
.decimals(5);

const COLUMNS: [ColumnSpec; 9] = [TOKEN, NAME, ART, categories::FACTORY, categories::CATEGORY, categories::CATEGORY_ART, categories::CATEGORY_KEY, crate::detail::produced::TYPE_KEY, UNITS];

const LOOKED: usize = 7;

pub static TYPES: Descriptor = Descriptor {
    name: "production.produced-types",
    version: 5,
    title: "Equipment types produced",
    shape: Shape::Table,
    key: "t#token: one row for every equipment type some country has a non-zero production total of in the branch (ProducedValues units or IC, refits counted)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[REFITS],
    missing: "The hour is refused, naming the table, while ProducedValues is not complete; a type's units are not recorded with the recorded reason when some country's total of it is not recorded, in this run or one before a load; names come from the token's spelling in LexicalTokens, kept across loads, and the recording's localisation, the token's own spelling where the localisation has no entry. The recorder counts ProducedValues from zero at each run; a carried join hands this fold the branch's totals so far and they are added to the new run's, at least, naming the hours, when the join missed hours or the run's first hour",
};

const FIELDS: [&str; 6] = ["units", "units_reason", "units_without_refits", "units_without_refits_reason", "ic", "ic_reason"];

const VALUES: usize = 0;
const LEXICAL: usize = 1;

const INPUTS: [Input; 2] = [Input { table: TableId::ProducedValues, columns: &FIELDS, keyed: false }, Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true }];

pub static DATASET: Dataset = Dataset {
    descriptor: &TYPES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |instance, facts| Box::new(ProducedTypes::new(instance.params.get(REFITS.name) == Some("with"), Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

const TYPE_NOT_RECORDED: &str = "Equipment Type Not Recorded";
pub const MISSED_AT_LOAD: &str = crate::produced::MISSED_AT_LOAD;
const UNITS_NOT_RECORDED: &str = "Some country's units of this type were not recorded";
const NO_TYPE: u8 = 2;

const COUNTS: usize = 4;
const UNITS_AT: usize = 0;
const MISSING_AT: usize = 1;
const ALL_UNITS_AT: usize = 2;
const IC_AT: usize = 3;

const SCALARS: u8 = handover::OWN;
const BANK: u8 = handover::OWN + 1;
const UNCOUNTED: u8 = BANK + Banked::<(u32, u32), COUNTS>::PARTS;

pub struct ProducedTypes {
    names: Arc<Names>,
    definitions: Arc<dataset::definitions::Definitions>,
    shown: Shown<u32>,
    bank: Banked<(u32, u32), COUNTS>,
    uncounted: Uncounted,
    keyed: Keyed,
    told: handover::Scalars,
    units: usize,
    unit_reason: usize,
    all_units: usize,
    ic: usize,
    literal: usize,
    refused: bool,
}

fn columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|spec| match spec.key {
            "units" => Column::new(spec.key, spec.label).format(Format::Integer),
            _ => Column::new(spec.key, spec.label),
        })
        .collect()
}

fn name_key(lexical: &In<'_>, literal: usize, token: u32) -> NameKey {
    if token == ProductionTypeTotalRow::NO_ARCHETYPE {
        return NameKey::Code(NO_TYPE);
    }
    let found = spell_token(lexical, literal, token);
    let found = found.as_ref().map(Option::as_deref).map_err(Clone::clone);
    Spelled::of(&found, token).key()
}

fn look(names: &Names, definitions: &dataset::definitions::Definitions, key: &NameKey) -> Option<[Cell; LOOKED]> {
    let spelled = |why: &str| Cell::Text(TextValue::NotRecorded(reason(why)));
    let type_key = match key.spelled() {
        Some(Spelled::Spelling(archetype)) => Cell::Text(known_text(archetype)),
        Some(Spelled::Unread(why)) => spelled(why),
        _ => spelled(TYPE_NOT_RECORDED),
    };
    let (name, art, category) = if *key == NameKey::Code(NO_TYPE) {
        (Cell::Text(known_text(TYPE_NOT_RECORDED)), Cell::Art(equipment(EquipmentIcon::Unresolved(TYPE_NOT_RECORDED), TYPE_NOT_RECORDED)), Err(TYPE_NOT_RECORDED.to_owned()))
    } else {
        match key.spelled()? {
            Spelled::Spelling(archetype) => {
                let name = names.text(archetype);
                let short = name.text().map_or("Equipment", |text| text.as_str()).to_owned();
                let art = equipment_type(definitions, archetype, None, short);
                let category = definitions.equipment_category(archetype).and_then(|token| Category::of_type(token.as_deref(), false));
                (Cell::Text(name), Cell::Art(art), category)
            }
            Spelled::Unspelled(_) => {
                let why = "This equipment type's name was not recorded".to_owned();
                (Cell::Text(TextValue::NotRecorded(reason(&why))), Cell::Art(equipment(EquipmentIcon::Unresolved(TYPE_NOT_RECORDED), "Equipment")), Err(why))
            }
            Spelled::Unread(why) => (Cell::Text(TextValue::NotRecorded(reason(why))), Cell::Art(equipment(EquipmentIcon::Unresolved(why), "Equipment")), Err(why.to_owned())),
        }
    };
    let [factory, kind, kind_art, token] = categories::cells(names, &category);
    Some([name, art, factory, kind, kind_art, token, type_key])
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    look(&facts.names, &facts.definitions, key?).map(|cells| Named::Cells(cells.into()))
}

#[derive(Default)]
struct Delivered {
    units: i128,
    missing: bool,
    produced: bool,
}

impl Delivered {
    fn add(&mut self, counts: &[i64; COUNTS]) {
        self.units += i128::from(counts[UNITS_AT]);
        self.missing |= counts[MISSING_AT] > 0;
        self.produced |= counts[ALL_UNITS_AT] != 0 || counts[IC_AT] != 0;
    }
}

impl ProducedTypes {
    fn new(refits: bool, names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        let c = |name| fold::column(TableId::ProducedValues, name);
        let (units, unit_reason) = if refits { (c("units"), c("units_reason")) } else { (c("units_without_refits"), c("units_without_refits_reason")) };
        Self {
            names,
            definitions,
            shown: Shown::new(columns()),
            bank: Banked::default(),
            uncounted: Uncounted::new(),
            keyed: Keyed::default(),
            told: handover::Scalars::default(),
            units,
            unit_reason,
            all_units: c("units"),
            ic: c("ic"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            refused: true,
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }

    fn counts(&self, values: &In<'_>, slot: u32) -> [i64; COUNTS] {
        let units = values.number(self.units, slot);
        let missing = units.is_none() && values.number(self.unit_reason, slot).is_some();
        let number = |column: usize| values.number(column, slot).unwrap_or(0);
        [units.unwrap_or(0), i64::from(missing), number(self.all_units), number(self.ic)]
    }

    fn hold(&mut self, values: &In<'_>) {
        let held: Vec<((u32, u32), [i64; COUNTS])> = values
            .rows()
            .into_iter()
            .filter_map(|(slot, key)| {
                let (country, token) = ((key >> 32) as u32, key as u32);
                let typed = country != ProducedValueRow::CLOCK && token != ProducedValueRow::WHOLE && token != ProducedValueRow::REST;
                typed.then(|| ((country, token), self.counts(values, slot)))
            })
            .collect();
        self.bank.hold_all(held);
    }

    fn rebuild(&mut self, lexical: &In<'_>) {
        let mut types: BTreeMap<u32, Delivered> = BTreeMap::new();
        for ((_, token), counts) in self.bank.held() {
            types.entry(*token).or_default().add(counts);
        }
        let banked: Vec<(u32, [i64; COUNTS])> = self.bank.banked_keys().filter_map(|key| self.bank.banked(key).map(|counts| (key.1, *counts))).collect();
        for (token, counts) in banked {
            types.entry(token).or_default().add(&counts);
        }
        let missed = self.bank.missed().then(|| reason(&self.uncounted.reason().unwrap_or_else(|| MISSED_AT_LOAD.to_owned())));
        self.shown.clear();
        let mut rows = BTreeSet::new();
        for (token, delivered) in types.into_iter().filter(|(_, delivered)| delivered.produced) {
            let row = RowKey::new(format!("t#{token}"));
            let fresh = name_key(lexical, self.literal, token);
            let key = match (fresh.spelled(), self.keyed.get(&row)) {
                (Some(Spelled::Unspelled(_) | Spelled::Unread(_)), Some(held)) if matches!(held.spelled(), Some(Spelled::Spelling(_))) => held,
                _ => fresh,
            };
            let looked = look(&self.names, &self.definitions, &key).unwrap_or_else(|| std::array::from_fn(|_| Cell::Empty));
            self.keyed.set(&row, key);
            let units = match delivered.missing {
                true => Value::NotRecorded(reason(UNITS_NOT_RECORDED)),
                false => match delivered.units.checked_mul(i128::from(UNIT_SCALE)).and_then(|raw| Fixed::new(raw, 5).ok()) {
                    None => Value::NotRecorded(reason(UNITS_NOT_RECORDED)),
                    Some(fixed) => match &missed {
                        Some(why) => Value::partial(fixed, why.clone(), Bound::AtLeast),
                        None => Value::known(fixed),
                    },
                },
            };
            rows.insert(row.as_str().to_owned());
            let mut cells = vec![Cell::Text(known_text(&token.to_string()))];
            cells.extend(looked);
            cells.push(Cell::Value(units));
            self.shown.set(token, row, cells);
        }
        self.keyed.retain(|row| rows.contains(row));
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn settle_all(&mut self) {
        self.bank.settle();
        self.uncounted.settle();
        self.keyed.settle();
    }
}

impl Fold for ProducedTypes {
    fn hour(&mut self, at: &Hour<'_>) {
        let (values, lexical) = (at.input(VALUES), at.input(LEXICAL));
        if !values.complete() {
            self.bank.stale();
            let why = values.refusal();
            return self.refuse(&why);
        }
        self.bank.fresh();
        let moved = stirred(&values);
        if !(self.refused || at.fresh || moved || stirred(&lexical)) {
            return;
        }
        if self.refused || at.fresh || moved {
            self.hold(&values);
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.rebuild(&lexical);
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_all();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.settle_all();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.settle_all();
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

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        let lost = self.uncounted.restarted(seam, self.bank.is_stale());
        self.bank.joined(lost);
        self.refused = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.bank.export(BANK, out) && self.uncounted.export(UNCOUNTED, out) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, handover::KEYS, BANK, BANK + 1, BANK + 2, UNCOUNTED, UNCOUNTED + 1])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the produced types' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("produced types' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.bank.import(BANK, records)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let bank = self.bank.changed(BANK, out);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        let keyed = self.keyed.changed(out);
        scalars && shown && bank && uncounted && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.bank.export_kept(BANK, out) && self.uncounted.export_packed(UNCOUNTED, out) && self.keyed.export_by_key(out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[BANK, BANK + 1, BANK + 2, UNCOUNTED, UNCOUNTED + 1, handover::KEYS])?;
        self.bank.import_kept(BANK, records)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        self.keyed.import_by_key(records)
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let bank = self.bank.changed_kept(BANK, out);
        let uncounted = self.uncounted.changed_packed(UNCOUNTED, out);
        let keyed = self.keyed.changed_by_key(out);
        bank && uncounted && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
