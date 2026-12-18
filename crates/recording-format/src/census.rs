use std::collections::BTreeMap;

use crate::directory::DirectoryPage;
use crate::envelope::{Extent, FOOTER_BYTES, read_footer};
use crate::file::RecordingFile;
use crate::header::HEADER_BYTES;
use crate::ids::{RunId, TableId};
use crate::refused::Refused;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Header,
    Root,
    Fact,
    Named,
    RunList,
    RunDirectory,
    DirectoryPages,
    YearPages,
    Keys,
    Lexicon,
    Snapshots,
    Changes,
    LogRows,
    LogAmendments,
    Superseded,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Header => "header",
            Part::Root => "the last revision's root",
            Part::Fact => "facts",
            Part::Named => "named sections",
            Part::RunList => "the finished runs' list",
            Part::RunDirectory => "run directories",
            Part::DirectoryPages => "directory pages",
            Part::YearPages => "year pages",
            Part::Keys => "key blocks",
            Part::Lexicon => "lexicon",
            Part::Snapshots => "epoch starts (a snapshot and its first changes)",
            Part::Changes => "changes after an epoch's start",
            Part::LogRows => "log rows",
            Part::LogAmendments => "log amendments",
            Part::Superseded => "earlier revisions' roots, directories and named sections the last revision no longer names",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    pub run: Option<RunId>,
    pub table: Option<TableId>,
    pub column: Option<u32>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted {
    pub place: Place,
    pub part: Part,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Census {
    pub length: u64,
    pub parts: Vec<Counted>,
}

impl Census {
    pub fn total(&self) -> u64 {
        self.parts.iter().map(|counted| counted.bytes).sum()
    }

    pub fn by_part(&self) -> BTreeMap<Part, u64> {
        let mut held = BTreeMap::new();
        for counted in &self.parts {
            *held.entry(counted.part).or_default() += counted.bytes;
        }
        held
    }
}

struct Tally {
    extents: BTreeMap<u64, (Extent, Vec<(Place, Part, Option<u16>)>)>,
    held: BTreeMap<(Place, Part), u64>,
}

impl Tally {
    fn add(&mut self, place: &Place, part: Part, extent: &Extent) {
        self.add_slot(place, part, extent, None);
    }

    fn add_slot(&mut self, place: &Place, part: Part, extent: &Extent, slot: Option<u16>) {
        if extent.stored == 0 {
            return;
        }
        let entry = self.extents.entry(extent.offset).or_insert_with(|| (*extent, Vec::new()));
        entry.1.push((place.clone(), part, slot));
    }

    fn bytes(&mut self, place: Place, part: Part, bytes: u64) {
        *self.held.entry((place, part)).or_default() += bytes;
    }

    fn resolve(mut self, file: &RecordingFile) -> BTreeMap<(Place, Part), u64> {
        for (_, (extent, refs)) in self.extents {
            let total = u64::from(extent.stored);
            if refs.len() == 1 {
                let (place, part, _) = refs.into_iter().next().unwrap();
                *self.held.entry((place, part)).or_default() += total;
                continue;
            }
            let slot_weights = refs
                .iter()
                .any(|(_, _, s)| s.is_some())
                .then(|| file.section(&extent).ok().and_then(|raw| crate::bundle::slot_weights(&raw).ok()))
                .flatten();
            let weights: Vec<u64> = refs
                .iter()
                .map(|(_, _, slot)| {
                    slot_weights
                        .as_ref()
                        .and_then(|ws| slot.and_then(|s| ws.get(usize::from(s)).copied()))
                        .unwrap_or(1)
                        .max(1) as u64
                })
                .collect();
            let sum_w: u128 = weights.iter().map(|&w| u128::from(w)).sum();
            let mut assigned = 0u64;
            let mut shares: Vec<(usize, u64, u128)> = Vec::with_capacity(refs.len());
            for (idx, &w) in weights.iter().enumerate() {
                let num = u128::from(total) * u128::from(w);
                let q = (num / sum_w) as u64;
                let r = num % sum_w;
                assigned += q;
                shares.push((idx, q, r));
            }
            let rem = (total - assigned) as usize;
            if rem > 0 {
                let mut order: Vec<usize> = (0..shares.len()).collect();
                order.sort_by(|&a, &b| shares[b].2.cmp(&shares[a].2).then_with(|| a.cmp(&b)));
                for idx in order.into_iter().take(rem) {
                    shares[idx].1 += 1;
                }
            }
            for ((place, part, _), (_, share, _)) in refs.into_iter().zip(shares) {
                if share > 0 {
                    *self.held.entry((place, part)).or_default() += share;
                }
            }
        }
        self.held
    }
}

impl RecordingFile {
    pub fn census(&self) -> Result<Census, Refused> {
        let length = self.revision().length;
        let mut tally = Tally { extents: BTreeMap::new(), held: BTreeMap::new() };
        tally.bytes(Place::default(), Part::Header, HEADER_BYTES as u64);
        let mut footer = [0u8; FOOTER_BYTES];
        self.reader().read_at(length - FOOTER_BYTES as u64, &mut footer)?;
        let footer = read_footer(&footer, length).ok_or(Refused::NoRevision)?;
        tally.bytes(Place::default(), Part::Root, footer.stored + FOOTER_BYTES as u64);
        let root = self.root();
        for fact in &root.facts {
            tally.add(&Place { name: Some(fact.name.clone()), ..Place::default() }, Part::Fact, &fact.extent);
        }
        for (name, extent) in &root.named {
            tally.add(&Place { name: Some(name.clone()), ..Place::default() }, Part::Named, extent);
        }
        if let Some(extent) = &root.finished {
            tally.add(&Place::default(), Part::RunList, extent);
        }
        for held in self.runs() {
            let place = Place { run: Some(held.run), ..Place::default() };
            if let Some(extent) = &held.directory {
                tally.add(&place, Part::RunDirectory, extent);
            }
            let mut next = held.page;
            while let Some(extent) = next {
                tally.add(&place, Part::DirectoryPages, &extent);
                next = DirectoryPage::decode(&self.section(&extent)?)?.previous;
            }
            let dir = self.run_dir(held.run)?;
            for extent in &dir.lexicon {
                tally.add(&place, Part::Lexicon, extent);
            }
            for table in &dir.tables {
                let place = Place { table: Some(table.spec.table), ..place.clone() };
                for block in &table.key_blocks {
                    tally.add_slot(&place, Part::Keys, &block.extent, block.slot);
                }
                for block in &table.log_blocks {
                    tally.add_slot(&place, Part::LogRows, &block.extent, block.slot);
                }
                for entry in &table.amendments {
                    tally.add(&place, Part::LogAmendments, &entry.extent);
                }
                for (at, column) in table.columns.iter().enumerate() {
                    let place = Place { column: Some(at as u32), ..place.clone() };
                    let mut epochs = column.recent.clone();
                    for extent in column.years.iter().flatten() {
                        tally.add(&place, Part::YearPages, extent);
                        epochs.extend(self.year_page(extent)?.epochs);
                    }
                    for entry in &epochs {
                        for (part, held) in entry.parts.iter().enumerate() {
                            tally.add_slot(
                                &place,
                                if part == 0 { Part::Snapshots } else { Part::Changes },
                                &held.extent,
                                held.slot,
                            );
                        }
                    }
                }
            }
        }
        let mut held = tally.resolve(self);
        let counted: u64 = held.values().sum();
        *held.entry((Place::default(), Part::Superseded)).or_default() += length.saturating_sub(counted);
        let parts = held.into_iter().map(|((place, part), bytes)| Counted { place, part, bytes }).collect();
        Ok(Census { length, parts })
    }
}
