use dashboard_base::test_fixtures::fixture_loads_with;
use replay_data::cadence::is_refresh;
use replay_data::rows::{LocalPlayerRow, ProvinceRow, StateRow, TableId, TableRows, sample_extended_table};
use replay_frame::frame::TableView;
use std::path::Path;

const HOURS: i32 = 49;
const LEFT_OUT: [TableId; 1] = [TableId::SliceReads];

pub fn recording(path: &Path, campaign: &[u8]) -> (i32, i32) {
    fixture_loads_with(path, campaign, &[(0..HOURS, 0)], &|hour, frame| {
        let controller = if hour < HOURS / 2 { 701 } else { 801 };
        let states = vec![StateRow { id: 1, owner: 701, controller, ..Default::default() }, StateRow { id: 2, owner: 801, controller: 801, ..Default::default() }];
        let provinces = vec![ProvinceRow { id: 1, state: 1, owner: 701, controller, ..Default::default() }, ProvinceRow { id: 2, state: 2, owner: 801, controller: 801, ..Default::default() }];
        frame.tables[TableId::States.index()] = TableView::Complete(TableRows::States(states)).into();
        frame.tables[TableId::Provinces.index()] = TableView::Complete(TableRows::Provinces(provinces)).into();
        frame.tables[TableId::LocalPlayer.index()] = TableView::Complete(TableRows::LocalPlayer(vec![LocalPlayerRow { country: 701, observer_country: 0 }])).into();
        for table in TableId::ALL {
            let at = table.index();
            if table.retired() || LEFT_OUT.contains(&table) || !matches!(&*frame.tables[at], TableView::Unavailable { .. }) {
                continue;
            }
            let read = (0..=hour).rev().find(|&refresh| refresh == 0 || is_refresh(table, refresh)).unwrap_or(0);
            let Some(rows) = sample_extended_table(table, usize::try_from(read).unwrap_or(0)) else {
                continue;
            };
            frame.tables[at] = TableView::Complete(rows).into();
            if read == hour {
                frame.metrics.table_ns[at] = 1;
            }
        }
    });
    (0, HOURS)
}
