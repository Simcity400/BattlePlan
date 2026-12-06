use crate::invalid;
use replay_columnar::{
    manifest::Status,
    state::Kind,
    unit::{
        BLOCK, BlockPage, TableEntry,
        reader::{self, Extents, PageEntry},
    },
};
use replay_data::Hour;
use std::{
    io,
    ops::Deref,
    sync::{Arc, OnceLock},
};

#[derive(Clone)]
pub struct EntryRef(EntryInner);

#[derive(Clone)]
enum EntryInner {
    Held(Arc<BlockPage>, usize),
    Empty,
}

impl EntryRef {
    pub fn held(page: Arc<BlockPage>, table: usize) -> Self {
        Self(EntryInner::Held(page, table))
    }

    pub fn empty() -> Self {
        Self(EntryInner::Empty)
    }
}

impl Deref for EntryRef {
    type Target = TableEntry;

    fn deref(&self) -> &TableEntry {
        static EMPTY: OnceLock<TableEntry> = OnceLock::new();
        match &self.0 {
            EntryInner::Held(page, table) => &page.tables[*table],
            EntryInner::Empty => EMPTY.get_or_init(TableEntry::default),
        }
    }
}

#[derive(Clone)]
pub struct PageView {
    pub block: u32,
    pub hours: u16,
    pub table: usize,
    pub entry: EntryRef,
}

impl PageEntry for PageView {
    fn block(&self) -> u32 {
        self.block
    }

    fn hours(&self) -> u16 {
        self.hours
    }

    fn table_entry(&self, table: usize) -> Option<&TableEntry> {
        (table == self.table).then_some(&*self.entry)
    }
}

#[derive(Debug)]
pub struct Run {
    pub first_hour: Hour,
    pages: Vec<Arc<BlockPage>>,
    hours: u32,
}

impl Run {
    pub fn new(first_hour: Hour, pages: Vec<BlockPage>) -> io::Result<Self> {
        for (index, page) in pages.iter().enumerate() {
            if page.block as usize != index {
                return Err(invalid(format!("Block page {index} names block {}", page.block)));
            }
            let whole = u32::from(page.hours) == BLOCK;
            if page.hours == 0 || (!whole && index + 1 != pages.len()) {
                return Err(invalid(format!("Block {index} holds {} hours", page.hours)));
            }
        }
        if pages.is_empty() {
            return Err(invalid("A run holds no block"));
        }
        let hours = pages.iter().map(|page| u32::from(page.hours)).sum();
        Ok(Self { first_hour, pages: pages.into_iter().map(Arc::new).collect(), hours })
    }

    pub fn hours(&self) -> u32 {
        self.hours
    }

    pub fn last_hour(&self) -> Hour {
        self.first_hour + self.hours as Hour - 1
    }

    pub fn blocks(&self) -> usize {
        self.pages.len()
    }

    pub fn block_hours(&self, block: usize) -> Option<u16> {
        self.pages.get(block).map(|page| page.hours)
    }

    pub fn held_pages(&self) -> &[Arc<BlockPage>] {
        &self.pages
    }

