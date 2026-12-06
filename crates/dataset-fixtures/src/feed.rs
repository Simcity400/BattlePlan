use std::ops::RangeInclusive;

use dataset::fold::{HOLDER_TABLES, Holders, column};
use dataset::testing::Campaign;
use dataset::{Fold, Hour, Instance, Registration, Seed, Stream};
use replay_recording::cells::TableReader;

pub(crate) enum Folding {
    Chain(Box<dyn Fold>),
    Stream(Box<dyn Stream>),
}

impl Folding {
    pub(crate) fn chain(&mut self) -> &mut dyn Fold {
        match self {
            Self::Chain(fold) => fold.as_mut(),
            Self::Stream(_) => panic!("a stream has no table"),
        }
    }

    pub(crate) fn stream_bytes(&mut self, seed: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        match self {
            Self::Chain(fold) => {
                let series = fold.series().expect("the dataset declares a series");
                series.take(&mut bytes);
                if seed {
                    bytes.clear();
                    series.seed(&mut bytes);
                }
                fold.take(&mut Vec::new());
            }
            Self::Stream(stream) => {
                stream.take(&mut bytes);
                if seed {
                    bytes.clear();
                    stream.seed(&mut bytes);
                }
            }
        }
        bytes
    }
}

pub(crate) fn feed(campaign: &Campaign, registration: Registration, instance: &Instance, stretches: &[(u32, i32, i32)], hours: RangeInclusive<i32>, mut each: impl FnMut(i32, &mut Folding)) {
    let mut fold = match registration {
        Registration::Chain(d) => Folding::Chain((d.open)(instance, &campaign.facts)),
        Registration::Stream(d) => Folding::Stream((d.open)(instance, &campaign.facts)),
    };
    let first = *hours.start();
    let start = match registration.seed() {
        Seed::BranchStart => stretches.first().map_or(first, |&(_, start, _)| start.min(first)),
        seed => stretches.iter().find(|&&(_, a, b)| (a..=b).contains(&first)).map_or(first, |&(_, a, _)| {
            if seed == Seed::RunStart { a } else { first.saturating_sub(1).max(a) }
        }),
    };
    let inputs = registration.inputs();
    let fields: Vec<_> = inputs.iter().map(|input| {
        let mut fields: Vec<_> = input.columns.iter().map(|name| column(input.table, name)).collect();
        fields.sort_unstable();
        fields
    }).collect();
    let map: Vec<_> = (0..inputs.len()).collect();
    let holder_map: Option<Vec<_>> = HOLDER_TABLES.iter().map(|h| inputs.iter().position(|input| {
        h.table == input.table && (!h.keyed || input.keyed) && h.columns.iter().all(|c| input.columns.contains(c))
    })).collect();
    let mut holders = Holders::default();
    let mut readers = Vec::<TableReader>::new();
    let mut stretch = None;
    for hour in start..=*hours.end() {
        let index = stretches.partition_point(|&(_, _, last)| last < hour);
        if let Some(&(run, a, _)) = stretches.get(index).filter(|&&(_, a, _)| a <= hour) {
            let fresh = stretch != Some(index);
            let before = if fresh {
                let base = campaign.recording.run(run).expect("fixture run").first_hour;
                let ordinal = u32::try_from(i64::from(hour) - i64::from(base)).expect("fixture hour in run");
                readers = inputs.iter().zip(&fields).map(|(input, fields)| {
                    let mut reader = TableReader::new(&campaign.recording, run, input.table, Some(fields)).expect("fixture table");
                    if input.keyed { reader.index_keys(); }
                    reader.seek(&campaign.recording, ordinal).expect("fixture hour");
                    reader
                }).collect();
                vec![None; readers.len()]
            } else {
                let before = readers.iter().map(|reader| Some(reader.status())).collect();
                for reader in &mut readers {
                    assert!(reader.step(&campaign.recording).expect("fixture table reads"), "fixture stretch starting at {a} ended before {hour}");
                }
                before
            };
            stretch = Some(index);
            let at = Hour::new(hour, fresh, &readers, &map, &before).projecting(&fields);
            let at = if let Some(indices) = &holder_map {
                holders.update(&at.input(indices[0]), &at.input(indices[1]), hour, &campaign.facts.identities);
                at.lending(&holders)
            } else { at };
            match &mut fold {
                Folding::Chain(fold) => fold.hour(&at),
                Folding::Stream(stream) => stream.hour(&at),
            }
        } else {
            stretch = None;
            holders.gap();
            match &mut fold {
                Folding::Chain(fold) => fold.gap_at(hour, dataset::live::GAP),
                Folding::Stream(stream) => stream.gap(hour, dataset::live::GAP),
            }
        }
        if hour >= first {
            each(hour, &mut fold);
        } else {
            match &mut fold {
                Folding::Chain(fold) => {
                    if let Some(series) = fold.series() { series.take(&mut Vec::new()); }
                    fold.take(&mut Vec::new());
                }
                Folding::Stream(stream) => { stream.take(&mut Vec::new()); }
            }
        }
    }
}
