use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::stream::{Dark, Reading, Record};
use crate::stream_out::Light;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeriesEvent<'a> {
    Reading { key: u64, hour: i32, reading: &'a Reading },
    Gone { key: u64, hour: i32 },
    GapBegins { hour: i32, reason: &'a Arc<str> },
    GapEnds { last: i32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeriesReplay {
    light: Light,
    absent: Option<Arc<str>>,
    pub lines: BTreeMap<u64, (Reading, i32)>,
}

impl SeriesReplay {
    pub fn resume(lines: BTreeMap<u64, (Reading, i32)>, gap: Option<Arc<str>>) -> Self {
        Self { light: gap.map_or(Light::Lit, |why| Light::Dark(Dark::Gap(why))), absent: None, lines }
    }

    pub fn resume_with(lines: BTreeMap<u64, (Reading, i32)>, gap: Option<Arc<str>>, absent: Option<Arc<str>>) -> Self {
        Self { absent, ..Self::resume(lines, gap) }
    }

    pub fn absent(&self) -> Option<&Arc<str>> {
        self.absent.as_ref()
    }

    pub fn dark(&self) -> Option<&Dark> {
        match &self.light {
            Light::Dark(dark) => Some(dark),
            _ => None,
        }
    }

    pub fn is_lit(&self) -> bool {
        self.light == Light::Lit
    }

    pub fn hour(&mut self, hour: i32, records: &[Record], mut f: impl FnMut(SeriesEvent<'_>)) {
        let mut listed: Option<BTreeSet<u64>> = None;
        for record in records {
            match record {
                Record::Sight { absent } => {
                    if matches!(self.light, Light::Dark(Dark::Gap(_))) {
                        f(SeriesEvent::GapEnds { last: hour - 1 });
                    }
                    self.light = Light::Lit;
                    self.absent = Some(Arc::clone(absent));
                    listed = Some(BTreeSet::new());
                }
                Record::Dark(dark) => {
                    if self.light == Light::Dark(dark.clone()) {
                        continue;
                    }
                    if matches!(self.light, Light::Dark(Dark::Gap(_))) {
                        f(SeriesEvent::GapEnds { last: hour - 1 });
                    }
                    let missing = Reading::Missing(Arc::clone(dark.reason()));
                    match dark {
                        Dark::Gap(reason) => {
                            f(SeriesEvent::GapBegins { hour, reason });
                            for line in self.lines.values_mut() {
                                *line = (missing.clone(), hour);
                            }
                        }
                        Dark::Blind(_) => {
                            for (&key, line) in &mut self.lines {
                                if line.0 != missing {
                                    *line = (missing.clone(), hour);
                                    f(SeriesEvent::Reading { key, hour, reading: &line.0 });
                                }
                            }
                        }
                    }
                    self.light = Light::Dark(dark.clone());
                }
                Record::Set { key, reading } => {
                    if let Some(seen) = &mut listed {
                        seen.insert(*key);
                    }
                    let line = self.lines.entry(*key).or_insert_with(|| (Reading::Missing(Arc::from("")), i32::MIN));
                    if line.1 == i32::MIN || line.0 != *reading {
                        *line = (reading.clone(), hour);
                        f(SeriesEvent::Reading { key: *key, hour, reading: &line.0 });
                    }
                }
                Record::Gone { key } => {
                    if self.lines.remove(key).is_some() {
                        f(SeriesEvent::Gone { key: *key, hour });
                    }
                }
                Record::Seed { absent } => self.absent = Some(Arc::clone(absent)),
                Record::Open { .. } | Record::Close { .. } => {}
            }
        }
        if let Some(seen) = listed {
            let gone: Vec<u64> = self.lines.keys().copied().filter(|key| !seen.contains(key)).collect();
            for key in gone {
                self.lines.remove(&key);
                f(SeriesEvent::Gone { key, hour });
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub key: u64,
    pub lane: u64,
    pub start: i32,
    pub id: Option<i64>,
    pub held_before: bool,
    pub end: Option<i32>,
    pub unseen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryEvent<'a> {
    Opened(usize),
    Closed(usize),
    GapBegins { hour: i32, reason: &'a Arc<str> },
    GapEnds { last: i32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryReplay {
    light: Light,
    open: BTreeMap<u64, usize>,
    pub runs: Vec<Run>,
}

impl HistoryReplay {
    pub fn resume(open: Vec<Run>, dark: Option<Arc<str>>) -> Self {
        let mut replay = Self { light: dark.map_or(Light::Lit, |why| Light::Dark(Dark::Gap(why))), open: BTreeMap::new(), runs: Vec::new() };
        for run in open {
            replay.open.insert(run.key, replay.runs.len());
            replay.runs.push(run);
        }
        replay
    }

    fn same_dark(&self, dark: &Dark) -> bool {
        matches!(&self.light, Light::Dark(held) if held == dark)
    }

    pub fn dark(&self) -> Option<&Dark> {
        match &self.light {
            Light::Dark(dark) => Some(dark),
            _ => None,
        }
    }

    pub fn open(&self) -> impl Iterator<Item = &Run> + '_ {
        self.open.values().map(|&i| &self.runs[i])
    }

    fn close(&mut self, key: u64, last: i32, unseen: bool) -> Option<usize> {
        let at = self.open.remove(&key)?;
        let run = &mut self.runs[at];
        run.end = Some(last.max(run.start));
        run.unseen = unseen;
        Some(at)
    }

    pub fn hour(&mut self, hour: i32, records: &[Record], mut f: impl FnMut(HistoryEvent<'_>, &[Run])) {
        let mut listed: Option<BTreeSet<u64>> = None;
        for record in records {
            match record {
                Record::Sight { .. } => {
                    if matches!(self.light, Light::Dark(_)) {
                        f(HistoryEvent::GapEnds { last: hour - 1 }, &self.runs);
                    }
                    self.light = Light::Lit;
                    listed = Some(BTreeSet::new());
                }
                Record::Dark(dark) => {
                    if self.same_dark(dark) {
                        continue;
                    }
                    if matches!(self.light, Light::Dark(_)) {
                        f(HistoryEvent::GapEnds { last: hour - 1 }, &self.runs);
                    }
                    let keys: Vec<u64> = self.open.keys().copied().collect();
                    for key in keys {
                        if let Some(at) = self.close(key, hour - 1, true) {
                            f(HistoryEvent::Closed(at), &self.runs);
                        }
                    }
                    f(HistoryEvent::GapBegins { hour, reason: dark.reason() }, &self.runs);
                    self.light = Light::Dark(dark.clone());
                }
                Record::Open { key, lane, id, known } => {
                    if let Some(seen) = &mut listed {
                        seen.insert(*key);
                    }
                    match self.open.get(key).copied() {
                        Some(at) if self.runs[at].id.is_some_and(|carried| carried != *id) => {
                            self.close(*key, hour - 1, false);
                            f(HistoryEvent::Closed(at), &self.runs);
                        }
                        Some(at) => {
                            self.runs[at].id = Some(*id);
                            continue;
                        }
                        None => {}
                    }
                    self.runs.push(Run { key: *key, lane: *lane, start: hour, id: Some(*id), held_before: !known, end: None, unseen: false });
                    self.open.insert(*key, self.runs.len() - 1);
                    f(HistoryEvent::Opened(self.runs.len() - 1), &self.runs);
                }
                Record::Close { key } => {
                    if let Some(at) = self.close(*key, hour - 1, false) {
                        f(HistoryEvent::Closed(at), &self.runs);
                    }
                }
                Record::Set { .. } | Record::Gone { .. } | Record::Seed { .. } => {}
            }
        }
        if let Some(seen) = listed {
            let gone: Vec<u64> = self.open.keys().copied().filter(|key| !seen.contains(key)).collect();
            for key in gone {
                if let Some(at) = self.close(key, hour - 1, false) {
                    f(HistoryEvent::Closed(at), &self.runs);
                }
            }
        }
    }
}

