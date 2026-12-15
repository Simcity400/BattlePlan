use replay_data::rows::TableId;

use crate::definitions::Definitions;
use crate::fold::{In, Input, column};

pub const INPUT: Input = Input { table: TableId::Campaign, columns: &["start"], keyed: false };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    read: bool,
    recorded: Option<i32>,
    define: Option<i32>,
}

impl Start {
    pub fn new(definitions: &Definitions) -> Self {
        Self::with_define(definitions.game_start().ok())
    }

    pub fn with_define(define: Option<i32>) -> Self {
        Self { read: false, recorded: None, define }
    }

    pub fn read(&mut self, campaign: &In<'_>) {
        if campaign.quiet() && self.read {
            return;
        }
        let Some(slot) = campaign.find(0) else { return };
        let at = column(TableId::Campaign, "start");
        self.read = true;
        self.recorded = campaign.recorded(at, slot).then(|| campaign.number(at, slot).and_then(|start| i32::try_from(start).ok())).flatten();
    }

    pub fn hour(&self) -> Option<i32> {
        self.recorded.or(self.define)
    }

    pub fn began_by(&self, hour: i64) -> bool {
        self.hour().is_some_and(|start| hour <= i64::from(start))
    }
}
