use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::fold::{Facts, Hour, Input, Seed};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, Descriptor, Instance, Shape};
use replay_data::rows::TableId;

pub static SUBJECTS: Descriptor = Descriptor {
    name: "diplomacy.subjects",
    version: 1,
    title: "Subject relations",
    shape: Shape::History,
    key: "The overlord's and the subject's own country ids, as Subjects holds them; a run lasts while the recording holds the pair",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with Subjects not complete, ends every run unseen and is a gap in the history; a run already held when the recording first sees it is marked held before",
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &SUBJECTS,
    inputs: &[Input { table: TableId::Subjects, columns: &["start_hour"], keyed: false }],
    kind: Kind::History,
    seed: Seed::HourBefore,
    open,
};

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(Subjects::default())
}

pub fn overlord(key: u64) -> u64 {
    key >> 32
}

pub fn subject(key: u64) -> u64 {
    key & u64::from(u32::MAX)
}

#[derive(Default)]
pub struct Subjects {
    out: HistoryOut,
}

impl Stream for Subjects {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour, at.fresh);
        let pairs = at.input(0);
        if !pairs.complete() {
            self.out.dark(Dark::Blind(Arc::from(pairs.refusal(TableId::Subjects))));
            return;
        }
        let listing = self.out.lit();
        if listing || pairs.whole {
            let present: BTreeSet<u64> = pairs.rows().iter().map(|&(_, key)| key as u64).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
            for key in gone {
                self.out.absent(key);
            }
            for key in present {
                self.out.present(key, overlord(key));
            }
            return;
        }
        for &(_, key) in pairs.deleted() {
            self.out.absent(key as u64);
        }
        for (_, key) in pairs.touched() {
            self.out.present(key as u64, overlord(key as u64));
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour, false);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
