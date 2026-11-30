use crate::{
    CacheKey, Error, Frontier, Position, Quality, Span,
    cache::{Removal, remove_locked},
    cursor::frontier,
    file::{self, Timeline, creation_value},
    format::{Commit, Header, INDEX_ENTRY, Kind, MAX_KEY_BYTES, crc, u64_at},
    sys,
    view::View,
};
use std::{
    borrow::Cow,
    fs::File,
    path::{Path, PathBuf},
};

const FLUSH_BYTES: usize = 8 << 20;
const VERIFY_HOURS: i32 = 1024;

pub struct StreamWriter {
    path: PathBuf,
    file: File,
    header: Header,
    commit: Commit,
    end: u64,
    flushed: u64,
    pending: Vec<u8>,
    index: Vec<u8>,
    index_from: u64,
    next: i64,
    dirty: bool,
    poisoned: bool,
}

fn entry(header: &Header, hour: i32, end: u64, records: &[u8]) -> [u8; INDEX_ENTRY] {
    let sum = crc(&[&header.creation.to_le_bytes(), &hour.to_le_bytes(), &end.to_le_bytes(), records]);
    let mut out = [0; INDEX_ENTRY];
    out[..8].copy_from_slice(&end.to_le_bytes());
    out[8..].copy_from_slice(&sum.to_le_bytes());
    out
}

impl StreamWriter {
    pub fn create(path: &Path, key: &CacheKey, span: Span, first: &[u8]) -> Result<Self, Error> {
        if key.canonical().len() > MAX_KEY_BYTES {
            return Err(Error::Mismatch("cache key is too long"));
        }
        if span.hours() > u64::from(u32::MAX) {
            return Err(Error::Mismatch("branch is too long for a stream index"));
        }
        file::create(path, |path, file| Self::create_in(path, file, key, span, first))
    }

    fn create_in(path: &Path, file: File, key: &CacheKey, span: Span, first: &[u8]) -> Result<Self, Error> {
        let header = Header::of(Kind::Stream, span, key.canonical(), creation_value());
        let mut bytes = header.encode();
        bytes.resize(header.data_start as usize, 0);
        sys::write_all_at(&file, &bytes, 0)?;
        let commit = Commit { seq: 0, fine_frontier: span.first(), coarse_days: 0, data_end: header.data_start, open: None };
        let mut writer = Self::assemble(path, file, header, commit);
        writer.next = i64::from(span.first());
        writer.append(span.first(), first)?;
        writer.publish()?;
        let older = Commit { seq: 0, ..writer.commit };
        sys::write_all_at(&writer.file, &older.encode(writer.header.creation), older.slot() as u64)?;
        writer.file.sync_data()?;
        Ok(writer)
    }

    fn assemble(path: &Path, file: File, header: Header, commit: Commit) -> Self {
        Self {
            path: path.to_owned(),
            file,
            header,
            commit,
            end: commit.data_end,
            flushed: commit.data_end,
            pending: Vec::new(),
            index: Vec::new(),
            index_from: 0,
            next: i64::from(commit.fine_frontier) + 1,
            dirty: false,
            poisoned: false,
        }
    }

    pub fn resume(path: &Path, key: &CacheKey) -> Result<Self, Error> {
        Self::resume_held(path, key).map_err(|(error, _)| error)
    }

    pub(crate) fn resume_held(path: &Path, key: &CacheKey) -> Result<Self, (Error, Option<File>)> {
        let (path, file) = file::claim_existing(path)?;
        match load(&file, key) {
            Ok((header, commit)) => Ok(Self::assemble(&path, file, header, commit)),
            Err(error) => Err((error, Some(file))),
        }
    }

    pub(crate) fn into_file(self) -> File {
        self.file
    }

    pub fn remove_file(self) -> Result<(), Error> {
        match remove_locked(&self.path, self.file, None)? {
            Removal::Kept(busy) => Err(busy),
            _ => Ok(()),
        }
    }

    pub fn span(&self) -> Span {
        self.header.span
    }

    pub fn frontier(&self) -> Frontier {
        frontier(self.header.span, &self.commit)
    }

