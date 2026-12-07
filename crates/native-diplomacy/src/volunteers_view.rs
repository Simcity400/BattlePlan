use views::common::{COUNTRIES, FOLLOW, TOP};
use views::flow::{Chosen, FlowLook, Heads, between};
use views::series::LABELS;
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_core::model::Valid;
use widget_flow::FlowModel;

use crate::volunteers::{COL_DIVISIONS, NOT_RECORDED, VOLUNTEERS};

pub const LOOK: FlowLook = FlowLook {
    names: &dataset::countries::COUNTRIES,
    heads: Heads { left: "Senders", right: "Hosts", out: "Sent", into: "Hosted" },
    unread: NOT_RECORDED,
    tint: widget_flow::Tint::Own,
    drill: None,
    legend: true,
};

pub const UNIT: &str = "Divisions";

static HIDDEN_CHOICES: views::Choices = views::Choices { dataset: &dataset::countries::COUNTRIES, key: "", label: dataset::NAME.key, art: None, group: None, choose: "Choose Forces", find: "Find A Force", every: None, unset: views::Unset::Every };

const BETWEEN: OptionSpec = between(&[("touching", "Their Forces With Anyone"), ("between", "Only Forces Between Them")]);

pub static READS: &[Read] = &[Read { dataset: &VOLUNTEERS, params: &[] }, LABELS];

fn project(options: &Options, state: &dataset::State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<FlowModel>, String> {
    let flows = views::flow::rates(state, COL_DIVISIONS, Some("part:"), NOT_RECORDED)?;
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
    options: &[TOP, FOLLOW, COUNTRIES, BETWEEN, views::chart::LEGEND, views::lanes::hidden(&HIDDEN_CHOICES)],
    choose: None,
    program: Program::Stamped(views::Stamped::Flow(project)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::{Facts, State};
    use dataset::testing::{holder, snapshot};
    use replay_data::rows::{MilitaryAidRow, Recorded, TableId, TagNameRow};
    use views::{Beside, OptionValue, Side};
    use widget_core::{Fixed, TextValue, Value};
    use widget_flow::{col, edge_key};

    use super::*;
    use crate::make_campaign;
    use crate::volunteers::{COL_EXPEDITIONARIES, COL_VOLUNTEERS};

    #[test]
    fn volunteers_flow_projects_senders_hosts_parts_and_keeps_missing_named() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        assert_eq!(DEFAULT.beside().len(), 1);
        assert_eq!(DEFAULT.beside()[0].dataset.name, "world.countries");

        let campaign = make_campaign!(Facts::default(), 3, vec![(0, 0, 2)], |s, h| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }, TagNameRow { number: 3, tag: b"KQC".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 1, 501), holder("KQB", 2, 2, 502), holder("KQC", 3, 3, 503)]);
            if h == 0 {
                snapshot(
                    s,
                    TableId::MilitaryAid,
                    &[
                        MilitaryAidRow { sender: 1, host: 2, channel: MilitaryAidRow::VOLUNTEERS, divisions: Recorded::Value(3) },
                        MilitaryAidRow { sender: 1, host: 2, channel: MilitaryAidRow::EXPEDITIONARIES, divisions: Recorded::Value(2) },
                        MilitaryAidRow { sender: 1, host: 9, channel: MilitaryAidRow::VOLUNTEERS, divisions: Recorded::NotRecorded },
                        MilitaryAidRow { sender: 3, host: 2, channel: MilitaryAidRow::VOLUNTEERS, divisions: Recorded::Value(1) },
                    ],
                );
            }
        });

        let vol_inst = VOLUNTEERS.instance(VOLUNTEERS.defaults());
        let vol_states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&crate::volunteers::DATASET), &vol_inst);
        let countries_inst = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
        let country_states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&dataset::countries::DATASET), &countries_inst);

        let sides = [Side::Read(Arc::new(country_states[&0].clone()))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let options = DEFAULT.options(Vec::new()).unwrap();
        let state = &vol_states[&0];
        let model = project(&options, state, &dataset::rows::population(state), &beside, 0).unwrap();

        let node_name = |key: &str| {
            let row = model.nodes.position(&widget_core::model::RowKey::from(key)).unwrap_or_else(|| panic!("missing node {key}"));
            model.nodes.cell(row, model.nodes.column(col::NAME).unwrap()).text().cloned().unwrap()
        };
        assert_eq!(node_name("l:1").text().map(|t| t.as_str()), Some("KQA"));
        assert_eq!(node_name("r:2").text().map(|t| t.as_str()), Some("KQB"));
        assert!(matches!(node_name("r:9"), TextValue::NotRecorded(why) if why.as_str().contains("world.countries holds no country")));

        let edge_val = |from: &str, to: &str, c: &str| {
            let row = model.edges.position(&edge_key(from, to)).unwrap_or_else(|| panic!("missing edge {from}->{to}"));
            model.edges.cell(row, model.edges.column(c).unwrap()).value().cloned().unwrap()
        };
        assert_eq!(edge_val("l:1", "r:2", col::AMOUNT), Value::known(Fixed::integer(5)));
        assert_eq!(edge_val("l:1", "r:2", &col::part(COL_VOLUNTEERS)), Value::known(Fixed::integer(3)));
        assert_eq!(edge_val("l:1", "r:2", &col::part(COL_EXPEDITIONARIES)), Value::known(Fixed::integer(2)));
        assert!(matches!(edge_val("l:1", "r:9", col::AMOUNT), Value::NotRecorded(why) if why.as_str() == NOT_RECORDED));

        let edges_with = |given: Vec<(String, OptionValue)>| {
            let chosen = project(&DEFAULT.options(given).unwrap(), state, &dataset::rows::population(state), &beside, 0).unwrap();
            chosen.edges.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>()
        };
        let countries = |tags: &[&str]| ("countries".to_owned(), OptionValue::Countries(tags.iter().map(|t| Arc::from(*t)).collect()));
        let between = ("between".to_owned(), OptionValue::Choice(Arc::from("between")));
        let key = |from: &str, to: &str| edge_key(from, to).as_str().to_owned();
        assert_eq!(edges_with(Vec::new()).len(), 3, "every force until countries are chosen");
        assert_eq!(edges_with(vec![countries(&["KQB"])]), [key("l:1", "r:2"), key("l:3", "r:2")], "a chosen host shows its forces with anyone");
        assert_eq!(edges_with(vec![countries(&["KQA", "KQB"]), between.clone()]), [key("l:1", "r:2")], "only forces between the chosen countries");
        assert!(edges_with(vec![countries(&["KQC"]), between]).is_empty(), "one chosen country has no forces between chosen countries");
        assert_eq!(edges_with(vec![("top".to_owned(), OptionValue::Count(Some(1)))]).len(), 3, "Countries shown folds the rest into others but reads every force");
        assert_eq!(DEFAULT.options.iter().map(|o| o.name).collect::<Vec<_>>(), ["top", "follow", "countries", "between", "legend", "hidden"]);

        let refused = State::with_missing(widget_core::model::Table::default(), "Military aid not recorded");
        assert!(project(&options, &refused, &Population::default(), &beside, 1).is_err_and(|why| why.contains("Military aid not recorded")));
    }
}
