use views::series::OPTIONS;
use views::{Family, Program, Read, View};
use widget_bars::Bind;

use crate::casualty_totals::{CASUALTY_TOTALS, DEALT, TAKEN};

const READS: &[Read] = &[Read { dataset: &CASUALTY_TOTALS, params: &[] }];

pub static BUTTERFLY: View = View {
    kind: "casualties",
    view: "butterfly",
    title: "Casualties",
    group: "Army",
    label: "Butterfly",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Bars(|o| views::common::countries(Bind::paired(TAKEN.key, DEALT.key), o)),
};

pub static RACE: View = View {
    kind: "casualties",
    view: "race",
    title: "Casualties",
    group: "Army",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, ..views::common::countries(Bind::race(TAKEN.key), o) }),
};
