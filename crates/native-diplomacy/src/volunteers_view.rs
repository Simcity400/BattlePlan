use views::flow::{FlowLook, flow};
use views::series::LABELS;
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_core::model::Valid;
use widget_flow::FlowModel;

use crate::volunteers::{COL_DIVISIONS, NOT_RECORDED, VOLUNTEERS};

pub const LOOK: FlowLook = FlowLook {
    value: COL_DIVISIONS,
    parts: Some("part:"),
    names: &dataset::countries::COUNTRIES,
    label: "Divisions",
    headers: ("Senders", "Hosts"),
    unread: NOT_RECORDED,
};

pub static READS: &[Read] = &[Read { dataset: &VOLUNTEERS, params: &[] }, LABELS];

fn project(_: &Options, state: &dataset::State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<FlowModel>, String> {
    flow(&LOOK, state, beside, hour)
}

pub static DEFAULT: View = View {
    kind: "volunteers",
    view: "default",
    title: "Volunteers & expeditionaries",
    group: "Diplomacy",
    label: "Flow",
    family: Family::Flow,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Flow(project)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::{Facts, State};
    use dataset::testing::{holder, snapshot};
    use replay_data::rows::{MilitaryAidRow, Recorded, TableId, TagNameRow};
    use views::{Beside, Side};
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
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 1, 501), holder("KQB", 2, 2, 502)]);
            if h == 0 {
                snapshot(
                    s,
                    TableId::MilitaryAid,
                    &[
                        MilitaryAidRow { sender: 1, host: 2, channel: MilitaryAidRow::VOLUNTEERS, divisions: Recorded::Value(3) },
                        MilitaryAidRow { sender: 1, host: 2, channel: MilitaryAidRow::EXPEDITIONARIES, divisions: Recorded::Value(2) },
                        MilitaryAidRow { sender: 1, host: 9, channel: MilitaryAidRow::VOLUNTEERS, divisions: Recorded::NotRecorded },
                    ],
                );
            }
        });

        let vol_inst = VOLUNTEERS.instance(VOLUNTEERS.defaults());
        let vol_states = bake::testing::states(&campaign, dataset::Registration::Chain(&crate::volunteers::DATASET), &vol_inst);
        let countries_inst = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
        let country_states = bake::testing::states(&campaign, dataset::Registration::Chain(&dataset::countries::DATASET), &countries_inst);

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

        let refused = State::with_missing(widget_core::model::Table::default(), "Military aid not recorded");
        assert!(project(&options, &refused, &Population::default(), &beside, 1).is_err_and(|why| why.contains("Military aid not recorded")));
    }
}
