use read_threads::Threads;
use recording_index::EpochEntry;

use crate::bits::{Bytes, Out};
use crate::cell::{ColumnKind, State};
use crate::envelope::{SectionKind, open_section, section};
use crate::epoch::{
    CHUNK, ChangeRun, EpochSink, Prior, RUN_KEY_MAJOR_D1, RUN_KEY_MAJOR_D1_SCALED, RUN_KEY_MAJOR_D2, RUN_KEY_MAJOR_D2_SCALED, RUN_KEY_MAJOR_HOUR_DELTA, delta_gcd_of,
};
use crate::ids::{Hour, Ordinal};
use crate::refused::Refused;
use crate::window::{BUNDLE, Bounds, ChunkCells, OTHER_COUNT, ColumnRuns, Steps, Wanted, Window, bundle_chunk, give};

pub(crate) const MAX_BUNDLE_COLS: usize = 64;
pub(crate) const MAX_PACK_SLOTS: usize = 512;

const VALUE: u8 = State::Value as u8;
const COL_MODE_D1: u8 = 0;
const COL_MODE_D2: u8 = 1;
const COL_MODE_HOUR_DELTA: u8 = 2;
const COL_MODE_D1_SCALED: u8 = 3;
const COL_MODE_D2_SCALED: u8 = 4;

fn carries(state: u8) -> bool {
    state <= State::Missing as u8
}

pub(crate) fn encode_pack(items: &[&[u8]]) -> Vec<u8> {
    debug_assert!((2..=MAX_PACK_SLOTS).contains(&items.len()));
    let mut out = Out::new();
    out.varint(items.len() as u64);
    for item in items {
        out.varint(item.len() as u64);
    }
    for item in items {
        out.raw(item);
    }
    section(SectionKind::Pack, &out.bytes)
}

pub(crate) fn slice_pack(pack_raw: &[u8], slot: u16) -> Result<&[u8], Refused> {
    let bad = |detail: &'static str| Refused::damaged("a section pack", detail);
    let mut bytes = open_section(SectionKind::Pack, pack_raw)?;
    let count = bytes.count()?;
    if !(2..=MAX_PACK_SLOTS).contains(&count) || usize::from(slot) >= count {
        return Err(bad("names an invalid pack slot"));
    }
    let slot_idx = usize::from(slot);
    let mut skip = 0usize;
    let mut target_len = 0usize;
    let mut total = 0usize;
    for i in 0..count {
        let len = bytes.count()?;
        if i < slot_idx {
            skip = skip.checked_add(len).ok_or_else(|| bad("overflows pack offset"))?;
        } else if i == slot_idx {
            target_len = len;
        }
        total = total.checked_add(len).ok_or_else(|| bad("overflows pack length"))?;
    }
    if total != bytes.remaining() {
        return Err(bad("payload length differs from header"));
    }
    let body = bytes.raw(total)?;
    bytes.finish("a section pack")?;
    Ok(&body[skip..skip + target_len])
}

pub(crate) fn extract_pack(pack_raw: &[u8], slot: u16, out: &mut Vec<u8>) -> Result<(), Refused> {
    let slice = slice_pack(pack_raw, slot)?;
    out.clear();
    out.extend_from_slice(slice);
    Ok(())
}

pub(crate) fn extract_slot(section_raw: &[u8], slot: u16, out: &mut Vec<u8>) -> Result<(), Refused> {
    if section_raw.first().copied() == Some(SectionKind::Pack.tag()) {
        extract_pack(section_raw, slot, out)
    } else {
        extract_epoch(section_raw, slot, out)
    }
}

pub(crate) fn slot_weights(section_raw: &[u8]) -> Result<Vec<usize>, Refused> {
    if section_raw.first().copied() == Some(SectionKind::Pack.tag()) {
        let mut bytes = open_section(SectionKind::Pack, section_raw)?;
        let count = bytes.count()?;
        if !(2..=MAX_PACK_SLOTS).contains(&count) {
            return Err(Refused::damaged("a section pack", "invalid slot count"));
        }
        let mut lengths = Vec::with_capacity(count);
        for _ in 0..count {
            lengths.push(bytes.count()?.max(1));
        }
        Ok(lengths)
    } else {
        let mut bytes = open_section(SectionKind::Bundle, section_raw)?;
        let _first = bytes.zigzag()?;
        let _max_span = bytes.varint_u32()?;
        let _keys = bytes.varint_u32()?;
        let num_cols = bytes.count()?;
        if !(2..=MAX_BUNDLE_COLS).contains(&num_cols) {
            return Err(Refused::damaged("a column bundle", "invalid column count"));
        }
        let mut weights = Vec::with_capacity(num_cols);
        for _ in 0..num_cols {
            let _col_span = bytes.varint_u32()?;
            let changes = bytes.count()?;
            let snap_len = bytes.count()?;
            let mode = bytes.u8()?;
            if mode == COL_MODE_D1_SCALED || mode == COL_MODE_D2_SCALED {
                let _scale = bytes.varint()?;
            }
            weights.push((snap_len + changes.saturating_mul(4)).max(1));
        }
        Ok(weights)
    }
}

