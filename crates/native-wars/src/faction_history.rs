use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{self, Hour, Input, Seed};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, Descriptor, Shape, handover};
use replay_data::rows::TableId;

use crate::factions::link;

pub static FACTION_HISTORY: Descriptor = Descriptor {
    name: "wars.faction-history",
    version: 1,
    title: "Faction membership history",
    shape: Shape::History,
    key: "Each member country's canonical holder slot as key, with the 64-bit recorded faction id as lane and id 1 while faction leader (ordinal 0) or 0 while member",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers while FactionMembers or CountryLinks is not complete, ends every run unseen and is a gap in the history; a member whose country link is not recorded at the hour has no run then",
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &FACTION_HISTORY,
    inputs: &[
        Input { table: TableId::FactionMembers, columns: &["faction", "ordinal"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    ],
    kind: Kind::History,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(FactionHistory::new()),
};

const MEMBERS_AT: usize = 0;
const LINKS_AT: usize = 1;

pub struct FactionHistory {
    out: HistoryOut,
    faction_col: usize,
    ordinal_col: usize,
    canonical_col: usize,
    placed: BTreeMap<u64, (u64, i64)>,
}

impl Default for FactionHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl FactionHistory {
    pub fn new() -> Self {
        Self {
            out: HistoryOut::new(),
            faction_col: fold::column(TableId::FactionMembers, "faction"),
            ordinal_col: fold::column(TableId::FactionMembers, "ordinal"),
            canonical_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            placed: BTreeMap::new(),
        }
    }

    fn dark(&mut self, dark: Dark) {
        self.placed.clear();
        self.out.dark(dark);
    }
}

impl Stream for FactionHistory {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let (members, links) = (at.input(MEMBERS_AT), at.input(LINKS_AT));
        let inputs = [(&members, TableId::FactionMembers), (&links, TableId::CountryLinks)];
        if let Some((table, id)) = inputs.iter().find(|(table, _)| !table.complete()) {
            self.dark(Dark::Blind(Arc::from(table.refusal(*id))));
            return;
        }
        let was_dark = self.out.lit();
        let quiet = inputs.iter().all(|(table, _)| table.quiet() && !table.moved);
        if quiet && !was_dark {
            return;
        }
        let mut next: BTreeMap<u64, (u64, i64)> = BTreeMap::new();
        for (row, raw) in members.rows() {
            let Some(faction) = members.number(self.faction_col, row).map(|v| v as u64).filter(|&id| id != 0) else { continue };
            let Some(slot) = link(&links, self.canonical_col, raw as u32) else { continue };
            let leader = i64::from(members.number(self.ordinal_col, row) == Some(0));
            next.insert(u64::from(slot), (faction, leader));
        }
        for &gone in self.placed.keys().filter(|k| !next.contains_key(k)) {
            self.out.absent(gone);
        }
        for (&slot, &(faction, leader)) in &next {
            let began = !was_dark && self.placed.get(&slot) != Some(&(faction, leader));
            self.out.present(slot, faction, leader, began);
        }
        self.placed = next;
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::HISTORY, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::HISTORY])?;
        self.out.import(handover::HISTORY, records)?;
        self.placed = self.out.open().map(|(key, presence)| (key, (presence.lane, presence.id))).collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::HISTORY, out)
    }
}
