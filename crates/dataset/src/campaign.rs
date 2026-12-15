use replay_data::rows::TableId;

use crate::definitions::Definitions;
use crate::fold::{In, Input, column};

pub const INPUT: Input = Input { table: TableId::Campaign, columns: &["start"], keyed: false };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    held: Held,
    define: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    Unread,
    NotInFile,
    Recorded(Option<i32>),
}

impl Start {
    pub fn new(definitions: &Definitions) -> Self {
        Self::with_define(definitions.game_start().ok())
    }

    pub fn with_define(define: Option<i32>) -> Self {
        Self { held: Held::Unread, define }
    }

    pub fn read(&mut self, campaign: &In<'_>) {
        if campaign.quiet() && self.held != Held::Unread {
            return;
        }
        let Some(slot) = campaign.find(0) else { return };
        let at = column(TableId::Campaign, "start");
        self.held = if campaign.recorded(at, slot) { Held::Recorded(campaign.number(at, slot).and_then(|start| i32::try_from(start).ok())) } else { Held::NotInFile };
    }

    pub fn hour(&self) -> Option<i32> {
        match self.held {
            Held::Recorded(start) => start,
            Held::Unread | Held::NotInFile => self.define,
        }
    }

    pub fn began_by(&self, hour: i64) -> bool {
        self.hour().is_some_and(|start| hour <= i64::from(start))
    }
}
