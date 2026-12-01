use views::{Family, Program, Read, View};
use widget_bars::Bind;

use crate::operative_pairs::PAIRS;

const READS: &[Read] = &[Read { dataset: &PAIRS, params: &[] }];

pub fn bind() -> Bind {
    Bind::race("operatives")
}

pub static PAIRS_VIEW: View = View {
    kind: "who-spies-on-whom",
    view: "pairs",
    title: "Who spies on whom",
    group: "Intelligence",
    label: "Top pairs",
    family: Family::Bars,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Bars(|_| bind()),
};