pub(crate) fn encode_bundle(first: Hour, keys: u32, columns: &[(Hour, Vec<u8>, ChangeRun)]) -> Vec<u8> {
    let num_cols = columns.len();
    debug_assert!((2..=MAX_BUNDLE_COLS).contains(&num_cols));

    let mut per_col: Vec<Vec<(Ordinal, Hour, u8, i64)>> = Vec::with_capacity(num_cols);
    let mut col_mode = vec![COL_MODE_D1; num_cols];
    let mut col_scale = vec![0u64; num_cols];
    let mut max_key = 0usize;
    let mut any_changes = false;

    for (col_idx, (_, _, run)) in columns.iter().enumerate() {
        let mut evs = run.extract_numeric_events();
        evs.sort_unstable_by_key(|&(ord, hour, _, _)| (ord, hour));
        if let Some(&(last_ord, ..)) = evs.last() {
            max_key = max_key.max(last_ord as usize);
            any_changes = true;
        }
        let scale_opt = delta_gcd_of(evs.iter().filter_map(|&(_, _, st, val)| (st == VALUE).then_some(val)));
        let scale_i128 = scale_opt.map(i128::from);
        let mut d1_size = 0usize;
        let mut d2_size = 0usize;
        let mut d1_scaled_size = scale_opt.map_or(usize::MAX, Out::varint_len);
        let mut d2_scaled_size = scale_opt.map_or(usize::MAX, Out::varint_len);
        let mut hd_size = 0usize;
        let mut hd_saved = 0usize;
        let mut hour_delta_ok = true;
        let mut pos = 0usize;
        while pos < evs.len() {
            let ord = evs[pos].0;
            let mut prev_d1 = 0i64;
            let mut prev_sd1 = 0i64;
            let mut prev_val_h: Option<i64> = None;
            while pos < evs.len() && evs[pos].0 == ord {
                let h = evs[pos].1;
                let st = evs[pos].2;
                let val = evs[pos].3;
                if st == VALUE {
                    let u1 = ((val << 1) ^ (val >> 63)) as u64;
                    let d2 = val.wrapping_sub(prev_d1);
                    let u2 = ((d2 << 1) ^ (d2 >> 63)) as u64;
                    d1_size += Out::varint_len(u1);
                    d2_size += Out::varint_len(u2);
                    prev_d1 = val;
                    if let Some(s) = scale_i128 {
                        let sv = (i128::from(val) / s) as i64;
                        let su1 = ((sv << 1) ^ (sv >> 63)) as u64;
                        let sd2 = sv.wrapping_sub(prev_sd1);
                        let su2 = ((sd2 << 1) ^ (sd2 >> 63)) as u64;
                        d1_scaled_size = d1_scaled_size.saturating_add(Out::varint_len(su1));
                        d2_scaled_size = d2_scaled_size.saturating_add(Out::varint_len(su2));
                        prev_sd1 = sv;
                    }
                    let h_i64 = i64::from(h);
                    match prev_val_h {
                        Some(ph) => {
                            if val == h_i64 - ph {
                                hd_saved += 1;
                            } else {
                                hour_delta_ok = false;
                            }
                        }
                        None => hd_size += Out::varint_len(u1),
                    }
                    prev_val_h = Some(h_i64);
                } else if carries(st) {
                    let u1 = ((val << 1) ^ (val >> 63)) as u64;
                    let len1 = Out::varint_len(u1);
                    d1_size += len1;
                    d2_size += len1;
                    if scale_i128.is_some() {
                        d1_scaled_size = d1_scaled_size.saturating_add(len1);
                        d2_scaled_size = d2_scaled_size.saturating_add(len1);
                    }
                    hd_size += len1;
                    prev_d1 = 0;
                    prev_sd1 = 0;
                    prev_val_h = None;
                } else {
                    prev_d1 = 0;
                    prev_sd1 = 0;
                    prev_val_h = None;
                }
                pos += 1;
            }
        }
        let best_unscaled = d1_size.min(d2_size);
        let best_scaled = d1_scaled_size.min(d2_scaled_size);
        if hour_delta_ok && hd_saved > 0 && hd_size < best_unscaled && hd_size < best_scaled {
            col_mode[col_idx] = COL_MODE_HOUR_DELTA;
        } else if let Some(s) = scale_opt
            && best_scaled < best_unscaled
        {
            col_mode[col_idx] = if d2_scaled_size < d1_scaled_size { COL_MODE_D2_SCALED } else { COL_MODE_D1_SCALED };
            col_scale[col_idx] = s;
        } else if d2_size < d1_size {
            col_mode[col_idx] = COL_MODE_D2;
        } else {
            col_mode[col_idx] = COL_MODE_D1;
        }
        per_col.push(evs);
    }

    let num_chunks = if any_changes { max_key / CHUNK + 1 } else { 0 };
    let mut col_cursors = vec![0usize; num_cols];
    let mut chunk_bufs: Vec<(u32, Out)> = Vec::with_capacity(num_chunks);
    let mut union_events: Vec<(Ordinal, Hour, u64)> = Vec::new();
    let mut col_states: Vec<u8> = Vec::new();
    let mut col_planes: Vec<(Out, Out)> = Vec::new();

    for chunk_idx in 0..num_chunks {
        let base_ord = (chunk_idx * CHUNK) as Ordinal;
        let end_ord = base_ord.saturating_add(CHUNK as Ordinal);

        let mut col_ranges = [(0usize, 0usize); MAX_BUNDLE_COLS];
        let mut present_mask = 0u64;
        let mut raw_coords: Vec<(Ordinal, Hour, u8)> = Vec::new();
        for c in 0..num_cols {
            let start = col_cursors[c];
            let evs = &per_col[c];
            let mut end = start;
            while end < evs.len() && evs[end].0 < end_ord {
                raw_coords.push((evs[end].0, evs[end].1, c as u8));
                end += 1;
            }
            col_cursors[c] = end;
            col_ranges[c] = (start, end);
            if end > start {
                present_mask |= 1u64 << c;
            }
        }

        if raw_coords.is_empty() {
            chunk_bufs.push((0, Out::new()));
            continue;
        }

        raw_coords.sort_unstable();
        union_events.clear();
        for &(ord, hour, c) in &raw_coords {
            if let Some(last) = union_events.last_mut()
                && last.0 == ord
                && last.1 == hour
            {
                last.2 |= 1u64 << c;
            } else {
                union_events.push((ord, hour, 1u64 << c));
            }
        }

        let mut cb = Out::new();
        let mut key_spans: Vec<(Ordinal, usize, usize)> = Vec::new();
        let mut u_pos = 0usize;
        while u_pos < union_events.len() {
            let ord = union_events[u_pos].0;
            let start = u_pos;
            while u_pos < union_events.len() && union_events[u_pos].0 == ord {
                u_pos += 1;
            }
            key_spans.push((ord, start, u_pos - start));
        }

        cb.varint(key_spans.len() as u64);
        let mut prev_ord = base_ord;
        for (j, &(kord, _, kcnt)) in key_spans.iter().enumerate() {
            let delta = if j == 0 { kord - base_ord } else { kord - prev_ord };
            cb.varint(u64::from(delta));
            cb.varint(kcnt as u64);
            prev_ord = kord;
        }
        for &(_, start, len) in &key_spans {
            let mut prev_h = i64::from(first);
            let mut prev_hd = 1i64;
            for &(_, h, _) in &union_events[start..start + len] {
                let h_i64 = i64::from(h);
                let hd = h_i64 - prev_h;
                cb.zigzag(hd - prev_hd);
                prev_h = h_i64;
                prev_hd = hd;
            }
        }
        for &(_, _, mask) in &union_events {
            cb.varint(mask);
        }

        col_planes.clear();
        for c in 0..num_cols {
            if (present_mask & (1u64 << c)) == 0 {
                continue;
            }
            let (start, end) = col_ranges[c];
            let evs = &per_col[c][start..end];
            col_states.clear();
            col_states.reserve(evs.len());
            let mut marked = false;
            for &(_, _, st, _) in evs {
                marked |= st != VALUE;
                col_states.push(st);
            }
            let mut st_out = Out::new();
            st_out.u8(u8::from(marked));
            if marked {
                st_out.plane(&col_states);
            }
            let mut val_out = Out::new();
            let mode = col_mode[c];
            let scale = col_scale[c];
            let is_scaled = mode == COL_MODE_D1_SCALED || mode == COL_MODE_D2_SCALED;
            let is_d2 = mode == COL_MODE_D2 || mode == COL_MODE_D2_SCALED;
            let mut i = 0usize;
            while i < evs.len() {
                let ord = evs[i].0;
                let mut prev_d1 = 0i64;
                let mut prev_val_h: Option<i64> = None;
                while i < evs.len() && evs[i].0 == ord {
                    let h = evs[i].1;
                    let st = evs[i].2;
                    let val = evs[i].3;
                    if mode == COL_MODE_HOUR_DELTA {
                        if st == VALUE {
                            if prev_val_h.is_none() {
                                val_out.zigzag(val);
                            }
                            prev_val_h = Some(i64::from(h));
                        } else if carries(st) {
                            prev_val_h = None;
                            val_out.zigzag(val);
                        } else {
                            prev_val_h = None;
                        }
                    } else if st == VALUE {
                        let v = if is_scaled { (i128::from(val) / i128::from(scale)) as i64 } else { val };
                        if is_d2 {
                            val_out.zigzag(v.wrapping_sub(prev_d1));
                            prev_d1 = v;
                        } else {
                            val_out.zigzag(v);
                        }
                    } else if carries(st) {
                        prev_d1 = 0;
                        val_out.zigzag(val);
                    } else {
                        prev_d1 = 0;
                    }
                    i += 1;
                }
            }
            col_planes.push((st_out, val_out));
        }

        for (st_out, val_out) in &col_planes {
            cb.varint(st_out.len() as u64);
            cb.varint(val_out.len() as u64);
        }
        for (st_out, val_out) in &col_planes {
            cb.raw(&st_out.bytes);
            cb.raw(&val_out.bytes);
        }
        chunk_bufs.push((union_events.len() as u32, cb));
    }

    let max_through = columns.iter().map(|&(t, _, _)| t).max().unwrap_or(first);
    let max_span = (max_through - first).max(0) as u32;
    let mut out = Out::new();
    out.zigzag(i64::from(first));
    out.varint(u64::from(max_span));
    out.varint(u64::from(keys));
    out.varint(num_cols as u64);
    for (col_idx, (col_through, snap, run)) in columns.iter().enumerate() {
        let col_span = (*col_through - first).max(0) as u32;
        out.varint(u64::from(col_span));
        out.varint(run.len() as u64);
        out.varint(snap.len() as u64);
        let mode = col_mode[col_idx];
        out.u8(mode);
        if mode == COL_MODE_D1_SCALED || mode == COL_MODE_D2_SCALED {
            out.varint(col_scale[col_idx]);
        }
    }
    out.varint(num_chunks as u64);
    for &(ev_count, ref cb) in &chunk_bufs {
        out.varint(u64::from(ev_count));
        out.varint(cb.len() as u64);
    }
    for (_, snap, _) in columns {
        out.raw(snap);
    }
    for (_, cb) in chunk_bufs {
        out.raw(&cb.bytes);
    }
    section(SectionKind::Bundle, &out.bytes)
}