    pub fn next_hour(&self) -> Option<i32> {
        let next = i32::try_from(self.next).ok()?;
        self.header.span.contains(next).then_some(next)
    }

    pub fn pending_bytes(&self) -> u64 {
        self.end - self.commit.data_end
    }

    pub fn append_hour(&mut self, hour: i32, records: &[u8]) -> Result<(), Error> {
        if self.poisoned {
            return Err(Error::Corrupt("writer failed earlier; resume it"));
        }
        let next = self.next_hour().ok_or(Error::Complete)?;
        if hour != next {
            return Err(Error::Order { expected: i64::from(next), got: i64::from(hour) });
        }
        let result = self.append(hour, records);
        self.poisoned |= result.is_err();
        result
    }

    pub fn commit(&mut self) -> Result<Frontier, Error> {
        if self.poisoned {
            return Err(Error::Corrupt("writer failed earlier; resume it"));
        }
        if self.dirty {
            let result = self.publish();
            self.poisoned |= result.is_err();
            result?;
        }
        Ok(self.frontier())
    }

    pub fn close(mut self) -> Result<Frontier, Error> {
        let frontier = self.commit()?;
        self.file.sync_data()?;
        if self.file.metadata()?.len() > self.end && self.file.set_len(self.end).is_ok() {
            self.file.sync_data()?;
        }
        Ok(frontier)
    }

    fn append(&mut self, hour: i32, records: &[u8]) -> Result<(), Error> {
        if self.index.is_empty() {
            self.index_from = self.header.index_offset(hour);
        }
        self.pending.extend_from_slice(records);
        self.end += records.len() as u64;
        self.index.extend_from_slice(&entry(&self.header, hour, self.end - self.header.data_start, records));
        self.next += 1;
        self.dirty = true;
        if self.pending.len() >= FLUSH_BYTES {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Error> {
        if !self.pending.is_empty() {
            sys::write_all_at(&self.file, &self.pending, self.flushed)?;
            self.flushed = self.end;
            self.pending.clear();
        }
        Ok(())
    }

    fn publish(&mut self) -> Result<(), Error> {
        self.flush()?;
        if !self.index.is_empty() {
            sys::write_all_at(&self.file, &self.index, self.index_from)?;
            self.index.clear();
        }
        self.file.sync_data()?;
        let commit = Commit { seq: self.commit.seq + 1, fine_frontier: (self.next - 1) as i32, coarse_days: 0, data_end: self.end, open: None };
        sys::write_all_at(&self.file, &commit.encode(self.header.creation), commit.slot() as u64)?;
        self.commit = commit;
        self.dirty = false;
        Ok(())
    }
}

fn load(file: &File, key: &CacheKey) -> Result<(Header, Commit), Error> {
    let (header, commit) = file::resumable(file, key, Kind::Stream)?;
    let view = View { file, image: None, header: &header, commit: &commit };
    let (_, end) = read_hours(&view, commit.fine_frontier, commit.fine_frontier, |_, _| {})?;
    if header.data_start + end != commit.data_end {
        return Err(Error::Corrupt("the newest commit does not load"));
    }
    file::cut_tail(file, commit.data_end)?;
    Ok((header, commit))
}

fn read_hours<'a>(view: &View<'a>, from: i32, through: i32, mut each: impl FnMut(i32, &[u8])) -> Result<(Cow<'a, [u8]>, u64), Error> {
    let header = view.header;
    let lead = usize::from(from > header.span.first());
    let count = (i64::from(through) - i64::from(from)) as usize + 1 + lead;
    let entries = view.bytes(header.index_offset(from - lead as i32), count * INDEX_ENTRY, "stream index")?;
    let end_of = |at: usize| u64_at(&entries, at * INDEX_ENTRY);
    let (start, end) = (if lead == 1 { end_of(0) } else { 0 }, end_of(count - 1));
    if start > end || header.data_start.checked_add(end).is_none_or(|last| last > view.commit.data_end) {
        return Err(Error::Corrupt("stream index outside committed data"));
    }
    let len = usize::try_from(end - start).map_err(|_| Error::Corrupt("stream range"))?;
    let bytes = view.bytes(header.data_start + start, len, "stream payload")?;
    let mut at = start;
    for (index, hour) in (lead..).zip(from..=through) {
        let hour_end = end_of(index);
        if hour_end < at || hour_end > end {
            return Err(Error::Corrupt("stream index out of order"));
        }
        let records = &bytes[(at - start) as usize..(hour_end - start) as usize];
        if entry(header, hour, hour_end, records)[8..] != entries[index * INDEX_ENTRY + 8..(index + 1) * INDEX_ENTRY] {
            return Err(Error::Corrupt("stream hour checksum"));
        }
        at = hour_end;
    }
    let mut at = start;
    for (index, hour) in (lead..).zip(from..=through) {
        let hour_end = end_of(index);
        each(hour, &bytes[(at - start) as usize..(hour_end - start) as usize]);
        at = hour_end;
    }
    Ok((bytes, end))
}

pub struct StreamCursor {
    timeline: Timeline,
}

impl StreamCursor {
    pub fn open(path: &Path, key: &CacheKey, span: Span) -> Result<Self, Error> {
        Ok(Self { timeline: Timeline::open(path, key, span)?.of(Kind::Stream)? })
    }

