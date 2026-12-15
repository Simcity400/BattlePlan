use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{Dataset, Facts, Fold, Hour, Seed, Stored};
use dataset::rows::Population;
use dataset::{ART, Cadence, Changed, Descriptor, NAME, Names, Shape, Shown, State};
use widget_data::model::{Cell, Column, RowKey};

use crate::construction_log::building_art;

pub static BUILDING_TYPES: Descriptor = Descriptor {
    name: "production.building-types",
    version: 1,
    title: "Building types",
    shape: Shape::Table,
    key: "The building's token in ASCII lower case, as the game matches tokens, for every building type the recording's own building definitions declare, in their declaration order",
    columns: &[NAME, ART],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Refused, naming why, while the recording's building definitions are unavailable; a building the localisation does not name keeps its reason",
};

pub static DATASET: Dataset = Dataset { descriptor: &BUILDING_TYPES, inputs: &[], stored: Stored::Chain, seed: Seed::HourBefore, series: false, open: |_, facts| Box::new(BuildingTypes::new(facts)) };

pub struct BuildingTypes {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    populated: bool,
}

impl BuildingTypes {
    fn new(facts: &Facts) -> Self {
        Self { names: Arc::clone(&facts.names), definitions: Arc::clone(&facts.definitions), shown: Shown::new(BUILDING_TYPES.columns.iter().map(|c| Column::new(c.key, c.label)).collect()), populated: false }
    }

    fn fill(&mut self) -> Result<(), String> {
        let buildings = self.definitions.buildings()?;
        self.shown.clear();
        for (id, (token, building)) in buildings.iter().enumerate() {
            let art = building_art(&self.definitions, token, building);
            self.shown.set(u32::try_from(id).unwrap_or(u32::MAX), RowKey::new(token.as_str()), vec![Cell::Text(self.names.text(&building.name_key)), art]);
        }
        self.shown.populate(Population::default());
        Ok(())
    }
}

impl Fold for BuildingTypes {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.populated = false;
        }
        if self.populated {
            return;
        }
        self.populated = true;
        self.shown.refuse(None);
        if let Err(why) = self.fill() {
            self.shown.clear();
            self.shown.populate(Population::default());
            self.shown.refuse(Some(why.into()));
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.populated = false;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(why.into()));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut Changed) -> bool {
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

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }
}
