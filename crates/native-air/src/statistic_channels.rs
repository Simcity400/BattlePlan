use std::sync::Arc;

use dataset::fold::{Dataset, Fold, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use views::{Choices, Followed, OptionKind, OptionSpec, Unset};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Text, TextValue};

use crate::statistics::{PAIRS, channel_label, localisation_key};

pub(crate) const DEFAULT_CHANNEL: &str = "3";

const CHANNEL_NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The statistic's own and enemy names from the recording's localisation, joined with ' / '; a name the localisation does not hold is its localisation key").label("Statistic");

pub static CHANNELS: Descriptor = Descriptor {
    name: "air.statistic-channels",
    version: 1,
    title: "Recorded air statistics",
    shape: Shape::Table,
    key: "The air statistic's channel pair (0..12); one row for each statistic the recording's air statistics hold",
    columns: &[CHANNEL_NAME],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while AirStatistics is not complete; a name the recording's localisation does not hold is its localisation key",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &CHANNELS,
    inputs: &[Input { table: TableId::AirStatistics, columns: &[], keyed: false }],
    stored: Stored::Nothing,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(StatisticChannels::new(Arc::clone(&facts.names))),
};

fn fighters_lost(_: &str, _: &State) -> Result<Followed<String>, String> {
    Ok(Followed::Row(DEFAULT_CHANNEL.to_owned()))
}

pub(crate) static CHANNEL_CHOICES: Choices = Choices { dataset: &CHANNELS, key: "", label: "name", art: None, group: None, choose: "Choose A Statistic", find: "Find A Statistic", every: None, unset: Unset::Follow(fighters_lost) };

pub(crate) const CHANNEL: OptionSpec = OptionSpec { name: "channel", label: "Statistic", kind: OptionKind::Row(&CHANNEL_CHOICES) };

pub(crate) fn statistic_name(names: &Names, pair: usize) -> String {
    let side = |enemy: bool| {
        let key = localisation_key(pair, enemy).unwrap_or_default();
        channel_label(names, pair + if enemy { PAIRS } else { 0 }, &key)
    };
    format!("{} / {}", side(false), side(true))
}

pub(crate) struct StatisticChannels {
    names: Arc<Names>,
    shown: Shown<u32>,
    stale: bool,
}

impl StatisticChannels {
    pub fn new(names: Arc<Names>) -> Self {
        Self { names, shown: Shown::new(vec![Column::new(CHANNEL_NAME.key, CHANNEL_NAME.label)]), stale: true }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.stale = true;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
    }
}

impl Fold for StatisticChannels {
    fn hour(&mut self, at: &Hour<'_>) {
        let table = at.input(0);
        if !table.complete() {
            if !self.stale || !self.shown.is_missing() || table.moved {
                self.refuse(&table.refused("Air statistics are"));
            }
            return;
        }
        if self.stale {
            self.shown.clear();
            self.shown.refuse(None);
            for pair in 0..PAIRS {
                let name = Text::new(statistic_name(&self.names, pair)).map_or_else(|_| TextValue::NotRecorded(reason("The statistic has no name")), TextValue::Known);
                self.shown.set(pair as u32, RowKey::new(Arc::from(pair.to_string())), vec![Cell::Text(name)]);
            }
            self.stale = false;
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }
}
