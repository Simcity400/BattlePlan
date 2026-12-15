use std::ops::RangeInclusive;

use dataset::fold::{HOLDER_TABLES, Holders, column};
use dataset::testing::Campaign;
use dataset::{Fold, Instance, Registration, Seed, State, Stream};

pub(crate) enum Folding {
    Chain(Box<dyn Fold>),
    Stream(Box<dyn Stream>),
}

impl Folding {
    pub(crate) fn open(registration: Registration, instance: &Instance, campaign: &Campaign) -> Folding {
        match registration {
            Registration::Chain(d) => Folding::Chain((d.open)(instance, &campaign.facts)),
            Registration::Stream(d) => Folding::Stream((d.open)(instance, &campaign.facts)),
        }
    }

    pub(crate) fn hour(&mut self, read: &dataset::fold::Hour<'_>, holders: &mut Holders, registration: Registration, identities: &dataset::Identities, hour: i32) {
        if let Folding::Stream(stream) = self {
            stream.take(&mut Vec::new());
        }
        self.fed(read, holders, registration, identities, hour);
        match self {
            Folding::Chain(fold) => {
                if let Some(series) = fold.series() { series.take(&mut Vec::new()); }
                fold.take(&mut Vec::new());
            }
            Folding::Stream(stream) => { stream.take(&mut Vec::new()); }
        }
    }

    pub(crate) fn fed(&mut self, read: &dataset::fold::Hour<'_>, holders: &mut Holders, registration: Registration, identities: &dataset::Identities, hour: i32) {
        let inputs = registration.inputs();
        let fields: Vec<Vec<usize>> = inputs.iter().map(|input| {
            let mut fields: Vec<_> = input.columns.iter().map(|name| column(input.table, name)).collect();
            fields.sort_unstable();
            fields
        }).collect();
        let holder_map: Option<Vec<usize>> = HOLDER_TABLES.iter().map(|h| inputs.iter().position(|input| {
            h.table == input.table && (!h.keyed || input.keyed) && h.columns.iter().all(|c| input.columns.contains(c))
        })).collect();
        let read = read.projecting(&fields);
        let read = match &holder_map {
            Some(indices) => {
                holders.update(&read.input(indices[0]), &read.input(indices[1]), hour, identities);
                read.lending(holders)
            }
            None => read,
        };
        match self {
            Folding::Chain(fold) => fold.hour(&read),
            Folding::Stream(stream) => stream.hour(&read),
        }
    }

    pub(crate) fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        match self {
            Folding::Chain(fold) => fold.export(out),
            Folding::Stream(stream) => stream.export(out),
        }
    }

    pub(crate) fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        match self {
            Folding::Chain(fold) => fold.import(records),
            Folding::Stream(stream) => stream.import(records),
        }
    }

    pub(crate) fn reach(&self) -> Option<u32> {
        match self {
            Folding::Chain(fold) => fold.reach(),
            Folding::Stream(stream) => stream.reach(),
        }
    }

    pub(crate) fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        match self {
            Folding::Chain(fold) => fold.export_kept(out),
            Folding::Stream(stream) => stream.export_kept(out),
        }
    }

    pub(crate) fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        match self {
            Folding::Chain(fold) => fold.import_kept(records),
            Folding::Stream(stream) => stream.import_kept(records),
        }
    }

    pub(crate) fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        match self {
            Folding::Chain(fold) => fold.changed(out),
            Folding::Stream(stream) => stream.changed(out),
        }
    }

    pub(crate) fn joined(&mut self, seam: dataset::fold::Seam) {
        match self {
            Folding::Chain(fold) => fold.joined(seam),
            Folding::Stream(stream) => stream.joined(seam),
        }
    }

    pub(crate) fn seeded(&mut self) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        match self {
            Folding::Chain(fold) => fold.series().map(|series| {
                series.seed(&mut bytes);
                bytes
            }),
            Folding::Stream(stream) => {
                stream.seed(&mut bytes);
                Some(bytes)
            }
        }
    }

    pub(crate) fn table(&self) -> Option<State> {
        match self {
            Folding::Chain(fold) => Some(fold.shown().clone()),
            Folding::Stream(_) => None,
        }
    }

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
    feed_many(campaign, &[Fed { registration, instance, joins: None }], stretches, hours, |_, hour, fold| each(hour, fold));
}

#[derive(Clone, Copy)]
pub(crate) struct Fed<'a> {
    pub registration: Registration,
    pub instance: &'a Instance,
    pub joins: Option<&'a [i32]>,
}

