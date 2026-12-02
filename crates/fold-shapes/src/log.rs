use std::collections::BTreeMap;

use crate::encode::{Encode, put_hour, put_len, put_u64};
use crate::points::{Hour, Points};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry<B, M> {
    Born { id: u64, birth: B },
    Amend { born: Hour, id: u64, change: M },
}

pub trait Amend<M> {
    fn amend(&mut self, hour: Hour, change: &M);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence<B> {
    pub born: Hour,
    pub id: u64,
    pub state: B,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logged<B, D> {
    pub light: D,
    pub occurrences: Vec<Occurrence<B>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogBreach {
    Stray { hour: Hour, born: Hour, id: u64 },
    Twice { born: Hour, id: u64 },
}

#[derive(Clone, Debug)]
pub struct LogForm<B, M, D> {
    first: Hour,
    last: Hour,
    light: Points<D>,
    entries: Vec<(Hour, Entry<B, M>)>,
    births: Vec<usize>,
    amendments: BTreeMap<(Hour, u64), Vec<usize>>,
    breach: Option<LogBreach>,
}

impl<B: Clone + Amend<M>, M: Clone, D: Clone + PartialEq> LogForm<B, M, D> {
    pub fn new() -> Self {
        Self { first: 0, last: i32::MIN, light: Points::default(), entries: Vec::new(), births: Vec::new(), amendments: BTreeMap::new(), breach: None }
    }

    pub fn push(&mut self, hour: Hour, light: D, entries: impl IntoIterator<Item = Entry<B, M>>) {
        if self.last == i32::MIN {
            self.first = hour;
        } else {
            assert_eq!(hour, self.last + 1, "a log form is written hour after hour");
        }
        self.last = hour;
        self.light.push(hour, light);
        for entry in entries {
            let at = self.entries.len();
            match &entry {
                Entry::Born { id, .. } => {
                    if self.amendments.insert((hour, *id), Vec::new()).is_some() && self.breach.is_none() {
                        self.breach = Some(LogBreach::Twice { born: hour, id: *id });
                    }
                    self.births.push(at);
                }
                Entry::Amend { born, id, .. } => match self.amendments.get_mut(&(*born, *id)) {
                    Some(list) => list.push(at),
                    None => {
                        if self.breach.is_none() {
                            self.breach = Some(LogBreach::Stray { hour, born: *born, id: *id });
                        }
                    }
                },
            }
            self.entries.push((hour, entry));
        }
    }

    pub fn breach(&self) -> Option<&LogBreach> {
        self.breach.as_ref()
    }

    pub fn first(&self) -> Hour {
        self.first
    }

    pub fn last(&self) -> Hour {
        self.last
    }

    pub fn light(&self, hour: Hour) -> Option<&D> {
        self.light.at(hour)
    }

    pub fn entries_at(&self, hour: Hour) -> &[(Hour, Entry<B, M>)] {
        let from = self.entries.partition_point(|(h, _)| *h < hour);
        let to = self.entries.partition_point(|(h, _)| *h <= hour);
        &self.entries[from..to]
    }

    pub fn occurrence(&self, at: usize, hour: Hour) -> Option<Occurrence<B>> {
        let (born, Entry::Born { id, birth }) = &self.entries[at] else { return None };
        if *born > hour {
            return None;
        }
        let mut state = birth.clone();
        for &change in self.amendments.get(&(*born, *id)).into_iter().flatten() {
            let (when, entry) = &self.entries[change];
            if *when > hour {
                break;
            }
            if let Entry::Amend { change, .. } = entry {
                state.amend(*when, change);
            }
        }
        Some(Occurrence { born: *born, id: *id, state })
    }

    pub fn at(&self, hour: Hour) -> Option<Logged<B, D>> {
        if hour < self.first || hour > self.last {
            return None;
        }
        let light = self.light.at(hour)?.clone();
        let born = self.births.partition_point(|&at| self.entries[at].0 <= hour);
        let occurrences = self.births[..born].iter().filter_map(|&at| self.occurrence(at, hour)).collect();
        Some(Logged { light, occurrences })
    }

    pub fn births(&self) -> usize {
        self.births.len()
    }

    pub fn changes(&self) -> usize {
        self.light.len() + self.entries.len()
    }
}

impl<B: Clone + Amend<M>, M: Clone, D: Clone + PartialEq> Default for LogForm<B, M, D> {
    fn default() -> Self {
        Self::new()
    }
}

impl<B: Encode, M: Encode, D: Encode> Encode for LogForm<B, M, D> {
    fn encode(&self, out: &mut Vec<u8>) {
        put_hour(out, self.first);
        put_hour(out, self.last);
        self.light.encode(out);
        put_len(out, self.entries.len());
        let mut last = self.first;
        for (hour, entry) in &self.entries {
            put_hour(out, hour - last);
            last = *hour;
            match entry {
                Entry::Born { id, birth } => {
                    out.push(0);
                    put_u64(out, *id);
                    birth.encode(out);
                }
                Entry::Amend { born, id, change } => {
                    out.push(1);
                    put_hour(out, hour - born);
                    put_u64(out, *id);
                    change.encode(out);
                }
            }
        }
    }
}