    pub fn span(&self) -> Span {
        self.timeline.header.span
    }

    pub fn frontier(&self) -> Frontier {
        frontier(self.span(), &self.timeline.commit)
    }

    pub fn refresh(&mut self) -> Result<Frontier, Error> {
        self.timeline.refresh()?;
        Ok(self.frontier())
    }

    pub fn verify(&mut self) -> Result<Option<i32>, Error> {
        self.timeline.refresh()?;
        let (view, first, last) = (self.timeline.view(), self.span().first(), self.timeline.commit.fine_frontier);
        let mut from = first;
        while from <= last {
            let through = from.saturating_add(VERIFY_HOURS - 1).min(last);
            match read_hours(&view, from, through, |_, _| {}) {
                Ok(_) => {}
                Err(Error::Corrupt(_)) => {
                    for hour in from..=through {
                        match read_hours(&view, hour, hour, |_, _| {}) {
                            Ok(_) => {}
                            Err(Error::Corrupt(_)) => return Ok(Some(hour)),
                            Err(error) => return Err(error),
                        }
                    }
                    return Err(Error::Corrupt("stream chunk"));
                }
                Err(error) => return Err(error),
            }
            from = through + 1;
        }
        Ok(None)
    }

    pub fn prefix(&mut self, hour: i32) -> Result<(Position, Cow<'_, [u8]>), Error> {
        let first = self.span().first();
        self.hours(first, hour)
    }

    pub fn hours(&mut self, from: i32, through: i32) -> Result<(Position, Cow<'_, [u8]>), Error> {
        let span = self.span();
        if let Some(hour) = [from, through].into_iter().find(|&hour| !span.contains(hour)) {
            return Err(Error::Outside { hour });
        }
        if from > through {
            return Err(Error::Order { expected: i64::from(from), got: i64::from(through) });
        }
        self.timeline.refresh()?;
        let shows = through.min(self.timeline.commit.fine_frontier);
        let position = Position { hour: through, shows, quality: if shows == through { Quality::Exact } else { Quality::Beyond } };
        if from > shows {
            return Ok((position, Cow::Borrowed(&[])));
        }
        let (bytes, _) = read_hours(&self.timeline.view(), from, shows, |_, _| {})?;
        Ok((position, bytes))
    }

    pub fn each_hour(&mut self, from: i32, through: i32, each: impl FnMut(i32, &[u8])) -> Result<Position, Error> {
        let span = self.span();
        if let Some(hour) = [from, through].into_iter().find(|&hour| !span.contains(hour)) {
            return Err(Error::Outside { hour });
        }
        if from > through {
            return Err(Error::Order { expected: i64::from(from), got: i64::from(through) });
        }
        self.timeline.refresh()?;
        let shows = through.min(self.timeline.commit.fine_frontier);
        let position = Position { hour: through, shows, quality: if shows == through { Quality::Exact } else { Quality::Beyond } };
        if from <= shows {
            read_hours(&self.timeline.view(), from, shows, each)?;
        }
        Ok(position)
    }
}
