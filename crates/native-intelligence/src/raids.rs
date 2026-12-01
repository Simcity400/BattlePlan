use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, ParamSpec, Shape};
use game_model::raids::{launched, succeeded};
use replay_data::rows::TableId;

pub const ABSENT: &str = "The country has no raid counted since raids were last read without a break";

pub static RAIDS: Descriptor = Descriptor {
    name: "intelligence.raids",
    version: 1,
    title: "Raid tally by country",
    shape: Shape::Series,
    key: "The raiding country's slot as the raid records it (the slot of world.countries' TAG#slot rows, which give its name, colour and flag)",
    columns: &[ColumnSpec::new(
        "raids",
        CellKind::Value,
        "Raids the country launched (or, with count=succeeded, that ended in success or critical success), counted from the start of the recording's current stretch; the count starts again after a gap or an hour Raids is not complete, since raids in a stretch the recording did not see cannot be counted",
    )
    .label("Raids")],
    cadence: Cadence::Hourly,
    content: false,
    params: &[ParamSpec {
        name: "count",
        choices: &["launched", "succeeded"],
        default: "launched",
        meaning: "launched counts each raid once when it is first seen under way or travelling; succeeded counts each raid once when it is first seen ended in success or critical success (limited success is not success)",
    }],
    missing: "The hour is dark while Raids is not complete, and the counts start again after it; a country with no counted raid is absent, never zero; a raid whose phase or outcome is not recorded at an hour is not counted at that hour",
};

const RAID_FIELDS: [&str; 4] = ["parent_slot", "phase", "outcome", "travelled"];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &RAIDS,
    inputs: &[Input { table: TableId::Raids, columns: &RAID_FIELDS, keyed: false }],
    kind: Kind::Series,
    seed: Seed::RunStart,
    open: |instance, _| Box::new(Raids::new(instance.params.get("count") == Some("succeeded"))),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Episode {
    raider: u32,
    phase: i32,
    counted: bool,
}

pub struct Raids {
    succeeded: bool,
    out: SeriesOut,
    episodes: HashMap<u128, Episode>,
    counts: BTreeMap<u32, i64>,
    fields: [usize; 4],
}

impl Raids {
    pub fn new(succeeded: bool) -> Self {
        Self { succeeded, out: SeriesOut::new(ABSENT), episodes: HashMap::new(), counts: BTreeMap::new(), fields: RAID_FIELDS.map(|f| fold::column(TableId::Raids, f)) }
    }

    fn restart(&mut self) {
        self.episodes.clear();
        let keys: Vec<u64> = self.out.keys().collect();
        for key in keys {
            self.out.gone(key);
        }
        self.counts.clear();
    }

    fn see(&mut self, rows: &In<'_>, slot: u32, key: u128, changed: &mut BTreeSet<u32>) {
        let [raider, phase, outcome, travelled] = self.fields;
        let (Some(raider), Some(phase), Some(outcome)) = (rows.number(raider, slot), rows.number(phase, slot), rows.number(outcome, slot)) else { return };
        let (raider, phase, outcome) = (raider as u32, phase as i32, outcome as i32);
        let counts = if self.succeeded { succeeded(phase, outcome) } else { launched(phase, rows.number(travelled, slot)) };
        let fresh = Episode { raider, phase, counted: false };
        let episode = self.episodes.entry(key).or_insert(fresh);
        if episode.raider != raider || phase < episode.phase {
            *episode = fresh;
        }
        episode.phase = phase;
        if counts && !episode.counted {
            episode.counted = true;
            *self.counts.entry(raider).or_default() += 1;
            changed.insert(raider);
        }
    }
}

impl Stream for Raids {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.restart();
        }
        let rows = at.input(0);
        if !rows.complete() {
            self.out.dark(Dark::Blind(Arc::from(rows.refusal(TableId::Raids))));
            self.restart();
            return;
        }
        let mut changed: BTreeSet<u32> = BTreeSet::new();
        if rows.whole || rows.moved {
            let listed = rows.rows();
            let present: BTreeSet<u128> = listed.iter().map(|&(_, key)| key).collect();
            self.episodes.retain(|key, _| present.contains(key));
            for (slot, key) in listed {
                self.see(&rows, slot, key, &mut changed);
            }
        } else {
            for &(_, key) in rows.deleted() {
                self.episodes.remove(&key);
            }
            for (slot, key) in rows.touched() {
                self.see(&rows, slot, key, &mut changed);
            }
        }
        let relist = self.out.lit();
        let shown: Vec<(u32, i64)> = if relist { self.counts.iter().map(|(&k, &v)| (k, v)).collect() } else { changed.iter().map(|k| (*k, self.counts[k])).collect() };
        for (raider, count) in shown {
            self.out.set(u64::from(raider), Reading::Value(count));
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
        self.restart();
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
