use std::sync::atomic::{AtomicBool, Ordering};

use dataset::testing::Campaign;
use dataset::{Instance, Registration, StateCodec};
use timeline::{Cache, Span};

use crate::drive::{Feed, Folding, Lane, Readers};
use crate::streams::StreamLane;
use crate::testing::{dir, hourly, job_units, key, read_back, same, stream_hours, stream_keys};
use crate::{Cost, Done};

pub fn check_dataset(campaign: &Campaign, registration: Registration, instance: &Instance, cuts: &[i32]) -> Result<(), String> {
    let units = [(registration, instance.clone())];
    let chunks = u8::try_from(cuts.len() + 1).unwrap_or(u8::MAX);
    for at in 0..chunks {
        let mut present = vec![0u8; usize::from(chunks)];
        present[usize::from(at)] = 1;
        check(campaign, &units, &Carrying { cuts, present: &present, kill: None, commit: 5 })?;
        check(campaign, &units, &Carrying { cuts, present: &[], kill: Some((at, 7)), commit: 5 })?;
    }
    let hourly: Vec<i32> = (1..=campaign.span.last() - campaign.span.first()).collect();
    for first in [0, 1] {
        let present: Vec<u8> = (0..=hourly.len()).map(|at| u8::from(at % 2 == first)).collect();
        check(campaign, &units, &Carrying { cuts: &hourly, present: &present, kill: None, commit: 5 })?;
    }
    Ok(())
}

fn unit_keys(registration: Registration, instance: &Instance, chunk: Span) -> dataset::UnitKeys {
    dataset::UnitKeys { chain: registration.chain().then(|| key(instance, chunk)), streams: if registration.streams().is_some() { stream_keys(instance, chunk) } else { Vec::new() } }
}

struct Stopping<'a> {
    feed: Readers<'a>,
    stop: Option<(&'a AtomicBool, i32)>,
}

impl Feed for Stopping<'_> {
    fn hour(&mut self, hour: i32, folds: &mut [Folding], costs: &mut [Cost]) -> std::io::Result<()> {
        self.feed.hour(hour, folds, costs)?;
        if let Some((stop, at)) = self.stop
            && hour >= at
        {
            stop.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    fn faults(&mut self) -> Vec<(usize, String)> {
        self.feed.faults()
    }
}

fn job(cache: &Cache, campaign: &Campaign, units: &[(Registration, Instance)], chunks: &[Span], kill: Option<i32>, commit: i32) -> Result<u64, String> {
    let registered: Vec<Registration> = units.iter().map(|(registration, _)| *registration).collect();
    let mut folds: Vec<Folding> = units.iter().map(|(registration, instance)| Folding::open(*registration, instance, &campaign.facts)).collect();
    let stop = AtomicBool::new(false);
    let mut feed = Stopping { feed: Readers::new(&campaign.recording, &campaign.stretches, &registered, &campaign.facts), stop: kill.map(|at| (&stop, at)) };
    let needed: Vec<(Span, Vec<usize>)> = chunks
        .iter()
        .map(|&chunk| (chunk, (0..units.len()).filter(|&at| crate::unsettled(cache, &unit_keys(units[at].0, &units[at].1, chunk), chunk).is_some()).collect::<Vec<_>>()))
        .filter(|(_, here)| !here.is_empty())
        .collect();
    let mut folded = 0;
    let mut carried = vec![crate::drive::Carry::default(); units.len()];
    for (at, (chunk, here)) in needed.iter().enumerate() {
        for (unit, carry) in carried.iter_mut().enumerate() {
            carry.keep = needed[at + 1..].iter().any(|(_, there)| there.contains(&unit));
        }
        let mut lanes = Vec::new();
        let mut streams = Vec::new();
        for &unit in here {
            let (registration, instance) = &units[unit];
            if registration.chain() {
                let mut lane = Lane::new(key(instance, *chunk), StateCodec::of(instance.descriptor));
                lane.fold = Some(unit);
                lane.commit = commit;
                lanes.push(lane);
            }
            if registration.streams().is_some() {
                let mut lane = StreamLane::of(*registration, unit, stream_keys(instance, *chunk), *chunk);
                lane.commit = commit;
                streams.push(lane);
            }
        }
        crate::drive::run_lanes(cache, *chunk, (&mut lanes, &mut streams), &mut folds, &mut feed, &stop, &|_, _| {}, &mut carried);
        folded += lanes.iter().map(|lane| lane.cost.hours).chain(streams.iter().map(|lane| lane.cost.hours)).sum::<u64>();
        if stop.load(Ordering::Relaxed) {
            lanes.iter_mut().for_each(|lane| drop(lane.writer.take()));
            return Ok(folded);
        }
        for lane in &mut lanes {
            let unit = &units[lane.fold.unwrap_or(0)].1;
            match crate::drive::finish(cache, *chunk, lane) {
                crate::drive::Finished::Done(Ok(Done::Baked)) => {}
                crate::drive::Finished::Done(other) => return Err(format!("{unit} {}..{} ended {other:?}", chunk.first(), chunk.last())),
                crate::drive::Finished::Rebuild => return Err(format!("{unit} {}..{} was found damaged", chunk.first(), chunk.last())),
            }
        }
        for lane in &mut streams {
            let unit = &units[lane.fold].1;
            match crate::streams::finish(cache, *chunk, lane) {
                crate::streams::Finished::Done(Ok(Done::Baked)) => {}
                crate::streams::Finished::Done(other) => return Err(format!("the stream of {unit} {}..{} ended {other:?}", chunk.first(), chunk.last())),
                crate::streams::Finished::Rebuild => return Err(format!("the stream of {unit} {}..{} was found damaged", chunk.first(), chunk.last())),
            }
        }
    }
    Ok(folded)
}

fn chunked(span: Span, cuts: &[i32]) -> Vec<Span> {
    let mut firsts: Vec<i32> = cuts.iter().map(|&c| span.first() + c).filter(|&h| h > span.first() && h <= span.last()).collect();
    firsts.sort_unstable();
    firsts.dedup();
    firsts.insert(0, span.first());
    firsts.iter().enumerate().map(|(i, &first)| Span::new(first, firsts.get(i + 1).map_or(span.last(), |next| next - 1)).unwrap()).collect()
}

pub struct Carrying<'a> {
    pub cuts: &'a [i32],
    pub present: &'a [u8],
    pub kill: Option<(u8, u8)>,
    pub commit: u8,
}

