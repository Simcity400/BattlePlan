#[cfg(target_arch = "x86_64")]
mod observe;

use super::{Result, Snapshot};
use replay_data::rows::{
    CountryPowerChangeRow, CountryPowerDailyCostRow, CountryPowerDailyRow,
    PoliticsCaptureCoverageRow, PowerCause, PowerCurrency, PowerOperation, PowerSite, Recorded,
    TableId, TableRows,
};
use std::collections::BTreeMap;

pub(in crate::native::game) const COUNTRY_INSTANCE: usize = 0xc;

#[derive(Default)]
struct Change {
    before: i64,
    requested: i64,
    after: i64,
}

impl Change {
    fn publish(
        &self,
        day: &CountryPowerDailyRow,
        currency: PowerCurrency,
        sequence: u64,
        changes: &mut Vec<CountryPowerChangeRow>,
    ) {
        let site = match currency {
            PowerCurrency::Political => PowerSite::AddPoliticalPowerNoDeficit,
            PowerCurrency::Command => PowerSite::AddCommandPower,
        };
        let common = CountryPowerChangeRow {
            country: day.country,
            instance: day.instance,
            epoch: day.epoch,
            hour: day.day_hour,
            currency,
            site,
            ..Default::default()
        };
        changes.push(CountryPowerChangeRow {
            sequence,
            operation: if self.requested < 0 {
                PowerOperation::Subtract
            } else {
                PowerOperation::Add
            },
            balance_before_raw: self.before,
            requested_delta_raw: Some(self.requested),
            cause: PowerCause::DailyGain,
            realized_delta_raw: Recorded::Value(self.after.wrapping_sub(self.before)),
            ..common.clone()
        });

        // As in the collector, the first event already contains the realized
        // delta. Correction rows explain the clamp without applying it twice.
        let mut correction =
            i128::from(self.after) - i128::from(self.before) - i128::from(self.requested);
        let mut ordinal = 0;
        while correction != 0 {
            ordinal += 1;
            let amount = correction.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
            changes.push(CountryPowerChangeRow {
                sequence: sequence + ordinal,
                operation: PowerOperation::Clamp,
                balance_before_raw: self.after,
                requested_delta_raw: Some(amount),
                cause: PowerCause::CapCorrection,
                realized_delta_raw: Recorded::Value(0),
                ..common.clone()
            });
            correction -= i128::from(amount);
        }
    }
}

#[derive(Default)]
pub(in crate::native) struct PowerBatch {
    owner: usize,
    status: usize,
    day: CountryPowerDailyRow,
    pp: Change,
    cp: Change,
    costs: Vec<CountryPowerDailyCostRow>,
    failure: Option<&'static str>,
}

struct Day {
    row: CountryPowerDailyRow,
    costs: Vec<CountryPowerDailyCostRow>,
}

#[derive(Default)]
pub(in crate::native) struct Output {
    armed: bool,
    previous: BTreeMap<u32, u32>,
    pending: Vec<PowerBatch>,
    days: BTreeMap<u32, Day>,
    sequence: u64,
}

impl Output {
    pub(in crate::native) fn begin(&mut self, armed: bool) {
        self.interrupt();
        self.armed = armed;
    }

    pub(in crate::native) fn interrupt(&mut self) {
        self.pending.clear();
        self.previous.clear();
        self.days.clear();
    }

    pub(in crate::native) fn observe(&mut self, batch: PowerBatch) {
        self.pending.push(batch);
    }

    fn drain(&mut self, epoch: u64, hour: i32) -> Result<Vec<CountryPowerChangeRow>> {
        let mut changes = Vec::new();
        let batches = std::mem::take(&mut self.pending);
        if hour.rem_euclid(24) == 0 {
            self.days.clear();
            if batches.is_empty() {
                return Err("native daily power pass was not observed");
            }
        }
        for batch in batches {
            if let Some(reason) = batch.failure {
                return Err(reason);
            }
            let PowerBatch {
                mut day,
                pp,
                cp,
                mut costs,
                ..
            } = batch;
            if day.day_hour != hour
                || hour.rem_euclid(24) != 0
                || day.pp_realized_delta_raw.is_none()
                || day.cp_realized_delta_raw.is_none()
                || self.days.contains_key(&day.country)
            {
                return Err("incomplete or duplicated native daily power pass");
            }
            // Reserve the same five sequence positions per mutation as the
            // collector so even extreme signed clamp corrections stay ordered.
            self.sequence = self
                .sequence
                .checked_add(10)
                .ok_or("native power sequence exhausted")?;
            let pp_sequence = self.sequence - 5;
            day.pp_sequence = Some(pp_sequence);
            day.cp_sequence = Some(self.sequence);
            day.epoch = epoch;
            pp.publish(&day, PowerCurrency::Political, pp_sequence, &mut changes);
            cp.publish(&day, PowerCurrency::Command, self.sequence, &mut changes);
            for cost in &mut costs {
                cost.epoch = epoch;
                cost.pp_sequence = pp_sequence;
            }
            self.days.insert(day.country, Day { row: day, costs });
        }
        changes.sort_unstable_by_key(|row| (row.country, row.sequence));
        Ok(changes)
    }

    pub(in crate::native) fn assemble(
        &mut self,
        snapshot: &mut Snapshot,
        epoch: u64,
        hour: i32,
        follows: bool,
    ) {
        let Some(coverage) = snapshot.tables.iter_mut().find_map(|rows| match rows {
            TableRows::PoliticsCaptureCoverage(rows) => Some(rows),
            _ => None,
        }) else {
            self.interrupt();
            return;
        };
        let changes = if !self.armed || !follows || self.previous.is_empty() {
            self.interrupt();
            Err("native daily power observation has no continuous interval")
        } else {
            self.drain(epoch, hour)
        };
        if changes.is_err() {
            self.days.clear();
        }
        let mut current = BTreeMap::new();
        for row in coverage {
            row.epoch = epoch;
            current.insert(row.country, row.instance);
            if changes.is_ok() && self.previous.get(&row.country) == Some(&row.instance) {
                row.since_hour = hour - 1;
                // A drained daily log does not witness arbitrary effects or
                // commands. Only the reconciled daily cost stream is covered.
                if self
                    .days
                    .get(&row.country)
                    .is_some_and(|day| day.row.instance == row.instance && !day.costs.is_empty())
                {
                    row.streams = PoliticsCaptureCoverageRow::PP_DAILY_COSTS;
                }
            }
        }
        self.previous = current;
        self.days
            .retain(|country, day| self.previous.get(country) == Some(&day.row.instance));
        match changes {
            Ok(changes) => snapshot.tables.extend([
                TableRows::CountryPowerChanges(changes),
                TableRows::CountryPowerDaily(
                    self.days.values().map(|day| day.row.clone()).collect(),
                ),
                TableRows::CountryPowerDailyCosts(
                    self.days
                        .values()
                        .flat_map(|day| day.costs.iter().cloned())
                        .collect(),
                ),
            ]),
            Err(reason) => {
                for table in [
                    TableId::CountryPowerChanges,
                    TableId::CountryPowerDaily,
                    TableId::CountryPowerDailyCosts,
                ] {
                    snapshot.unavailable.push((table, reason));
                }
            }
        }
    }
}
