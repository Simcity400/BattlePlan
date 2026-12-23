use std::collections::{BTreeMap, BTreeSet};

use recording::{At, Choices, Generation, Reader, Refusal, links};
use recording_format::{Hour, RecordingFile, RunDir};
use replay_data::rows::{
    AirNavalPatrolHistoryRow, ClockRow, EQUIPMENT_DESTRUCTION_PARTIAL_REASON, EquipmentLossCoverageRow, NavalLossTotalRow,
    PoliticsCaptureCoverageRow, ProducedValueRow, ProductionCoverageRow, Recorded, TableId, tables,
};
use replay_frame::frame::{DecodedFrame, TableView};

use crate::back::{NOT_ASSEMBLED, refused};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Reading {
    Air,
    Bombing,
    Production,
    Lines,
    Refits,
    Months,
    Construction,
    Equipment,
    Power,
    Naval,
    Battles,
}

impl Reading {
    fn for_dataset(name: &str) -> Option<Self> {
        Some(match name {
            "air.losses" => Self::Air,
            "air.bombing" | "air.bombing-totals" => Self::Bombing,
            "production.produced" | "production.produced-types" | "production.produced-models"
            | "production.spending" | "wars.scoreboard" => Self::Production,
            "production.lines" | "production.conversions" => Self::Lines,
            "naval.refit-history" => Self::Refits,
            "production.spending-months" | "production.spending-month-totals" => Self::Months,
            "production.construction" => Self::Construction,
            "production.losses" => Self::Equipment,
            "politics.power-spending" => Self::Power,
            "naval.losses" | "naval.sunk-classes" => Self::Naval,
            "land.leader-choices" | "land.leader-career" => Self::Battles,
            _ => return None,
        })
    }

    fn tables(self) -> &'static [TableId] {
        use TableId::*;
        match self {
            Self::Air => &[AirNavalPatrolHistories, AirLossEvents, AirLossTotals],
            Self::Bombing => &[BuildingBombingDamage, BombingTotals],
            Self::Production => &[Clock, ProducedValues, ProductionCoverage, ProductionTotals, ProductionLineOutput, RocketProductionOutput],
            Self::Lines => &[ProductionLines, ProductionLineConversions],
            Self::Refits => &[NavalRefitProgress, NavalRefitShips],
            Self::Months => &[DockyardRepairRates],
            Self::Construction => &[Clock, ConstructionLineOutput, ConstructionSpend],
            Self::Equipment => &[EquipmentLossTotals, EquipmentLossCoverage, EquipmentDestruction, ShipLosses, LendLeaseEquipment],
            Self::Power => &[Countries, PoliticsCaptureCoverage, CountryPowerChanges, PowerSpendPayments, PowerSpendDays, PowerSpendGains],
            Self::Naval => &[SunkShips, SunkConvoys, NavalLossTotals],
            Self::Battles => &[LeaderBattleTotals, LandCombatDetails, NavalCombatDetails],
        }
    }
}

#[derive(Default)]
pub(super) struct Readings(BTreeSet<Reading>);

impl Readings {
    pub(super) fn request(&mut self, name: &str) {
        let Some(reading) = Reading::for_dataset(name) else { return };
        self.0.insert(reading);
        if matches!(reading, Reading::Lines | Reading::Refits | Reading::Months | Reading::Equipment) {
            self.0.insert(Reading::Production);
        }
        if reading == Reading::Refits {
            self.0.insert(Reading::Lines);
        }
        if reading == Reading::Equipment {
            self.0.insert(Reading::Naval);
        }
    }

    pub(super) fn any(&self) -> bool {
        !self.0.is_empty()
    }

    pub(super) fn covers(&self, name: &str) -> bool {
        Reading::for_dataset(name).is_some_and(|reading| self.0.contains(&reading))
    }

    pub(super) fn joined(&mut self, other: &Self) {
        self.0.extend(&other.0);
    }

    pub(super) fn holds_all(&self, other: &Self) -> bool {
        other.0.is_subset(&self.0)
    }

    pub(super) fn both(&self, other: &Self) -> Self {
        Self(self.0.intersection(&other.0).copied().collect())
    }