pub(crate) fn extract_epoch(bundle_raw: &[u8], slot: u16, out: &mut Vec<u8>) -> Result<(), Refused> {
    let bad = |detail: &'static str| Refused::damaged("a table bundle", detail);
    let mut bytes = open_section(SectionKind::Bundle, bundle_raw)?;
    let first = bytes.hour()?;
    let max_span = bytes.varint_u32()?;
    let max_through = Hour::try_from(i64::from(first) + i64::from(max_span)).map_err(|_| bad("ends out of range"))?;
    let keys = bytes.varint_u32()?;
    let num_cols = bytes.count()?;
    if !(2..=MAX_BUNDLE_COLS).contains(&num_cols) || usize::from(slot) >= num_cols {
        return Err(bad("names an invalid column slot"));
    }

    let mut col_spans = Vec::with_capacity(num_cols);
    let mut col_changes = Vec::with_capacity(num_cols);
    let mut snap_lens = Vec::with_capacity(num_cols);
    let mut col_modes = Vec::with_capacity(num_cols);
    let mut col_scales = Vec::with_capacity(num_cols);
    for _ in 0..num_cols {
        let col_span = bytes.varint_u32()?;
        if col_span > max_span {
            return Err(bad("column span exceeds bundle span"));
        }
        col_spans.push(col_span);
        col_changes.push(bytes.count()?);
        snap_lens.push(bytes.count()?);
        let mode = bytes.u8()?;
        if mode > COL_MODE_D2_SCALED {
            return Err(bad("names an unknown column value mode"));
        }
        let scale = if mode == COL_MODE_D1_SCALED || mode == COL_MODE_D2_SCALED {
            let s = bytes.varint()?;
            if s <= 1 {
                return Err(bad("holds an invalid column value scale"));
            }
            s
        } else {
            0
        };
        col_modes.push(mode);
        col_scales.push(scale);
    }

    let num_chunks = bytes.count()?;
    let mut chunk_meta = Vec::with_capacity(num_chunks.min(bytes.remaining()));
    for _ in 0..num_chunks {
        let ev_count = bytes.count()?;
        let c_len = bytes.count()?;
        chunk_meta.push((ev_count, c_len));
    }

    let slot_idx = usize::from(slot);
    let mut slot_snap: &[u8] = &[];
    for (c, &len) in snap_lens.iter().enumerate() {
        let slice = bytes.raw(len)?;
        if c == slot_idx {
            slot_snap = slice;
        }
    }

    let span = col_spans[slot_idx];
    let through = Hour::try_from(i64::from(first) + i64::from(span)).map_err(|_| bad("ends out of range"))?;
    let target_changes = col_changes[slot_idx];
    let target_mode = col_modes[slot_idx];
    let target_scale = col_scales[slot_idx];
    let target_bit = 1u64 << slot_idx;

    let mut epoch_out = Out::new();
    epoch_out.u8(SectionKind::Epoch.tag());
    epoch_out.u8(ColumnKind::Number.tag());
    epoch_out.zigzag(i64::from(first));
    epoch_out.varint(u64::from(span));
    epoch_out.varint(u64::from(keys));
    epoch_out.varint(target_changes as u64);
    epoch_out.varint(slot_snap.len() as u64);
    epoch_out.raw(slot_snap);

    if target_changes > 0 {
        epoch_out.u8(match target_mode {
            COL_MODE_D1 => RUN_KEY_MAJOR_D1,
            COL_MODE_D2 => RUN_KEY_MAJOR_D2,
            COL_MODE_HOUR_DELTA => RUN_KEY_MAJOR_HOUR_DELTA,
            COL_MODE_D1_SCALED => RUN_KEY_MAJOR_D1_SCALED,
            _ => RUN_KEY_MAJOR_D2_SCALED,
        });
        if target_mode == COL_MODE_D1_SCALED || target_mode == COL_MODE_D2_SCALED {
            epoch_out.varint(target_scale);
        }
        epoch_out.varint(num_chunks as u64);
    }

    let mut slot_chunks: Vec<(usize, Out)> = Vec::with_capacity(if target_changes > 0 { num_chunks } else { 0 });
    let mut key_counts: Vec<(Ordinal, usize)> = Vec::new();
    let mut shared_hours: Vec<Hour> = Vec::new();
    let mut shared_masks: Vec<u64> = Vec::new();
    let mut slot_key_spans: Vec<(Ordinal, usize, usize)> = Vec::new();
    let mut slot_hours: Vec<Hour> = Vec::new();
    let mut total_slot_events = 0usize;

    for (chunk_idx, &(ev_count, c_len)) in chunk_meta.iter().enumerate() {
        let slice = bytes.raw(c_len)?;
        if ev_count == 0 {
            if !slice.is_empty() {
                return Err(bad("has bytes in an empty chunk"));
            }
            if target_changes > 0 {
                slot_chunks.push((0, Out::new()));
            }
            continue;
        }
        let mut cb = Bytes::new(slice);
        let active_keys = cb.count()?;
        let base_ord = chunk_idx
            .checked_mul(CHUNK)
            .and_then(|v| Ordinal::try_from(v).ok())
            .ok_or_else(|| bad("names a chunk out of range"))?;
        if ev_count > cb.remaining() {
            return Err(bad("counts more chunk events than its bytes can hold"));
        }
        key_counts.clear();
        key_counts.reserve(active_keys.min(ev_count).min(cb.remaining()));
        let mut ord = base_ord;
        let mut key_total = 0usize;
        for j in 0..active_keys {
            let delta = cb.varint_u32()?;
            if j > 0 && delta == 0 {
                return Err(bad("names duplicate keys in a chunk"));
            }
            ord = if j == 0 {
                base_ord.checked_add(delta).ok_or_else(|| bad("names a key out of range"))?
            } else {
                ord.checked_add(delta).ok_or_else(|| bad("names a key out of range"))?
            };
            if (ord - base_ord) as usize >= CHUNK {
                return Err(bad("names a key outside its chunk"));
            }
            let kcnt = cb.count()?;
            if kcnt == 0 {
                return Err(bad("names an active key with no events"));
            }
            key_total = key_total.checked_add(kcnt).ok_or_else(|| bad("overflows chunk count"))?;
            key_counts.push((ord, kcnt));
        }
        if key_total != ev_count {
            return Err(bad("holds another number of chunk events than its header"));
        }

        shared_hours.clear();
        shared_hours.reserve(ev_count.min(cb.remaining()));
        for &(_, kcnt) in &key_counts {
            let mut prev_h = i64::from(first);
            let mut prev_hd = 1i64;
            for _ in 0..kcnt {
                let hdd = cb.zigzag()?;
                let hd = prev_hd.checked_add(hdd).ok_or_else(|| bad("names an hour out of range"))?;
                let h_i64 = prev_h.checked_add(hd).ok_or_else(|| bad("names an hour out of range"))?;
                let h = Hour::try_from(h_i64).map_err(|_| bad("names an hour out of range"))?;
                if h <= first || h > max_through || h_i64 <= prev_h {
                    return Err(bad("holds an event outside its epoch or out of order"));
                }
                prev_h = h_i64;
                prev_hd = hd;
                shared_hours.push(h);
            }
        }

        shared_masks.clear();
        shared_masks.reserve(ev_count.min(cb.remaining()));
        let mut present_mask = 0u64;
        let valid_mask = if num_cols == 64 { u64::MAX } else { (1u64 << num_cols) - 1 };
        for _ in 0..ev_count {
            let mask = cb.varint()?;
            if mask == 0 || (mask & !valid_mask) != 0 {
                return Err(bad("holds an invalid column mask"));
            }
            present_mask |= mask;
            shared_masks.push(mask);
        }

        if (present_mask & target_bit) == 0 {
            if target_changes > 0 {
                slot_chunks.push((0, Out::new()));
            }
            continue;
        }
        if target_changes == 0 {
            return Err(bad("extracted a different change count than declared"));
        }

        let mut plane_lens: Vec<(usize, usize, usize)> = Vec::new();
        for c in 0..num_cols {
            if (present_mask & (1u64 << c)) != 0 {
                let st_len = cb.count()?;
                let val_len = cb.count()?;
                plane_lens.push((c, st_len, val_len));
            }
        }
        let mut slot_st_slice: &[u8] = &[];
        let mut slot_val_slice: &[u8] = &[];
        for &(c, st_len, val_len) in &plane_lens {
            let st_s = cb.raw(st_len)?;
            let val_s = cb.raw(val_len)?;
            if c == slot_idx {
                slot_st_slice = st_s;
                slot_val_slice = val_s;
            }
        }
        cb.finish("a table bundle chunk")?;

        slot_key_spans.clear();
        slot_hours.clear();
        let mut u_at = 0usize;
        for &(kord, kcnt) in &key_counts {
            let h_start = slot_hours.len();
            for j in 0..kcnt {
                if (shared_masks[u_at + j] & target_bit) != 0 {
                    let h = shared_hours[u_at + j];
                    if h > through {
                        return Err(bad("holds an event past its column span"));
                    }
                    slot_hours.push(h);
                }
            }
            u_at += kcnt;
            let len = slot_hours.len() - h_start;
            if len > 0 {
                slot_key_spans.push((kord, h_start, len));
            }
        }

        let slot_c_count = slot_hours.len();
        total_slot_events = total_slot_events.checked_add(slot_c_count).ok_or_else(|| bad("overflows slot count"))?;
        let mut scb = Out::new();
        scb.varint(slot_key_spans.len() as u64);
        let mut prev_ord = base_ord;
        for (j, &(kord, _, kcnt)) in slot_key_spans.iter().enumerate() {
            let delta = if j == 0 { kord - base_ord } else { kord - prev_ord };
            scb.varint(u64::from(delta));
            scb.varint(kcnt as u64);
            prev_ord = kord;
        }
        scb.raw(slot_st_slice);
        for &(_, h_start, h_len) in &slot_key_spans {
            let mut prev_h = i64::from(first);
            let mut prev_hd = 1i64;
            for &h in &slot_hours[h_start..h_start + h_len] {
                let h_i64 = i64::from(h);
                let hd = h_i64 - prev_h;
                scb.zigzag(hd - prev_hd);
                prev_h = h_i64;
                prev_hd = hd;
            }
        }
        scb.raw(slot_val_slice);
        slot_chunks.push((slot_c_count, scb));
    }
    bytes.finish("a table bundle")?;

    if total_slot_events != target_changes {
        return Err(bad("extracted a different change count than declared"));
    }

    if target_changes == 0 {
        ChangeRun::new(first).encode(ColumnKind::Number, through, &mut epoch_out);
    } else {
        for &(c_count, ref scb) in &slot_chunks {
            epoch_out.varint(c_count as u64);
            epoch_out.varint(scb.len() as u64);
        }
        for (_, scb) in slot_chunks {
            epoch_out.raw(&scb.bytes);
        }
    }

    out.clear();
    out.extend_from_slice(&epoch_out.bytes);
    Ok(())
}

