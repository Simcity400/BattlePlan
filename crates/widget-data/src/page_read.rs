use crate::date::{Chip, format_chip};
use crate::frame::TimeChip;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Read {
    pub track: u32,
    pub hour: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub read: Read,
    pub dataset: usize,
    pub long: bool,
}

pub fn awaits(loading: bool, chip: Option<TimeChip>) -> Option<i32> {
    match chip.map(TimeChip::unwrapped) {
        Some(TimeChip::Reading { hour, spinner: true }) if loading => Some(hour),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageRead {
    read: Read,
    asked: Vec<usize>,
    long: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageNote {
    pub title: String,
    pub progress: Option<(usize, usize)>,
}

impl PageNote {
    pub fn value(&self) -> Option<String> {
        self.progress.map(|(read, asked)| if asked == 1 { format!("{read} of 1 dataset read") } else { format!("{read} of {asked} datasets read") })
    }

    pub fn fraction(&self) -> Option<f32> {
        self.progress.filter(|(_, asked)| *asked > 0).map(|(read, asked)| read as f32 / asked as f32)
    }
}

impl PageRead {
    pub fn step(held: Option<PageRead>, waiting: &[Waiting]) -> Option<PageRead> {
        if let Some(mut held) = held.filter(|held| waiting.iter().any(|w| w.read == held.read)) {
            for w in waiting.iter().filter(|w| w.read == held.read) {
                if let Err(at) = held.asked.binary_search(&w.dataset) {
                    held.asked.insert(at, w.dataset);
                }
            }
            held.long |= waiting.iter().any(|w| w.read == held.read && w.long);
            return Some(held);
        }
        let mut reads: Vec<Read> = waiting.iter().map(|w| w.read).collect();
        reads.sort_unstable();
        let mut best: Option<(usize, Read)> = None;
        for run in reads.chunk_by(|a, b| a == b) {
            if run.len() > 1 && best.is_none_or(|(count, _)| run.len() > count) {
                best = Some((run.len(), run[0]));
            }
        }
        let (_, read) = best?;
        let mut asked: Vec<usize> = waiting.iter().filter(|w| w.read == read).map(|w| w.dataset).collect();
        asked.sort_unstable();
        asked.dedup();
        let long = waiting.iter().any(|w| w.read == read && w.long);
        Some(PageRead { read, asked, long })
    }

    pub fn read(&self) -> Read {
        self.read
    }

    pub fn quiets(&self, read: Read) -> bool {
        self.read == read
    }

    pub fn note(&self, waiting: &[Waiting]) -> Option<PageNote> {
        if !self.long {
            return None;
        }
        let mut left: Vec<usize> = waiting.iter().filter(|w| w.read == self.read).map(|w| w.dataset).collect();
        left.sort_unstable();
        left.dedup();
        let read = self.asked.iter().filter(|dataset| left.binary_search(dataset).is_err()).count();
        Some(PageNote { title: format_chip(Chip::Reading, self.read.hour), progress: Some((read, self.asked.len())) })
    }
}

pub fn settle(held: Option<PageRead>, waiting: &[Waiting], bar_taken: bool) -> (Option<PageRead>, Option<PageNote>) {
    let read = PageRead::step(held, waiting);
    let note = read.as_ref().filter(|_| !bar_taken).and_then(|read| read.note(waiting));
    (read, note)
}

#[cfg(test)]
mod tests;
