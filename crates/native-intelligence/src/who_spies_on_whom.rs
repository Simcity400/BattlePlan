use dataset::State;
use views::common::COUNTRIES;
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_models::bars::{BarsModel, Bind};
use widget_data::model::{Table, Valid};

use crate::operative_pairs::PAIRS;

const READS: &[Read] = &[Read { dataset: &PAIRS, params: &[] }];

pub fn bind() -> Bind {
    Bind { facts: vec![std::sync::Arc::from("names")], pair_art: Some(std::sync::Arc::from("target_art")), ..Bind::race("operatives") }
}

fn holds(end: &str, tag: &str) -> bool {
    end == tag || end.strip_prefix(tag).is_some_and(|rest| rest.starts_with('#'))
}

pub fn chosen(options: &Options, state: &State) -> Table {
    let only = options.countries(COUNTRIES.name);
    let t = &state.table;
    let mut kept = Table::new(t.columns().to_vec());
    for row in t.rows() {
        let (spy, target) = row.key.as_str().split_once('>').unwrap_or((row.key.as_str(), ""));
        if only.is_empty() || only.iter().any(|tag| holds(spy, tag) || holds(target, tag)) {
            let _ = kept.push(row.key.clone(), row.cells.clone());
        }
    }
    kept
}

fn pairs(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let population = widget_models::bars::Population { refused: population.refused.clone(), unplaced: population.unplaced, breakdown: population.breakdown.clone() };
    widget_models::bars::project_population(&bind(), &chosen(options, state), &population, hour).map_err(views::not_built)
}

pub static PAIRS_VIEW: View = View {
    kind: "who-spies-on-whom",
    view: "pairs",
    title: "Who Spies On Whom",
    group: "Intelligence",
    label: "Top Pairs",
    family: Family::Bars,
    reads: READS,
    options: &[COUNTRIES],
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(pairs)),
};