pub(crate) type BundlePart0Meta = (ColumnKind, Hour, Hour, usize, usize, Prior);

pub(crate) fn window_slot_part0<S: EpochSink + Send + Sync>(section_raw: &[u8], slot: u16, entry: &EpochEntry, window: &Window<'_>, more: bool, sink: &mut S) -> Result<BundlePart0Meta, Refused> {
    if section_raw.first().copied() == Some(SectionKind::Pack.tag()) {
        return crate::epoch::window_part0(slice_pack(section_raw, slot)?, entry, window, more, sink);
    }
    let mut metas = window_slots_part0(section_raw, &[slot], &[entry], window, &[more], std::slice::from_mut(sink))?.ok_or_else(|| Refused::damaged("a table bundle", "is not a bundle section"))?;
    Ok(metas.pop().expect("one bundle target yields one metadata tuple"))
}

pub(crate) fn window_slots_part0<S: EpochSink + Send + Sync>(section_raw: &[u8], slots: &[u16], entries: &[&EpochEntry], window: &Window<'_>, more: &[bool], sinks: &mut [S]) -> Result<Option<Vec<BundlePart0Meta>>, Refused> {
    let threads = Threads::Global;
    debug_assert_eq!(slots.len(), sinks.len());
    if section_raw.first().copied() != Some(SectionKind::Bundle.tag()) || slots.is_empty() {
        return Ok(None);
    }
    let bad = |detail: &'static str| Refused::damaged(BUNDLE.what, detail);
    let mut bytes = open_section(SectionKind::Bundle, section_raw)?;
    let first = bytes.hour()?;
    let span = bytes.varint_u32()?;
    let hour_at = |span: u32| Hour::try_from(i64::from(first) + i64::from(span)).map_err(|_| bad("ends out of range"));
    let through = hour_at(span)?;
    let keys = bytes.varint_u32()? as usize;
    if let Some(entry) = entries.iter().find(|entry| first != entry.first || keys != entry.keys as usize) {
        return Err(crate::file::differs(entry));
    }
    let columns = bytes.count()?;
    if !(2..=MAX_BUNDLE_COLS).contains(&columns) || slots.iter().any(|&slot| usize::from(slot) >= columns) {
        return Err(bad("names an invalid column slot"));
    }
    let slots: Vec<usize> = slots.iter().map(|&slot| usize::from(slot)).collect();
    if slots.iter().fold(0u64, |seen, slot| seen | 1 << slot).count_ones() as usize != slots.len() {
        return Ok(None);
    }
    let mut held = Vec::with_capacity(columns);
    for _ in 0..columns {
        let (own_span, changes, snapshot, mode) = (bytes.varint_u32()?, bytes.count()?, bytes.count()?, bytes.u8()?);
        if own_span > span {
            return Err(bad("column span exceeds bundle span"));
        }
        if mode > COL_MODE_D2_SCALED {
            return Err(bad("names an unknown column value mode"));
        }
        let scale = if matches!(mode, COL_MODE_D1_SCALED | COL_MODE_D2_SCALED) { Some(bytes.varint()?) } else { None };
        if scale.is_some_and(|scale| scale <= 1) {
            return Err(bad("holds an invalid column value scale"));
        }
        let steps = Steps { second: matches!(mode, COL_MODE_D2 | COL_MODE_D2_SCALED), hours: mode == COL_MODE_HOUR_DELTA, scale: scale.map(i128::from) };
        held.push((hour_at(own_span)?, changes, snapshot, steps));
    }
    let chunks = bytes.count()?;
    let mut lengths = Vec::with_capacity(chunks.min(bytes.remaining()));
    for _ in 0..chunks {
        lengths.push((bytes.count()?, bytes.count()?));
    }
    if slots.iter().any(|&slot| keys > held[slot].2.saturating_mul(CHUNK).saturating_add(CHUNK) || held[slot].1 > section_raw.len()) {
        return Err(bad("counts more keys or changes than its bytes can hold"));
    }
    let snapshots = held.iter().map(|&(_, _, length, _)| bytes.raw(length)).collect::<Result<Vec<_>, Refused>>()?;
    let named: Vec<bool> = if window.through > first { lengths.iter().map(|&(count, _)| count > 0).collect() } else { Vec::new() };
    let open = |((&slot, &more), sink): ((&usize, &bool), &mut S)| -> Result<BundlePart0Meta, Refused> {
        let (own_through, changes, ..) = held[slot];
        sink.begin(ColumnKind::Number, first, own_through, keys, changes)?;
        let prior = crate::epoch::decode_snapshot_into(ColumnKind::Number, snapshots[slot], keys, window, (!more).then_some(if changes == 0 { &[] } else { &named[..] }), sink)?;
        Ok((ColumnKind::Number, first, own_through, keys, changes, prior))
    };
    let opening = slots.iter().zip(more).zip(sinks.iter_mut());
    let mut metas: Vec<BundlePart0Meta> = if slots.len() >= 4 && keys >= 512 && threads.spread_within(slots.len() * keys, 500_000) {
        threads.map(opening.collect::<Vec<_>>(), 1, open).into_iter().collect::<Result<_, Refused>>()?
    } else {
        opening.map(open).collect::<Result<_, Refused>>()?
    };
    let moving: Vec<usize> = (0..slots.len()).filter(|&target| window.through > first && held[slots[target]].1 > 0).collect();
    if window.through <= first {
        return Ok(Some(metas));
    }
    let moving_slots: Vec<usize> = moving.iter().map(|&target| slots[target]).collect();
    let steps: Vec<Steps> = moving_slots.iter().map(|&slot| held[slot].3).collect();
    let ends: Vec<Hour> = moving_slots.iter().map(|&slot| held[slot].0).collect();
    let still = slots.iter().filter(|&&slot| held[slot].1 == 0).fold(0u64, |still, &slot| still | 1 << slot);
    let wanted = Wanted { slots: &moving_slots, steps: &steps, ends: &ends, still, columns };
    let (mut work, mut whole) = (Vec::with_capacity(chunks), true);
    for (chunk, (count, length)) in lengths.into_iter().enumerate() {
        let slice = bytes.raw(length)?;
        if count == 0 && !slice.is_empty() {
            return Err(bad("has bytes in an empty chunk"));
        }
        if count > 0 && window.wants_chunk(chunk) {
            work.push((chunk, count, slice));
        } else {
            whole &= count == 0;
        }
    }
    bytes.finish(BUNDLE.what)?;
    let bounds = Bounds { after: first, through };
    let events: usize = work.iter().map(|&(_, count, _)| count).sum();
    let spread = threads.spread_within(events, 200_000);
    let by_column = spread && work.len() <= 3 && moving.len() >= 6 && events >= 16_384;
    let priors: Vec<&Prior> = moving.iter().map(|&target| &metas[target].5).collect();
    let read = |&(chunk, count, slice): &(usize, usize, &[u8])| -> Result<Vec<Option<ChunkCells>>, Refused> {
        let runs = bundle_chunk(slice, chunk, count, bounds, window, &wanted)?;
        let values = |((runs, &steps), prior): ((Option<ColumnRuns<'_>>, &Steps), &&Prior)| runs.map(|runs| runs.read(steps, prior, &BUNDLE)).transpose();
        let columns = runs.into_iter().zip(&steps).zip(&priors);
        if by_column { threads.map(columns.collect::<Vec<_>>(), 1, values).into_iter().collect() } else { columns.map(values).collect() }
    };
    let read: Vec<Vec<Option<ChunkCells>>> =
        if spread && work.len() >= 2 && events >= 8_192 { threads.map(&work, 1, read).into_iter().collect::<Result<_, Refused>>()? } else { work.iter().map(read).collect::<Result<_, Refused>>()? };
    let mut by_target: Vec<Vec<ChunkCells>> = slots.iter().map(|_| Vec::with_capacity(read.len())).collect();
    for chunk in read {
        for (&target, cells) in moving.iter().zip(chunk) {
            by_target[target].extend(cells);
        }
    }
    if whole && moving.iter().any(|&target| by_target[target].iter().map(|cells| cells.changes).sum::<usize>() != held[slots[target]].1) {
        return Err(bad(OTHER_COUNT));
    }
    let landing = by_target.into_iter().zip(more).zip(&mut metas).zip(sinks);
    let land = |(((chunks, &more), meta), sink): (((Vec<ChunkCells>, &bool), &mut BundlePart0Meta), &mut S)| give(chunks, window, more, &mut meta.5, sink);
    if spread && slots.len() >= 4 && work.len() >= 2 {
        threads.map(landing.collect::<Vec<_>>(), 1, land).into_iter().collect::<Result<(), Refused>>()?;
    } else {
        landing.map(land).collect::<Result<(), Refused>>()?;
    }
    Ok(Some(metas))
}
