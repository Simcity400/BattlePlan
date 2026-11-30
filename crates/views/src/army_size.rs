use widget_bars::{Bind, Parts};

use crate::common::{COUNTRIES, FOLLOW, TOP, countries};
use crate::{Family, OptionKind, OptionSpec, Param, Program, Read, View, register};

const COUNT_FOR: OptionSpec = OptionSpec {
    name: "countFor",
    label: "Expeditionary forces count for",
    kind: OptionKind::Choice { choices: &[("owner", "Owner"), ("host", "Host")], default: "owner" },
};
const OPTIONS: &[OptionSpec] = &[COUNT_FOR, TOP, FOLLOW, COUNTRIES];
const READS: &[Read] = &[Read { dataset: "land.army", params: &[("count", Param::Option("countFor"))] }];

pub static RACE: View = View {
    kind: "army-size",
    view: "race",
    title: "Army size",
    group: "Army",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { ranks: true, ..countries(Bind::race("battalions"), o) }),
};
register!(RACE);

pub static MIX: View = View {
    kind: "army-size",
    view: "mix",
    title: "Army size",
    group: "Army",
    label: "Battalion mix",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Bars(|o| countries(Bind::shares("battalions", Parts::Prefix("part:".into())), o)),
};
register!(MIX);
