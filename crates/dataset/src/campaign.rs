use replay_data::rows::TableId;
use widget_data::model::CodecError;

use crate::definitions::Definitions;
use crate::fold::{In, Input, column};
use crate::handover::{self, Scalars};

pub const INPUT: Input = Input { table: TableId::Campaign, columns: &["start"], keyed: false };

pub struct Start {
    read: bool,
    recorded: Option<i32>,
    define: Option<i32>,
    told: Scalars,
    told_kept: Scalars,
}

impl Start {
    pub fn new(definitions: &Definitions) -> Self {
        Self::with_define(definitions.game_start().ok())
    }

    pub fn with_define(define: Option<i32>) -> Self {
        Self { read: false, recorded: None, define, told: Scalars::default(), told_kept: Scalars::default() }
    }

    #[must_use = "a fold judges again what it judged by the start when the start changes"]
    pub fn read(&mut self, campaign: &In<'_>) -> bool {
        if campaign.quiet() && self.read {
            return false;
        }
        let Some(slot) = campaign.find(0) else { return false };
        let at = column(TableId::Campaign, "start");
        let was = self.hour();
        self.read = true;
        self.recorded = campaign.recorded(at, slot).then(|| campaign.number(at, slot).and_then(|start| i32::try_from(start).ok())).flatten();
        self.hour() != was
    }

    pub fn hour(&self) -> Option<i32> {
        self.recorded.or(self.define)
    }

    pub fn began_by(&self, hour: i64) -> bool {
        self.hour().is_some_and(|start| hour <= i64::from(start))
    }

    fn record(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.bool(self.read);
            w.opt(&self.recorded, |w, start| w.i64(i64::from(*start)));
        })
    }

    pub fn export(&self, part: u8, out: &mut dyn FnMut(u128, &[u8])) {
        out(handover::key(part, 0), &self.record());
    }

    pub fn import(&mut self, part: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.told.import();
        self.told_kept.import();
        (self.read, self.recorded) = (false, None);
        for (_, bytes) in handover::of(records, part) {
            (self.read, self.recorded) = handover::read("campaign start", bytes, |r| Ok((r.bool()?, r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?)))?;
        }
        Ok(())
    }

    pub fn changed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let now = self.record();
        self.told.changed(handover::key(part, 0), now, out)
    }

    pub fn changed_kept(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let now = self.record();
        self.told_kept.changed(handover::key(part, 0), now, out)
    }
}
