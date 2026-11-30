use crate::{
    Error,
    format::{
        Commit, DAY, DAY_BASE, DIR_SLOT, DirSlot, ENTRY, Entry, Header, KEY, NONE, Pass, READING, RECORD_HEADER,
        RecordHeader, Ref, SUB, crc, decode_record,
    },
    cursor::Mode,
    image::Image,
    sys,
};
use std::{borrow::Cow, fs::File, io};

#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub file: &'a File,
    pub image: &'a Image,
    pub header: &'a Header,
    pub commit: &'a Commit,
    pub mode: Mode,
}

#[derive(Clone)]
pub(crate) struct Record<'a> {
    pub header: RecordHeader,
    bytes: Cow<'a, [u8]>,
}

impl Record<'_> {
    pub(crate) fn len(&self) -> usize {
        self.header.count
    }

    pub(crate) fn entry(&self, index: usize) -> Entry {
        let at = RECORD_HEADER + index * ENTRY;
        Entry::decode(&self.bytes[at..at + ENTRY])
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        (0..self.len()).map(|index| self.entry(index))
    }

    pub(crate) fn reading_at(&self, hour: i32) -> Option<usize> {
        (0..self.len()).rev().find(|&index| {
            let entry = self.entry(index);
            entry.is(READING) && entry.hour <= hour
        })
    }

    pub(crate) fn find(&self, role: u8) -> Option<Entry> {
        self.entries().find(|entry| entry.is(role))
    }
}

impl<'a> View<'a> {
    pub(crate) fn baked_days(&self, pass: Pass) -> u32 {
        match pass {
            Pass::Coarse => self.commit.coarse_days,
            Pass::Fine => self.header.span.complete_days(self.commit.fine_frontier),
        }
    }

    pub(crate) fn dir_slot(&self, pass: Pass, day: u32) -> Result<DirSlot, Error> {
        if day >= self.baked_days(pass) {
            return Err(Error::Corrupt("directory slot past the frontier"));
        }
        let bytes = self.metadata(self.header.dir_offset(pass, day), DIR_SLOT, "directory slot")?;
        let slot = DirSlot::decode(&bytes).ok_or(Error::Corrupt("directory slot checksum"))?;
        if slot.last_change != NONE && slot.last_change > day {
            return Err(Error::Corrupt("directory slot names a later day"));
        }
        Ok(slot)
    }

    pub(crate) fn last_change(&self, pass: Pass, day: i64) -> Result<i64, Error> {
        if day < 0 {
            return Ok(-1);
        }
        let slot = self.dir_slot(pass, day as u32)?;
        Ok(if slot.last_change == NONE { -1 } else { i64::from(slot.last_change) })
    }

    pub(crate) fn day_record(&self, pass: Pass, day: u32) -> Result<Option<Record<'a>>, Error> {
        match self.dir_slot(pass, day)?.record {
            Some(at) => self.record(pass, day, at, false).map(Some),
            None => Ok(None),
        }
    }

    pub(crate) fn fine_record(&self, day: u32) -> Result<Option<Record<'a>>, Error> {
        if day < self.baked_days(Pass::Fine) {
            return self.day_record(Pass::Fine, day);
        }
        if day != self.header.span.day_of(self.commit.fine_frontier) {
            return Err(Error::Corrupt("fine day past the frontier"));
        }
        match self.commit.open {
            Some(at) => self.record(Pass::Fine, day, at, true).map(Some),
            None => Ok(None),
        }
    }

    pub(crate) fn change_record(&self, pass: Pass, day: u32) -> Result<Record<'a>, Error> {
        let record = self.day_record(pass, day)?.ok_or(Error::Corrupt("change day without a record"))?;
        if record.find(DAY).is_none() {
            return Err(Error::Corrupt("change record without a day delta"));
        }
        Ok(record)
    }

    pub(crate) fn initial(&self) -> Result<Cow<'a, [u8]>, Error> {
        let initial = self.header.initial;
        self.read(initial.offset, initial.len as usize, |bytes| crc(&[bytes]) == initial.crc, "initial state")
    }

    pub(crate) fn payload(&self, payload: Ref) -> Result<Cow<'a, [u8]>, Error> {
        if payload.offset < self.header.initial.end() || payload.end() > self.commit.data_end {
            return Err(Error::Corrupt("payload outside committed data"));
        }
        self.read(payload.offset, payload.len as usize, |bytes| crc(&[bytes]) == payload.crc, "payload")
    }

    fn read(&self, offset: u64, len: usize, valid: impl Fn(&[u8]) -> bool, what: &'static str) -> Result<Cow<'a, [u8]>, Error> {
        if let Some(bytes) = self.image.bytes(offset, len)
            && valid(bytes)
        {
            return Ok(Cow::Borrowed(bytes));
        }
        if self.mode == Mode::Settled {
            return Err(Error::Corrupt(what));
        }
        let bytes = self.positional(offset, len, what)?;
        if valid(&bytes) { Ok(Cow::Owned(bytes)) } else { Err(Error::Corrupt(what)) }
    }

    fn metadata(&self, offset: u64, len: usize, what: &'static str) -> Result<Cow<'a, [u8]>, Error> {
        match self.mode {
            Mode::Settled => self.image.bytes(offset, len).map(Cow::Borrowed).ok_or(Error::Corrupt(what)),
            Mode::Following => self.positional(offset, len, what).map(Cow::Owned),
        }
    }

    fn positional(&self, offset: u64, len: usize, what: &'static str) -> Result<Vec<u8>, Error> {
        let mut bytes = vec![0; len];
        match sys::read_exact_at(self.file, &mut bytes, offset) {
            Ok(()) => Ok(bytes),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Err(Error::Corrupt(what)),
            Err(error) => Err(error.into()),
        }
    }

    fn record(&self, pass: Pass, day: u32, (offset, len): (u64, u32), partial: bool) -> Result<Record<'a>, Error> {
        let end = offset.checked_add(u64::from(len)).ok_or(Error::Corrupt("record range"))?;
        if offset < self.header.initial.end() || end > self.commit.data_end {
            return Err(Error::Corrupt("record outside committed data"));
        }
        let bytes = self.metadata(offset, len as usize, "record")?;
        let (header, _) = decode_record(&bytes)?;
        let record = Record { header, bytes };
        check_record(&record, self, pass, day, partial)?;
        Ok(record)
    }
}

