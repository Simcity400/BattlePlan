use std::sync::Arc;

use game_base::designer_panels::{DIVISION, Panel, division_percent, equipment_panel, percent};
use replay_data::rows::VariantStatsRow;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

use crate::definitions::{Definitions, EquipmentStat};
use crate::descriptor::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use crate::fold::{Dataset, Facts, Fold, Hour, Seed, Stored};
use crate::names::Names;
use crate::rows::{Population, reason};
use crate::state::{Changed, Shown, State};

pub const EQUIPMENT: &str = "equipment/";
pub const DIVISION_ROW: &str = "division/";

pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The stat's name as the game labels it, through the recording's localisation, with the label's trailing colon removed; the localisation key where the localisation has none").label("Stat");
pub const PANEL: ColumnSpec = ColumnSpec::new("panel", CellKind::Text, "The title of the designer panel the game lists the stat under, through the recording's localisation: equipment stats as the equipment designers place them (a stat no designer panel lists falls under the misc panel), template stats as the division designer places them").label("Panel");
pub const ORDER: ColumnSpec = ColumnSpec::new("order", CellKind::Value, "The stat's place in the designers' panels: equipment stats by panel in the game's order, then the order the designers list them, then the executable stat table's order; template stats in the order the division designer lists them").label("Order");
pub const HIGHER: ColumnSpec = ColumnSpec::new("higher", CellKind::Value, "One when the game's designers count a higher value of the stat as better, zero when they count a lower value as better, from the recording's executable stat table; not applicable for a template stat the table does not hold").label("Higher Is Better");

pub const PERCENT: ColumnSpec = ColumnSpec::new("percent", CellKind::Value, "One when the game's designers show the stat as a percentage of a fraction, zero when they show the number").label("Percent");

const COLUMNS: [ColumnSpec; 5] = [NAME, PANEL, ORDER, HIGHER, PERCENT];

pub static STAT_PANELS: Descriptor = Descriptor {
    name: "production.stat-panels",
    version: 1,
    title: "Designer stat panels",
    shape: Shape::Table,
    key: "equipment/<stat keyword> for every stat of the recording's executable equipment stat table, and division/<land.templates column key> for every stat the division designer shows",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Refused, naming why, while the recording's executable stat table is unavailable. A stat the localisation does not name shows its localisation key; a template stat the stat table does not hold has no better direction",
};

pub static DATASET: Dataset = Dataset { descriptor: &STAT_PANELS, inputs: &[], stored: Stored::Chain, seed: Seed::HourBefore, series: false, open: |_, facts| Box::new(StatPanels::new(facts)) };

const STAT_COUNT: u32 = (VariantStatsRow::LANE_STATS.len() + VariantStatsRow::CACHE_STAT_COUNT) as u32;
const PANEL_SPAN: i64 = 100_000;
const NO_DIRECTION: &str = "The game's designers give this stat no better direction";

pub fn stat_label(text: &str) -> &str {
    text.trim_end_matches(|c: char| c == ':' || c.is_whitespace()).trim_start()
}

fn label(names: &Names, key: &str) -> TextValue {
    let known = |text: &str| Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(&format!("The localisation key {key} names nothing"))), TextValue::Known);
    match names.get(key) {
        Ok(Some(text)) if !stat_label(&text).is_empty() => known(stat_label(&text)),
        Ok(_) => known(key),
        Err(why) => TextValue::NotRecorded(reason(&why)),
    }
}

fn order(panel: Panel, at: i64) -> Cell {
    let rank = Panel::ALL.iter().position(|known| *known == panel).unwrap_or(Panel::ALL.len()) as i64;
    Cell::Value(Value::known(Fixed::from(rank * PANEL_SPAN + at)))
}

fn direction(higher: bool) -> Cell {
    Cell::Value(Value::known(Fixed::from(i64::from(higher))))
}

pub struct StatPanels {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    populated: bool,
}

impl StatPanels {
    fn new(facts: &Facts) -> Self {
        Self { names: Arc::clone(&facts.names), definitions: Arc::clone(&facts.definitions), shown: Shown::new(COLUMNS.iter().map(|c| Column::new(c.key, c.label)).collect()), populated: false }
    }

    fn table(&self) -> Result<Vec<EquipmentStat>, String> {
        (0..STAT_COUNT).map(|index| self.definitions.equipment_stat(index)?.ok_or_else(|| format!("The recording's executable stat table has no stat {index}"))).collect()
    }

    fn fill(&mut self) -> Result<(), String> {
        let stats = self.table()?;
        let title = |panel: Panel| label(&self.names, panel.title_key());
        let mut rows = Vec::with_capacity(stats.len() + DIVISION.len());
        for (index, stat) in stats.iter().enumerate() {
            let (panel, at) = equipment_panel(&stat.label_key);
            let at = i64::from(u16::try_from(at).unwrap_or(u16::MAX)) * 100 + index as i64;
            rows.push((format!("{EQUIPMENT}{}", stat.keyword), vec![Cell::Text(label(&self.names, &stat.label_key)), Cell::Text(title(panel)), order(panel, at), direction(stat.higher_is_better), direction(percent(&stat.keyword))]));
        }
        for (at, line) in DIVISION.iter().enumerate() {
            let higher = stats.iter().find(|stat| stat.label_key == line.label_key).map_or_else(|| Cell::Value(Value::NotApplicable(reason(NO_DIRECTION))), |stat| direction(stat.higher_is_better));
            rows.push((format!("{DIVISION_ROW}{}", line.key), vec![Cell::Text(label(&self.names, line.label_key)), Cell::Text(title(line.panel)), Cell::Value(Value::known(Fixed::from(at as i64))), higher, direction(division_percent(line.key))]));
        }
        self.shown.clear();
        for (id, (key, cells)) in rows.into_iter().enumerate() {
            self.shown.set(u32::try_from(id).unwrap_or(u32::MAX), RowKey::new(key), cells);
        }
        self.shown.populate(Population::default());
        Ok(())
    }
}

impl Fold for StatPanels {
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
            self.shown.refuse(Some(Arc::from(why)));
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.populated = false;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stat_label_loses_the_games_trailing_colon_and_spaces() {
        assert_eq!(stat_label("Soft Attack: "), "Soft Attack");
        assert_eq!(stat_label(" Production Cost: "), "Production Cost");
        assert_eq!(stat_label("Amphibious defense"), "Amphibious defense");
        assert_eq!(stat_label("Ratio: 2:1"), "Ratio: 2:1");
    }
}
