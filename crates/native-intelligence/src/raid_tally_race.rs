use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::LABELS;
use views::{Family, OptionSpec, Param, Program, Read, View};
use widget_bars::Bind;

use crate::raid_tally::COUNT;
use crate::raids::RAIDS;

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, COUNT];
const READS: &[Read] = &[Read { dataset: &RAIDS, params: &[("count", Param::Option("count"))] }, LABELS];

pub static RACE: View = View {
    kind: "raid-tally",
    view: "race",
    title: "Raid tally",
    group: "Intelligence",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, ..views::common::countries(Bind::race(RAIDS.columns[0].key), o) }),
};
