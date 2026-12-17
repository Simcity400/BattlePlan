
use widget_data::missing::Missing;
use widget_data::model::Column;

use crate::descriptor::{ART, Cadence, Descriptor, NAME, PAINT, Shape, TAG};
use crate::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, Seed, Stored};
use crate::rows::Population;
use crate::state::Shown;

pub static COUNTRIES: Descriptor = Descriptor {
    name: "world.countries",
    version: 1,
    title: "Countries",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot), or #slot while the slot holds more than one tag; one row for every slot holding a tag at the hour. Every country series is keyed by this slot",
    columns: &[NAME, PAINT, ART, TAG],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag is not known; a name the recording does not hold is the tag with the reason",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &COUNTRIES,
    inputs: &HOLDER_TABLES,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(Countries::new(), facts, DATASET.inputs),
};

pub struct Countries {
    shown: Shown<u32>,
    refused: bool,
}

impl Default for Countries {
    fn default() -> Self {
        Self::new()
    }
}

impl Countries {
    pub fn new() -> Self {
        Self { shown: Shown::new(COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect()), refused: false }
    }

    fn refuse(&mut self, why: &Missing) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(why.clone()));
        self.refused = true;
    }
}

impl Fold for Countries {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        if let Some(why) = held.holding().refused() {
            if !self.refused || at.input(0).moved {
                self.refuse(why);
            }
            return;
        }
        let all = self.refused || held.whole() || held.renamed();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut slots: Vec<u32> = if all { self.shown.ids().chain(held.slots()).collect() } else { held.changed().iter().copied().collect() };
        slots.sort_unstable();
        slots.dedup();
        fold::visit(slots.len());
        for slot in slots {
            match held.country(slot) {
                Some(country) => self.shown.set(slot, country.key.clone(), country.cells.to_vec()),
                None => self.shown.remove(slot),
            }
        }
    }

    fn gap(&mut self, why: &str) {
        self.refuse(&Missing::from(why));
    }

    fn table(&self) -> &dyn crate::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn crate::ShownOut {
        &mut self.shown
    }

    fn retained_bytes(&self) -> usize {
        self.shown.memory_bytes()
    }

    fn pure_snapshot(&self) -> bool {
        true
    }
}
