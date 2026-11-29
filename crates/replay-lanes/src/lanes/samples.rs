use super::{ColumnFrame, Piece, Recording, Shape, TableId, UNIT_ORDINALS, check_withheld_run, folded_span, invalid, ordinal_of, pieces, summary, uncovered};
use rayon::prelude::*;
use std::{io, ops::Range};

pub struct ValueSamples<const N: usize> {
    pub keys: Vec<u128>,
    values: Vec<[Option<i64>; N]>,
    samples: usize,
}

impl<const N: usize> ValueSamples<N> {
    pub fn at(&self, key: usize, sample: usize) -> [Option<i64>; N] {
        self.values[key * self.samples + sample]
    }
}

struct SamplePiece<'a> {
    piece: Piece<'a>,
    columns: Vec<ColumnFrame>,
    covered: Range<i64>,
    wanted: Range<usize>,
}

pub fn value_samples<const N: usize>(
    recording: &Recording, run: u32, table: TableId, sources: [u32; N],
    from: i32, to: i32, hours: &[i32],
) -> io::Result<Option<ValueSamples<N>>> {
    let (first, last) = (ordinal_of(recording, run, from)?, ordinal_of(recording, run, to)?);
    if N == 0 || first > last || hours.is_empty() || hours.iter().any(|&hour| hour < from || hour > to)
        || check_withheld_run(recording, run, table, from, to)?.is_some_and(|valid| valid > from)
    {
        return Ok(None);
    }
    let buckets: Vec<i64> = hours.iter().map(|&hour| summary::bucket_of(i64::from(hour), 0)).collect();
    if buckets.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Ok(None);
    }
    let registry = replay_recording::summaries::registry()?;
    let Some((_, Shape::Values(declared))) = registry.iter().find(|(held, _)| *held == table.index()) else {
        return Ok(None);
    };
    let aggregates: Vec<u8> = sources.iter().filter_map(|&source| {
        declared.iter().find(|column| column.source.id() == source).map(|column| column.aggregates)
    }).collect();
    if aggregates.len() != N {
        return Ok(None);
    }
    let blocks = first / UNIT_ORDINALS..last / UNIT_ORDINALS + 1;
    let extents = pieces(recording, run, table.index(), blocks.clone(), 0)?;
    let bytes = extents.par_iter().map(|extent| recording.stored_bytes(extent)).collect::<io::Result<Vec<_>>>()?;
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut covered = Vec::with_capacity(bytes.len());
    for raw in &bytes {
        let piece = Piece::read(raw)?;
        let directory = &piece.directory;
        if directory.level != 0 {
            return Ok(None);
        }
        let inside = match folded_span(directory, i64::from(from), i64::from(to), i64::MIN) {
            Some((lo, hi)) => {
                covered.push((lo, hi));
                summary::bucket_of(lo, 0)..summary::bucket_of(hi - 1, 0) + 1
            }
            None => 0..0,
        };
        let wanted = buckets.partition_point(|&bucket| bucket < inside.start)..buckets.partition_point(|&bucket| bucket < inside.end);
        decoded.push(SamplePiece { piece, columns: Vec::new(), covered: inside, wanted });
    }
    if !uncovered(recording, run, blocks, &covered, first, last)?.is_empty() {
        return Ok(None);
    }
    for read in &mut decoded {
        read.columns.reserve_exact(N);
        for (source, required) in sources.into_iter().zip(&aggregates) {
            let Some(at) = read.piece.column_of(source).filter(|&at| read.piece.directory.columns[at].1 & required == *required) else {
                return Ok(None);
            };
            read.columns.push(read.piece.column(at)?);
        }
    }
    let mut keys: Vec<u128> = decoded.iter().flat_map(|read| read.piece.keys.iter().copied()).collect();
    keys.sort_unstable();
    keys.dedup();
    let samples = hours.len();
    let len = keys.len().checked_mul(samples).ok_or_else(|| invalid("Too many summary samples"))?;
    let mut values = Vec::new();
    values.try_reserve_exact(len).map_err(io::Error::other)?;
    values.resize(len, [None; N]);
    let seen = values.par_chunks_mut(samples).zip(keys.par_iter()).map(|(values, &key)| {
        let mut seen = false;
        for read in &decoded {
            let Some(at) = read.piece.key_at(key) else { continue };
            seen |= read.sample(at, &buckets, values)?;
        }
        Ok(seen)
    }).collect::<io::Result<Vec<_>>>()?;
    let mut at = 0;
    let mut kept = 0;
    keys.retain(|_| {
        let keep = seen[at];
        if keep {
            if kept != at {
                values.copy_within(at * samples..(at + 1) * samples, kept * samples);
            }
            kept += 1;
        }
        at += 1;
        keep
    });
    values.truncate(kept * samples);
    Ok(Some(ValueSamples { keys, values, samples }))
}

impl SamplePiece<'_> {
    fn sample<const N: usize>(&self, at: usize, wanted: &[i64], values: &mut [[Option<i64>; N]]) -> io::Result<bool> {
        let directory = &self.piece.directory;
        let first = directory.first_bucket;
        let end = first + i64::from(directory.buckets);
        let next = |bucket, count| {
            i64::try_from(count).ok().and_then(|count| i64::checked_add(bucket, count))
                .filter(|&next| next <= end).ok_or_else(|| invalid("A key's tokens pass its piece's buckets"))
        };
        let inside = |bucket, next| bucket < self.covered.end && next > self.covered.start && !self.covered.is_empty();
        let mut seen = false;
        for (column, frame) in self.columns.iter().enumerate() {
            let mut tokens = frame.tokens(at);
            let mut sample = self.wanted.start;
            let mut bucket = first;
            while bucket < end {
                let full = directory.covered((bucket - first) as u32);
                let (last, after) = match tokens.span(bucket, full)? {
                    summary::Span::None(count) => (None, next(bucket, count)?),
                    summary::Span::Same(last, count) => (Some(last), next(bucket, count)?),
                    summary::Span::One(fold) if fold.hours > 0 && fold.hours <= full => (Some(fold.last), bucket + 1),
                    summary::Span::One(_) => return Err(invalid("A value fold has unexpected coverage")),
                };
                seen |= column == 0 && last.is_some() && inside(bucket, after);
                while sample < self.wanted.end && wanted[sample] < after {
                    if let Some(last) = last {
                        values[sample][column] = Some(last);
                    }
                    sample += 1;
                }
                bucket = after;
            }
        }
        let mut lives = self.piece.lives(at);
        let mut bucket = first;
        while bucket < end {
            let (live, after) = match lives.span()? {
                summary::LifeSpan::Empty(count) => (false, next(bucket, count)?),
                summary::LifeSpan::Full(count) => (true, next(bucket, count)?),
                summary::LifeSpan::Part(lived) if lived.hours <= directory.covered((bucket - first) as u32) => (lived.hours > 0, bucket + 1),
                summary::LifeSpan::Part(_) => return Err(invalid("A life fold has unexpected coverage")),
            };
            seen |= live && inside(bucket, after);
            bucket = after;
        }
        Ok(seen)
    }
}