pub fn check(campaign: &Campaign, units: &[(Registration, Instance)], carrying: &Carrying<'_>) -> Result<u64, String> {
    let Carrying { cuts, present, kill, commit } = *carrying;
    let chunks = chunked(campaign.span, cuts);
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let commit = i32::from(commit.max(1));
    for (&chunk, &held) in chunks.iter().zip(present) {
        let baked: Vec<(Registration, Instance)> = units.iter().enumerate().filter(|(at, _)| held >> (at % 8) & 1 == 1).map(|(_, unit)| unit.clone()).collect();
        job_units(&cache, campaign, &baked, chunk, None, commit)?;
    }
    let mut folded = 0;
    if let Some((chunk, at)) = kill {
        let chunk = chunks[usize::from(chunk) % chunks.len()];
        folded += job(&cache, campaign, units, &chunks, Some(chunk.first() + i32::from(at) % (chunk.last() - chunk.first() + 1)), commit)?;
    }
    folded += job(&cache, campaign, units, &chunks, None, commit)?;
    for (registration, instance) in units {
        match registration {
            Registration::Chain(dataset) => {
                let states = hourly(campaign, dataset, instance);
                for &chunk in &chunks {
                    let mut cursor = cache.open(&key(instance, chunk), chunk, StateCodec::of(instance.descriptor)).unwrap().ok_or_else(|| format!("{instance} {}..{} is not stored", chunk.first(), chunk.last()))?;
                    cursor.verify_chain().map_err(|why| format!("{instance} {}..{}: the stored chain does not check: {why}", chunk.first(), chunk.last()))?;
                    for hour in chunk.first()..=chunk.last() {
                        cursor.seek(hour).unwrap();
                        same("carried and stored against continuous", instance, hour, cursor.state().unwrap(), &states[usize::try_from(hour - campaign.span.first()).unwrap()])?;
                    }
                }
            }
            Registration::Stream(_) => {
                for &chunk in &chunks {
                    let stored = read_back(&cache, &stream_keys(instance, chunk), chunk);
                    let straight = stream_hours(campaign, *registration, instance, chunk);
                    if stored[0] != straight {
                        return Err(format!("the carried hour stream of {instance} {}..{} is what a bake seeded at the chunk writes", chunk.first(), chunk.last()));
                    }
                    let levels = match registration.streams() {
                        Some(dataset::Kind::Log) => dataset::log::build(chunk, &straight).map_err(|e| format!("the log index of {instance} {}..{} does not build: {e}", chunk.first(), chunk.last()))?,
                        _ => dataset::level::build(chunk, &straight).unwrap(),
                    };
                    if stored[1..] != levels[..] {
                        return Err(format!("the carried levels of {instance} {}..{} are what a bake seeded at the chunk writes", chunk.first(), chunk.last()));
                    }
                }
            }
        }
    }
    Ok(folded)
}
