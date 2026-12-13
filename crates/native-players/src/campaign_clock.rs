use dataset::State;
use dataset::rows::reason;
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::model::Valid;
use widget_data::Value;
use widget_models::card::{CardBuilder, CardModel};

use crate::clock::{CLOCK, PAUSED, PAUSES, PLAYING, RECORDED};

const READS: &[Read] = &[Read { dataset: &CLOCK, params: &[] }];
const FIGURES: [&dataset::ColumnSpec; 4] = [&RECORDED, &PLAYING, &PAUSED, &PAUSES];
const ABSENT: &str = "No campaign clock figure was recorded for this stretch.";
const MISSING: &str = "The dataset holds no campaign clock";
const EMPTY: &str = "No Player Clock Entries";

fn campaign_clock(_: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let mut b = CardBuilder::new(hour, RECORDED.label, widget_data::Format::ClockSeconds);
    let Some(row) = t.len().checked_sub(1) else {
        b.empty(EMPTY);
        return b.build().map_err(views::not_built);
    };
    for spec in FIGURES {
        let at = t.column(spec.key).ok_or(MISSING).map_err(views::not_recorded)?;
        let value = t.cell(row, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(ABSENT)));
        b.hero(spec.key, spec.label, t.columns()[at].format.clone(), value);
    }
    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "campaign-clock",
    view: "default",
    title: "Campaign Clock",
    group: "Overview",
    label: "Figures",
    family: Family::Card,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Card(campaign_clock)),
};

#[cfg(test)]
mod tests {
    use widget_data::model::{Cell, Column, RowKey, Table};
    use widget_data::{Fixed, Format};

    use super::*;

    #[test]
    fn the_campaign_clock_reads_as_four_figures_of_the_stretch_with_no_coverage_word_beside_them() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        let mut t = Table::new(vec![
            Column::new(dataset::NAME.key, "Stretch"),
            Column::new(RECORDED.key, RECORDED.label).format(Format::ClockSeconds),
            Column::new(PLAYING.key, PLAYING.label).format(Format::ClockSeconds),
            Column::new(PAUSED.key, PAUSED.label).format(Format::ClockSeconds),
            Column::new(PAUSES.key, PAUSES.label),
        ]);
        let seconds = |n: i64| Cell::Value(Value::known(Fixed::from(n)));
        t.push(RowKey::from("0"), vec![Cell::Empty, seconds(1_937), seconds(1_822), seconds(115), seconds(3)]).unwrap();
        let model = campaign_clock(&DEFAULT.options(Vec::new()).unwrap(), &State::new(t), &Population::default(), &Beside::NONE, 9).unwrap();
        let heroes: Vec<&str> = model.spec.0.heroes.iter().map(|hero| &*hero.key).collect();
        assert_eq!(heroes, ["recorded", "playing", "paused", "pauses"], "recorded time leads, then the playing and paused split and the pauses");
    }
}
