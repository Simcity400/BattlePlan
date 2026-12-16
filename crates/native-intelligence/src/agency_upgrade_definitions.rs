use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{Dataset, Facts, Fold, Hour, Seed, Stored};
use dataset::rows::Population;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, Text, TextValue, Value};

pub const BRANCH: &str = "branch";
pub const BRANCH_NAME: &str = "branch-name";
pub const UPGRADE: &str = "upgrade";
pub const NAME: &str = "name";
pub const ART: &str = "art";
pub const LEVELS: &str = "levels";
pub const ORDER: &str = "order";

pub static AGENCY_UPGRADE_DEFINITIONS: Descriptor = Descriptor {
    name: "intelligence.agency-upgrade-definitions",
    version: 1,
    title: "Agency upgrade definitions",
    shape: Shape::Table,
    key: "branch/upgrade: the game keys of the branch and the upgrade, one row for every upgrade common/intelligence_agency_upgrades of the recorded mod stack defines, in its branch's file order",
    columns: &[
        ColumnSpec::new(BRANCH, CellKind::Text, "The branch's game key").label("Branch Key"),
        ColumnSpec::new(BRANCH_NAME, CellKind::Text, "The branch's name, its key looked up in the recording's localisation; the key itself when the localisation has no entry for it").label("Branch"),
        ColumnSpec::new(UPGRADE, CellKind::Text, "The upgrade's game key").label("Upgrade Key"),
        ColumnSpec::new(NAME, CellKind::Text, "The upgrade's name, its name key looked up in the recording's localisation; the key itself when the localisation has no entry for it").label("Upgrade"),
        ColumnSpec::new(ART, CellKind::Art, "The upgrade's picture sprite, as the recorded mod stack names it"),
        ColumnSpec::new(LEVELS, CellKind::Value, "How many levels the upgrade has").label("Levels"),
        ColumnSpec::new(ORDER, CellKind::Value, "The upgrade's 0-based place among all upgrades: branches in the order the game lists them, each branch's upgrades in file order").label("Order"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Refused, naming why, when the recording's content definitions are unavailable or its agency upgrade definitions cannot be read",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &AGENCY_UPGRADE_DEFINITIONS,
    inputs: &[],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(AgencyUpgradeDefinitions::new(facts)),
};

fn columns() -> Vec<Column> {
    AGENCY_UPGRADE_DEFINITIONS
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn key_text(key: &str) -> TextValue {
    Text::new(key).map_or_else(|_| TextValue::NotRecorded(dataset::rows::reason("This upgrade has no name in the recording's game content")), TextValue::Known)
}

fn whole(n: usize) -> Cell {
    Cell::Value(Value::known(Fixed::integer(i128::try_from(n).unwrap_or(i128::MAX))))
}

pub struct AgencyUpgradeDefinitions {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    populated: bool,
}

impl AgencyUpgradeDefinitions {
    pub fn new(facts: &Facts) -> Self {
        Self { names: Arc::clone(&facts.names), definitions: Arc::clone(&facts.definitions), shown: Shown::new(columns()), populated: false }
    }

    fn populate(&mut self) {
        let branches = match self.definitions.agency_upgrades() {
            Ok(branches) => branches,
            Err(why) => {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
                return;
            }
        };
        let upgrades = branches.iter().flat_map(|branch| branch.upgrades.iter().map(move |upgrade| (branch, upgrade)));
        for (order, (branch, upgrade)) in upgrades.enumerate() {
            let name = self.names.text(&upgrade.name_key);
            let short: String = name.text().map_or(upgrade.key.as_str(), |t| t.as_str()).to_owned();
            let cells = vec![
                Cell::Text(key_text(&branch.key)),
                Cell::Text(self.names.text(&branch.key)),
                Cell::Text(key_text(&upgrade.key)),
                Cell::Text(name),
                Cell::Art(dataset::art::sprite(&upgrade.sprite, short)),
                whole(upgrade.levels),
                whole(order),
            ];
            self.shown.set(u32::try_from(order).unwrap_or(u32::MAX), RowKey::new(format!("{}/{}", branch.key, upgrade.key)), cells);
        }
        self.shown.populate(Population::default());
    }
}

impl Fold for AgencyUpgradeDefinitions {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.shown.clear();
            self.populated = false;
        }
        if self.populated {
            return;
        }
        self.shown.refuse(None);
        self.populated = true;
        self.populate();
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.populated = false;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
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

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }
}
