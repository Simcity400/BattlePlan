use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::history::Presence;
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
    pub fn resume(lines: BTreeMap<u64, (Reading, i32)>, dark: Option<Dark>) -> Self {
        Self { light: dark.map_or(Light::Lit, Light::Dark), absent: None, lines }
    }

    pub fn resume_with(lines: BTreeMap<u64, (Reading, i32)>, dark: Option<Dark>, absent: Option<Arc<str>>) -> Self {
        Self { absent, ..Self::resume(lines, dark) }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub key: u64,
    pub lane: u64,
    pub start: i32,
    pub id: i64,
    pub held_before: bool,
    pub end: Option<i32>,
    pub unseen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryEvent {
    Closed(Run),
    GapEnds { last: i32 },
    GapBegins { hour: i32, dark: Dark },
    Opened(Run),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub runs: Vec<Run>,
    pub open: Vec<Run>,
    pub dark: Option<Dark>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryReplay {
    light: Light,
    open: BTreeMap<u64, i32>,
    runs: BTreeMap<(i32, u64), Run>,
}

impl HistoryReplay {
    pub fn resume(open: impl IntoIterator<Item = Run>, dark: Option<Dark>) -> Self {
        let mut replay = Self { light: dark.map_or(Light::Lit, Light::Dark), ..Self::default() };
        for run in open {
            replay.open.insert(run.key, run.start);
            replay.runs.insert((run.start, run.key), Run { end: None, unseen: false, ..run });
        }
        replay
    }

    pub fn dark(&self) -> Option<&Dark> {
        match &self.light {
            Light::Dark(dark) => Some(dark),
            _ => None,
        }
    }

    fn open(&self) -> impl Iterator<Item = &Run> + '_ {
        self.open.iter().filter_map(|(&key, &start)| self.runs.get(&(start, key)))
    }

    pub fn shown(&self, first: i32) -> Shown {
        let from = |run: &Run| if run.start < first { Run { start: first, held_before: true, ..*run } } else { *run };
        let mut runs: Vec<Run> = self.runs.values().filter(|run| run.end.is_none_or(|end| end >= first)).map(from).collect();
        runs.sort_unstable_by_key(|run| (run.start, run.key));
        Shown { runs, open: self.open().map(from).collect(), dark: self.dark().cloned() }
    }

    pub fn hour(&mut self, hour: i32, records: &[Record]) -> Vec<HistoryEvent> {
        self.hour_matching(hour, records, |_| true)
    }

    pub fn hour_matching(&mut self, hour: i32, records: &[Record], keep: impl Fn(u64) -> bool) -> Vec<HistoryEvent> {
        let mut light: Option<Light> = None;
        let mut seed = false;
        let mut presented: BTreeMap<u64, Presence> = BTreeMap::new();
        let mut absent: Vec<u64> = Vec::new();
        for record in records {
            match record {
                Record::Seed { .. } => seed = true,
                Record::Sight { .. } => light = Some(Light::Lit),
                Record::Dark(dark) => light = Some(Light::Dark(dark.clone())),
                Record::Open { key, lane, id, known } if keep(*key) => {
                    presented.insert(*key, Presence { lane: *lane, id: *id, began: *known });
                }
                Record::Close { key } if keep(*key) => absent.push(*key),
                Record::Open { .. } | Record::Close { .. } | Record::Set { .. } | Record::Gone { .. } => {}
            }
        }
        let next_light = light.unwrap_or_else(|| self.light.clone());
        let seen = next_light == Light::Lit;
        let mut events = Vec::new();
        if !seen {
            let keys: Vec<u64> = self.open.keys().copied().collect();
            for key in keys {
                if let Some(start) = self.open.remove(&key)
                    && let Some(run) = self.runs.get_mut(&(start, key))
                {
                    run.end = Some((hour - 1).max(run.start));
                    run.unseen = true;
                    events.push(HistoryEvent::Closed(*run));
                }
            }
            if next_light != self.light {
                if let Light::Dark(_) = self.light {
                    events.push(HistoryEvent::GapEnds { last: hour - 1 });
                }
                if let Light::Dark(dark) = &next_light {
                    events.push(HistoryEvent::GapBegins { hour, dark: dark.clone() });
                }
            }
            self.light = next_light;
            return events;
        }
        let continues = |runs: &BTreeMap<(i32, u64), Run>, start: i32, key: u64, p: &Presence| {
            !p.began && runs.get(&(start, key)).is_some_and(|run| run.lane == p.lane && run.id == p.id)
        };
        let mut closing: Vec<u64> = Vec::new();
        if seed {
            for (&key, &start) in &self.open {
                let keep_open = presented.get(&key).is_some_and(|p| continues(&self.runs, start, key, p));
                if !keep_open {
                    closing.push(key);
                }
            }
        } else {
            for &key in &absent {
                if !presented.contains_key(&key) && self.open.contains_key(&key) {
                    closing.push(key);
                }
            }
            for (&key, p) in &presented {
                if let Some(&start) = self.open.get(&key)
                    && !continues(&self.runs, start, key, p)
                {
                    closing.push(key);
                }
            }
            closing.sort_unstable();
            closing.dedup();
        }
        for key in closing {
            if let Some(start) = self.open.remove(&key)
                && let Some(run) = self.runs.get_mut(&(start, key))
            {
                run.end = Some((hour - 1).max(run.start));
                run.unseen = false;
                events.push(HistoryEvent::Closed(*run));
            }
        }
        if next_light != self.light
            && let Light::Dark(_) = self.light
        {
            events.push(HistoryEvent::GapEnds { last: hour - 1 });
        }
        for (&key, &p) in &presented {
            if self.open.contains_key(&key) {
                continue;
            }
            let run = Run { key, lane: p.lane, start: hour, id: p.id, held_before: !p.began, end: None, unseen: false };
            self.open.insert(key, hour);
            self.runs.insert((hour, key), run);
            events.push(HistoryEvent::Opened(run));
        }
        self.light = next_light;
        events
    }
}

