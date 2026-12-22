use std::collections::HashMap;
use std::io;

use engine_allocation::zstd::Compressor;

use super::cycle::{SETTLED, Settled, each_extent, page_extents};
use super::{FileWriter, Sink};
use crate::bits::{Bytes, Out, check};
use crate::codec::{BASE_MAX, Codec, Compression, decompress_on};
use crate::directory::{Revision, RunDir, YearPage};
use crate::envelope::{BASE_BYTES, Extent, name_base};
use crate::file::RecordingFile;
use crate::ids::{Field, TableId};
use crate::refused::Refused;

pub const TIGHT: &str = "format.tight";

fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "tightening the recording was stopped")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Held {
    Lexicon(usize),
    Keys(TableId, usize),
    Column(TableId, Field),
}

pub struct Tightener<'a> {
    alone: Compressor,
    based: Compressor,
    go: &'a mut dyn FnMut() -> bool,
    openings: HashMap<Held, (Extent, Extent)>,
    raw: Vec<u8>,
    stored: Vec<u8>,
    on_base: Vec<u8>,
    proof: Vec<u8>,
}

impl<'a> Tightener<'a> {
    pub fn new(go: &'a mut dyn FnMut() -> bool) -> io::Result<Self> {
        Ok(Tightener {
            alone: crate::codec::tight_compressor()?,
            based: crate::codec::based_compressor()?,
            go,
            openings: HashMap::new(),
            raw: Vec::new(),
            stored: Vec::new(),
            on_base: Vec::new(),
            proof: Vec::new(),
        })
    }

    pub(super) fn place<S: Sink>(&mut self, sink: &mut S, src: &RecordingFile, extent: &Extent, stored: &[u8], opening: Vec<Held>) -> io::Result<Extent> {
        if !(self.go)() {
            return Err(stopped());
        }
        src.read_extent_into(extent, &mut self.raw)?;
        let (mut codec, mut best) = (extent.codec, stored);
        self.stored.clear();
        if matches!(extent.codec, Codec::Zstd | Codec::ZstdOn) {
            if !self.alone.compress_stream_while(&self.raw, &mut self.stored, &mut *self.go).map_err(refused)? {
                return Err(stopped());
            }
            Codec::Zstd.decompress_into(&self.stored, self.raw.len(), &mut self.proof)?;
            let proven = self.proof == self.raw;
            if proven && (self.stored.len() < stored.len() || extent.codec == Codec::ZstdOn) {
                (codec, best) = (Codec::Zstd, &self.stored);
            } else if extent.codec == Codec::ZstdOn {
                (codec, best) = (Codec::Packed, &self.raw);
            }
        }
        let base = opening.iter().find_map(|held| self.openings.get(held)).copied();
        if let Some((base, whole)) = base && self.raw.len() <= BASE_MAX && best.len() > 4 * BASE_BYTES {
            let whole = src.section(&whole)?;
            self.on_base.clear();
            self.on_base.extend_from_slice(&name_base(&base));
            if !self.based.compress_prefixed_while(&whole, &self.raw, &mut self.on_base, &mut *self.go).map_err(refused)? {
                return Err(stopped());
            }
            if self.on_base.len() < best.len() / 4 * 3 {
                decompress_on(&whole, &self.on_base[BASE_BYTES..], self.raw.len(), &mut self.proof)?;
                if self.proof == self.raw {
                    (codec, best) = (Codec::ZstdOn, &self.on_base);
                }
            }
        }
        let offset = sink.len();
        sink.append(best)?;
        let placed = Extent { offset, stored: best.len() as u32, raw: extent.raw, codec, check: check(best) };
        if codec != Codec::ZstdOn && self.raw.len() <= BASE_MAX {
            self.openings.extend(opening.into_iter().map(|held| (held, (placed, *extent))));
        }
        Ok(placed)
    }
}

fn refused(error: engine_allocation::zstd::Error) -> io::Error {
    error.refused(|held| held)
}

