use std::sync::Arc;

use dataset::fold::{Dataset, Facts, Fold, Hour, Input, Seed, Stored};
use dataset::{ART, Cadence, Descriptor, NAME, Names, PAINT, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};

use crate::resource_defs::ResourceDefs;

pub static RESOURCE_NAMES: Descriptor = Descriptor {
    name: "economy.resource-names",
    version: 1,
    title: "Resource names",
    shape: Shape::Table,
    key: "r#<id>: one row for every resource the recording defines at the hour, by its recorded id (ResourceDefinitions.id), the part of economy.resource-series it names",
    columns: &[NAME, PAINT, ART],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while ResourceDefinitions is not complete; a resource without a recorded spelling or localised name keeps its reason, and one without a spelling has no icon",
};

const INPUTS: [Input; 2] = [Input { table: TableId::ResourceDefinitions, columns: &["token"], keyed: false }, Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true }];

pub static DATASET: Dataset = Dataset {
    descriptor: &RESOURCE_NAMES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(ResourceNames::new(facts)),
};

pub fn row_key(id: u32) -> RowKey {
    RowKey::new(format!("r#{id}"))
}

pub struct ResourceNames {
    shown: Shown<u32>,
    names: Arc<Names>,
    defs: ResourceDefs,
    refused: Option<String>,
}

impl ResourceNames {
    pub fn new(facts: &Facts) -> Self {
        let columns = RESOURCE_NAMES.columns.iter().map(|c| Column::new(c.key, c.label)).collect();
        Self { shown: Shown::new(columns), names: Arc::clone(&facts.names), defs: ResourceDefs::new(), refused: None }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
        self.refused = Some(why.to_string());
    }
}

impl Fold for ResourceNames {
    fn hour(&mut self, at: &Hour<'_>) {
        let (defs_in, tokens_in) = (at.input(0), at.input(1));
        let changed = self.defs.update(&defs_in, &tokens_in);
        if !defs_in.complete() {
            self.refuse(defs_in.refused("Resources are"));
            return;
        }
        if !changed && self.refused.is_none() {
            return;
        }
        self.refused = None;
        self.shown.refuse(None);
        let resolved = self.defs.resolved(&tokens_in, &self.names);
        let gone: Vec<u32> = self.shown.ids().filter(|id| !resolved.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for (&id, resource) in &resolved {
            self.shown.set(id, row_key(id), vec![Cell::Text(resource.name.clone()), Cell::Paint(resource.paint()), resource.art().map_or(Cell::Empty, Cell::Art)]);
        }
    }

    fn gap(&mut self, why: &str) {
        self.defs.forget();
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
