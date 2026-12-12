use std::sync::Arc;

use dataset::art::equipment_type;
use dataset::fold::{self, Dataset, Facts, Fold, Hour, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::{ART, Cadence, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};

use crate::organisations::spell_token;

pub static TYPE_NAMES: Descriptor = Descriptor {
    name: "production.type-names",
    version: 1,
    title: "Equipment type names",
    shape: Shape::Table,
    key: "t#token: every equipment type a design in VariantDefinitions belongs to, by the recorded token of its archetype, gathered along the whole line",
    columns: &[NAME, ART],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Rows gather along the whole line, across gaps and loads, so a type named in an earlier run keeps its name; an hour whose VariantDefinitions or LexicalTokens are not complete adds none and keeps every name read before it; a token the lexical tokens do not spell is left out until they do",
};

const ARCHETYPE_FIELDS: [&str; 1] = ["archetype_token"];
const LEXICAL_FIELDS: [&str; 1] = ["literal"];

const INPUTS: [Input; 2] = [
    Input { table: TableId::VariantDefinitions, columns: &ARCHETYPE_FIELDS, keyed: true },
    Input { table: TableId::LexicalTokens, columns: &LEXICAL_FIELDS, keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &TYPE_NAMES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| Box::new(TypeNames::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

const SCALARS: u8 = handover::OWN;
const SEEN: u8 = handover::OWN + 1;

pub fn type_key(token: u32) -> RowKey {
    RowKey::new(format!("t#{token}"))
}

fn type_cells(names: &Names, definitions: &dataset::definitions::Definitions, spelled: &str) -> [Cell; 2] {
    let name = names.text(spelled);
    let short = name.text().map_or("Equipment", |text| text.as_str()).to_owned();
    [Cell::Text(name), Cell::Art(equipment_type(definitions, spelled, None, short))]
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let NameKey::Spelling(spelled) = key? else { return None };
    Some(Named::Cells(type_cells(&facts.names, &facts.definitions, spelled).to_vec()))
}

fn put_spelled(spelled: &Arc<str>, w: &mut Writer) {
    w.str(spelled);
}

fn spelled_of(r: &mut Reader<'_>) -> Result<Arc<str>, CodecError> {
    r.str()
}

pub struct TypeNames {
    names: Arc<Names>,
    definitions: Arc<dataset::definitions::Definitions>,
    shown: Shown<u32>,
    seen: Kept<u32, Arc<str>>,
    keyed: Keyed,
    behind: bool,
    told: Scalars,
    archetype: usize,
    literal: usize,
}

impl TypeNames {
    pub fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        Self {
            names,
            definitions,
            shown: Shown::new(TYPE_NAMES.columns.iter().map(|c| Column::new(c.key, c.label)).collect()),
            seen: Kept::new(),
            keyed: Keyed::default(),
            behind: false,
            told: Scalars::default(),
            archetype: fold::column(TableId::VariantDefinitions, ARCHETYPE_FIELDS[0]),
            literal: fold::column(TableId::LexicalTokens, LEXICAL_FIELDS[0]),
        }
    }
}

impl TypeNames {
    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.behind))
    }
}

impl Fold for TypeNames {
    fn hour(&mut self, at: &Hour<'_>) {
        let (variants, lexical) = (at.input(0), at.input(1));
        if !variants.complete() || !lexical.complete() {
            self.behind = true;
            return;
        }
        let whole = std::mem::take(&mut self.behind) || at.fresh || variants.whole || variants.resumed || lexical.whole || lexical.resumed || !lexical.quiet();
        let source = if whole { variants.rows() } else { variants.touched() };
        for (slot, _) in source {
            let Some(token) = variants.number(self.archetype, slot).and_then(|v| u32::try_from(v).ok()).filter(|&token| token != 0) else { continue };
            let Ok(Some(spelled)) = spell_token(&lexical, self.literal, token) else { continue };
            if self.seen.get(&token).is_some_and(|held| held.as_ref() == spelled.as_str()) {
                continue;
            }
            let spelled: Arc<str> = Arc::from(spelled.as_str());
            let row = type_key(token);
            self.keyed.set(&row, NameKey::Spelling(Arc::clone(&spelled)));
            self.shown.set(token, row, type_cells(&self.names, &self.definitions, &spelled).to_vec());
            self.seen.insert(token, spelled);
        }
    }

    fn gap(&mut self, _: &str) {
        self.behind = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.seen.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.seen.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.seen.settle();
        self.keyed.settle();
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

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.seen.export(SEEN, out, put_spelled) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, SEEN, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the equipment type names' loose fields are not one record".to_owned());
        };
        self.behind = handover::read("equipment type names' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.seen.import(SEEN, records, spelled_of)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let seen = self.seen.changed(SEEN, out, put_spelled);
        let keyed = self.keyed.changed(out);
        scalars && shown && seen && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