fn check_record(record: &Record<'_>, view: &View<'_>, pass: Pass, day: u32, partial: bool) -> Result<(), Error> {
    let header = record.header;
    let span = view.header.span;
    let last_hour = header.last_hour;
    let last_ok = if partial {
        span.day_start(day) <= last_hour && last_hour <= view.commit.fine_frontier
    } else {
        last_hour == span.day_end(day)
    };
    let fits = header.pass == pass
        && header.partial == partial
        && header.day == day
        && last_ok
        && (header.prev == NONE || header.prev < day)
        && (header.key == NONE || header.key <= day);
    if !fits {
        return Err(Error::Corrupt("record does not belong here"));
    }
    let first_hour = span.day_start(day);
    let mut last_reading: Option<i32> = None;
    let (mut days, mut keys) = (0, 0);
    for (index, entry) in record.entries().enumerate() {
        let known = entry.role != 0 && entry.role & !(READING | SUB | DAY | KEY) == 0;
        if !known || entry.hour < first_hour || entry.hour > last_hour {
            return Err(Error::Corrupt("record entry"));
        }
        if entry.payload.offset < view.header.initial.end() || entry.payload.end() > view.commit.data_end {
            return Err(Error::Corrupt("record entry outside committed data"));
        }
        if entry.is(READING) {
            if pass == Pass::Coarse || last_reading.is_some_and(|hour| entry.hour <= hour) || days + keys > 0 {
                return Err(Error::Corrupt("record readings are out of order"));
            }
            last_reading = Some(entry.hour);
            let base_ok = match entry.base {
                DAY_BASE => true,
                base => {
                    let base = usize::from(base);
                    !entry.is(SUB) && base < index && {
                        let sub = record.entry(base);
                        sub.is(SUB) && sub.base == DAY_BASE
                    }
                }
            };
            if !base_ok || (entry.is(DAY) && entry.base != DAY_BASE) || (entry.is(KEY)) {
                return Err(Error::Corrupt("record entry base"));
            }
        } else if entry.is(SUB) || entry.base != DAY_BASE || entry.hour != last_hour || (entry.is(DAY) && entry.is(KEY)) {
            return Err(Error::Corrupt("record day entry"));
        }
        days += usize::from(entry.is(DAY));
        keys += usize::from(entry.is(KEY));
    }
    let key_ok = if header.key == day { keys == 1 } else { keys == 0 };
    if partial && (days > 0 || keys > 0) || days > 1 || !key_ok || keys > days {
        return Err(Error::Corrupt("record day and key entries"));
    }
    if let Some(index) = (0..record.len()).find(|&index| record.entry(index).is(DAY) && record.entry(index).is(READING))
        && record.reading_at(i32::MAX) != Some(index)
    {
        return Err(Error::Corrupt("day delta on a reading that is not the last"));
    }
    Ok(())
}