    pub(super) fn verified(&self, reader: &Reader, src: &RecordingFile, parent: &RunDir, child: &RunDir, hour: Hour) -> Result<Self, String> {
        if !self.any() || parent.through <= hour || parent.start.first >= hour || child.start.first != hour || child.start.loaded.is_some_and(|h| h != hour) {
            return Ok(Self::default());
        }
        let counters = |dir: &RunDir| links::read_counters(src, dir, hour).map_err(|why| why.to_string());
        let (Some(saved), Some(seen)) = (counters(parent)?, counters(child)?) else { return Ok(Self::default()) };
        if !links::follows(&saved, &seen) {
            return Ok(Self::default());
        }
        if reader.file().is_none_or(|file| file.revision() != src.revision()) {
            return Err("the reader holds another revision of the recording".to_owned());
        }
        let mut tables: Vec<_> = self.0.iter().flat_map(|reading| reading.tables().iter().copied()).collect();
        tables.sort_unstable_by_key(|table| table.index());
        tables.dedup();
        let asked: Vec<_> = tables.iter().copied().map(recording::TableId::from).collect();
        let frame = |dir: &RunDir, hour| -> Result<DecodedFrame, String> {
            let alone = Choices { parents: BTreeMap::from([(dir.run, None)]) };
            let line = reader.line(u64::from(dir.run.0), &alone).map_err(|why| why.to_string())?;
            let at = At { revision: reader.revision(), line: line.id, hour };
            let mut batch = reader.batch(&Generation::new(0));
            let slot = batch.rows(&at, &asked);
            let rows = batch.run(None).take(slot).map_err(|why| format!("{why:?}"))?;
            match tables.iter().find_map(|&table| Some((table, rows.failure(table)?))) {
                Some((table, why)) => Err(format!("{table:?} could not be read at hour {hour}: {why}")),
                None => Ok(rows.into_frame()),
            }
        };
        let before = frame(parent, hour - 1)?;
        let earlier = frame(parent, hour)?;
        let loaded = frame(child, hour)?;
        let production = self.0.contains(&Reading::Production) && production_matches(&before, &earlier, &loaded) == Some(true);
        let lines = production && self.0.contains(&Reading::Lines)
            && same(&before, &earlier, TableId::ProductionLineConversions)
            && same(&earlier, &loaded, TableId::ProductionLines);
        let naval = self.0.contains(&Reading::Naval) && naval_matches(&before, &earlier, &loaded) == Some(true);
        let verified = self.0.iter().copied().filter(|reading| match reading {
            Reading::Air => air_matches(&before, &earlier, &loaded) == Some(true),
            Reading::Bombing => bombing_matches(&before, &earlier, &loaded) == Some(true),
            Reading::Production => production,
            Reading::Lines => lines,
            Reading::Refits => lines && same(&earlier, &loaded, TableId::NavalRefitProgress) && same(&earlier, &loaded, TableId::NavalRefitShips),
            Reading::Months => production && same(&earlier, &loaded, TableId::DockyardRepairRates),
            Reading::Construction => construction_matches(&before, &earlier, &loaded) == Some(true),
            Reading::Equipment => production && naval && equipment_matches(&before, &earlier, &loaded) == Some(true),
            Reading::Power => power_matches(&earlier, &loaded) == Some(true),
            Reading::Naval => naval,
            Reading::Battles => same(&before, &earlier, TableId::LeaderBattleTotals)
                && same(&earlier, &loaded, TableId::LandCombatDetails)
                && same(&earlier, &loaded, TableId::NavalCombatDetails)
                && loaded.complete::<tables::LeaderBattleTotals>().is_ok_and(|rows| rows.is_empty()),
        }).collect();
        Ok(Self(verified))
    }
}

pub(super) fn load_hour_follows(reader: &Reader, src: &RecordingFile, parent: &RunDir, child: &RunDir, hour: Hour, dataset: &str) -> Result<bool, Refusal> {
    let unread = |why: String| refused(NOT_ASSEMBLED, format!("whether {dataset} runs on across the load at hour {hour} could not be read: {why}"));
    if links::read_rereads(src, parent, child, hour).map_err(|why| unread(why.to_string()))? {
        return Ok(true);
    }
    let mut requested = Readings::default();
    requested.request(dataset);
    Ok(requested.verified(reader, src, parent, child, hour).map_err(unread)?.covers(dataset))
}

