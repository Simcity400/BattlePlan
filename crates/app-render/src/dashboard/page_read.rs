use app_base::chrome_host::PageNote;
use widget_core::date::{Chip, format_chip};
use widget_core::format::counted;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Read {
    pub track: u32,
    pub hour: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub widget: usize,
    pub read: Read,
    pub dataset: usize,
    pub long: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageRead {
    read: Read,
    asked: Vec<usize>,
    long: bool,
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
        let asked = self.asked.len();
        Some(PageNote {
            title: format_chip(Chip::Reading, self.read.hour),
            value: Some(format!("{read} of {} read", counted(asked, "dataset", "datasets"))),
            progress: (asked > 0).then(|| read as f32 / asked as f32),
        })
    }
}