impl<S: Sink> FileWriter<S> {
    pub fn mark_tight(&mut self, origin: Revision) -> io::Result<()> {
        let mut out = Out::new();
        out.varint(self.revision + 1);
        out.varint(origin.number);
        out.varint(origin.length);
        out.raw(&origin.root);
        self.named(TIGHT, &out.bytes)?;
        let end = self.sink.len();
        let hours = self.hours();
        self.named(SETTLED, &Settled { settled: end, pieces: end, hours, revision: self.revision + 1, moving: None }.encode())
    }
}

impl RecordingFile {
    fn tightened_from(&self, revision: Revision) -> Option<Revision> {
        let raw = self.named(TIGHT).ok()??;
        let mut bytes = Bytes::new(&raw);
        let made = bytes.varint().ok()?;
        let origin = Revision { number: bytes.varint().ok()?, length: bytes.varint().ok()?, root: bytes.raw(16).ok()?.try_into().ok()? };
        (made == revision.number).then_some(origin)
    }

    pub fn is_tight(&self) -> bool {
        self.tightened_from(self.revision()).is_some()
    }

    pub fn identity(&self) -> Revision {
        self.identity_of(self.revision())
    }

    pub fn identity_of(&self, revision: Revision) -> Revision {
        self.tightened_from(revision).unwrap_or(revision)
    }

    pub fn holds_the_same(&self, other: &RecordingFile, go: &mut dyn FnMut() -> bool) -> io::Result<()> {
        let differs = |what: &str| io::Error::new(io::ErrorKind::InvalidData, format!("the tightened recording differs in {what}"));
        if self.runs().len() != other.runs().len() || self.root().forms != other.root().forms {
            return Err(differs("its runs"));
        }
        let named = |file: &RecordingFile| -> Vec<_> { file.facts().iter().map(|fact| fact.name.clone()).collect() };
        if named(self) != named(other) {
            return Err(differs("its facts"));
        }
        for name in named(self) {
            if self.fact(&name)? != other.fact(&name)? {
                return Err(differs("a fact"));
            }
        }
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for run in self.runs() {
            let (mut ours, mut theirs) = (sections(self, run.run)?, sections(other, run.run)?);
            if ours.2 != theirs.2 || ours.1.len() != theirs.1.len() {
                return Err(differs("how its hours are laid out"));
            }
            for (a, b) in ours.1.iter().zip(&theirs.1) {
                if !go() {
                    return Err(stopped());
                }
                self.read_extent_into(a, &mut left)?;
                other.read_extent_into(b, &mut right)?;
                if left != right {
                    return Err(differs("a section"));
                }
            }
            each_extent(&mut ours.0, |extent| *extent = Extent::EMPTY);
            each_extent(&mut theirs.0, |extent| *extent = Extent::EMPTY);
            if ours.0 != theirs.0 {
                return Err(differs("a run's directory"));
            }
        }
        Ok(())
    }
}

fn sections(file: &RecordingFile, run: crate::ids::RunId) -> Result<(RunDir, Vec<Extent>, Vec<YearPage>), Refused> {
    let mut dir = file.run_dir(run)?;
    let mut pages = Vec::new();
    for column in dir.tables.iter().flat_map(|table| &table.columns) {
        for extent in column.years.iter().flatten() {
            pages.push(file.year_page(extent)?);
        }
    }
    let mut years: Vec<Extent> = dir.tables.iter().flat_map(|table| &table.columns).flat_map(|column| column.years.iter().flatten().copied()).collect();
    years.sort_unstable_by_key(|extent| extent.offset);
    let mut out = Vec::new();
    each_extent(&mut dir, |extent| {
        if years.binary_search_by_key(&extent.offset, |held| held.offset).is_err() {
            out.push(*extent);
        }
    });
    for page in &mut pages {
        page_extents(page, |extent| out.push(std::mem::replace(extent, Extent::EMPTY)));
    }
    Ok((dir, out, pages))
}
