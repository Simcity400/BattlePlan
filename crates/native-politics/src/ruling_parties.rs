use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::handover;
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, Descriptor, Facts, Instance, Shape};
use replay_data::rows::TableId;
use views::series::part_key;

use crate::parties::party_part;

pub(crate) static RULING_PARTIES: Descriptor = Descriptor {
    name: "politics.ruling-party",
    version: 2,
    title: "Ruling party by country",
    shape: Shape::History,
    key: "A run for each party that ruled a holder slot: key (slot << 32) | part, the part numbering the ideology as politics.parties numbers it; lane the holder slot; id 0",
    columns: &[],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour is dark, naming why, while who holds each tag or PoliticalParties is not complete, and through hours no session recorded; a slot whose parties mark none ruling, more than one ruling, or a ruling party without a recorded token holds no run at that hour; a run whose start was not seen is held before",
};

const PARTIES: Input = Input { table: TableId::PoliticalParties, columns: &["is_ruling", "token"], keyed: false };

pub static DATASET: StreamDataset = StreamDataset { descriptor: &RULING_PARTIES, inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], PARTIES], kind: Kind::History, seed: Seed::HourBefore, open, stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Spans, dataset::form::Carry::Local, dataset::form::Served::Windows)) };

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(RulingParties::new(Arc::clone(&facts.definitions)))
}

pub fn run_slot(key: u64) -> u32 {
    (key >> 32) as u32
}

pub(crate) fn run_part(key: u64) -> u32 {
    key as u32
}

pub(crate) struct RulingParties {
    definitions: Arc<Definitions>,
    out: HistoryOut,
    holding: Holding,
    columns: [usize; 2],
    rows: HashMap<u32, BTreeMap<u32, Option<String>>>,
    complete: bool,
    seen: u64,
    placed: BTreeMap<u32, u64>,
}

impl RulingParties {
    fn new(definitions: Arc<Definitions>) -> Self {
        Self {
            definitions,
            out: HistoryOut::new(),
            holding: Holding::default(),
            columns: ["is_ruling", "token"].map(|name| fold::column(TableId::PoliticalParties, name)),
            rows: HashMap::new(),
            complete: false,
            seen: u64::MAX,
            placed: BTreeMap::new(),
        }
    }

    fn ruling_token(&self, table: &In<'_>, row: u32) -> Option<Option<String>> {
        (table.number(self.columns[0], row).unwrap_or(0) != 0).then(|| table.text(self.columns[1], row).and_then(|raw| std::str::from_utf8(raw).ok()).filter(|text| !text.is_empty()).map(str::to_owned))
    }

    fn ruling(&self, slot: u32) -> Option<u64> {
        if !self.holding.held(slot) {
            return None;
        }
        let parties = self.holding.ids_of_slot(slot).find_map(|id| self.rows.get(&id))?;
        let mut ruling = parties.values();
        match (ruling.next(), ruling.next()) {
            (Some(Some(token)), None) => Some(part_key(u64::from(slot), party_part(&self.definitions, token))),
            _ => None,
        }
    }

    fn dark(&mut self, dark: Dark) {
        self.placed.clear();
        self.out.dark(dark);
    }
}

impl Stream for RulingParties {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rekeyed = self.holding.update(&at.input(0), &at.input(1));
        let table = at.input(2);
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let mut all = false;
        if !table.complete() {
            self.rows.clear();
            self.complete = false;
        } else if table.whole || table.moved || !self.complete {
            self.rows.clear();
            for (row, key) in table.rows() {
                if let Some(token) = self.ruling_token(&table, row) {
                    self.rows.entry((key >> 32) as u32).or_default().insert(key as u32, token);
                }
            }
            self.complete = true;
            all = true;
        } else if !table.quiet() {
            let touched: Vec<(u32, u128)> = table.touched();
            for &(_, key) in table.deleted().iter().chain(&touched) {
                let id = (key >> 32) as u32;
                if let Some(parties) = self.rows.get_mut(&id) {
                    parties.remove(&(key as u32));
                    if parties.is_empty() {
                        self.rows.remove(&id);
                    }
                }
                ids.insert(id);
            }
            for (row, key) in touched {
                if let Some(token) = self.ruling_token(&table, row) {
                    self.rows.entry((key >> 32) as u32).or_default().insert(key as u32, token);
                }
            }
        }
        if let Some(why) = self.holding.refused() {
            let why = Arc::from(why);
            self.dark(Dark::Blind(why));
            return;
        }
        if !table.complete() {
            let why = table.refused("Political parties are");
            self.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        let lit = self.out.lit();
        let holders_changed = self.holding.version() != self.seen;
        self.seen = self.holding.version();
        let slots: BTreeSet<u32> = if lit || all || holders_changed {
            self.holding.slots().chain(self.placed.keys().copied()).collect()
        } else {
            ids.iter().flat_map(|&id| self.holding.slots_of_id(id).collect::<Vec<_>>()).chain(rekeyed).collect()
        };
        for slot in slots {
            let next = self.ruling(slot);
            let before = self.placed.remove(&slot);
            if let Some(gone) = before.filter(|key| next != Some(*key)) {
                self.out.absent(gone);
            }
            if let Some(key) = next {
                self.out.present(key, u64::from(slot), 0, !lit && before != Some(key));
                self.placed.insert(slot, key);
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.holding = Holding::default();
        self.rows.clear();
        self.complete = false;
        self.seen = u64::MAX;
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
        for (key, presence) in self.out.open() {
            let slot = u32::try_from(presence.lane).map_err(|_| format!("a handed-over ruling run {key:#x} names no holder slot"))?;
            self.placed.insert(slot, key);
        }
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::HISTORY, out)
    }
}
