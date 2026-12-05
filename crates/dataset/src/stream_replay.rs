use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::history::{self, Declared, Presence, Said};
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

    fn declared(&self) -> Declared {
        let open = self.open().map(|run| (run.key, Presence { lane: run.lane, id: run.id, began: false })).collect();
        Declared { light: self.light.clone(), open }
    }

    pub fn hour(&mut self, hour: i32, records: &[Record]) -> Vec<HistoryEvent> {
        let (said, seed) = Said::of(records);
        let light = said.light.clone().unwrap_or_else(|| self.light.clone());
        if seed || light != Light::Lit {
            return self.whole(hour, &said, seed);
        }
        let mut closed = Vec::new();
        let mut opened = Vec::new();
        for key in said.absent.iter().chain(said.presented.keys()).copied().collect::<BTreeSet<u64>>() {
            let now = said.presented.get(&key);
            let held = self.open.get(&key).and_then(|&start| self.runs.get(&(start, key)));
            let continues = matches!((now, held), (Some(p), Some(run)) if !p.began && p.lane == run.lane && p.id == run.id);
            if continues {
                continue;
            }
            if held.is_some() {
                closed.push(key);
            }
            if let Some(&p) = now {
                opened.push((key, p));
            }
        }
        let mut events = Vec::with_capacity(closed.len() + opened.len() + 1);
        for key in closed {
            if let Some(start) = self.open.remove(&key)
                && let Some(run) = self.runs.get_mut(&(start, key))
            {
                run.end = Some((hour - 1).max(run.start));
                run.unseen = false;
                events.push(HistoryEvent::Closed(*run));
            }
        }
        if let Light::Dark(_) = self.light {
            events.push(HistoryEvent::GapEnds { last: hour - 1 });
        }
        for (key, p) in opened {
            let run = Run { key, lane: p.lane, start: hour, id: p.id, held_before: !p.began, end: None, unseen: false };
            self.open.insert(key, hour);
            self.runs.insert((hour, key), run);
            events.push(HistoryEvent::Opened(run));
        }
        self.light = light;
        events
    }

    fn whole(&mut self, hour: i32, said: &Said, seed: bool) -> Vec<HistoryEvent> {
        let before = self.declared();
        let now = if seed { said.declare(&Declared { light: before.light.clone(), open: BTreeMap::new() }) } else { said.declare(&before) };
        let seen = now.light == Light::Lit;
        let mut events = Vec::new();
        for key in history::ends(&before, &now) {
            if let Some(start) = self.open.remove(&key)
                && let Some(run) = self.runs.get_mut(&(start, key))
            {
                run.end = Some((hour - 1).max(run.start));
                run.unseen = !seen;
                events.push(HistoryEvent::Closed(*run));
            }
        }
        if now.light != before.light {
            if let Light::Dark(_) = before.light {
                events.push(HistoryEvent::GapEnds { last: hour - 1 });
            }
            if let Light::Dark(dark) = &now.light {
                events.push(HistoryEvent::GapBegins { hour, dark: dark.clone() });
            }
        }
        for (key, p) in history::opens(&before, &now) {
            let run = Run { key, lane: p.lane, start: hour, id: p.id, held_before: !p.began, end: None, unseen: false };
            self.open.insert(key, hour);
            self.runs.insert((hour, key), run);
            events.push(HistoryEvent::Opened(run));
        }
        self.light = now.light;
        events
    }
}

