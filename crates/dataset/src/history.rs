use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::stream::Record;
use crate::stream_out::Light;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Presence {
    pub lane: u64,
    pub id: i64,
    pub began: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub light: Option<Light>,
    pub ended: BTreeSet<u64>,
    pub presented: BTreeMap<u64, Presence>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declared {
    pub light: Light,
    pub ended: BTreeSet<u64>,
    pub open: BTreeMap<u64, Presence>,
}

impl Said {
    pub fn declare(&self, before: &Declared) -> Declared {
        let light = self.light.clone().unwrap_or_else(|| before.light.clone());
        let carried = before.open.iter().filter(|(key, _)| !self.ended.contains(key)).map(|(&key, &p)| (key, Presence { began: false, ..p }));
        let open = if light == Light::Lit { carried.chain(self.presented.iter().map(|(&key, &p)| (key, p))).collect() } else { BTreeMap::new() };
        Declared { light, ended: self.ended.clone(), open }
    }

    pub fn of(records: &[Record]) -> (Said, bool) {
        let mut said = Said::default();
        let mut seed = false;
        for record in records {
            match record {
                Record::Seed { .. } => seed = true,
                Record::Sight { .. } => said.light = Some(Light::Lit),
                Record::Dark(dark) => said.light = Some(Light::Dark(dark.clone())),
                Record::Close { key } => _ = said.ended.insert(*key),
                Record::Open { key, lane, id, known } => _ = said.presented.insert(*key, Presence { lane: *lane, id: *id, began: *known }),
                Record::Set { .. } | Record::Gone { .. } => {}
            }
        }
        (said, seed)
    }
}

fn continues(before: &Declared, now: &Declared, key: u64) -> bool {
    !now.ended.contains(&key) && matches!((now.open.get(&key), before.open.get(&key)), (Some(p), Some(carried)) if !p.began && p.lane == carried.lane && p.id == carried.id)
}

pub fn ends<'a>(before: &'a Declared, now: &'a Declared) -> impl Iterator<Item = (u64, bool)> + 'a {
    before.open.keys().filter(|&&key| !continues(before, now, key)).map(|&key| (key, now.ended.contains(&key) || now.light == Light::Lit))
}

pub fn opens<'a>(before: &'a Declared, now: &'a Declared) -> impl Iterator<Item = (u64, Presence)> + 'a {
    now.open.iter().filter(|&(&key, _)| !continues(before, now, key)).map(|(&key, &p)| (key, p))
}

fn open(key: u64, p: Presence) -> Record {
    Record::Open { key, lane: p.lane, id: p.id, known: p.began }
}

pub fn delta(before: &Declared, now: &Declared) -> Vec<Record> {
    let mut records: Vec<Record> = ends(before, now).filter(|&(_, seen)| seen).map(|(key, _)| Record::Close { key }).collect();
    if now.light != before.light {
        records.extend(now.light.mark(&Arc::from("")));
    }
    records.extend(opens(before, now).map(|(key, p)| open(key, p)));
    records
}

pub fn seed(now: &Declared) -> Vec<Record> {
    let mut records = vec![Record::Seed { absent: Arc::from("") }];
    records.extend(now.ended.iter().map(|&key| Record::Close { key }));
    records.extend(now.light.mark(&Arc::from("")));
    records.extend(now.open.iter().map(|(&key, &p)| open(key, p)));
    records
}
