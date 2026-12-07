use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::TextValue;

use crate::organisations::{known_text, spell_token, stirred};

pub const DESIGN_NAME: ColumnSpec = ColumnSpec::new(NAME.key, CellKind::Text, "The design's name at the hour, from the recording's own design definitions and localisation, or not recorded naming why");
pub const DESIGN_ART: ColumnSpec = ColumnSpec::new(ART.key, CellKind::Art, "The design's icon as the game picks it at the hour: the recorded icon, else the equipment's fallback sprites and graphics pools; a named placeholder when no picture matches");
pub const EQUIPMENT: ColumnSpec = ColumnSpec::new("equipment", CellKind::Text, "The design's underlying equipment type name from LexicalTokens and recorded localisation").label("Equipment");
pub const CURRENT: &str = "Current";
pub const STATE: ColumnSpec = ColumnSpec::new("state", CellKind::Text, "Whether the design is Current or Obsolete at this hour (VariantDefinitions.obsolete)").label("State");

const COLUMNS: [ColumnSpec; 8] = [DESIGN_NAME, DESIGN_ART, EQUIPMENT, dataset::categories::FACTORY, dataset::categories::CATEGORY, dataset::categories::CATEGORY_ART, dataset::categories::CATEGORY_KEY, STATE];

pub static DESIGNS: Descriptor = Descriptor {
    name: "production.designs",
    version: 1,
    title: "Equipment designs",
    shape: Shape::Table,
    key: "Creator country tag, holder slot and variant id (TAG#slot/variant); one row for every country-created equipment design at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, VariantDefinitions or CountryLinks is not complete. A design whose creator has no recorded link or held tag is left out and counted in the population refusal; generic template definitions with no creator are omitted. Design and equipment type names come from dataset::designs, LexicalTokens and the recording's localisation; each icon is the design's icon as the game picks it at the hour: the recorded icon, else the equipment's fallback sprites and graphics pools over the creator's recorded ruling party, culture, faction and capital continent; a named placeholder when no picture matches or a fact is not recorded",
};

const FIRST: usize = HOLDER_TABLES.len();
const DEFINITIONS: usize = FIRST;
const LEXICAL: usize = FIRST + 1;
const EXTRA: usize = FIRST + designs::INPUTS.len();

const EXTRA_FIELDS: [&str; 1] = ["obsolete"];

const INPUTS: [Input; 15] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    designs::INPUTS[0],
    designs::INPUTS[1],
    designs::INPUTS[2],
    designs::INPUTS[3],
    designs::INPUTS[4],
    designs::INPUTS[5],
    designs::INPUTS[6],
    designs::INPUTS[7],
    designs::INPUTS[8],
    designs::INPUTS[9],
    designs::INPUTS[10],
    designs::INPUTS[11],
    Input { table: TableId::VariantDefinitions, columns: &EXTRA_FIELDS, keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &DESIGNS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(EquipmentDesigns::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const TYPE_MISSING: &str = "Equipment type not recorded";
const UNPLACED: &str = "Some equipment designs could not be placed on a country because no tag holds their creator at this hour";

pub(crate) fn equipment_type(names: &Names, lexical: &In<'_>, literal_col: usize, token_id: u32) -> TextValue {
    if token_id == 0 {
        return TextValue::NotRecorded(reason(TYPE_MISSING));
    }
    match spell_token(lexical, literal_col, token_id) {
        Ok(Some(spelled)) => names.text(&spelled),
        Ok(None) => TextValue::NotRecorded(reason(&format!("Lexical tokens lack equipment type token {token_id}"))),
        Err(why) => TextValue::NotRecorded(reason(&why)),
    }
}

fn table_columns() -> Vec<Column> {
    COLUMNS.iter().map(|spec| Column::new(spec.key, spec.label)).collect()
}

pub struct EquipmentDesigns {
    names: Arc<Names>,
    designs: Designs,
    creator_col: usize,
    equipment_col: usize,
    obsolete_col: usize,
    literal_col: usize,
    shown: Shown<(u32, u64)>,
    refused: bool,
}

impl EquipmentDesigns {
    fn new(names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        Self {
            designs: Designs::new(Arc::clone(&names), definitions, FIRST),
            names,
            creator_col: fold::column(TableId::VariantDefinitions, "creator_link"),
            equipment_col: fold::column(TableId::VariantDefinitions, "equipment_token"),
            obsolete_col: fold::column(TableId::VariantDefinitions, "obsolete"),
            literal_col: fold::column(TableId::LexicalTokens, "literal"),
            shown: Shown::new(table_columns()),
            refused: true,
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.refused = true;
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let extra = at.input(EXTRA);
        let lexical = at.input(LEXICAL);
        let mut by_key: BTreeMap<(u32, u64), (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut unplaced: BTreeSet<u64> = BTreeSet::new();
        for (slot_row, key) in definitions.rows() {
            let variant = key as u64;
            let creator = definitions.number(self.creator_col, slot_row).unwrap_or(0) as u32;
            if creator == 0 {
                continue;
            }
            let Ok(country_slot) = self.designs.slot(at, creator) else {
                unplaced.insert(variant);
                continue;
            };
            let Some(country) = holders.country(country_slot) else {
                unplaced.insert(variant);
                continue;
            };
            let design = self.designs.design(at, holders, variant);
            let token_id = definitions.number(self.equipment_col, slot_row).unwrap_or(0) as u32;
            let equipment = equipment_type(&self.names, &lexical, self.literal_col, token_id);
            let obsolete = extra.find(key).and_then(|s| extra.number(self.obsolete_col, s)).is_some_and(|v| v != 0);
            let state = known_text(if obsolete { "Obsolete" } else { CURRENT });
            let row_key = RowKey::new(format!("{}/{variant}", country.key.as_str()));
            let mut cells = vec![design.name_cell(), design.art_cell(), Cell::Text(equipment)];
            cells.extend(design.category_cells(&self.names));
            cells.push(Cell::Text(state));
            by_key.insert((country_slot, variant), (row_key, cells));
        }
        self.shown.clear();
        for (id, (row_key, cells)) in by_key {
            self.shown.set(id, row_key, cells);
        }
        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Fold for EquipmentDesigns {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        for (input, table) in [(DEFINITIONS, TableId::VariantDefinitions), (FIRST + 3, TableId::CountryLinks)] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal(table);
                return self.refuse(&why);
            }
        }
        let moved = stirred(&at.input(EXTRA)) || stirred(&at.input(LEXICAL)) || stirred(&at.input(DEFINITIONS));
        if !(self.refused || at.fresh || held || changed.all || !changed.variants.is_empty() || moved) {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.rebuild(at);
    }

    fn gap(&mut self, why: &str) {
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
