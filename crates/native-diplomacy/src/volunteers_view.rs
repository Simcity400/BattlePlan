use views::common::{COUNTRIES, FOLLOW, TOP};
use views::flow::{Chosen, FlowLook, Heads, between};
use views::series::LABELS;
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::Valid;
use widget_models::flow::FlowModel;

use crate::volunteers::{COL_DIVISIONS, NOT_RECORDED, VOLUNTEERS};

pub const LOOK: FlowLook = FlowLook {
    names: &dataset::countries::COUNTRIES,
    heads: Heads { left: "Senders", right: "Hosts", out: "Sent", into: "Hosted" },
    unread: NOT_RECORDED,
    tint: widget_models::flow::Tint::Own,
    drill: None,
    legend: true,
    none: "No country has volunteers or expeditionary forces abroad at this date",
};

pub const UNIT: &str = "Divisions";


const BETWEEN: OptionSpec = between(&[("touching", "Their Forces With Anyone"), ("between", "Only Forces Between Them")]);

pub static READS: &[Read] = &[Read { dataset: &VOLUNTEERS, params: &[] }, LABELS];

fn project(options: &Options, state: &dataset::State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<FlowModel>, views::Blocked> {
    let flows = views::flow::rates(state, COL_DIVISIONS, Some("part:"), NOT_RECORDED).map_err(views::not_recorded)?;
    views::flow::project(&LOOK, &Chosen::of(options), flows, beside, hour, UNIT)
}

pub static DEFAULT: View = View {
    kind: "volunteers",
    view: "default",
    title: "Volunteers & Expeditionaries",
    group: "Diplomacy",
    label: "Flow",
    family: Family::Flow,
    reads: READS,
    options: &[TOP, FOLLOW, COUNTRIES, BETWEEN, views::chart::LEGEND, views::chart::HIDDEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Flow(project)),
};