    fn held_entry(&self, block: usize, table: usize) -> io::Result<EntryRef> {
        let page = self.pages.get(block).ok_or_else(|| invalid(format!("Run holds no block {block}")))?;
        if table >= page.tables.len() {
            return Err(invalid(format!("Block {block} names no table {table}")));
        }
        Ok(EntryRef::held(Arc::clone(page), table))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableWritten {
    Written,
    Unwritten,
    Withheld(String),
    Damaged(String),
}

pub fn entry_recorded(entry: &TableEntry, first_hour: Hour) -> bool {
    let mut hour = 0;
    loop {
        match reader::status(entry, hour, first_hour) {
            Ok((status, ..)) if status != Status::NotRecorded => return true,
            Ok((_, _, _, Some(next))) if next > hour => hour = next,
            _ => return false,
        }
    }
}

pub trait Pages: Send + Sync {
    fn extents(&self, run: usize) -> &dyn Extents;
    fn runs(&self) -> &[Run];
    fn table_entry(&self, run: usize, block: usize, table: usize) -> io::Result<EntryRef> {
        self.runs()
            .get(run)
            .ok_or_else(|| invalid(format!("No run {run}")))?
            .held_entry(block, table)
    }
    fn table_pages(&self, run: usize, table: usize, from: usize, to: usize) -> io::Result<Vec<PageView>> {
        let held = self.runs().get(run).ok_or_else(|| invalid(format!("No run {run}")))?;
        let end = to.min(held.blocks());
        let mut pages = Vec::with_capacity(end.saturating_sub(from));
        for block in from..end {
            let hours = held.block_hours(block).ok_or_else(|| invalid(format!("Run {run} holds no block {block}")))?;
            let entry = self.table_entry(run, block, table)?;
            pages.push(PageView { block: block as u32, hours, table, entry });
        }
        Ok(pages)
    }
    fn kinds(&self, table: usize) -> Option<&[Kind]>;
    fn held(&self, table: usize) -> usize {
        self.kinds(table).map_or(0, <[Kind]>::len)
    }
    fn format(&self) -> u16 {
        replay_data::FORMAT_VERSION
    }
    fn withheld_at(&self, _run: usize, _table: usize, _hour: Hour) -> Option<&str> {
        None
    }
    fn held_tables(&self, tables: usize) -> Vec<bool> {
        let runs = self.runs();
        (0..tables)
            .map(|table| {
                let unwithheld = self.kinds(table).is_some_and(|kinds| !kinds.is_empty())
                    && runs.iter().enumerate().any(|(run, held)| self.withheld_at(run, table, held.last_hour()).is_none());
                if !unwithheld {
                    return false;
                }
                let restored = runs.iter().enumerate().all(|(run_idx, run)| {
                    (0..run.blocks()).any(|block| {
                        self.table_entry(run_idx, block, table)
                            .is_ok_and(|entry| entry.first.is_some() || entry.restore.is_some())
                    })
                });
                if !restored {
                    return false;
                }
                runs.iter().enumerate().any(|(run_idx, run)| {
                    (0..run.blocks()).any(|block| {
                        self.table_entry(run_idx, block, table)
                            .is_ok_and(|entry| entry_recorded(&entry, run.first_hour + (block as u32 * BLOCK) as Hour))
                    })
                })
            })
            .collect()
    }
    fn written_tables(&self, runs: &[usize], tables: usize) -> Vec<TableWritten> {
        let total_runs = self.runs().len();
        (0..tables)
            .map(|table| {
                if self.kinds(table).is_none() {
                    if self.held(table) == 0 {
                        return TableWritten::Unwritten;
                    }
                    return runs
                        .iter()
                        .copied()
                        .filter(|&run| run < total_runs)
                        .find_map(|run| self.withheld_at(run, table, self.runs()[run].first_hour).map(|reason| TableWritten::Withheld(reason.to_owned())))
                        .unwrap_or(TableWritten::Unwritten);
                }
                let mut damaged = None;
                for &run in runs {
                    if run >= total_runs {
                        continue;
                    }
                    match self.table_entry(run, 0, table) {
                        Ok(entry) if entry.first.is_some() => return TableWritten::Written,
                        Ok(_) => {}
                        Err(error) if damaged.is_none() => damaged = Some(error.to_string()),
                        Err(_) => {}
                    }
                }
                damaged.map_or(TableWritten::Unwritten, TableWritten::Damaged)
            })
            .collect()
    }
    fn table_has_activity(&self, table: usize) -> bool {
        self.kinds(table).is_some()
            && self.runs().iter().enumerate().any(|(run_idx, run)| {
                (0..run.blocks()).any(|block| {
                    self.table_entry(run_idx, block, table)
                        .is_ok_and(|entry| !entry.parts.is_empty() || entry.first.is_some() || entry.restore.is_some())
                })
            })
    }
}
