use std::ops::Range;

use crate::bits::{Bytes, Out};
use crate::{Codec, Compression, Hour, ReadAt, Refused};

const MAGIC: &[u8; 8] = b"BPROWS\x00\x02";
const HEAD: usize = MAGIC.len() + 8;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline<'a> {
    pub life: Vec<(Hour, bool)>,
    pub rank: Vec<(Hour, u64)>,
    pub cells: Vec<Vec<(Hour, &'a [u8])>>,
}

pub struct RowsWriter {
    columns: usize,
    rows: Vec<(Vec<u8>, Codec, usize, Vec<u8>)>,
}

impl RowsWriter {
    pub fn new(columns: usize) -> RowsWriter {
        RowsWriter { columns, rows: Vec::new() }
    }

    pub fn row(&mut self, key: &[u8], timeline: &Timeline<'_>) {
        let mut out = Out::new();
        let hours = |out: &mut Out, hours: &mut dyn Iterator<Item = Hour>| {
            let mut before = 0i64;
            for hour in hours {
                out.zigzag(i64::from(hour) - before);
                before = i64::from(hour);
            }
        };
        out.varint(timeline.life.len() as u64);
        hours(&mut out, &mut timeline.life.iter().map(|&(hour, _)| hour));
        for &(_, alive) in &timeline.life {
            out.u8(u8::from(alive));
        }
        out.varint(timeline.rank.len() as u64);
        hours(&mut out, &mut timeline.rank.iter().map(|&(hour, _)| hour));
        for &(_, rank) in &timeline.rank {
            out.varint(rank);
        }
        for column in 0..self.columns {
            let cells = timeline.cells.get(column).map_or(&[][..], Vec::as_slice);
            out.varint(cells.len() as u64);
            hours(&mut out, &mut cells.iter().map(|&(hour, _)| hour));
            for &(_, cell) in cells {
                out.blob(cell);
            }
        }
        let raw = out.bytes.len();
        let (codec, stored) = Codec::Zstd.compress_settled(out.bytes);
        self.rows.push((key.to_vec(), codec, raw, stored));
    }

    pub fn finish(mut self, note: &[u8]) -> Vec<u8> {
        self.rows.sort_by(|a, b| a.0.cmp(&b.0));
        let mut file = Vec::with_capacity(HEAD + self.rows.iter().map(|(key, .., body)| key.len() + body.len() + 16).sum::<usize>());
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&0u64.to_le_bytes());
        let mut directory = Out::new();
        directory.blob(note);
        directory.varint(self.columns as u64);
        directory.varint(self.rows.len() as u64);
        for (key, codec, raw, body) in &self.rows {
            directory.blob(key);
            directory.u8(codec.tag());
            directory.varint(*raw as u64);
            directory.varint(body.len() as u64);
            file.extend_from_slice(body);
        }
        let at = file.len() as u64;
        file[MAGIC.len()..HEAD].copy_from_slice(&at.to_le_bytes());
        file.extend_from_slice(&directory.bytes);
        file
    }
}

pub struct Rows<R> {
    read: R,
    note: Vec<u8>,
    columns: usize,
    keys: Vec<u8>,
    ends: Vec<usize>,
    bodies: Vec<u64>,
    stored: Vec<(Codec, usize)>,
}