struct Feeding {
    fold: Folding,
    start: i32,
    fields: Vec<Vec<usize>>,
    holder_map: Option<Vec<usize>>,
    holders: Holders,
    stretch: Option<usize>,
    ran: Option<(u32, i32)>,
}

pub(crate) fn feed_many(campaign: &Campaign, fed: &[Fed<'_>], stretches: &[(u32, i32, i32)], hours: RangeInclusive<i32>, mut each: impl FnMut(usize, i32, &mut Folding)) {
    let first = *hours.start();
    let mut feeding: Vec<Feeding> = fed.iter().map(|item| {
        let registration = item.registration;
        let fold = match registration {
            Registration::Chain(d) => Folding::Chain((d.open)(item.instance, &campaign.facts)),
            Registration::Stream(d) => Folding::Stream((d.open)(item.instance, &campaign.facts)),
        };
        let start = match registration.seed() {
            Seed::BranchStart => stretches.first().map_or(first, |&(_, start, _)| start.min(first)),
            Seed::Hour => first,
            seed => stretches.iter().find(|&&(_, a, b)| (a..=b).contains(&first)).map_or(first, |&(_, a, _)| {
                if seed == Seed::RunStart { a } else { first.saturating_sub(1).max(a) }
            }),
        };
        let inputs = registration.inputs();
        let fields = inputs.iter().map(|input| {
            let mut fields: Vec<_> = input.columns.iter().map(|name| column(input.table, name)).collect();
            fields.sort_unstable();
            fields
        }).collect();
        let holder_map = HOLDER_TABLES.iter().map(|h| inputs.iter().position(|input| {
            h.table == input.table && (!h.keyed || input.keyed) && h.columns.iter().all(|c| input.columns.contains(c))
        })).collect();
        Feeding { fold, start, fields, holder_map, holders: Holders::default(), stretch: None, ran: None }
    }).collect();
    let readers: Vec<_> = fed.iter().map(|item| item.registration.inputs()).collect();
    let mut cursor = None;
    let mut shared = None;
    let Some(start) = feeding.iter().map(|item| item.start).min() else { return };
    for hour in start..=*hours.end() {
        let index = stretches.partition_point(|&(_, _, last)| last < hour);
        let within = stretches.get(index).filter(|&&(_, a, _)| a <= hour).map(|&(run, _, _)| run);
        if let Some(run) = within {
            if shared != Some(index) { cursor = Some(campaign.recording.cursors(run, &readers)); }
            shared = Some(index);
            cursor.as_mut().expect("fixture stretch").advance(hour);
        } else {
            shared = None;
        }
        for (at, (item, feeding)) in fed.iter().zip(&mut feeding).enumerate() {
            if hour < feeding.start {
                continue;
            }
            let fold = &mut feeding.fold;
            if let Some(run) = within {
                let fresh = feeding.stretch != Some(index);
                if let Some((held, last)) = feeding.ran
                    && item.joins.map_or(held != run, |joins| fresh && joins.contains(&hour))
                {
                    match &mut *fold {
                        Folding::Chain(fold) => fold.joined(dataset::fold::Seam { last, first: hour, handed: last }),
                        Folding::Stream(stream) => stream.joined(dataset::fold::Seam { last, first: hour, handed: last }),
                    }
                }
                feeding.ran = Some((run, hour));
                feeding.stretch = Some(index);
                let read = cursor.as_mut().expect("fixture stretch").at(at, hour, fresh).projecting(&feeding.fields);
                let read = if let Some(indices) = &feeding.holder_map {
                    feeding.holders.update(&read.input(indices[0]), &read.input(indices[1]), hour, &campaign.facts.identities);
                    read.lending(&feeding.holders)
                } else { read };
                match fold {
                    Folding::Chain(fold) => fold.hour(&read),
                    Folding::Stream(stream) => stream.hour(&read),
                }
            } else {
                feeding.stretch = None;
                feeding.holders.gap();
                match fold {
                    Folding::Chain(fold) => fold.gap_at(hour, dataset::live::GAP),
                    Folding::Stream(stream) => stream.gap(hour, dataset::live::GAP),
                }
            }
            if hour >= first {
                each(at, hour, fold);
            } else {
                match fold {
                    Folding::Chain(fold) => {
                        if let Some(series) = fold.series() { series.take(&mut Vec::new()); }
                        fold.take(&mut Vec::new());
                    }
                    Folding::Stream(stream) => { stream.take(&mut Vec::new()); }
                }
            }
        }
    }
}
