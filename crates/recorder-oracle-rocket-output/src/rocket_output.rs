use super::{Report, complete, daily_read, invalid};
use replay::campaign::recorded::Recorded as Recording;
use replay_data::{rows::RocketProductionOutputRow, rows::RowCodec, rows::TableId, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};

pub fn compare(replay: &Recording, frame: &DecodedFrame, report: &mut Report) -> io::Result<()> {
    report.limitation(
        "rocket ready counts and current progress in a save cannot certify historical IC or deliveries; this self-check verifies recorded continuity only",
        "RocketProductionOutput",
    );
    complete::<tables::RocketProductionOutput>(frame)?;
    let selected = [TableId::RocketProductionOutput];
    let mut check = Continuity {
        event_losses: replay.event_losses(frame.branch).collect(),
        ..Continuity::default()
    };
    for block in replay
        .index
        .iter()
        .filter(|block| block.branch == frame.branch && block.first_hour <= frame.hour)
    {
        replay.visit(
            &[block],
            &selected,
            |_, hour_frame| {
            if hour_frame.hour > frame.hour {
                return Ok(false);
            }
            check.observe(Ok::<&replay_frame::frame::DecodedFrame, std::io::Error>(hour_frame)?)?;
                Ok(true)
            },
            || Ok(()),
        )?;
    }
    report.compared("RocketProductionOutput continuity", check.compared);
    Ok(())
}

#[derive(Default)]
struct Continuity {
    previous: BTreeMap<(u32, u64), RocketProductionOutputRow>,
    read: Option<i32>,
    event_losses: Vec<(i32, i32)>,
    compared: usize,
}

impl Continuity {
    fn observe(&mut self, frame: &DecodedFrame) -> io::Result<()> {
        if self.read.is_some_and(|read| {
            self.event_losses
                .iter()
                .any(|&(_, lost)| read < lost && lost <= frame.hour)
        }) {
            self.previous.clear();
        }
        if !daily_read(frame, TableId::RocketProductionOutput) {
            return Ok(());
        }
        self.read = Some(frame.hour);
        let Ok(rows) = complete::<tables::RocketProductionOutput>(frame) else {
            self.previous.clear();
            return Ok(());
        };
        check_rows(&mut self.previous, rows)?;
        self.compared += rows.len();
        Ok(())
    }
}

fn check_rows(
    previous: &mut BTreeMap<(u32, u64), RocketProductionOutputRow>,
    rows: &[RocketProductionOutputRow],
) -> io::Result<()> {
    let world = rows
        .iter()
        .find(|row| (row.country, row.variant) == (0, 0))
        .ok_or_else(|| invalid("rocket output lacks world coverage"))?;
    let mut current = BTreeMap::new();
    for row in rows {
        row.check_key_fields()?;
        if row.since_hour != world.since_hour {
            return Err(invalid(
                "rocket output contains different observation starts",
            ));
        }
        let key = (row.country, row.variant);
        if current.insert(key, row.clone()).is_some() {
            return Err(invalid("rocket output repeats a country/design"));
        }
        if let Some(before) = previous.get(&key) {
            check_change(before, row)?;
        }
    }
    for row in current.values() {
        if row.country != 0 && row.variant != 0 && !current.contains_key(&(row.country, 0)) {
            return Err(invalid("rocket design lacks country coverage"));
        }
    }
    if previous.keys().any(|key| !current.contains_key(key)) {
        return Err(invalid("retained rocket output disappeared"));
    }
    *previous = current;
    Ok(())
}

fn check_change(
    before: &RocketProductionOutputRow,
    row: &RocketProductionOutputRow,
) -> io::Result<()> {
    if row.since_hour != before.since_hour
        || row.ticks < before.ticks
        || row.inexact_ticks < before.inexact_ticks
        || row.unknown_design_ticks < before.unknown_design_ticks
        || row.unknown_country_ticks < before.unknown_country_ticks
        || row.deliveries < before.deliveries
        || row.inexact_deliveries < before.inexact_deliveries
        || row.exact && !before.exact
        || row.units_exact && !before.units_exact
        || row.ticks == before.ticks
            && (row.spent_raw != before.spent_raw || row.instant_raw != before.instant_raw)
        || row.deliveries == before.deliveries && row.units != before.units
    {
        return Err(invalid(
            "rocket output changed without its recorded event or recovered exactness",
        ));
    }
    Ok(())
}
