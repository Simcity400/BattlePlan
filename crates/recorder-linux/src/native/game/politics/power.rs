mod government;
#[cfg(target_arch = "x86_64")]
mod observe;
#[cfg(target_arch = "x86_64")]
mod writers;
pub(in crate::native::game) use government::Government;
#[cfg(target_arch = "x86_64")]
pub(in crate::native::game) use writers::Writers;

use super::Result;
use collector_politics::{
    events::{Event, Kind},
    politics::{Ledger, TABLES},
};
use engine_events::politics_sites::{BalanceSnapshot, Literal};
use replay_data::rows::{
    PoliticsCaptureCoverageRow, PowerCause, PowerCurrency, PowerOriginKind, TableId,
};
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};
use std::{collections::HashMap, io};

#[derive(Default)]
pub(in crate::native) struct Charge {
    event: Event,
    item: Vec<u8>,
    slot: Vec<u8>,
    origin: Vec<u8>,
}

#[derive(Default)]
pub(in crate::native) struct PowerBatch {
    owner: usize,
    day: Event,
    components: Vec<Event>,
    failure: Option<&'static str>,
}

struct Daily {
    net: i64,
    political: bool,
    command: bool,
}

#[derive(Default)]
pub(in crate::native) struct Output {
    armed: bool,
    baseline: bool,
    epoch: u64,
    countries: HashMap<u32, Daily>,
    events: Vec<Event>,
    bytes: Vec<u8>,
    failure: Option<&'static str>,
    ledger: Ledger,
}

impl Output {
    pub(in crate::native) fn begin(&mut self) {
        self.interrupt();
        self.armed = true;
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
        let daily = Daily {
            net: day.net,
            political: false,
            command: false,
        };
        if self.countries.insert(day.country, daily).is_some() {
            self.failure
                .get_or_insert("incomplete or duplicated native daily power pass");
            return;
        }
        self.events.extend(batch.components);
        self.events.push(day);
    }

    pub(in crate::native) fn charge(&mut self, charge: Result<Box<Charge>>) {
        let mut charge = match charge {
            Ok(charge) => charge,
            Err(reason) => {
                self.failure.get_or_insert(reason);
                return;
            }
        };
        let event = &mut charge.event;
        if event.cause == PowerCause::DailyGain {
            let valid =
                self.countries
                    .get_mut(&event.country)
                    .is_some_and(|day| match event.currency {
                        PowerCurrency::Political => {
                            event.requested == Some(day.net)
                                && !std::mem::replace(&mut day.political, true)
                        }
                        PowerCurrency::Command => {
                            day.political && !std::mem::replace(&mut day.command, true)
                        }
                    });
            if !valid {
                self.failure
                    .get_or_insert("unexpected native daily power gain");
                return;
            }
        }
        event.identity.keys[0] = self.literal(&charge.item);
        event.identity.keys[1] = self.literal(&charge.slot);
        if !charge.origin.is_empty() {
            event.identity.keys[2] = self.literal(&charge.origin);
        } else if matches!(
            event.identity.origin_kind,
            PowerOriginKind::Focus | PowerOriginKind::Decision
        ) {
            event.identity.keys[2] = event.identity.keys[0];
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
        } else if hour.rem_euclid(24) == 0
            && (self.countries.is_empty() || self.countries.values().any(|day| !day.command))
        {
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
            PoliticsCaptureCoverageRow::ALL_STREAMS,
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
