use crate::bits::{Bytes, Out};
use crate::cell::{ColumnKind, State};
use crate::envelope::{SectionKind, open_section, section};
use crate::epoch::{CHUNK, ChangeRun, RUN_KEY_MAJOR_D1, RUN_KEY_MAJOR_D2, RUN_KEY_MAJOR_HOUR_DELTA};
use crate::ids::{Hour, Ordinal};
use crate::refused::Refused;

pub(crate) const MAX_BUNDLE_COLS: usize = 64;

const VALUE: u8 = State::Value as u8;
const COL_MODE_D1: u8 = 0;
const COL_MODE_D2: u8 = 1;
const COL_MODE_HOUR_DELTA: u8 = 2;

fn carries(state: u8) -> bool {
    state <= State::Missing as u8
}

pub(crate) fn encode_bundle(first: Hour, through: Hour, keys: u32, columns: &[(Vec<u8>, ChangeRun)]) -> Vec<u8> {
    let num_cols = columns.len();
    debug_assert!((2..=MAX_BUNDLE_COLS).contains(&num_cols));
    let span = (through - first).max(0) as u32;

    let mut per_col: Vec<Vec<(Ordinal, Hour, u8, i64)>> = Vec::with_capacity(num_cols);
    let mut col_mode = vec![COL_MODE_D1; num_cols];
    let mut max_key = 0usize;
    let mut any_changes = false;

    for (col_idx, (_, run)) in columns.iter().enumerate() {
        let mut evs = run.extract_numeric_events();
        evs.sort_unstable_by_key(|&(ord, hour, _, _)| (ord, hour));
        if let Some(&(last_ord, ..)) = evs.last() {
            max_key = max_key.max(last_ord as usize);
            any_changes = true;
        }
        let mut d1_size = 0usize;
        let mut d2_size = 0usize;
        let mut hd_size = 0usize;
        let mut hd_saved = 0usize;
        let mut hour_delta_ok = true;
        let mut pos = 0usize;
        while pos < evs.len() {
            let ord = evs[pos].0;
            let mut prev_d1 = 0i64;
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
                    hd_size += len1;
                    prev_d1 = 0;
                    prev_val_h = None;
                } else {
                    prev_d1 = 0;
                    prev_val_h = None;
                }
                pos += 1;
            }
        }
        col_mode[col_idx] = if hour_delta_ok && hd_saved > 0 && hd_size < d1_size && hd_size < d2_size {
            COL_MODE_HOUR_DELTA
        } else if d2_size < d1_size {
            COL_MODE_D2
        } else {
            COL_MODE_D1
        };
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
                        if mode == COL_MODE_D2 {
                            val_out.zigzag(val.wrapping_sub(prev_d1));
                            prev_d1 = val;
                        } else {
                            val_out.zigzag(val);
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

    let mut out = Out::new();
    out.zigzag(i64::from(first));
    out.varint(u64::from(span));
    out.varint(u64::from(keys));
    out.varint(num_cols as u64);
    for (col_idx, (snap, run)) in columns.iter().enumerate() {
        out.varint(run.len() as u64);
        out.varint(snap.len() as u64);
        out.u8(col_mode[col_idx]);
    }
    out.varint(num_chunks as u64);
    for &(ev_count, ref cb) in &chunk_bufs {
        out.varint(u64::from(ev_count));
        out.varint(cb.len() as u64);
    }
    for (snap, _) in columns {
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
    let span = bytes.varint_u32()?;
    let through = Hour::try_from(i64::from(first) + i64::from(span)).map_err(|_| bad("ends out of range"))?;
    let keys = bytes.varint_u32()?;
    let num_cols = bytes.count()?;
    if !(2..=MAX_BUNDLE_COLS).contains(&num_cols) || usize::from(slot) >= num_cols {
        return Err(bad("names an invalid column slot"));
    }

    let mut col_changes = Vec::with_capacity(num_cols);
    let mut snap_lens = Vec::with_capacity(num_cols);
    let mut col_modes = Vec::with_capacity(num_cols);
    for _ in 0..num_cols {
        col_changes.push(bytes.count()?);
        snap_lens.push(bytes.count()?);
        let mode = bytes.u8()?;
        if mode > COL_MODE_HOUR_DELTA {
            return Err(bad("names an unknown column value mode"));
        }
        col_modes.push(mode);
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

    let target_changes = col_changes[slot_idx];
    let target_mode = col_modes[slot_idx];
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
            _ => RUN_KEY_MAJOR_HOUR_DELTA,
        });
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
                if h <= first || h > through || h_i64 <= prev_h {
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
                    slot_hours.push(shared_hours[u_at + j]);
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
