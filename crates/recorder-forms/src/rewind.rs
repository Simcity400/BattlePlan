use std::collections::BTreeMap;

use recording::{At, Choices, Generation, Limits, Reader, Threads, links};
use recording_format::{Hour, RecordingFile, RunDir};
use replay_data::rows::{AirNavalPatrolHistoryRow, ProducedValueRow, ProductionCoverageRow, TableId, tables};
use replay_frame::frame::{DecodedFrame, TableView};

#[derive(Clone, Copy, Default)]
pub(super) struct Readings {
    air: bool,
    production: bool,
}

impl Readings {
    pub(super) fn for_dataset(name: &str) -> Self {
        Self {
            air: name == "air.losses",
            production: matches!(
                name,
                "production.produced" | "production.produced-types" | "production.produced-models" | "production.spending" | "wars.scoreboard"
            ),
        }
    }

    pub(super) fn include(&mut self, other: Self) {
        self.air |= other.air;
        self.production |= other.production;
    }

    pub(super) fn any(self) -> bool {
        self.air || self.production
    }

    pub(super) fn covers(self, name: &str) -> bool {
        let wanted = Self::for_dataset(name);
        (wanted.air && self.air) || (wanted.production && self.production)
    }

    pub(super) fn verified(self, src: &RecordingFile, parent: &RunDir, child: &RunDir, hour: Hour) -> Option<Self> {
        if !self.any() || parent.through <= hour || parent.start.first >= hour || child.start.first != hour || child.start.loaded.is_some_and(|h| h != hour) {
            return None;
        }
        if !links::follows(&links::run_counters(src, parent, hour)?, &links::run_counters(src, child, hour)?) {
            return None;
        }

        let reader = Reader::open_with(src.read_at(), Limits::default(), Threads::Inline).ok()?;
        if reader.file()?.revision() != src.revision() {
            return None;
        }
        let mut tables = Vec::new();
        if self.air {
            tables.extend([TableId::AirNavalPatrolHistories, TableId::AirLossEvents, TableId::AirLossTotals]);
        }
        if self.production {
            tables.extend([TableId::ProducedValues, TableId::ProductionCoverage, TableId::ProductionTotals, TableId::ProductionLineOutput, TableId::RocketProductionOutput]);
        }
        let tables: Vec<_> = tables.into_iter().map(recording::TableId::from).collect();
        let frame = |dir: &RunDir, hour| {
            let alone = Choices { parents: BTreeMap::from([(dir.run, None)]) };
            let line = reader.line(u64::from(dir.run.0), &alone).ok()?;
            let at = At { revision: reader.revision(), line: line.id, hour };
            let mut batch = reader.batch(&Generation::new(0));
            let slot = batch.rows(&at, &tables);
            Some(batch.run(None).take(slot).ok()?.into_frame())
        };
        let before = frame(parent, hour - 1)?;
        let earlier = frame(parent, hour)?;
        let loaded = frame(child, hour)?;
        Some(Self {
            air: self.air && air_matches(&before, &earlier, &loaded) == Some(true),
            production: self.production && production_matches(&before, &earlier, &loaded) == Some(true),
        })
    }
}

fn air_matches(before: &DecodedFrame, earlier: &DecodedFrame, loaded: &DecodedFrame) -> Option<bool> {
    let events = earlier.complete::<tables::AirLossEvents>().ok()?;
    if events.is_empty()
        || !matches!(&*loaded.tables[TableId::AirLossEvents.index()], TableView::Unavailable { .. })
        || !loaded.complete::<tables::AirLossTotals>().ok()?.is_empty()
    {
        return None;
    }
    earlier.complete::<tables::AirLossTotals>().ok()?;
    let history = earlier.complete::<tables::AirNavalPatrolHistories>().ok()?;
    if history != loaded.complete::<tables::AirNavalPatrolHistories>().ok()? {
        return None;
    }
    let mut changes = BTreeMap::new();
    for event in events {
        if event.game_hour != earlier.hour || event.amount_raw <= 0 {
            return None;
        }
        let key = (event.country, event.region, event.daily_slot);
        for channel in [event.family_base, event.family_base.checked_add(event.native_cause)?] {
            let amount = changes.entry((key, channel as usize)).or_insert(0_i64);
            *amount = amount.checked_add(event.amount_raw)?;
        }
    }
    let previous = before.complete::<tables::AirNavalPatrolHistories>().ok()?;
    for ((key, channel), amount) in changes {
        let value = |rows: &[AirNavalPatrolHistoryRow]| {
            let row = rows.iter().find(|r| r.level == 0 && (r.country, r.region, r.index) == key)?;
            row.channels().ok()?.get(channel).copied()
        };
        if value(history)?.checked_sub(value(previous)?)? != amount {
            return None;
        }
    }
    Some(true)
}

fn production_matches(before: &DecodedFrame, earlier: &DecodedFrame, loaded: &DecodedFrame) -> Option<bool> {
    let hour = loaded.hour;
    let totals = earlier.complete::<tables::ProducedValues>().ok()?;
    let read = totals.iter().find(|r| r.country == ProducedValueRow::CLOCK)?.as_of?;
    let values = |row: &&ProducedValueRow| row.country != ProducedValueRow::CLOCK;
    let previous = before.complete::<tables::ProducedValues>().ok()?;
    if read != hour
        || totals.iter().filter(values).ne(previous.iter().filter(values))
        || earlier.complete::<tables::ProductionLineOutput>().ok()? != before.complete::<tables::ProductionLineOutput>().ok()?
        || earlier.complete::<tables::ProductionCoverage>().ok()? != before.complete::<tables::ProductionCoverage>().ok()?
        || earlier.complete::<tables::ProductionTotals>().ok()? != before.complete::<tables::ProductionTotals>().ok()?
        || earlier.complete::<tables::RocketProductionOutput>().ok()? != before.complete::<tables::RocketProductionOutput>().ok()?
    {
        return None;
    }
    for (frame, restart) in [(earlier, false), (loaded, true)] {
        let coverage = frame.complete::<tables::ProductionCoverage>().ok()?;
        for source in [ProductionCoverageRow::LINES, ProductionCoverageRow::ROCKET] {
            let row = coverage.iter().find(|r| r.country == ProductionCoverageRow::RUN && r.source == source)?;
            let since = row.observation_since?;
            if row.units_unknown_from.is_some() || row.spending_unknown_from.is_some()
                || (restart && since != hour)
                || (!restart && since > read)
            {
                return None;
            }
        }
    }
    let reset = loaded.complete::<tables::ProducedValues>().ok()?.iter().find(|r| r.country == ProducedValueRow::CLOCK)?;
    Some(reset.since == Some(hour) && reset.as_of == Some(hour)
        && loaded.complete::<tables::ProductionLineOutput>().ok()?.iter().all(|r| r.since_hour == hour && r.units == 0 && r.exact)
        && loaded.complete::<tables::ProductionTotals>().ok()?.iter().all(|r| r.units == 0 && r.spent == replay_data::rows::Recorded::Value(0))
        && loaded.complete::<tables::RocketProductionOutput>().ok()?.iter().all(|r| r.units == 0 && r.spent_raw == 0))
}
