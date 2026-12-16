
use crate::playhead_host::mirror::{Cell, Mirror, Resolved};
use replay_columnar::{manifest::Status, state::Kind};
use replay_data::{rows::{Field, List, Opaque, RowChanges, TableId, TableRows}, scope::CaptureMode};
use replay_frame::frame::TableView;
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeadFailureKind {
    BuildError(String),
    Panicked(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadFailure {
    pub table: TableId,
    pub kind: HeadFailureKind,
}

impl HeadFailure {
    pub fn format(&self) -> String {
        match &self.kind {
            HeadFailureKind::BuildError(error) => {
                format!("{:?}'s rows at the head could not be made: {error}", self.table)
            }
            HeadFailureKind::Panicked(detail) => {
                format!("{:?}'s rows at the head could not be made ({detail})", self.table)
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Made {
    pub rows: usize,
    pub untold: u64,
    pub failure: Option<HeadFailureKind>,
}

pub fn lexical_tokens_unchanged(mirror: &Mirror, previous: &[replay_data::rows::LexicalTokenRow]) -> bool {
    if mirror.live_count() != previous.len() {
        return false;
    }
    let col0 = mirror.resolve(0);
    let mut rows_iter = previous.iter();
    for slot in mirror.rows() {
        let Some(row) = rows_iter.next() else { return false };
        let Some(key) = mirror.key(slot) else { return false };
        if key != u128::from(row.token) {
            return false;
        }
        let bytes: &[u8] = match col0.bits(slot) {
            Cell::Value(id) => match mirror.string(id as u32) {
                Some(text) => text,
                None => return false,
            },
            _ => &[],
        };
        if row.literal.as_slice() != bytes {
            return false;
        }
    }
    rows_iter.next().is_none()
}

pub fn sync_research_technologies(
    mirror: &Mirror,
    previous: &mut Vec<replay_data::rows::ResearchTechnologyRow>,
    made: &mut Made,
) -> io::Result<bool> {
    use replay_data::rows::ResearchTechnologyRow;
    const MAX_BUCKETS: usize = 8192;
    let col0 = mirror.resolve(0);
    let live_count = mirror.live_count();
    if live_count >= 16_384 {
        let words = mirror.live_words();
        if !words.is_empty() {
            // Fast 1-pass dense path: fresh snapshots loaded from columnar storage hold live slots
            // contiguously at 0..live_count in ascending key order. Write directly into uninitialized
            // capacity in parallel (parallelizing OS page faults and avoiding 1,024 bucket Vec allocs).
            let full_words = live_count / 64;
            let rem_bits = live_count & 63;
            let dense = full_words <= words.len()
                && words[..full_words].iter().all(|&w| w == u64::MAX)
                && (rem_bits == 0
                    || (full_words < words.len()
                        && words[full_words] == ((1u64 << rem_bits) - 1)))
                && words[full_words + usize::from(rem_bits != 0)..].iter().all(|&w| w == 0);
            let sample_sorted = dense && {
                let mut ok = true;
                for base in [0usize, live_count / 4, live_count / 2, (live_count * 3) / 4] {
                    let end = (base + 4).min(live_count.saturating_sub(1));
                    for s in base..end {
                        match (mirror.key(s as u32), mirror.key((s + 1) as u32)) {
                            (Some(a), Some(b)) if a < b => {}
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if !ok {
                        break;
                    }
                }
                ok
            };
            if sample_sorted {
                previous.clear();
                if previous.capacity() < live_count {
                    previous.reserve_exact(live_count - previous.len());
                }
                let spare = &mut previous.spare_capacity_mut()[..live_count];
                let chunk_len = live_count.div_ceil(8).max(8_192);
                let chunk_stats: Vec<Option<(bool, u128, u128)>> =
                    viewer_runtime::parallel::map_slice_mut(spare, chunk_len, |start, dst| {
                        let mut sorted = true;
                        let mut first_key = 0u128;
                        let mut prev_key = 0u128;
                        for (off, out) in dst.iter_mut().enumerate() {
                            let slot = (start + off) as u32;
                            let key = mirror.key(slot)?;
                            if (key >> 64) != 0 {
                                return None;
                            }
                            if off == 0 {
                                first_key = key;
                            } else if key <= prev_key {
                                sorted = false;
                            }
                            prev_key = key;
                            let cls = match col0.bits(slot) {
                                Cell::Value(bits) => bits as u32,
                                _ => 0,
                            };
                            out.write(ResearchTechnologyRow {
                                country: (key >> 32) as u32,
                                database_index: key as u32 as i32,
                                classifier: cls,
                                ..Default::default()
                            });
                        }
                        Some((sorted, first_key, prev_key))
                    });
                if chunk_stats.iter().all(Option::is_some) {
                    // SAFETY: every element in `spare[..live_count]` was initialized above because
                    // every chunk returned `Some` (only returning `None` on early exit).
                    unsafe {
                        previous.set_len(live_count);
                    }
                    let mut all_sorted = true;
                    let mut prev_last: Option<u128> = None;
                    for stat in chunk_stats.into_iter().flatten() {
                        let (sorted, first, last) = stat;
                        if !sorted || prev_last.is_some_and(|p| first <= p) {
                            all_sorted = false;
                            break;
                        }
                        prev_last = Some(last);
                    }
                    if !all_sorted {
                        previous.sort_unstable_by_key(|r| (r.country, r.database_index as u32));
                    }
                    made.rows = live_count;
                    return Ok(true);
                }
            }
            let chunk_words = words.len().div_ceil(8).max(64);
            let ranges: Vec<(usize, usize)> = (0..words.len())
                .step_by(chunk_words)
                .map(|s| (s, (s + chunk_words).min(words.len())))
                .collect();
            let parts: Vec<Option<(Vec<Vec<(i32, u32)>>, usize)>> =
                viewer_runtime::parallel::map(&ranges, |&(w_start, w_end)| {
                    let mut buckets: Vec<Vec<(i32, u32)>> = Vec::with_capacity(128);
                    let mut count = 0usize;
                    for wi in w_start..w_end {
                        let mut word = words[wi];
                        let base = (wi as u32) * 64;
                        while word != 0 {
                            let bit = word.trailing_zeros();
                            word &= word - 1;
                            let slot = base + bit;
                            let key = mirror.key(slot)?;
                            let country = (key >> 32) as usize;
                            if country >= MAX_BUCKETS {
                                return None;
                            }
                            if country >= buckets.len() {
                                buckets.resize_with(country + 1, Vec::new);
                            }
                            let cls = match col0.bits(slot) {
                                Cell::Value(bits) => bits as u32,
                                _ => 0,
                            };
                            buckets[country].push((key as u32 as i32, cls));
                            count += 1;
                        }
                    }
                    Some((buckets, count))
                });
            if parts.iter().all(Option::is_some) {
                let parts: Vec<(Vec<Vec<(i32, u32)>>, usize)> =
                    parts.into_iter().map(Option::unwrap).collect();
                let num_buckets = parts.iter().map(|(b, _)| b.len()).max().unwrap_or(0);
                let mut total = 0usize;
                let mut offsets = vec![0usize; num_buckets + 1];
                for c in 0..num_buckets {
                    offsets[c] = total;
                    for (b, _) in &parts {
                        if let Some(v) = b.get(c) {
                            total += v.len();
                        }
                    }
                }
                offsets[num_buckets] = total;
                previous.clear();
                if previous.capacity() < total {
                    previous.reserve_exact(total - previous.len());
                }
                let spare = &mut previous.spare_capacity_mut()[..total];
                let mut slices: Vec<(usize, &mut [std::mem::MaybeUninit<ResearchTechnologyRow>])> = Vec::with_capacity(num_buckets);
                let mut rest = spare;
                for c in 0..num_buckets {
                    let len = offsets[c + 1] - offsets[c];
                    let (head, tail) = rest.split_at_mut(len);
                    rest = tail;
                    if len > 0 {
                        slices.push((c, head));
                    }
                }
                let parts_ref = &parts;
                let slice_cells: Vec<std::cell::UnsafeCell<Option<(usize, &mut [std::mem::MaybeUninit<ResearchTechnologyRow>])>>> =
                    slices.into_iter().map(|s| std::cell::UnsafeCell::new(Some(s))).collect();
                struct SyncSlices<'a>(&'a [std::cell::UnsafeCell<Option<(usize, &'a mut [std::mem::MaybeUninit<ResearchTechnologyRow>])>>]);
                // SAFETY: each index is claimed at most once via atomic index in parallel::map.
                unsafe impl Sync for SyncSlices<'_> {}
                impl<'a> SyncSlices<'a> {
                    #[expect(clippy::mut_from_ref, reason = "each index is claimed at most once by parallel::map")]
                    unsafe fn take(&self, idx: usize) -> (usize, &'a mut [std::mem::MaybeUninit<ResearchTechnologyRow>]) {
                        unsafe { (*self.0[idx].get()).take().unwrap() }
                    }
                }
                let sync_slices = SyncSlices(&slice_cells);
                let indices: Vec<usize> = (0..slice_cells.len()).collect();
                viewer_runtime::parallel::map(&indices, |&i| {
                    let (c, dst) = unsafe { sync_slices.take(i) };
                    let country_u32 = c as u32;
                    let mut pos = 0usize;
                    for (b, _) in parts_ref {
                        if let Some(v) = b.get(c) {
                            for &(db_idx, cls) in v {
                                dst[pos].write(ResearchTechnologyRow {
                                    country: country_u32,
                                    database_index: db_idx,
                                    classifier: cls,
                                    ..Default::default()
                                });
                                pos += 1;
                            }
                        }
                    }
                    debug_assert_eq!(pos, dst.len());
                    // SAFETY: `pos == dst.len()` because `offsets` summed `v.len()` across all `parts_ref`.
                    let init = unsafe { std::slice::from_raw_parts_mut(dst.as_mut_ptr().cast::<ResearchTechnologyRow>(), dst.len()) };
                    if init.len() > 1 && !init.is_sorted_by_key(|r| r.database_index as u32) {
                        init.sort_unstable_by_key(|r| r.database_index as u32);
                    }
                });
                // SAFETY: every non-empty country slice in `spare[..total]` was completely initialized above.
                unsafe {
                    previous.set_len(total);
                }
                made.rows = total;
                return Ok(true);
            }
        }
    }
    let mut index = 0usize;
    let mut prev_key: Option<u128> = None;
    let mut in_order = true;
    let mut counts: Vec<u32> = Vec::with_capacity(128);
    let mut total = 0usize;
    let mut prefix_ok = true;
    for slot in mirror.rows() {
        let key = mirror.key(slot).ok_or_else(|| io::Error::other("ResearchTechnologies is held without keys"))?;
        let country = (key >> 32) as usize;
        if country >= MAX_BUCKETS {
            return Ok(false);
        }
        if country >= counts.len() {
            counts.resize(country + 1, 0);
        }
        counts[country] += 1;
        if let Some(prev) = prev_key
            && key <= prev
        {
            in_order = false;
            prefix_ok = false;
        }
        prev_key = Some(key);
        if prefix_ok {
            let db_idx = key as u32 as i32;
            let cls = match col0.bits(slot) {
                Cell::Value(bits) => bits as u32,
                _ => 0,
            };
            if index < previous.len() {
                let row = &mut previous[index];
                if row.country == country as u32 && row.database_index == db_idx {
                    if row.classifier != cls {
                        row.classifier = cls;
                    }
                } else {
                    prefix_ok = false;
                }
            } else {
                previous.push(ResearchTechnologyRow {
                    country: country as u32,
                    database_index: db_idx,
                    classifier: cls,
                    ..Default::default()
                });
            }
            index += 1;
        }
        total += 1;
    }
    if prefix_ok {
        if index < previous.len() {
            previous.truncate(index);
        }
        made.rows = previous.len();
        return Ok(true);
    }
    if in_order {
        previous.clear();
        if previous.capacity() < total {
            previous.reserve(total - previous.len());
        }
        for slot in mirror.rows() {
            let key = mirror.key(slot).ok_or_else(|| io::Error::other("ResearchTechnologies is held without keys"))?;
            let cls = match col0.bits(slot) {
                Cell::Value(bits) => bits as u32,
                _ => 0,
            };
            previous.push(ResearchTechnologyRow {
                country: (key >> 32) as u32,
                database_index: key as u32 as i32,
                classifier: cls,
                ..Default::default()
            });
        }
        made.rows = previous.len();
        return Ok(true);
    }
    let num_buckets = counts.len();
    let mut offsets = vec![0usize; num_buckets + 1];
    let mut acc = 0usize;
    for c in 0..num_buckets {
        offsets[c] = acc;
        acc += counts[c] as usize;
    }
    offsets[num_buckets] = acc;
    let mut cursor = offsets[..num_buckets].to_vec();
    previous.clear();
    previous.resize(total, ResearchTechnologyRow::default());
    for slot in mirror.rows() {
        let key = mirror.key(slot).ok_or_else(|| io::Error::other("ResearchTechnologies is held without keys"))?;
        let country = (key >> 32) as usize;
        let dst = cursor[country];
        cursor[country] = dst + 1;
        let out = &mut previous[dst];
        out.country = country as u32;
        out.database_index = key as u32 as i32;
        out.classifier = match col0.bits(slot) {
            Cell::Value(bits) => bits as u32,
            _ => 0,
        };
    }
    for c in 0..num_buckets {
        let start = offsets[c];
        let end = offsets[c + 1];
        if end - start > 1 {
            let slice = &mut previous[start..end];
            if !slice.is_sorted_by_key(|r| r.database_index as u32) {
                slice.sort_unstable_by_key(|r| r.database_index as u32);
            }
        }
    }
    made.rows = total;
    Ok(true)
}

pub fn build_lexical_tokens_parallel(
    mirror: &Mirror,
    made: &mut Made,
) -> io::Result<Option<Vec<replay_data::rows::LexicalTokenRow>>> {
    use replay_data::rows::LexicalTokenRow;
    let live_count = mirror.live_count();
    if live_count < 8_192 {
        return Ok(None);
    }
    let words = mirror.live_words();
    if words.is_empty() {
        return Ok(None);
    }
    let col0 = mirror.resolve(0);
    let chunk_words = words.len().div_ceil(8).max(32);
    let ranges: Vec<(usize, usize)> = (0..words.len())
        .step_by(chunk_words)
        .map(|s| (s, (s + chunk_words).min(words.len())))
        .collect();
    let parts: Vec<Option<(Vec<LexicalTokenRow>, bool, u64)>> =
        viewer_runtime::parallel::map(&ranges, |&(w_start, w_end)| {
            let mut rows = Vec::with_capacity(live_count / ranges.len() + 64);
            let mut sorted = true;
            let mut prev_tok: Option<u32> = None;
            let mut untold = 0u64;
            for wi in w_start..w_end {
                let mut word = words[wi];
                let base = (wi as u32) * 64;
                while word != 0 {
                    let bit = word.trailing_zeros();
                    word &= word - 1;
                    let slot = base + bit;
                    let key = mirror.key(slot)?;
                    let token = u32::try_from(key).ok()?;
                    if let Some(prev) = prev_tok
                        && token <= prev
                    {
                        sorted = false;
                    }
                    prev_tok = Some(token);
                    let literal = match col0.bits(slot) {
                        Cell::Value(id) => match mirror.string(id as u32) {
                            Some(text) => text.to_vec(),
                            None => {
                                untold += 1;
                                Vec::new()
                            }
                        },
                        _ => Vec::new(),
                    };
                    rows.push(LexicalTokenRow { token, literal });
                }
            }
            Some((rows, sorted, untold))
        });
    if parts.iter().any(Option::is_none) {
        return Ok(None);
    }
    let mut total = 0usize;
    let mut all_sorted = true;
    let mut prev_max: Option<u32> = None;
    let mut untold = 0u64;
    let parts: Vec<(Vec<LexicalTokenRow>, bool, u64)> =
        parts.into_iter().map(Option::unwrap).collect();
    for (rows, sorted, u) in &parts {
        total += rows.len();
        untold += *u;
        if !*sorted {
            all_sorted = false;
        }
        if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
            if let Some(pm) = prev_max
                && first.token <= pm
            {
                all_sorted = false;
            }
            prev_max = Some(last.token);
        }
    }
    let mut out = Vec::with_capacity(total);
    for (mut rows, _, _) in parts {
        out.append(&mut rows);
    }
    if !all_sorted {
        out.sort_unstable_by_key(|r| r.token);
    }
    made.rows = out.len();
    made.untold += untold;
    Ok(Some(out))
}

pub fn lexical_token_ids(mirror: &Mirror, rows: &[replay_data::rows::LexicalTokenRow]) -> Option<(usize, Vec<u32>)> {
    let pages_id = mirror.text_pages_id();
    if pages_id == 0 || mirror.live_count() != rows.len() {
        return None;
    }
    let col0 = mirror.resolve(0);
    let mut ids = Vec::with_capacity(rows.len());
    let mut rows_iter = rows.iter();
    for slot in mirror.rows() {
        let row = rows_iter.next()?;
        let key = mirror.key(slot)?;
        if key != u128::from(row.token) {
            return None;
        }
        let id = match col0.bits(slot) {
            Cell::Value(id) => id as u32,
            _ => u32::MAX,
        };
        ids.push(id);
    }
    rows_iter.next().is_none().then_some((pages_id, ids))
}

pub fn sync_lexical_tokens_cached(
    mirror: &Mirror,
    previous: &mut Vec<replay_data::rows::LexicalTokenRow>,
    cached: &mut Option<(usize, Vec<u32>)>,
    made: &mut Made,
) -> io::Result<bool> {
    use replay_data::rows::LexicalTokenRow;
    let pages_id = mirror.text_pages_id();
    if pages_id != 0
        && let Some((saved_pages, ids)) = cached.as_mut()
        && *saved_pages == pages_id
        && ids.len() == previous.len()
    {
        let col0 = mirror.resolve(0);
        let mut untold = 0u64;
        let mut index = 0usize;
        let mut prev_token: Option<u32> = None;
        let mut fast_ok = true;
        let mut diverged = false;
        for slot in mirror.rows() {
            let key = mirror.key(slot).ok_or_else(|| io::Error::other("LexicalTokens is held without keys"))?;
            let Ok(token) = u32::try_from(key) else {
                fast_ok = false;
                break;
            };
            if let Some(prev) = prev_token
                && token <= prev
            {
                fast_ok = false;
                break;
            }
            prev_token = Some(token);
            let id = match col0.bits(slot) {
                Cell::Value(id) => id as u32,
                _ => u32::MAX,
            };
            if index < previous.len() {
                if previous[index].token != token {
                    diverged = true;
                    break;
                }
                if ids[index] != id {
                    let bytes: &[u8] = if id == u32::MAX {
                        &[]
                    } else if let Some(text) = mirror.string(id) {
                        text
                    } else {
                        untold += 1;
                        &[]
                    };
                    if previous[index].literal.as_slice() != bytes {
                        previous[index].literal.clear();
                        previous[index].literal.extend_from_slice(bytes);
                    }
                    ids[index] = id;
                }
            } else {
                let bytes: &[u8] = if id == u32::MAX {
                    &[]
                } else if let Some(text) = mirror.string(id) {
                    text
                } else {
                    untold += 1;
                    &[]
                };
                previous.push(LexicalTokenRow { token, literal: bytes.to_vec() });
                ids.push(id);
            }
            index += 1;
        }
        if fast_ok && !diverged {
            if index < previous.len() {
                previous.truncate(index);
                ids.truncate(index);
            }
            made.rows = previous.len();
            made.untold += untold;
            return Ok(true);
        }
    }
    let ok = sync_lexical_tokens(mirror, previous, made)?;
    *cached = if ok { lexical_token_ids(mirror, previous) } else { None };
    Ok(ok)
}

pub fn sync_lexical_tokens(mirror: &Mirror, previous: &mut Vec<replay_data::rows::LexicalTokenRow>, made: &mut Made) -> io::Result<bool> {
    use replay_data::rows::LexicalTokenRow;
    const MAX_DIRECT_TOKENS: usize = 262_144;
    let mut max_key = 0usize;
    let mut total = 0usize;
    let mut in_order = true;
    let mut prev_key: Option<u128> = None;
    for slot in mirror.rows() {
        let key = mirror.key(slot).ok_or_else(|| io::Error::other("LexicalTokens is held without keys"))?;
        if key >= MAX_DIRECT_TOKENS as u128 {
            return Ok(false);
        }
        if let Some(prev) = prev_key
            && key <= prev
        {
            in_order = false;
        }
        prev_key = Some(key);
        let k = key as usize;
        if k > max_key {
            max_key = k;
        }
        total += 1;
    }
    let col0 = mirror.resolve(0);
    let mut untold = 0u64;
    let old = std::mem::replace(previous, Vec::with_capacity(total));
    let mut old_iter = old.into_iter().peekable();
    let mut push_merged = |token: u32, slot: u32, out: &mut Vec<LexicalTokenRow>| {
        let bytes: &[u8] = match col0.bits(slot) {
            Cell::Value(id) => match mirror.string(id as u32) {
                Some(text) => text,
                None => {
                    untold += 1;
                    &[]
                }
            },
            _ => &[],
        };
        while old_iter.peek().is_some_and(|row| row.token < token) {
            old_iter.next();
        }
        if old_iter.peek().is_some_and(|row| row.token == token) {
            let mut row = old_iter.next().expect("peeked");
            if row.literal.as_slice() != bytes {
                row.literal.clear();
                row.literal.extend_from_slice(bytes);
            }
            out.push(row);
        } else {
            out.push(LexicalTokenRow { token, literal: bytes.to_vec() });
        }
    };
    if in_order {
        for slot in mirror.rows() {
            let key = mirror.key(slot).ok_or_else(|| io::Error::other("LexicalTokens is held without keys"))?;
            push_merged(key as u32, slot, previous);
        }
    } else {
        let mut direct = vec![u32::MAX; max_key + 1];
        for slot in mirror.rows() {
            let key = mirror.key(slot).ok_or_else(|| io::Error::other("LexicalTokens is held without keys"))?;
            direct[key as usize] = slot;
        }
        for (token, &slot) in direct.iter().enumerate() {
            if slot == u32::MAX {
                continue;
            }
            push_merged(token as u32, slot, previous);
        }
    }
    made.rows = previous.len();
    made.untold += untold;
    Ok(true)
}

pub fn make(table: TableId, mirror: &Mirror, held: (&[Kind], u64), gap: bool, order: &mut Vec<(u128, u32)>) -> (TableView, Made) {
    make_of(table, mirror, held, gap, |_| true, order)
}

pub fn make_of(table: TableId, mirror: &Mirror, (kinds, declared): (&[Kind], u64), gap: bool, keep: impl Fn(u128) -> bool, order: &mut Vec<(u128, u32)>) -> (TableView, Made) {
    let mut made = Made::default();
    let status = if gap { Status::NotRecorded } else { mirror.status().unwrap_or(Status::NotRecorded) };
    let (view, failure) = make_rows(table, status, mirror.capture(), |_| mirror.reason().unwrap_or("unavailable for a reason the mirror does not hold").to_owned(), || rows(table, mirror, (kinds, declared), &keep, order, &mut made));
    made.failure = failure.map(|failure| failure.kind);
    (view, made)
}

pub(crate) fn make_rows(table: TableId, status: Status, capture: Option<CaptureMode>, reason: impl FnOnce(u32) -> String, rows: impl FnOnce() -> io::Result<TableRows>) -> (TableView, Option<HeadFailure>) {
    let view = match status {
        Status::NotRecorded => match capture {
            Some(mode) => TableView::NotRecorded { mode },
            None => TableView::Unavailable { reason: format!("{table:?} is not recorded here, in a recording whose capture mode the playhead was not given") },
        },
        Status::Unavailable { reason: id } => TableView::Unavailable { reason: reason(id) },
        Status::Complete | Status::Truncated { .. } => match rows() {
            Ok(rows) => match status {
                Status::Truncated { missing } => TableView::Truncated { rows, missing },
                _ => TableView::Complete(rows),
            },
            Err(error) => return failed_rows(table, error),
        },
    };
    (view, None)
}

pub(crate) fn failed_rows(table: TableId, error: io::Error) -> (TableView, Option<HeadFailure>) {
    let failure = HeadFailure { table, kind: HeadFailureKind::BuildError(error.to_string()) };
    (TableView::Unavailable { reason: failure.format() }, Some(failure))
}

fn sort_order(order: &mut Vec<(u128, u32)>) {
    if order.len() <= 1 || order.is_sorted() {
        return;
    }
    order.sort_unstable();
}

fn can_merge_parallel(table: TableId) -> bool {
    matches!(
        table,
        TableId::ResearchTechnologies
            | TableId::DivisionEquipment
            | TableId::LexicalTokens
            | TableId::WeatherProvinces
            | TableId::Provinces
            | TableId::Characters
            | TableId::CharacterPortraits
            | TableId::CharacterRoleTraits
            | TableId::VariantDefinitions
            | TableId::DivisionStatus
            | TableId::DivisionPanelStats
            | TableId::DivisionModelInputs
            | TableId::DivisionTemplateIcons
            | TableId::CountryCounterInputs
            | TableId::StateBuildings
            | TableId::ProvinceBuildings
            | TableId::AirWings
            | TableId::Ships
            | TableId::TaskForces
            | TableId::UnitLeaders
            | TableId::States
            | TableId::Countries
            | TableId::Projects
            | TableId::ModifierDefinitions
            | TableId::ScriptVariables
    )
}

fn merge_table_chunks(chunks: Vec<TableRows>, total: usize) -> Option<TableRows> {
    let mut iter = chunks.into_iter();
    let first = iter.next()?;
    macro_rules! merge_variant {
        ($var:ident) => {{
            if let TableRows::$var(mut out) = first {
                out.reserve(total.saturating_sub(out.len()));
                for chunk in iter {
                    if let TableRows::$var(more) = chunk {
                        out.extend(more);
                    }
                }
                return Some(TableRows::$var(out));
            }
        }};
    }
    merge_variant!(ResearchTechnologies);
    merge_variant!(DivisionEquipment);
    merge_variant!(LexicalTokens);
    merge_variant!(WeatherProvinces);
    merge_variant!(Provinces);
    merge_variant!(Characters);
    merge_variant!(CharacterPortraits);
    merge_variant!(CharacterRoleTraits);
    merge_variant!(VariantDefinitions);
    merge_variant!(DivisionStatus);
    merge_variant!(DivisionPanelStats);
    merge_variant!(DivisionModelInputs);
    merge_variant!(DivisionTemplateIcons);
    merge_variant!(CountryCounterInputs);
    merge_variant!(StateBuildings);
    merge_variant!(ProvinceBuildings);
    merge_variant!(AirWings);
    merge_variant!(Ships);
    merge_variant!(TaskForces);
    merge_variant!(UnitLeaders);
    merge_variant!(States);
    merge_variant!(Countries);
    merge_variant!(Projects);
    merge_variant!(ModifierDefinitions);
    merge_variant!(ScriptVariables);
    None
}

fn direct_unsorted_fast_rows(
    table: TableId,
    mirror: &Mirror,
    declared: u64,
    keep: &impl Fn(u128) -> bool,
    made: &mut Made,
) -> io::Result<Option<TableRows>> {
    use replay_data::rows::{LexicalTokenRow, ResearchTechnologyRow};
    match table {
        TableId::ResearchTechnologies if declared == 1 => {
            const MAX_COUNTRIES: usize = 4096;
            let mut counts = vec![0u32; MAX_COUNTRIES];
            let mut max_country = 0usize;
            let mut total = 0usize;
            for slot in mirror.rows() {
                let key = mirror.key(slot).ok_or_else(|| io::Error::other("ResearchTechnologies is held without keys"))?;
                if !keep(key) {
                    continue;
                }
                if (key >> 64) != 0 {
                    return Ok(None);
                }
                let country = (key >> 32) as usize;
                if country >= MAX_COUNTRIES {
                    return Ok(None);
                }
                counts[country] += 1;
                if country > max_country {
                    max_country = country;
                }
                total += 1;
            }
            let num_buckets = max_country + 1;
            let mut offsets = vec![0usize; num_buckets + 1];
            let mut acc = 0usize;
            for c in 0..num_buckets {
                offsets[c] = acc;
                acc += counts[c] as usize;
            }
            offsets[num_buckets] = acc;
            let col0 = mirror.resolve(0);
            let mut rows = vec![ResearchTechnologyRow::default(); total];
            if total >= 16_384 && viewer_runtime::parallel::usable_processors() > 1 {
                let mut cursor = offsets[..num_buckets].to_vec();
                for slot in mirror.rows() {
                    let key = mirror.key(slot).ok_or_else(|| io::Error::other("ResearchTechnologies is held without keys"))?;
                    if !keep(key) {
                        continue;
                    }
                    let country = (key >> 32) as usize;
                    let dst = cursor[country];
                    cursor[country] = dst + 1;
                    let out = &mut rows[dst];
                    out.country = country as u32;
                    out.database_index = key as u32 as i32;
                    out.classifier = match col0.bits(slot) {
                        Cell::Value(bits) => bits as u32,
                        _ => 0,
                    };
                }
                let mut rem: &mut [ResearchTechnologyRow] = &mut rows;
                let mut slices: Vec<std::sync::Mutex<&mut [ResearchTechnologyRow]>> = Vec::with_capacity(num_buckets);
                let mut prev_end = 0usize;
                for c in 0..num_buckets {
                    let start = offsets[c];
                    let end = offsets[c + 1];
                    let (_, after_gap) = rem.split_at_mut(start - prev_end);
                    let (bucket, rest) = after_gap.split_at_mut(end - start);
                    if bucket.len() > 1 {
                        slices.push(std::sync::Mutex::new(bucket));
                    }
                    rem = rest;
                    prev_end = end;
                }
                viewer_runtime::parallel::map(&slices, |cell| {
                    let mut slice = cell.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if !slice.is_sorted_by_key(|r| r.database_index as u32) {
                        slice.sort_unstable_by_key(|r| r.database_index as u32);
                    }
                });
            } else {
                let mut cursor = offsets[..num_buckets].to_vec();
                for slot in mirror.rows() {
                    let key = mirror.key(slot).ok_or_else(|| io::Error::other("ResearchTechnologies is held without keys"))?;
                    if !keep(key) {
                        continue;
                    }
                    let country = (key >> 32) as usize;
                    let dst = cursor[country];
                    cursor[country] = dst + 1;
                    let out = &mut rows[dst];
                    out.country = country as u32;
                    out.database_index = key as u32 as i32;
                    out.classifier = match col0.bits(slot) {
                        Cell::Value(bits) => bits as u32,
                        _ => 0,
                    };
                }
                for c in 0..num_buckets {
                    let start = offsets[c];
                    let end = offsets[c + 1];
                    if end - start > 1 {
                        let slice = &mut rows[start..end];
                        if !slice.is_sorted_by_key(|r| r.database_index as u32) {
                            slice.sort_unstable_by_key(|r| r.database_index as u32);
                        }
                    }
                }
            }
            made.rows = total;
            Ok(Some(TableRows::ResearchTechnologies(rows)))
        }
        TableId::LexicalTokens if declared == 1 => {
            const MAX_DIRECT_TOKENS: usize = 262_144;
            let mut max_key = 0usize;
            let mut total = 0usize;
            let mut in_order = true;
            let mut prev_key: Option<u128> = None;
            for slot in mirror.rows() {
                let key = mirror.key(slot).ok_or_else(|| io::Error::other("LexicalTokens is held without keys"))?;
                if !keep(key) {
                    continue;
                }
                if key >= MAX_DIRECT_TOKENS as u128 {
                    return Ok(None);
                }
                if let Some(prev) = prev_key
                    && key < prev
                {
                    in_order = false;
                }
                prev_key = Some(key);
                let k = key as usize;
                if k > max_key {
                    max_key = k;
                }
                total += 1;
            }
            let col0 = mirror.resolve(0);
            let mut untold = 0u64;
            let pairs: Vec<(u32, u32)> = if in_order {
                let mut pairs = Vec::with_capacity(total);
                for slot in mirror.rows() {
                    let key = mirror.key(slot).ok_or_else(|| io::Error::other("LexicalTokens is held without keys"))?;
                    if !keep(key) {
                        continue;
                    }
                    pairs.push((key as u32, slot));
                }
                pairs
            } else {
                let mut direct = vec![u32::MAX; max_key + 1];
                for slot in mirror.rows() {
                    let key = mirror.key(slot).ok_or_else(|| io::Error::other("LexicalTokens is held without keys"))?;
                    if !keep(key) {
                        continue;
                    }
                    direct[key as usize] = slot;
                }
                let mut pairs = Vec::with_capacity(total);
                for (token, &slot) in direct.iter().enumerate() {
                    if slot != u32::MAX {
                        pairs.push((token as u32, slot));
                    }
                }
                pairs
            };
            let rows = if pairs.len() >= 16_384 && viewer_runtime::parallel::usable_processors() > 1 {
                let workers = viewer_runtime::parallel::usable_processors().min(8);
                let chunk_size = pairs.len().div_ceil(workers);
                let chunks: Vec<&[(u32, u32)]> = pairs.chunks(chunk_size).collect();
                let parts: Vec<(Vec<LexicalTokenRow>, u64)> = viewer_runtime::parallel::map(&chunks, |slice| {
                    let mut local = Vec::with_capacity(slice.len());
                    let mut local_untold = 0u64;
                    for &(token, slot) in *slice {
                        let literal = match col0.bits(slot) {
                            Cell::Value(id) => match mirror.string(id as u32) {
                                Some(text) => text.to_vec(),
                                None => {
                                    local_untold += 1;
                                    Vec::new()
                                }
                            },
                            _ => Vec::new(),
                        };
                        local.push(LexicalTokenRow { token, literal });
                    }
                    (local, local_untold)
                });
                let mut rows = Vec::with_capacity(pairs.len());
                for (part, u) in parts {
                    untold += u;
                    rows.extend(part);
                }
                rows
            } else {
                let mut rows = Vec::with_capacity(pairs.len());
                for (token, slot) in pairs {
                    let literal = match col0.bits(slot) {
                        Cell::Value(id) => match mirror.string(id as u32) {
                            Some(text) => text.to_vec(),
                            None => {
                                untold += 1;
                                Vec::new()
                            }
                        },
                        _ => Vec::new(),
                    };
                    rows.push(LexicalTokenRow { token, literal });
                }
                rows
            };
            made.rows = total;
            made.untold += untold;
            Ok(Some(TableRows::LexicalTokens(rows)))
        }
        _ => Ok(None),
    }
}

fn direct_fast_rows(
    table: TableId,
    mirror: &Mirror,
    declared: u64,
    order: &[(u128, u32)],
    made: &mut Made,
) -> Option<TableRows> {
    use replay_data::rows::{
        BuildingRow, CharacterRoleTraitRow, CharacterRow, ControllerAreaNode, DayNightClock,
        LexicalTokenRow, ModifierDefinitionRow, NativeValue, ProjectRow, ProvinceAttackInputs,
        ProvinceRow, Recorded, ResearchTechnologyRow, Retired, ScriptVariableEntry,
        ScriptVariablesRow, VariantDefinitionRow, WeatherDisplay, WeatherProvinceRow, Witnessed,
    };
    let read_bytes = |col: Resolved<'_>, slot: u32, untold: &mut u64| -> Vec<u8> {
        match col.bits(slot) {
            Cell::Value(id) => match mirror.string(id as u32) {
                Some(text) => text.to_vec(),
                None => {
                    *untold += 1;
                    Vec::new()
                }
            },
            _ => Vec::new(),
        }
    };
    let read_u32_list = |col: Resolved<'_>, slot: u32| -> Option<Vec<u32>> {
        match col.list(slot) {
            Cell::Value(bytes) => {
                if !bytes.len().is_multiple_of(4) {
                    return None;
                }
                let mut out = Vec::with_capacity(bytes.len() / 4);
                for chunk in bytes.chunks_exact(4) {
                    out.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                }
                Some(out)
            }
            Cell::Missing | Cell::Unrecorded => Some(Vec::new()),
        }
    };
    match table {
        TableId::ResearchTechnologies if declared == 1 => {
            let col0 = mirror.resolve(0);
            let mut rows = vec![ResearchTechnologyRow::default(); order.len()];
            for (&(key, slot), out) in order.iter().zip(rows.iter_mut()) {
                out.country = (key >> 32) as u32;
                out.database_index = key as u32 as i32;
                out.classifier = match col0.bits(slot) {
                    Cell::Value(bits) => bits as u32,
                    _ => 0,
                };
            }
            Some(TableRows::ResearchTechnologies(rows))
        }
        TableId::LexicalTokens if declared == 1 => {
            let col0 = mirror.resolve(0);
            let mut rows = vec![LexicalTokenRow::default(); order.len()];
            let mut untold = 0u64;
            for (&(key, slot), out) in order.iter().zip(rows.iter_mut()) {
                out.token = key as u32;
                out.literal = read_bytes(col0, slot, &mut untold);
            }
            made.untold += untold;
            Some(TableRows::LexicalTokens(rows))
        }
        TableId::Projects if declared == 0x9 => {
            let col0 = mirror.resolve(0);
            let col3 = mirror.resolve(3);
            let mut rows = vec![ProjectRow::default(); order.len()];
            for (&(key, slot), out) in order.iter().zip(rows.iter_mut()) {
                out.owner = (key >> 32) as u32;
                out.local_id = key as u32;
                out.definition_id = match col0.bits(slot) {
                    Cell::Value(bits) => bits as u32,
                    _ => 0,
                };
                out.completed = match col3.bits(slot) {
                    Cell::Value(bits) => bits as u8,
                    _ => 0,
                };
            }
            Some(TableRows::Projects(rows))
        }
        TableId::CharacterRoleTraits => {
            let need0 = declared & 1 != 0;
            let need1 = declared & 2 != 0;
            let decode_slice = |slice: &[(u128, u32)]| -> Option<Vec<CharacterRoleTraitRow>> {
                let col0 = mirror.resolve(0);
                let col1 = mirror.resolve(1);
                let mut rows = Vec::with_capacity(slice.len());
                for &(key, slot) in slice {
                    let character = (key >> 40) as u32;
                    let kind = (key >> 32) as u8;
                    let role = key as u32;
                    if kind > CharacterRoleTraitRow::SCIENTIST {
                        return None;
                    }
                    if kind == CharacterRoleTraitRow::SCIENTIST && role != 0 {
                        return None;
                    }
                    let tokens = if need0 { read_u32_list(col0, slot)? } else { Vec::new() };
                    let definitions = if need1 { read_u32_list(col1, slot)? } else { Vec::new() };
                    if tokens.is_empty() {
                        return None;
                    }
                    let expect_defs = if kind == CharacterRoleTraitRow::SCIENTIST { 0 } else { tokens.len() };
                    if definitions.len() != expect_defs {
                        return None;
                    }
                    rows.push(CharacterRoleTraitRow { character, kind, role, tokens, definitions });
                }
                Some(rows)
            };
            if !in_parallel_views() && order.len() >= 4_096 && viewer_runtime::parallel::usable_processors() > 1 {
                let workers = viewer_runtime::parallel::usable_processors().min(4);
                let chunk_size = order.len().div_ceil(workers);
                let chunks: Vec<&[(u128, u32)]> = order.chunks(chunk_size).collect();
                let parts: Vec<Option<Vec<CharacterRoleTraitRow>>> =
                    viewer_runtime::parallel::map(&chunks, |s| decode_slice(s));
                let mut rows = Vec::with_capacity(order.len());
                for part in parts {
                    rows.extend(part?);
                }
                Some(TableRows::CharacterRoleTraits(rows))
            } else {
                Some(TableRows::CharacterRoleTraits(decode_slice(order)?))
            }
        }
        TableId::Characters => {
            let decode_slice = |slice: &[(u128, u32)]| -> (Vec<CharacterRow>, u64) {
                let c0 = mirror.resolve(0);
                let c1 = mirror.resolve(1);
                let c2 = mirror.resolve(2);
                let c3 = mirror.resolve(3);
                let c4 = mirror.resolve(4);
                let c5 = mirror.resolve(5);
                let c6 = mirror.resolve(6);
                let c7 = mirror.resolve(7);
                let c8 = mirror.resolve(8);
                let c9 = mirror.resolve(9);
                let c10 = mirror.resolve(10);
                let c11 = mirror.resolve(11);
                let mut rows = Vec::with_capacity(slice.len());
                let mut untold = 0u64;
                for &(key, slot) in slice {
                    let mut row = CharacterRow { id: key as u32, ..Default::default() };
                    if declared & (1 << 0) != 0 && let Cell::Value(b) = c0.bits(slot) { row.country = b as u32; }
                    if declared & (1 << 1) != 0 && let Cell::Value(b) = c1.bits(slot) { row.name_token_id = b as u32 as i32; }
                    if declared & (1 << 2) != 0 && let Cell::Value(b) = c2.bits(slot) { row.roster = b as u8; }
                    if declared & (1 << 3) != 0 && let Cell::Value(b) = c3.bits(slot) { row.ordinal = b as u32; }
                    if declared & (1 << 4) != 0 { row.name = read_bytes(c4, slot, &mut untold); }
                    if declared & (1 << 5) != 0 { row.token = read_bytes(c5, slot, &mut untold); }
                    if declared & (1 << 6) != 0 && let Cell::Value(b) = c6.bits(slot) { row.template_present = b as u8; }
                    if declared & (1 << 7) != 0 && let Cell::Value(b) = c7.bits(slot) { row.template_tag = b as u32; }
                    if declared & (1 << 8) != 0 { row.template_file = read_bytes(c8, slot, &mut untold); }
                    if declared & (1 << 9) != 0 && let Cell::Value(b) = c9.bits(slot) { row.template_line = b as u32 as i32; }
                    if declared & (1 << 10) != 0 && let Cell::Value(b) = c10.bits(slot) { row.template_generated = b as u8; }
                    if declared & (1 << 11) != 0 && let Cell::Value(b) = c11.bits(slot) { row.gender = b as u32; }
                    rows.push(row);
                }
                (rows, untold)
            };
            if !in_parallel_views() && order.len() >= 4_096 && viewer_runtime::parallel::usable_processors() > 1 {
                let workers = viewer_runtime::parallel::usable_processors().min(4);
                let chunk_size = order.len().div_ceil(workers);
                let chunks: Vec<&[(u128, u32)]> = order.chunks(chunk_size).collect();
                let parts: Vec<(Vec<CharacterRow>, u64)> =
                    viewer_runtime::parallel::map(&chunks, |s| decode_slice(s));
                let mut rows = Vec::with_capacity(order.len());
                for (part, u) in parts {
                    made.untold += u;
                    rows.extend(part);
                }
                Some(TableRows::Characters(rows))
            } else {
                let (rows, u) = decode_slice(order);
                made.untold += u;
                Some(TableRows::Characters(rows))
            }
        }
        TableId::VariantDefinitions if declared & (1 << 15) == 0 => {
            let decode_slice = |slice: &[(u128, u32)]| -> (Vec<VariantDefinitionRow>, u64) {
                let c0 = mirror.resolve(0);
                let c1 = mirror.resolve(1);
                let c2 = mirror.resolve(2);
                let c3 = mirror.resolve(3);
                let c4 = mirror.resolve(4);
                let c5 = mirror.resolve(5);
                let c6 = mirror.resolve(6);
                let c7 = mirror.resolve(7);
                let c8 = mirror.resolve(8);
                let c9 = mirror.resolve(9);
                let c10 = mirror.resolve(10);
                let c11 = mirror.resolve(11);
                let c12 = mirror.resolve(12);
                let c13 = mirror.resolve(13);
                let c14 = mirror.resolve(14);
                let mut rows = Vec::with_capacity(slice.len());
                let mut untold = 0u64;
                for &(key, slot) in slice {
                    let mut row = VariantDefinitionRow { id: key as u64, ..Default::default() };
                    if declared & (1 << 0) != 0 && let Cell::Value(b) = c0.bits(slot) { row.equipment_token = b as u32; }
                    if declared & (1 << 1) != 0 && let Cell::Value(b) = c1.bits(slot) { row.creator_link = b as u32; }
                    if declared & (1 << 2) != 0 && let Cell::Value(b) = c2.bits(slot) { row.origin_link = b as u32; }
                    if declared & (1 << 3) != 0 && let Cell::Value(b) = c3.bits(slot) { row.append_variant_name = b as u8; }
                    if declared & (1 << 4) != 0 && let Cell::Value(b) = c4.bits(slot) { row.obsolete = b as u8; }
                    if declared & (1 << 5) != 0 && let Cell::Value(b) = c5.bits(slot) { row.classifier_flags = b; }
                    if declared & (1 << 6) != 0 && let Cell::Value(b) = c6.bits(slot) { row.mission_mask = b as u32; }
                    if declared & (1 << 7) != 0 { row.display_name = read_bytes(c7, slot, &mut untold); }
                    if declared & (1 << 8) != 0 { row.variant_name = read_bytes(c8, slot, &mut untold); }
                    if declared & (1 << 9) != 0 { row.explicit_entity = read_bytes(c9, slot, &mut untold); }
                    if declared & (1 << 10) != 0 && let Cell::Value(b) = c10.bits(slot) { row.archetype_token = b as u32; }
                    if declared & (1 << 11) != 0 && let Cell::Value(b) = c11.bits(slot) { row.icon_active = b as u8; }
                    if declared & (1 << 12) != 0 && let Cell::Value(b) = c12.bits(slot) { row.icon_kind = b as u32; }
                    if declared & (1 << 13) != 0 { row.icon = read_bytes(c13, slot, &mut untold); }
                    if declared & (1 << 14) != 0 {
                        row.version = match c14.bits(slot) {
                            Cell::Value(b) => Recorded::Value(b as u8),
                            _ => Recorded::NotRecorded,
                        };
                    }
                    rows.push(row);
                }
                (rows, untold)
            };
            if !in_parallel_views() && order.len() >= 4_096 && viewer_runtime::parallel::usable_processors() > 1 {
                let workers = viewer_runtime::parallel::usable_processors().min(6);
                let chunk_size = order.len().div_ceil(workers);
                let chunks: Vec<&[(u128, u32)]> = order.chunks(chunk_size).collect();
                let parts: Vec<(Vec<VariantDefinitionRow>, u64)> =
                    viewer_runtime::parallel::map(&chunks, |s| decode_slice(s));
                let mut rows = Vec::with_capacity(order.len());
                for (part, u) in parts {
                    made.untold += u;
                    rows.extend(part);
                }
                Some(TableRows::VariantDefinitions(rows))
            } else {
                let (rows, u) = decode_slice(order);
                made.untold += u;
                Some(TableRows::VariantDefinitions(rows))
            }
        }
        TableId::ProvinceBuildings | TableId::StateBuildings => {
            let c0 = mirror.resolve(0);
            let c1 = mirror.resolve(1);
            let c2 = mirror.resolve(2);
            let c3 = mirror.resolve(3);
            let c4 = mirror.resolve(4);
            let c5 = mirror.resolve(5);
            let c6 = mirror.resolve(6);
            let mut rows = Vec::with_capacity(order.len());
            for &(key, slot) in order {
                let mut row = BuildingRow {
                    location: (key >> 32) as u32,
                    building_type: key as u32,
                    ..Default::default()
                };
                if declared & (1 << 0) != 0 && let Cell::Value(b) = c0.bits(slot) { row.ordinal = b as u32; }
                if declared & (1 << 1) != 0 && let Cell::Value(b) = c1.bits(slot) { row.status_flags = b as u32; }
                if declared & (1 << 2) != 0 && let Cell::Value(b) = c2.bits(slot) { row.country = b as u32; }
                if declared & (1 << 3) != 0 && let Cell::Value(b) = c3.bits(slot) { row.level = b as i16; }
                if declared & (1 << 4) != 0 && let Cell::Value(b) = c4.bits(slot) { row.healthy_level = b as i16; }
                if declared & (1 << 5) != 0 && let Cell::Value(b) = c5.bits(slot) { row.partial_health = b as i64; }
                if declared & (1 << 6) != 0 && let Cell::Value(b) = c6.bits(slot) { row.active = b != 0; }
                rows.push(row);
            }
            Some(if table == TableId::ProvinceBuildings {
                TableRows::ProvinceBuildings(rows)
            } else {
                TableRows::StateBuildings(rows)
            })
        }
        TableId::ModifierDefinitions => {
            let c0 = mirror.resolve(0);
            let c1 = mirror.resolve(1);
            let c2 = mirror.resolve(2);
            let c3 = mirror.resolve(3);
            let c4 = mirror.resolve(4);
            let c5 = mirror.resolve(5);
            let c6 = mirror.resolve(6);
            let c7 = mirror.resolve(7);
            let c8 = mirror.resolve(8);
            let mut rows = Vec::with_capacity(order.len());
            let mut untold = 0u64;
            for &(key, slot) in order {
                let mut row = ModifierDefinitionRow { index: key as u32, ..Default::default() };
                if declared & (1 << 0) != 0 && let Cell::Value(b) = c0.bits(slot) { row.token = b as u32; }
                if declared & (1 << 1) != 0 { row.name_key = read_bytes(c1, slot, &mut untold); }
                if declared & (1 << 2) != 0 { row.postfix_key = read_bytes(c2, slot, &mut untold); }
                if declared & (1 << 3) != 0 { row.argument = read_bytes(c3, slot, &mut untold); }
                if declared & (1 << 4) != 0 && let Cell::Value(b) = c4.bits(slot) { row.flags = b as u32; }
                if declared & (1 << 5) != 0 && let Cell::Value(b) = c5.bits(slot) { row.category_mask = b as u32; }
                if declared & (1 << 6) != 0 && let Cell::Value(b) = c6.bits(slot) { row.feature_selector = b as u32; }
                if declared & (1 << 7) != 0 && let Cell::Value(b) = c7.bits(slot) { row.precision = b as i32; }
                if declared & (1 << 8) != 0 && let Cell::Value(b) = c8.bits(slot) { row.eligibility = b as u8; }
                if row.eligibility > 1 {
                    return None;
                }
                rows.push(row);
            }
            made.untold += untold;
            Some(TableRows::ModifierDefinitions(rows))
        }
        TableId::Provinces if declared & !0x1fff == 0 => {
            let format = mirror.format();
            let c0 = mirror.resolve(0);
            let c1 = mirror.resolve(1);
            let c2 = mirror.resolve(2);
            let c3 = mirror.resolve(3);
            let c4 = mirror.resolve(4);
            let c5 = mirror.resolve(5);
            let c6 = mirror.resolve(6);
            let c7 = mirror.resolve(7);
            let c8 = mirror.resolve(8);
            let c9 = mirror.resolve(9);
            let c10 = mirror.resolve(10);
            let c11 = mirror.resolve(11);
            let c12 = mirror.resolve(12);
            let mut rows = Vec::with_capacity(order.len());
            for &(key, slot) in order {
                let mut row = ProvinceRow { id: key as u32, ..Default::default() };
                if declared & (1 << 0) != 0 && let Cell::Value(b) = c0.bits(slot) { row.state = b as u32; }
                if declared & (1 << 1) != 0 && let Cell::Value(b) = c1.bits(slot) { row.owner = b as u32; }
                if declared & (1 << 2) != 0 && let Cell::Value(b) = c2.bits(slot) { row.controller = b as u32; }
                if declared & (1 << 3) != 0 && let Cell::Value(b) = c3.bits(slot) { row.victory_points = b as u32 as i32; }
                if declared & (1 << 4) != 0 && let Cell::Value(b) = c4.bits(slot) { row.fort_positive = b as u8; }
                if declared & (1 << 5) != 0 && let Cell::Value(b) = c5.bits(slot) { row.move_gate = b as u8; }
                if declared & (1 << 6) != 0 && let Cell::Value(b) = c6.bits(slot) { row.port_sea = b as u32 as i32; }
                if declared & (1 << 7) != 0 {
                    row.attack = match c7.list(slot) {
                        Cell::Value(bytes) => {
                            <Recorded<Witnessed<ProvinceAttackInputs>> as NativeValue>::from_field(
                                Field::Opaque(Opaque::Encoded(bytes, format)),
                            )
                            .ok()?
                        }
                        Cell::Missing | Cell::Unrecorded => Recorded::NotRecorded,
                    };
                }
                if declared & (1 << 8) != 0 {
                    row.selected_areas = match c8.list(slot) {
                        Cell::Value(bytes) => {
                            <Recorded<Retired> as NativeValue>::from_field(
                                Field::Opaque(Opaque::Encoded(bytes, format)),
                            )
                            .ok()?
                        }
                        Cell::Missing | Cell::Unrecorded => Recorded::NotRecorded,
                    };
                }
                if declared & (1 << 9) != 0 {
                    row.fort_bunker = match c9.bits(slot) {
                        Cell::Value(b) => Recorded::Value(Some(b as i64)),
                        Cell::Missing => Recorded::Value(None),
                        Cell::Unrecorded => Recorded::NotRecorded,
                    };
                }
                if declared & (1 << 10) != 0 {
                    row.controller_area = match c10.bits(slot) {
                        Cell::Value(b) => Recorded::Value(Some(b as u32)),
                        Cell::Missing => Recorded::Value(None),
                        Cell::Unrecorded => Recorded::NotRecorded,
                    };
                }
                if declared & (1 << 11) != 0 {
                    row.owner_area = match c11.bits(slot) {
                        Cell::Value(b) => Recorded::Value(Some(b as u32)),
                        Cell::Missing => Recorded::Value(None),
                        Cell::Unrecorded => Recorded::NotRecorded,
                    };
                }
                if declared & (1 << 12) != 0 {
                    row.area_node = match c12.list(slot) {
                        Cell::Value(bytes) => {
                            <Recorded<Option<ControllerAreaNode>> as NativeValue>::from_field(
                                Field::Opaque(Opaque::Encoded(bytes, format)),
                            )
                            .ok()?
                        }
                        Cell::Missing | Cell::Unrecorded => Recorded::NotRecorded,
                    };
                }
                rows.push(row);
            }
            Some(TableRows::Provinces(rows))
        }
        TableId::ScriptVariables if declared & !0x3 == 0 => {
            let format = mirror.format();
            let c0 = mirror.resolve(0);
            let c1 = mirror.resolve(1);
            let mut rows = Vec::with_capacity(order.len());
            for &(key, slot) in order {
                let entries = if declared & (1 << 0) != 0 {
                    match c0.list(slot) {
                        Cell::Value(bytes) => {
                            <Vec<ScriptVariableEntry> as NativeValue>::from_field(
                                Field::Opaque(Opaque::Encoded(bytes, format)),
                            )
                            .ok()?
                        }
                        Cell::Missing | Cell::Unrecorded => Vec::new(),
                    }
                } else {
                    Vec::new()
                };
                let seed = if declared & (1 << 1) != 0 {
                    match c1.bits(slot) {
                        Cell::Value(b) => Recorded::Value(Some(b as u32)),
                        Cell::Missing => Recorded::Value(None),
                        Cell::Unrecorded => Recorded::NotRecorded,
                    }
                } else {
                    Recorded::NotRecorded
                };
                rows.push(ScriptVariablesRow {
                    scope_kind: (key >> 32) as u8,
                    scope_id: key as u32,
                    entries,
                    seed,
                });
            }
            Some(TableRows::ScriptVariables(rows))
        }
        TableId::WeatherProvinces if declared & !0x3ff == 0 => {
            let format = mirror.format();
            let decode_slice = |slice: &[(u128, u32)]| -> Option<Vec<WeatherProvinceRow>> {
                let c0 = mirror.resolve(0);
                let c1 = mirror.resolve(1);
                let c2 = mirror.resolve(2);
                let c3 = mirror.resolve(3);
                let c4 = mirror.resolve(4);
                let c5 = mirror.resolve(5);
                let c6 = mirror.resolve(6);
                let c7 = mirror.resolve(7);
                let c8 = mirror.resolve(8);
                let c9 = mirror.resolve(9);
                let mut rows = Vec::with_capacity(slice.len());
                for &(key, slot) in slice {
                    let mut row = WeatherProvinceRow { id: key as u32, ..Default::default() };
                    if declared & (1 << 0) != 0 && let Cell::Value(b) = c0.bits(slot) { row.snow = b as i64; }
                    if declared & (1 << 1) != 0 && let Cell::Value(b) = c1.bits(slot) { row.permanent_snow = b as i64; }
                    if declared & (1 << 2) != 0 && let Cell::Value(b) = c2.bits(slot) { row.display_snow = b as u8; }
                    if declared & (1 << 3) != 0 && let Cell::Value(b) = c3.bits(slot) { row.display_mud = b as u8; }
                    if declared & (1 << 4) != 0 {
                        row.temperature.temperature = match c4.bits(slot) {
                            Cell::Value(b) => Recorded::Value(b as i64),
                            _ => Recorded::NotRecorded,
                        };
                    }
                    if declared & (1 << 5) != 0 {
                        row.raw_mud = match c5.bits(slot) {
                            Cell::Value(b) => Recorded::Value(b as u8),
                            _ => Recorded::NotRecorded,
                        };
                    }
                    if declared & ((1 << 6) | (1 << 7) | (1 << 9)) != 0 {
                        let local_hour = if declared & (1 << 6) != 0 {
                            match c6.bits(slot) {
                                Cell::Value(b) => Recorded::Value(b as i32),
                                _ => Recorded::NotRecorded,
                            }
                        } else {
                            Recorded::Value(0)
                        };
                        let night_factor = if declared & (1 << 7) != 0 {
                            match c7.bits(slot) {
                                Cell::Value(b) => Recorded::Value(b as i64),
                                _ => Recorded::NotRecorded,
                            }
                        } else {
                            Recorded::Value(0)
                        };
                        let source = if declared & (1 << 9) != 0 {
                            match c9.bits(slot) {
                                Cell::Value(b) => Recorded::Value(b as u8),
                                _ => Recorded::NotRecorded,
                            }
                        } else {
                            Recorded::Value(0)
                        };
                        row.clock = DayNightClock { local_hour, night_factor, source };
                    }
                    if declared & (1 << 8) != 0 {
                        row.display = match c8.list(slot) {
                            Cell::Value(bytes) => {
                                <Recorded<Option<WeatherDisplay>> as NativeValue>::from_field(
                                    Field::Opaque(Opaque::Encoded(bytes, format)),
                                )
                                .ok()?
                            }
                            Cell::Missing | Cell::Unrecorded => Recorded::NotRecorded,
                        };
                    }
                    row.clock.canonical().ok()?;
                    row.temperature.record().ok()?;
                    rows.push(row);
                }
                Some(rows)
            };
            if !in_parallel_views() && order.len() >= 8_192 && viewer_runtime::parallel::usable_processors() > 1 {
                let workers = viewer_runtime::parallel::usable_processors().min(6);
                let chunk_size = order.len().div_ceil(workers);
                let chunks: Vec<&[(u128, u32)]> = order.chunks(chunk_size).collect();
                let parts: Vec<Option<Vec<WeatherProvinceRow>>> =
                    viewer_runtime::parallel::map(&chunks, |s| decode_slice(s));
                let mut rows = Vec::with_capacity(order.len());
                for part in parts {
                    rows.extend(part?);
                }
                Some(TableRows::WeatherProvinces(rows))
            } else {
                Some(TableRows::WeatherProvinces(decode_slice(order)?))
            }
        }
        _ => None,
    }
}

std::thread_local! {
    static IN_PARALLEL_VIEWS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct ParallelViewsGuard(bool);

impl ParallelViewsGuard {
    pub fn enter() -> Self {
        Self(IN_PARALLEL_VIEWS.with(|c| c.replace(true)))
    }
}

impl Drop for ParallelViewsGuard {
    fn drop(&mut self) {
        IN_PARALLEL_VIEWS.with(|c| c.set(self.0));
    }
}

fn in_parallel_views() -> bool {
    IN_PARALLEL_VIEWS.with(std::cell::Cell::get)
}

fn allow_nested_parallel(table: TableId) -> bool {
    matches!(table, TableId::DivisionStatus)
}

fn rows(table: TableId, mirror: &Mirror, (kinds, declared): (&[Kind], u64), keep: &impl Fn(u128) -> bool, order: &mut Vec<(u128, u32)>, made: &mut Made) -> io::Result<replay_data::rows::TableRows> {
    if let Some(fast) = direct_unsorted_fast_rows(table, mirror, declared, keep, made)? {
        return Ok(fast);
    }
    order.clear();
    let slots = mirror.slots();
    if order.capacity() < slots {
        order.reserve(slots - order.len());
    }
    for slot in mirror.rows() {
        let key = mirror.key(slot).ok_or_else(|| io::Error::other(format!("{table:?} is held without keys")))?;
        if keep(key) {
            order.push((key, slot));
        }
    }
    sort_order(order);
    made.rows = order.len();
    let order = &*order;
    if let Some(fast) = direct_fast_rows(table, mirror, declared, order, made) {
        return Ok(fast);
    }
    if order.len() >= 2_048
        && can_merge_parallel(table)
        && (!in_parallel_views() || allow_nested_parallel(table))
        && viewer_runtime::parallel::usable_processors() > 1
    {
        let cap = if order.len() >= 8_192 { 8 } else { 4 };
        let workers = viewer_runtime::parallel::usable_processors().min(cap).min((order.len() / 1_024).max(1));
        if workers > 1 {
            let chunk_size = order.len().div_ceil(workers);
            let chunks: Vec<&[(u128, u32)]> = order.chunks(chunk_size).collect();
            let parts: Vec<io::Result<(TableRows, u64)>> = viewer_runtime::parallel::map(&chunks, |slice| {
                let keys: Vec<u128> = slice.iter().map(|&(key, _)| key).collect();
                let held = resolve(mirror, kinds, declared);
                let mut local_untold = 0u64;
                let rows = table.rows_from_wire_fields(&keys, declared, &mut |row, column| wire(table, mirror, &held, slice[row].1, column, &mut local_untold))?;
                Ok((rows, local_untold))
            });
            let mut decoded = Vec::with_capacity(parts.len());
            for part in parts {
                let (rows, local_untold) = part?;
                made.untold += local_untold;
                decoded.push(rows);
            }
            if let Some(merged) = merge_table_chunks(decoded, order.len()) {
                return Ok(merged);
            }
        }
    }
    let keys: Vec<u128> = order.iter().map(|&(key, _)| key).collect();
    let untold = &mut made.untold;
    let held = resolve(mirror, kinds, declared);
    table.rows_from_wire_fields(&keys, declared, &mut |row, column| wire(table, mirror, &held, order[row].1, column, untold))
}

fn resolve<'m>(mirror: &'m Mirror, kinds: &[Kind], declared: u64) -> Vec<(Kind, bool, Resolved<'m>)> {
    (0..kinds.len()).map(|column| (kinds[column], column >= 64 || declared & (1 << column) != 0, mirror.resolve(column))).collect()
}

pub const EVERY: u64 = u64::MAX;

pub fn patch(table: TableId, mirror: &Mirror, (kinds, declared): (&[Kind], u64), previous: TableView, touched: &[(u128, u64)], made: &mut Made) -> io::Result<TableView> {
    let (mut rows, missing) = match previous {
        TableView::Complete(rows) => (rows, None),
        TableView::Truncated { rows, missing } => (rows, Some(missing)),
        _ => return Err(io::Error::other(format!("{table:?} holds no rows to patch"))),
    };
    let (mut written, mut whole, mut deleted) = (Vec::new(), Vec::new(), Vec::new());
    for &(key, columns) in touched {
        match mirror.slot(key) {
            Some(slot) if columns != EVERY && rows.contains_key(key) => written.push((key, columns, slot)),
            Some(slot) => whole.push((key, slot)),
            None if rows.contains_key(key) => deleted.push(key),
            None => {}
        }
    }
    made.rows = written.len() + whole.len();
    let untold = &mut made.untold;
    let held = resolve(mirror, kinds, declared);
    if !written.is_empty() {
        let patches: Vec<(u128, u64)> = written.iter().map(|&(key, columns, _)| (key, columns)).collect();
        rows.patch_from_wire(&patches, &mut |at, column| wire(table, mirror, &held, written[at].2, column, untold))?;
    }
    if !whole.is_empty() || !deleted.is_empty() {
        let keys: Vec<u128> = whole.iter().map(|&(key, _)| key).collect();
        let fresh = table.rows_from_wire(&keys, &mut |at, column| wire(table, mirror, &held, whole[at].1, column, untold))?;
        rows = rows.apply_changes(RowChanges::new(fresh, deleted))?;
    }
    Ok(match missing {
        Some(missing) => TableView::Truncated { rows, missing },
        None => TableView::Complete(rows),
    })
}

fn wire<'m>(table: TableId, mirror: &'m Mirror, held: &[(Kind, bool, Resolved<'m>)], slot: u32, column: usize, untold: &mut u64) -> io::Result<Field<'m>> {
    let &(kind, named, resolved) = held.get(column).ok_or_else(|| io::Error::other(format!("{table:?} has no column {column}")))?;
    if !named {
        return Ok(zero(kind));
    }
    Ok(field(mirror, kind, resolved, slot, untold))
}

fn field<'m>(mirror: &'m Mirror, kind: Kind, resolved: Resolved<'m>, slot: u32, untold: &mut u64) -> Field<'m> {
    match kind {
        Kind::U32List | Kind::U64List | Kind::Opaque => match resolved.list(slot) {
            Cell::Value(bytes) => match kind {
                Kind::U32List => Field::U32List(List::Encoded(bytes)),
                Kind::U64List => Field::U64List(List::Encoded(bytes)),
                _ => Field::Opaque(Opaque::Encoded(bytes, mirror.format())),
            },
            Cell::Missing | Cell::Unrecorded => Field::NotRecorded,
        },
        Kind::Bytes => match resolved.bits(slot) {
            Cell::Value(id) => match mirror.string(id as u32) {
                Some(text) => Field::Bytes(text),
                None => {
                    *untold += 1;
                    Field::NotRecorded
                }
            },
            Cell::Missing | Cell::Unrecorded => Field::NotRecorded,
        },
        _ => match resolved.bits(slot) {
            Cell::Value(bits) => number(kind, bits),
            Cell::Missing => match kind {
                Kind::OptionalI32 => Field::OptionalI32(None),
                Kind::OptionalU32 => Field::OptionalU32(None),
                Kind::OptionalI64 => Field::OptionalI64(None),
                Kind::OptionalU64 => Field::OptionalU64(None),
                _ => Field::NotRecorded,
            },
            Cell::Unrecorded => Field::NotRecorded,
        },
    }
}

pub(in crate::playhead_host) fn zero(kind: Kind) -> Field<'static> {
    match kind {
        Kind::Bytes => Field::Bytes(&[]),
        Kind::U32List => Field::U32List(List::Native(&[])),
        Kind::U64List => Field::U64List(List::Native(&[])),
        Kind::Opaque => Field::NotRecorded,
        Kind::OptionalI32 => Field::OptionalI32(None),
        Kind::OptionalU32 => Field::OptionalU32(None),
        Kind::OptionalI64 => Field::OptionalI64(None),
        Kind::OptionalU64 => Field::OptionalU64(None),
        number => self::number(number, 0),
    }
}

fn number(kind: Kind, bits: u64) -> Field<'static> {
    match kind {
        Kind::U8 => Field::U8(bits as u8),
        Kind::I8 => Field::I8(bits as u8 as i8),
        Kind::Bool => Field::Bool(bits != 0),
        Kind::U16 => Field::U16(bits as u16),
        Kind::I16 => Field::I16(bits as u16 as i16),
        Kind::U32 => Field::U32(bits as u32),
        Kind::I32 => Field::I32(bits as u32 as i32),
        Kind::U64 => Field::U64(bits),
        Kind::I64 => Field::I64(bits as i64),
        Kind::OptionalI32 => Field::OptionalI32(Some(bits as u32 as i32)),
        Kind::OptionalU32 => Field::OptionalU32(Some(bits as u32)),
        Kind::OptionalI64 => Field::OptionalI64(Some(bits as i64)),
        Kind::OptionalU64 => Field::OptionalU64(Some(bits)),
        Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque => Field::NotRecorded,
    }
}