fn same(a: &DecodedFrame, b: &DecodedFrame, table: TableId) -> bool {
    let left = &*a.tables[table.index()];
    matches!(left, TableView::Complete(_)) && left == &*b.tables[table.index()]
}

fn clock(frame: &DecodedFrame) -> Option<&ClockRow> {
    let [clock] = frame.complete::<tables::Clock>().ok()? else { return None };
    (clock.hour == frame.hour).then_some(clock)
}

fn partial_interval(frame: &DecodedFrame, table: TableId) -> bool {
    matches!(&*frame.tables[table.index()], TableView::Unavailable { reason }
        if reason == "event ledger first/branch/recovery interval is partial")
}

fn power_matches(earlier: &DecodedFrame, loaded: &DecodedFrame) -> Option<bool> {
    for frame in [earlier, loaded] {
        if !frame.complete::<tables::CountryPowerChanges>().ok()?.is_empty()
            || !frame.complete::<tables::PowerSpendPayments>().ok()?.is_empty()
            || !frame.complete::<tables::PowerSpendDays>().ok()?.is_empty()
            || !frame.complete::<tables::PowerSpendGains>().ok()?.is_empty()
        {
            return None;
        }
    }
    let old = earlier.complete::<tables::Countries>().ok()?;
    let new = loaded.complete::<tables::Countries>().ok()?;
    let witnesses = earlier.complete::<tables::PoliticsCaptureCoverage>().ok()?;
    let restart = loaded.complete::<tables::PoliticsCaptureCoverage>().ok()?;
    let streams = PoliticsCaptureCoverageRow::PP | PoliticsCaptureCoverageRow::CP;
    if old.is_empty() || old.len() != new.len() || old.len() != witnesses.len() || old.len() != restart.len() {
        return None;
    }
    Some(old.iter().zip(new).enumerate().all(|(index, (saved, current))| {
        let prior = &witnesses[index];
        let now = &restart[index];
        saved.id == current.id && saved.canonical_slot == current.canonical_slot
            && saved.political_power_raw.is_some() && saved.political_power_raw == current.political_power_raw
            && saved.command_power_raw == current.command_power_raw
            && prior.country == saved.id && now.country == current.id && prior.instance == now.instance
            && prior.through_hour == earlier.hour && prior.since_hour < earlier.hour
            && prior.streams & streams == streams && prior.epoch.checked_add(1) == Some(now.epoch)
            && now.since_hour == loaded.hour && now.through_hour == loaded.hour
    }))
}

fn bombing_matches(before: &DecodedFrame, earlier: &DecodedFrame, loaded: &DecodedFrame) -> Option<bool> {
    Some(earlier.complete::<tables::BuildingBombingDamage>().ok()?.is_empty()
        && same(before, earlier, TableId::BombingTotals)
        && partial_interval(loaded, TableId::BuildingBombingDamage)
        && loaded.complete::<tables::BombingTotals>().ok()?.is_empty())
}

fn air_matches(before: &DecodedFrame, earlier: &DecodedFrame, loaded: &DecodedFrame) -> Option<bool> {
    let events = earlier.complete::<tables::AirLossEvents>().ok()?;
    if !partial_interval(loaded, TableId::AirLossEvents)
        || !loaded.complete::<tables::AirLossTotals>().ok()?.is_empty()
    {
        return None;
    }
    earlier.complete::<tables::AirLossTotals>().ok()?;
    let history = earlier.complete::<tables::AirNavalPatrolHistories>().ok()?;
    if history != loaded.complete::<tables::AirNavalPatrolHistories>().ok()? {
        return None;
    }
    if events.is_empty() {
        return Some(same(before, earlier, TableId::AirLossTotals));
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
    let current = read == hour || (read < hour
        && clock(earlier)?.production_sample == Recorded::Value(Some(read))
        && clock(loaded)?.production_sample == Recorded::Value(Some(hour)));
    if !current
        || totals.iter().filter(values).ne(previous.iter().filter(values))
        || !same(before, earlier, TableId::ProductionLineOutput)
        || !same(before, earlier, TableId::ProductionCoverage)
        || !same(before, earlier, TableId::ProductionTotals)
        || !same(before, earlier, TableId::RocketProductionOutput)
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
        && loaded.complete::<tables::ProductionLineOutput>().ok()?.iter().all(|r| r.since_hour == hour && r.units == 0 && r.exact && r.spent_raw == Recorded::Value(Some(0)))
        && loaded.complete::<tables::ProductionTotals>().ok()?.iter().all(|r| r.units == 0 && r.spent == Recorded::Value(0))
        && loaded.complete::<tables::RocketProductionOutput>().ok()?.iter().all(|r| r.since_hour == hour && r.units == 0 && r.spent_raw == 0 && r.exact && r.units_exact))
}