impl<R: ReadAt> Rows<R> {
    pub fn open(read: R) -> Result<Rows<R>, Refused> {
        let len = read.len()?;
        let mut head = [0u8; HEAD];
        if len < HEAD as u64 {
            return Err(Refused::damaged("a rows file", "is shorter than its header"));
        }
        read.read_at(0, &mut head)?;
        if &head[..MAGIC.len()] != MAGIC {
            return Err(Refused::damaged("a rows file", "does not begin with its mark"));
        }
        let at = u64::from_le_bytes(head[MAGIC.len()..].try_into().map_err(|_| Refused::damaged("a rows file", "has no directory offset"))?);
        let size = len.checked_sub(at).filter(|_| at >= HEAD as u64).and_then(|size| usize::try_from(size).ok()).ok_or_else(|| Refused::damaged("a rows file", "names a directory outside itself"))?;
        let mut raw = vec![0u8; size];
        read.read_at(at, &mut raw)?;
        let mut directory = Bytes::new(&raw);
        let note = directory.blob()?.to_vec();
        let columns = directory.count()?;
        let rows = directory.count()?;
        let (mut keys, mut ends, mut bodies, mut stored) = (Vec::new(), Vec::with_capacity(rows), Vec::with_capacity(rows + 1), Vec::with_capacity(rows));
        let mut body = HEAD as u64;
        for _ in 0..rows {
            let key = directory.blob()?;
            let before = ends.len().checked_sub(2).map_or(0, |before: usize| ends[before]);
            if ends.last().is_some_and(|&end| &keys[before..end] >= key) {
                return Err(Refused::damaged("a rows file", "lists its keys out of order"));
            }
            keys.extend_from_slice(key);
            ends.push(keys.len());
            bodies.push(body);
            stored.push((Codec::from_tag(directory.u8()?)?, directory.count()?));
            body = body.checked_add(directory.varint()?).filter(|&end| end <= at).ok_or_else(|| Refused::damaged("a rows file", "holds a row that runs into its directory"))?;
        }
        bodies.push(body);
        directory.finish("a rows directory")?;
        Ok(Rows { read, note, columns, keys, ends, bodies, stored })
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn note(&self) -> &[u8] {
        &self.note
    }

    pub fn key(&self, row: usize) -> &[u8] {
        &self.keys[row.checked_sub(1).map_or(0, |before| self.ends[before])..self.ends[row]]
    }

    pub fn find(&self, key: &[u8]) -> Option<usize> {
        let at = self.first_not_before(key);
        (at < self.len() && self.key(at) == key).then_some(at)
    }

    pub fn prefixed(&self, prefix: &[u8]) -> Range<usize> {
        let from = self.first_not_before(prefix);
        let mut to = from;
        let (mut low, mut high) = (from, self.len());
        while low < high {
            let middle = low + (high - low) / 2;
            if self.key(middle).starts_with(prefix) {
                low = middle + 1;
                to = low;
            } else {
                high = middle;
            }
        }
        from..to.max(from)
    }

    fn first_not_before(&self, key: &[u8]) -> usize {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let middle = low + (high - low) / 2;
            if self.key(middle) < key {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low
    }

    pub fn row(&self, row: usize) -> Result<Row, Refused> {
        let (from, to) = (self.bodies[row], self.bodies[row + 1]);
        let mut bytes = vec![0u8; usize::try_from(to - from).map_err(|_| Refused::damaged("a rows file", "holds a row too long to read"))?];
        self.read.read_at(from, &mut bytes)?;
        let (codec, raw) = self.stored[row];
        Row::decode(codec.decompress(bytes, raw)?, self.columns)
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    bytes: Vec<u8>,
    life: Vec<(Hour, bool)>,
    rank: Vec<(Hour, u64)>,
    cells: Vec<Vec<(Hour, Range<usize>)>>,
}

fn hours(bytes: &mut Bytes<'_>, count: usize) -> Result<Vec<Hour>, Refused> {
    let mut before = 0i64;
    (0..count)
        .map(|_| {
            before += bytes.zigzag()?;
            Hour::try_from(before).map_err(|_| Refused::damaged("a row", "holds an hour outside the calendar"))
        })
        .collect()
}

impl Row {
    fn decode(bytes: Vec<u8>, columns: usize) -> Result<Row, Refused> {
        let mut read = Bytes::new(&bytes);
        let count = read.count()?;
        let at = hours(&mut read, count)?;
        let life = at.into_iter().map(|hour| Ok((hour, read.u8()? != 0))).collect::<Result<Vec<_>, Refused>>()?;
        let count = read.count()?;
        let at = hours(&mut read, count)?;
        let rank = at.into_iter().map(|hour| Ok((hour, read.varint()?))).collect::<Result<Vec<_>, Refused>>()?;
        let mut cells = Vec::with_capacity(columns);
        for _ in 0..columns {
            let count = read.count()?;
            let at = hours(&mut read, count)?;
            let mut held = Vec::with_capacity(count);
            for hour in at {
                let size = read.count()?;
                let from = read.at();
                read.raw(size)?;
                held.push((hour, from..from + size));
            }
            cells.push(held);
        }
        read.finish("a row")?;
        Ok(Row { bytes, life, rank, cells })
    }

    pub fn alive(&self, hour: Hour) -> bool {
        last(&self.life, hour).is_some_and(|&alive| alive)
    }

    pub fn rank(&self, hour: Hour) -> Option<u64> {
        last(&self.rank, hour).copied()
    }

    pub fn cell(&self, column: usize, hour: Hour) -> Option<&[u8]> {
        last(self.cells.get(column)?, hour).map(|held| &self.bytes[held.clone()])
    }

    pub fn changed_between(&self, from: Hour, to: Hour) -> bool {
        let (low, high) = (from.min(to), from.max(to));
        let within = |hour: Hour| hour > low && hour <= high;
        self.life.iter().any(|&(hour, _)| within(hour)) || self.rank.iter().any(|&(hour, _)| within(hour)) || self.cells.iter().any(|cells| cells.iter().any(|(hour, _)| within(*hour)))
    }
}

fn last<T>(held: &[(Hour, T)], hour: Hour) -> Option<&T> {
    held.partition_point(|(from, _)| *from <= hour).checked_sub(1).map(|at| &held[at].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Vec<u8> {
        let mut writer = RowsWriter::new(2);
        writer.row(b"GER#3/b", &Timeline { life: vec![(10, true), (40, false), (50, true)], rank: vec![(10, 7), (30, 2)], cells: vec![vec![(10, b"one"), (20, b"two")], vec![(10, b"")]] });
        writer.row(b"FRA#1/a", &Timeline { life: vec![(-5, true)], rank: vec![(-5, 1)], cells: vec![vec![(-5, b"x")], vec![(-5, b"y"), (100_000, b"z")]] });
        writer.row(b"GER#3/a", &Timeline { life: vec![(12, true)], rank: vec![(12, 9)], cells: vec![vec![(12, b"p")], Vec::new()] });
        writer.row(b"GER#30/a", &Timeline { life: vec![(1, true)], rank: vec![(1, 1)], cells: vec![Vec::new(), Vec::new()] });
        let hourly: Vec<(Hour, &[u8])> = (0..2000).map(|hour| (hour, if hour % 2 == 0 { &b"even"[..] } else { &b"odd"[..] })).collect();
        writer.row(b"ITA#9/long", &Timeline { life: vec![(0, true)], rank: vec![(0, 3)], cells: vec![hourly, vec![(0, b"steady")]] });
        writer.finish(b"stood")
    }

    #[test]
    fn a_row_shows_each_cell_as_it_stood_at_any_hour_in_either_direction() {
        let bytes = file();
        let rows = Rows::open(bytes).unwrap();
        let row = rows.row(rows.find(b"GER#3/b").unwrap()).unwrap();
        for hour in [60, 19, 20, 9, 45, 10, 39, 30] {
            assert_eq!(row.alive(hour), (10..40).contains(&hour) || hour >= 50, "alive at {hour}");
            assert_eq!(row.cell(0, hour), if hour < 10 { None } else if hour < 20 { Some(&b"one"[..]) } else { Some(&b"two"[..]) }, "first cell at {hour}");
            assert_eq!(row.cell(1, hour), (hour >= 10).then_some(&b""[..]), "second cell at {hour}");
            assert_eq!(row.rank(hour), if hour < 10 { None } else if hour < 30 { Some(7) } else { Some(2) }, "rank at {hour}");
        }
        assert!(row.changed_between(19, 20) && row.changed_between(20, 19) && !row.changed_between(20, 29) && row.changed_between(45, 55));
    }

    #[test]
    fn a_prefix_finds_exactly_the_rows_whose_keys_begin_with_it() {
        let bytes = file();
        let bytes_len = bytes.len();
        let rows = Rows::open(bytes).unwrap();
        let keys = |range: Range<usize>| range.map(|row| String::from_utf8_lossy(rows.key(row)).into_owned()).collect::<Vec<_>>();
        assert_eq!(keys(rows.prefixed(b"GER#3/")), ["GER#3/a", "GER#3/b"]);
        assert_eq!(keys(rows.prefixed(b"GER#")), ["GER#3/a", "GER#3/b", "GER#30/a"]);
        assert_eq!(keys(rows.prefixed(b"")), ["FRA#1/a", "GER#3/a", "GER#3/b", "GER#30/a", "ITA#9/long"]);
        assert!(rows.prefixed(b"JAP#").is_empty() && rows.prefixed(b"ZZZ").is_empty() && rows.prefixed(b"A").is_empty());
        assert_eq!((rows.len(), rows.columns(), rows.find(b"GER#3"), rows.note()), (5, 2, None, &b"stood"[..]));
        let long = rows.row(rows.find(b"ITA#9/long").unwrap()).unwrap();
        assert_eq!((long.cell(0, 1998), long.cell(0, 1999), long.cell(0, 5000), long.cell(1, 1234)), (Some(&b"even"[..]), Some(&b"odd"[..]), Some(&b"odd"[..]), Some(&b"steady"[..])));
        assert!(bytes_len < 2000 * 4, "a row that repeats is stored compressed: {bytes_len} bytes");
        let far = rows.row(rows.find(b"FRA#1/a").unwrap()).unwrap();
        assert_eq!((far.cell(1, 99_999), far.cell(1, 100_000), far.alive(-6), far.alive(-5)), (Some(&b"y"[..]), Some(&b"z"[..]), false, true));
    }

    #[test]
    fn a_cut_or_foreign_file_is_refused_and_never_read_as_rows() {
        let bytes = file();
        assert!(Rows::open(bytes[..10].to_vec()).is_err() && Rows::open(bytes[..bytes.len() - 1].to_vec()).is_err() && Rows::open(b"BPRECORDxxxxxxxxxxxxxxxx".to_vec()).is_err());
        let mut moved = bytes.clone();
        moved[MAGIC.len()..HEAD].copy_from_slice(&(bytes.len() as u64 + 4).to_le_bytes());
        assert!(Rows::open(moved).is_err());
    }
}
