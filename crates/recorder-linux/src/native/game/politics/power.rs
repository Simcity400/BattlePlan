mod government;
#[cfg(target_arch = "x86_64")]
mod observe;
pub(in crate::native::game) use government::Government;

use super::Result;
use collector_politics::{
    events::{Event, Kind, delta_operation},
    politics::{Ledger, TABLES},
};
use engine_events::politics_sites::{BalanceSnapshot, Literal};
use replay_data::rows::{
    PoliticsCaptureCoverageRow, PowerCause, PowerCurrency, PowerSite, TableId,
};
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};
use std::{collections::HashSet, io};

pub(in crate::native) struct Charge {
    pub(in crate::native::game) account: usize,
    pub(in crate::native::game) subject: usize,
    pub(in crate::native::game) event: Event,
    pub(in crate::native::game) focus: Vec<u8>,
}

#[derive(Default)]
pub(in crate::native) struct PowerBatch {
    owner: usize,
    status: usize,
    day: Event,
    pp: Event,
    cp: Event,
    components: Vec<Event>,
    failure: Option<&'static str>,
}

#[derive(Default)]
pub(in crate::native) struct Output {
    armed: bool,
    baseline: bool,
    epoch: u64,
    countries: HashSet<u32>,
    events: Vec<Event>,
    bytes: Vec<u8>,
    failure: Option<&'static str>,
    ledger: Ledger,
}

impl Output {
    pub(in crate::native) fn begin(&mut self, armed: bool) {
        self.interrupt();
        self.armed = armed;
    }

    pub(in crate::native) fn interrupt(&mut self) {
        self.countries.clear();
        self.events.clear();
        self.bytes.clear();
        self.failure = None;
        self.baseline = false;
    }

    pub(in crate::native) fn observe(&mut self, batch: PowerBatch) {
        if let Some(reason) = batch.failure {
            self.failure.get_or_insert(reason);
            return;
        }
        let day = batch.day;
        if batch.pp.requested != Some(day.net)
            || batch.cp.requested.is_none()
            || !self.countries.insert(day.country)
        {
            self.failure
                .get_or_insert("incomplete or duplicated native daily power pass");
            return;
        }
        self.events.extend(batch.components);
        self.events.push(day);
        for (mut gain, currency, site) in [
            (
                batch.pp,
                PowerCurrency::Political,
                PowerSite::AddPoliticalPowerNoDeficit,
            ),
            (batch.cp, PowerCurrency::Command, PowerSite::AddCommandPower),
        ] {
            gain.country = day.country;
            gain.instance = day.instance;
            gain.hour = day.hour;
            gain.currency = currency;
            gain.site = site;
            gain.cause = PowerCause::DailyGain;
            gain.operation = delta_operation(gain.cause, gain.requested);
            self.events.push(gain);
        }
    }

    pub(in crate::native) fn charge(&mut self, charge: Result<Box<Charge>>) {
        let mut charge = match charge {
            Ok(charge) => charge,
            Err(reason) => {
                self.failure.get_or_insert(reason);
                return;
            }
        };
        if !charge.focus.is_empty() {
            let literal = self.literal(&charge.focus);
            charge.event.identity.keys[0] = literal;
            charge.event.identity.keys[2] = literal;
        }
        self.events.push(charge.event);
    }

    fn literal(&mut self, bytes: &[u8]) -> Literal {
        let address = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        Literal {
            address,
            len: bytes.len(),
        }
    }

    pub(in crate::native) fn assemble(
        &mut self,
        frame: &mut FrameInput,
        balances: Vec<BalanceSnapshot>,
        continuous: bool,
    ) -> io::Result<()> {
        let hour = frame.hour;
        if !self.armed || balances.is_empty() {
            self.failure
                .get_or_insert("native daily power observation has no continuous interval");
        } else if !continuous || !self.baseline {
            self.failure
                .get_or_insert(collector_politics::politics::OBSERVATION_RESTARTED);
        } else if hour.rem_euclid(24) == 0 && self.countries.is_empty() {
            self.failure
                .get_or_insert("native daily power pass was not observed");
        } else if self.events.iter().any(|event| match event.kind {
            Kind::Power | Kind::Government if event.cause != PowerCause::DailyGain => {
                event.hour != hour && event.hour.checked_add(1) != Some(hour)
            }
            _ => event.hour != hour || hour.rem_euclid(24) != 0,
        }) {
            self.failure
                .get_or_insert("native power event outside its observation interval");
        }
        let failure = self.failure.take();
        if failure.is_some() {
            self.interrupt();
            self.epoch = self
                .epoch
                .checked_add(1)
                .ok_or_else(|| io::Error::other("native power epoch exhausted"))?;
        }
        self.baseline = !balances.is_empty();
        self.countries.clear();
        self.ledger.assemble_observed(
            frame,
            self.epoch,
            PoliticsCaptureCoverageRow::PP_DAILY_COSTS,
            std::mem::take(&mut self.events),
            std::mem::take(&mut self.bytes),
            balances,
        )?;
        for table in TABLES {
            if let Some(reason) = failure
                && table != TableId::PoliticsCaptureCoverage
            {
                frame.tables[table.index()] = TableInput::Sampled(TableView::Unavailable {
                    reason: reason.into(),
                });
            }
            frame.metrics.table_ns[table.index()] = READ_TIME_NOT_RECORDED;
        }
        Ok(())
    }
}