fn construction_matches(before: &DecodedFrame, earlier: &DecodedFrame, loaded: &DecodedFrame) -> Option<bool> {
    let hour = loaded.hour;
    let Recorded::Value(Some(read)) = clock(earlier)?.construction_sample else { return None };
    Some(read <= hour && (read == hour || clock(before)?.construction_sample == Recorded::Value(Some(read)))
        && clock(loaded)?.construction_sample == Recorded::Value(Some(hour))
        && same(before, earlier, TableId::ConstructionLineOutput)
        && same(before, earlier, TableId::ConstructionSpend)
        && loaded.complete::<tables::ConstructionLineOutput>().ok()?.iter().all(|r| {
            r.since_hour == hour && r.exact && !r.linked && r.ticks == 0 && r.repair_ticks == 0
                && r.construction_raw == 0 && r.repair_raw == 0 && r.bank_raw == 0 && r.instant_raw == 0 && r.carry_raw == 0
        })
        && loaded.complete::<tables::ConstructionSpend>().ok()?.iter().all(|r| r.total == Recorded::Value(0) && r.unknown == 0))
}

fn naval_matches(before: &DecodedFrame, earlier: &DecodedFrame, loaded: &DecodedFrame) -> Option<bool> {
    use NavalLossTotalRow as Loss;
    if !same(before, earlier, TableId::NavalLossTotals)
        || !same(earlier, loaded, TableId::SunkShips) || !same(earlier, loaded, TableId::SunkConvoys)
    {
        return None;
    }
    for (frame, restart) in [(earlier, false), (loaded, true)] {
        let totals = frame.complete::<tables::NavalLossTotals>().ok()?;
        for kind in [Loss::SHIPS, Loss::CONVOYS] {
            let run = totals.iter().find(|r| r.slot == Loss::RUN && r.country == Loss::RUN && r.kind == kind)?;
            let Recorded::Value(since) = run.counted_from else { return None };
            if run.known != Recorded::Value(true) || since > frame.hour || (restart && since != frame.hour) || run.lost_from != Recorded::Value(None) {
                return None;
            }
        }
    }
    Some(loaded.complete::<tables::NavalLossTotals>().ok()?.iter().all(|r| r.slot == Loss::RUN))
}

fn equipment_matches(before: &DecodedFrame, earlier: &DecodedFrame, loaded: &DecodedFrame) -> Option<bool> {
    use EquipmentLossCoverageRow as Coverage;
    for (frame, expected, reason) in [
        (earlier, Coverage::DRAIN_STATE_COMPLETE, ""),
        (loaded, Coverage::DRAIN_STATE_PARTIAL_INTERVAL, EQUIPMENT_DESTRUCTION_PARTIAL_REASON),
    ] {
        let run = frame.complete::<tables::EquipmentLossCoverage>().ok()?.iter()
            .find(|r| r.slot == Coverage::RUN && r.country == Coverage::RUN)?;
        if run.drain_state != Recorded::Value(expected) || run.withheld_from != Recorded::Value(None)
            || !matches!(&run.drain, Recorded::Value(text) if text == reason.as_bytes())
        {
            return None;
        }
    }
    Some(earlier.complete::<tables::EquipmentDestruction>().ok()?.is_empty()
        && earlier.complete::<tables::ShipLosses>().ok()?.is_empty()
        && same(before, earlier, TableId::EquipmentLossTotals)
        && same(earlier, loaded, TableId::LendLeaseEquipment)
        && loaded.complete::<tables::EquipmentLossTotals>().is_ok())
}
