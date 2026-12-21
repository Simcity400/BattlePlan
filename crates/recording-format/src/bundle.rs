use crate::bits::{Bytes, Out, plane_all_zero, plane_count_carries};
use crate::cell::{ColumnKind, State};
use crate::envelope::{SectionKind, open_section, section};
use crate::epoch::{
    CHUNK, ChangeRun, RUN_KEY_MAJOR_D1, RUN_KEY_MAJOR_D1_SCALED, RUN_KEY_MAJOR_D2, RUN_KEY_MAJOR_D2_SCALED, RUN_KEY_MAJOR_HOUR_DELTA, delta_gcd_of,
};
use crate::ids::{Hour, Ordinal};
use crate::refused::Refused;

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

pub(crate) fn seek_slot_part0<S: crate::epoch::EpochSink + Send + Sync>(
    section_raw: &[u8],
    slot: u16,
    filter: Option<&crate::epoch::ChunkRange>,
    upto: Hour,
    sink: &mut S,
) -> Result<(ColumnKind, Hour, Hour, usize, usize, Option<crate::epoch::Prior>), Refused> {
    if section_raw.first().copied() == Some(SectionKind::Pack.tag()) {
        let item = slice_pack(section_raw, slot)?;
        return crate::epoch::seek_epoch_part0(item, filter, upto, sink);
    }
    let targets = [(slot, filter.cloned(), upto)];
    let mut metas = seek_bundle_slots_part0(section_raw, &targets, std::slice::from_mut(sink))?
        .ok_or_else(|| Refused::damaged("a table bundle", "is not a bundle section"))?;
    Ok(metas.pop().expect("one bundle target yields one metadata tuple"))
}

pub(crate) type BundlePart0Meta = (ColumnKind, Hour, Hour, usize, usize, Option<crate::epoch::Prior>);

pub(crate) fn seek_bundle_slots_part0<S: crate::epoch::EpochSink + Send + Sync>(
    section_raw: &[u8],
    targets: &[(u16, Option<crate::epoch::ChunkRange>, Hour)],
    sinks: &mut [S],
) -> Result<Option<Vec<BundlePart0Meta>>, Refused> {
    debug_assert_eq!(targets.len(), sinks.len());
    if section_raw.first().copied() != Some(SectionKind::Bundle.tag()) || targets.is_empty() {
        return Ok(None);
    }
    let bad = |detail: &'static str| Refused::damaged("a table bundle", detail);
    let mut bytes = open_section(SectionKind::Bundle, section_raw)?;
    let first = bytes.hour()?;
    let max_span = bytes.varint_u32()?;
    let max_through = Hour::try_from(i64::from(first) + i64::from(max_span)).map_err(|_| bad("ends out of range"))?;
    let keys = bytes.varint_u32()? as usize;
    let num_cols = bytes.count()?;
    if !(2..=MAX_BUNDLE_COLS).contains(&num_cols) {
        return Err(bad("names an invalid column slot"));
    }
    let mut seen_slots = 0u64;
    for &(slot, _, _) in targets {
        if usize::from(slot) >= num_cols {
            return Err(bad("names an invalid column slot"));
        }
        let bit = 1u64 << slot;
        if seen_slots & bit != 0 {
            return Ok(None);
        }
        seen_slots |= bit;
    }

    let mut col_spans = [0u32; MAX_BUNDLE_COLS];
    let mut col_changes = [0usize; MAX_BUNDLE_COLS];
    let mut snap_lens = [0usize; MAX_BUNDLE_COLS];
    let mut col_modes = [0u8; MAX_BUNDLE_COLS];
    let mut col_scales = [0u64; MAX_BUNDLE_COLS];
    for c in 0..num_cols {
        let col_span = bytes.varint_u32()?;
        if col_span > max_span {
            return Err(bad("column span exceeds bundle span"));
        }
        col_spans[c] = col_span;
        col_changes[c] = bytes.count()?;
        snap_lens[c] = bytes.count()?;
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
        col_modes[c] = mode;
        col_scales[c] = scale;
    }

    let num_chunks = bytes.count()?;
    let mut chunk_meta = Vec::with_capacity(num_chunks.min(bytes.remaining()));
    for _ in 0..num_chunks {
        let ev_count = bytes.count()?;
        let c_len = bytes.count()?;
        chunk_meta.push((ev_count, c_len));
    }

    let mut col_snaps: [&[u8]; MAX_BUNDLE_COLS] = [&[]; MAX_BUNDLE_COLS];
    for (c, &len) in snap_lens[..num_cols].iter().enumerate() {
        col_snaps[c] = bytes.raw(len)?;
    }

    let valid_mask = if num_cols == 64 { u64::MAX } else { (1u64 << num_cols) - 1 };
    let mut metas: Vec<BundlePart0Meta> = if targets.len() >= 4 && keys >= 512 && crate::allow_inner_par(targets.len() * keys, 500_000) {
        use rayon::prelude::*;
        targets
            .par_iter()
            .zip(sinks.par_iter_mut())
            .map(|(&(slot, ref filter, _), sink)| {
                let slot_idx = usize::from(slot);
                let through = Hour::try_from(i64::from(first) + i64::from(col_spans[slot_idx])).map_err(|_| bad("ends out of range"))?;
                let target_changes = col_changes[slot_idx];
                sink.begin(ColumnKind::Number, first, through, keys, target_changes)?;
                let prior = crate::epoch::decode_snapshot_into(ColumnKind::Number, col_snaps[slot_idx], keys, filter.as_ref(), sink)?;
                Ok((ColumnKind::Number, first, through, keys, target_changes, prior))
            })
            .collect::<Result<Vec<_>, Refused>>()?
    } else {
        let mut out = Vec::with_capacity(targets.len());
        for (t_idx, &(slot, ref filter, _)) in targets.iter().enumerate() {
            let slot_idx = usize::from(slot);
            let through = Hour::try_from(i64::from(first) + i64::from(col_spans[slot_idx])).map_err(|_| bad("ends out of range"))?;
            let target_changes = col_changes[slot_idx];
            sinks[t_idx].begin(ColumnKind::Number, first, through, keys, target_changes)?;
            let prior = crate::epoch::decode_snapshot_into(ColumnKind::Number, col_snaps[slot_idx], keys, filter.as_ref(), &mut sinks[t_idx])?;
            out.push((ColumnKind::Number, first, through, keys, target_changes, prior));
        }
        out
    };
    let mut active_targets: Vec<(usize, usize, u64, Hour, Hour, Option<i128>, bool, bool)> = Vec::with_capacity(targets.len());
    for (t_idx, &(slot, _, upto)) in targets.iter().enumerate() {
        let slot_idx = usize::from(slot);
        let through = metas[t_idx].2;
        let target_changes = metas[t_idx].4;
        if upto > first && target_changes > 0 {
            let mode = col_modes[slot_idx];
            let scale = (mode == COL_MODE_D1_SCALED || mode == COL_MODE_D2_SCALED).then(|| i128::from(col_scales[slot_idx]));
            let use_d2 = mode == COL_MODE_D2 || mode == COL_MODE_D2_SCALED;
            let use_hour_delta = mode == COL_MODE_HOUR_DELTA;
            let bit = 1u64 << slot_idx;
            active_targets.push((t_idx, slot_idx, bit, through, upto, scale, use_d2, use_hour_delta));
        }
    }

    if active_targets.is_empty() {
        return Ok(Some(metas));
    }

    let mut chunks_to_decode: Vec<(usize, usize, &[u8])> = Vec::with_capacity(num_chunks);
    for (chunk_idx, &(ev_count, c_len)) in chunk_meta.iter().enumerate() {
        let slice = bytes.raw(c_len)?;
        if ev_count == 0 {
            if !slice.is_empty() {
                return Err(bad("has bytes in an empty chunk"));
            }
            continue;
        }
        let wanted = active_targets.iter().any(|&(t_idx, ..)| match &targets[t_idx].1 {
            Some(range) => (range.start as usize..range.end as usize).contains(&chunk_idx),
            None => true,
        });
        if wanted {
            chunks_to_decode.push((chunk_idx, ev_count, slice));
        }
    }

    let all_same_upto = active_targets.iter().all(|t| t.4 == active_targets[0].4);
    let common_upto_i64 = i64::from(active_targets[0].4);
    let all_full_span = active_targets.iter().all(|t| t.3 == max_through);
    let total_union_events: usize = chunks_to_decode.iter().map(|&(_, ev_count, _)| ev_count).sum();
    let par_cols = chunks_to_decode.len() <= 3 && active_targets.len() >= 6 && total_union_events >= 16_384 && crate::allow_inner_par(total_union_events, 200_000);

    type SlotChunkOut = (usize, Vec<Ordinal>, Vec<u8>, Vec<i64>, Vec<bool>);
    let decode_chunk = |&(chunk_idx, ev_count, slice): &(usize, usize, &[u8])| -> Result<Vec<SlotChunkOut>, Refused> {
        let mut cb = Bytes::new(slice);
        let active_keys = cb.count()?;
        let base_ord = chunk_idx
            .checked_mul(CHUNK)
            .and_then(|v| Ordinal::try_from(v).ok())
            .ok_or_else(|| bad("names a chunk out of range"))?;
        if ev_count > cb.remaining() {
            return Err(bad("counts more chunk events than its bytes can hold"));
        }
        let mut key_counts = Vec::with_capacity(active_keys.min(ev_count).min(cb.remaining()));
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

        let mut slot_to_active = [u8::MAX; MAX_BUNDLE_COLS];
        let mut active_chunk_mask = 0u64;
        let mut hour_delta_mask = 0u64;
        for (a_idx, &(t_idx, slot_idx, target_bit, _, _, _, _, use_hour_delta)) in active_targets.iter().enumerate() {
            let in_range = match &targets[t_idx].1 {
                Some(range) => (range.start as usize..range.end as usize).contains(&chunk_idx),
                None => true,
            };
            if in_range {
                slot_to_active[slot_idx] = a_idx as u8;
                active_chunk_mask |= target_bit;
                if use_hour_delta {
                    hour_delta_mask |= target_bit;
                }
            }
        }

        let first_i64 = i64::from(first);
        let max_through_i64 = i64::from(max_through);
        let n_act = active_targets.len();
        let mut counts: Vec<(u32, u32)> = vec![(0, 0); n_act * active_keys];
        let mut target_total: Vec<usize> = vec![0; n_act];
        let mut target_last_ki: Vec<usize> = vec![0; n_act];
        let mut target_any_applied: Vec<bool> = vec![false; n_act];
        let mut hd_events: Vec<Vec<(u32, Hour)>> = Vec::new();
        let mut hd_last_applied: Vec<usize> = Vec::new();
        let mut present_mask = 0u64;

        if all_same_upto && all_full_span && hour_delta_mask == 0 {
            let mut key_apply: Vec<u32> = Vec::with_capacity(key_counts.len());
            for &(_, kcnt) in &key_counts {
                key_apply.push(cb.count_hours_le(
                    kcnt,
                    first_i64,
                    max_through_i64,
                    common_upto_i64,
                    "a table bundle",
                    "holds an event outside its epoch or out of order",
                )?);
            }
            let mut k_apply = [0u32; MAX_BUNDLE_COLS];
            let mut k_after = [0u32; MAX_BUNDLE_COLS];
            for (ki, (&(_, kcnt), &apply_u)) in key_counts.iter().zip(&key_apply).enumerate() {
                let apply_u = apply_u as usize;
                let mut key_hit = 0u64;
                if apply_u > 0 {
                    let mut run_mask = 0u64;
                    let mut run_len = 0u32;
                    for _ in 0..apply_u {
                        let mask = cb.varint()?;
                        if mask == run_mask && run_len > 0 {
                            run_len += 1;
                            continue;
                        }
                        if run_len > 0 {
                            let mut hit = run_mask & active_chunk_mask;
                            key_hit |= hit;
                            while hit != 0 {
                                let bit = hit.trailing_zeros() as usize;
                                hit &= hit - 1;
                                k_apply[bit] += run_len;
                            }
                        }
                        if mask == 0 || (mask & !valid_mask) != 0 {
                            return Err(bad("holds an invalid column mask"));
                        }
                        present_mask |= mask;
                        run_mask = mask;
                        run_len = 1;
                    }
                    if run_len > 0 {
                        let mut hit = run_mask & active_chunk_mask;
                        key_hit |= hit;
                        while hit != 0 {
                            let bit = hit.trailing_zeros() as usize;
                            hit &= hit - 1;
                            k_apply[bit] += run_len;
                        }
                    }
                }
                if kcnt > apply_u {
                    let mut run_mask = 0u64;
                    let mut run_len = 0u32;
                    for _ in apply_u..kcnt {
                        let mask = cb.varint()?;
                        if mask == run_mask && run_len > 0 {
                            run_len += 1;
                            continue;
                        }
                        if run_len > 0 {
                            let mut hit = run_mask & active_chunk_mask;
                            key_hit |= hit;
                            while hit != 0 {
                                let bit = hit.trailing_zeros() as usize;
                                hit &= hit - 1;
                                k_after[bit] += run_len;
                            }
                        }
                        if mask == 0 || (mask & !valid_mask) != 0 {
                            return Err(bad("holds an invalid column mask"));
                        }
                        present_mask |= mask;
                        run_mask = mask;
                        run_len = 1;
                    }
                    if run_len > 0 {
                        let mut hit = run_mask & active_chunk_mask;
                        key_hit |= hit;
                        while hit != 0 {
                            let bit = hit.trailing_zeros() as usize;
                            hit &= hit - 1;
                            k_after[bit] += run_len;
                        }
                    }
                }
                let mut kh = key_hit;
                while kh != 0 {
                    let bit = kh.trailing_zeros() as usize;
                    kh &= kh - 1;
                    let a_idx = usize::from(slot_to_active[bit]);
                    let ap = k_apply[bit];
                    let tot = ap + k_after[bit];
                    k_apply[bit] = 0;
                    k_after[bit] = 0;
                    counts[a_idx * active_keys + ki] = (ap, tot);
                    target_total[a_idx] += tot as usize;
                    if ap > 0 {
                        target_any_applied[a_idx] = true;
                        target_last_ki[a_idx] = ki;
                    }
                }
            }
        } else {
            let mut shared_hours = Vec::with_capacity(ev_count.min(cb.remaining()));
            for &(_, kcnt) in &key_counts {
                let mut prev_h = first_i64;
                let mut prev_hd = 1i64;
                for _ in 0..kcnt {
                    let hdd = cb.zigzag()?;
                    let hd = prev_hd.wrapping_add(hdd);
                    let h_i64 = prev_h.wrapping_add(hd);
                    if h_i64 <= prev_h || h_i64 > max_through_i64 {
                        return Err(bad("holds an event outside its epoch or out of order"));
                    }
                    prev_h = h_i64;
                    prev_hd = hd;
                    shared_hours.push(h_i64 as Hour);
                }
            }
            if hour_delta_mask != 0 {
                hd_events = active_targets
                    .iter()
                    .map(|&(_, _, bit, ..)| {
                        if (bit & hour_delta_mask) != 0 {
                            Vec::with_capacity(active_keys)
                        } else {
                            Vec::new()
                        }
                    })
                    .collect();
                hd_last_applied = vec![0; n_act];
            }
            let mut u_at = 0usize;
            let mut k_apply = [0u32; MAX_BUNDLE_COLS];
            let mut k_after = [0u32; MAX_BUNDLE_COLS];
            for (ki, &(_, kcnt)) in key_counts.iter().enumerate() {
                let ki_u32 = ki as u32;
                let mut key_hit_non_hd = 0u64;
                for _ in 0..kcnt {
                    let mask = cb.varint()?;
                    if mask == 0 || (mask & !valid_mask) != 0 {
                        return Err(bad("holds an invalid column mask"));
                    }
                    present_mask |= mask;
                    let mut hit = mask & active_chunk_mask;
                    if hit != 0 {
                        let h = shared_hours[u_at];
                        key_hit_non_hd |= hit & !hour_delta_mask;
                        while hit != 0 {
                            let bit = hit.trailing_zeros() as usize;
                            let bit_mask = 1u64 << bit;
                            hit &= hit - 1;
                            let a_idx = usize::from(slot_to_active[bit]);
                            let (_, _, _, through, upto, ..) = active_targets[a_idx];
                            if h > through {
                                return Err(bad("holds an event past its column span"));
                            }
                            if (bit_mask & hour_delta_mask) != 0 {
                                let evs = &mut hd_events[a_idx];
                                if h <= upto {
                                    target_any_applied[a_idx] = true;
                                    hd_last_applied[a_idx] = evs.len();
                                }
                                evs.push((ki_u32, h));
                            } else if h <= upto {
                                k_apply[bit] += 1;
                            } else {
                                k_after[bit] += 1;
                            }
                        }
                    }
                    u_at += 1;
                }
                let mut kh = key_hit_non_hd;
                while kh != 0 {
                    let bit = kh.trailing_zeros() as usize;
                    kh &= kh - 1;
                    let a_idx = usize::from(slot_to_active[bit]);
                    let ap = k_apply[bit];
                    let tot = ap + k_after[bit];
                    k_apply[bit] = 0;
                    k_after[bit] = 0;
                    counts[a_idx * active_keys + ki] = (ap, tot);
                    target_total[a_idx] += tot as usize;
                    if ap > 0 {
                        target_any_applied[a_idx] = true;
                        target_last_ki[a_idx] = ki;
                    }
                }
            }
        }
        if (present_mask & active_chunk_mask) == 0 {
            return Ok(Vec::new());
        }

        let mut plane_lens: [(usize, usize, usize); MAX_BUNDLE_COLS] = [(0, 0, 0); MAX_BUNDLE_COLS];
        let mut plane_count = 0usize;
        for c in 0..num_cols {
            if (present_mask & (1u64 << c)) != 0 {
                let st_len = cb.count()?;
                let val_len = cb.count()?;
                plane_lens[plane_count] = (c, st_len, val_len);
                plane_count += 1;
            }
        }
        let mut slot_planes: [(&[u8], &[u8]); MAX_BUNDLE_COLS] = [(&[], &[]); MAX_BUNDLE_COLS];
        for &(c, st_len, val_len) in &plane_lens[..plane_count] {
            let st_s = cb.raw(st_len)?;
            let val_s = cb.raw(val_len)?;
            slot_planes[c] = (st_s, val_s);
        }

        let decode_col = |a_idx: usize| -> Result<Option<SlotChunkOut>, Refused> {
            if !target_any_applied[a_idx] {
                return Ok(None);
            }
            let (t_idx, slot_idx, _, _, upto, target_scale, use_d2, use_hour_delta) = active_targets[a_idx];
            let (slot_st_slice, slot_val_slice) = slot_planes[slot_idx];
            let mut st_bytes = Bytes::new(slot_st_slice);
            let c_marked = st_bytes.u8()? != 0;
            let mut val_bytes = Bytes::new(slot_val_slice);

            if !use_hour_delta {
                let c_plane = if c_marked { st_bytes.raw(target_total[a_idx].div_ceil(4))? } else { &[] };
                let limit_ki = target_last_ki[a_idx];
                let cap = limit_ki + 1;
                let mut out_ords = Vec::with_capacity(cap);
                let mut out_states = Vec::with_capacity(cap);
                let mut out_vals = Vec::with_capacity(cap);
                let mut out_is_delta = Vec::with_capacity(cap);
                let row_counts = &counts[a_idx * active_keys..a_idx * active_keys + cap];

                if !c_marked && !use_d2 && target_scale.is_none() {
                    for (ki, &(apply_cnt, total_cnt)) in row_counts.iter().enumerate() {
                        if total_cnt == 0 {
                            continue;
                        }
                        if apply_cnt > 0 {
                            let cur_val = val_bytes.sum_zigzags(apply_cnt as usize)?;
                            if total_cnt > apply_cnt {
                                val_bytes.skip_varints((total_cnt - apply_cnt) as usize)?;
                            }
                            out_ords.push(key_counts[ki].0);
                            out_states.push(VALUE);
                            out_vals.push(cur_val);
                            out_is_delta.push(true);
                        } else {
                            val_bytes.skip_varints(total_cnt as usize)?;
                        }
                    }
                } else if !c_marked && use_d2 && target_scale.is_none() {
                    for (ki, &(apply_cnt, total_cnt)) in row_counts.iter().enumerate() {
                        if total_cnt == 0 {
                            continue;
                        }
                        if apply_cnt > 0 {
                            let cur_val = val_bytes.sum_d2_zigzags(apply_cnt as usize)?;
                            if total_cnt > apply_cnt {
                                val_bytes.skip_varints((total_cnt - apply_cnt) as usize)?;
                            }
                            out_ords.push(key_counts[ki].0);
                            out_states.push(VALUE);
                            out_vals.push(cur_val);
                            out_is_delta.push(true);
                        } else {
                            val_bytes.skip_varints(total_cnt as usize)?;
                        }
                    }
                } else if !c_marked && let Some(s) = target_scale {
                    for (ki, &(apply_cnt, total_cnt)) in row_counts.iter().enumerate() {
                        if total_cnt == 0 {
                            continue;
                        }
                        if apply_cnt > 0 {
                            let cur_val = if use_d2 {
                                val_bytes.sum_d2_zigzags_scaled(apply_cnt as usize, s, "a table bundle", "scaled bundle delta overflows i64")?
                            } else {
                                val_bytes.sum_zigzags_scaled(apply_cnt as usize, s, "a table bundle", "scaled bundle delta overflows i64")?
                            };
                            if total_cnt > apply_cnt {
                                val_bytes.skip_varints((total_cnt - apply_cnt) as usize)?;
                            }
                            out_ords.push(key_counts[ki].0);
                            out_states.push(VALUE);
                            out_vals.push(cur_val);
                            out_is_delta.push(true);
                        } else {
                            val_bytes.skip_varints(total_cnt as usize)?;
                        }
                    }
                } else {
                    let mut slot_pos = 0usize;
                    for (ki, &(apply_cnt, total_cnt)) in row_counts.iter().enumerate() {
                        if total_cnt == 0 {
                            continue;
                        }
                        let apply_u = apply_cnt as usize;
                        let total_u = total_cnt as usize;
                        if apply_u == 0 {
                            if c_marked {
                                let to_skip = plane_count_carries(c_plane, slot_pos, total_u);
                                if to_skip > 0 {
                                    val_bytes.skip_varints(to_skip)?;
                                }
                            } else {
                                val_bytes.skip_varints(total_u)?;
                            }
                            slot_pos += total_u;
                            continue;
                        }
                        if c_marked && plane_all_zero(c_plane, slot_pos, apply_u) {
                            let cur_val = match (use_d2, target_scale) {
                                (false, None) => val_bytes.sum_zigzags(apply_u)?,
                                (true, None) => val_bytes.sum_d2_zigzags(apply_u)?,
                                (false, Some(s)) => val_bytes.sum_zigzags_scaled(apply_u, s, "a table bundle", "scaled bundle delta overflows i64")?,
                                (true, Some(s)) => val_bytes.sum_d2_zigzags_scaled(apply_u, s, "a table bundle", "scaled bundle delta overflows i64")?,
                            };
                            if total_u > apply_u {
                                let to_skip = plane_count_carries(c_plane, slot_pos + apply_u, total_u - apply_u);
                                if to_skip > 0 {
                                    val_bytes.skip_varints(to_skip)?;
                                }
                            }
                            out_ords.push(key_counts[ki].0);
                            out_states.push(VALUE);
                            out_vals.push(cur_val);
                            out_is_delta.push(true);
                            slot_pos += total_u;
                            continue;
                        }
                        let mut cur_st = VALUE;
                        let mut cur_val = 0i64;
                        let mut is_delta = true;
                        let mut prev_d1 = 0i64;
                        for _ in 0..apply_cnt {
                            let st = if c_marked { (c_plane[slot_pos / 4] >> ((slot_pos % 4) * 2)) & 3 } else { VALUE };
                            slot_pos += 1;
                            let val = if carries(st) {
                                let raw_v = val_bytes.zigzag()?;
                                if st == VALUE {
                                    let d1_unscaled = if use_d2 {
                                        let d1 = prev_d1.wrapping_add(raw_v);
                                        prev_d1 = d1;
                                        d1
                                    } else {
                                        raw_v
                                    };
                                    if let Some(s) = target_scale {
                                        i128::from(d1_unscaled)
                                            .checked_mul(s)
                                            .and_then(|v| i64::try_from(v).ok())
                                            .ok_or_else(|| bad("scaled bundle delta overflows i64"))?
                                    } else {
                                        d1_unscaled
                                    }
                                } else {
                                    prev_d1 = 0;
                                    raw_v
                                }
                            } else {
                                prev_d1 = 0;
                                0
                            };
                            if st == VALUE && cur_st == VALUE {
                                cur_val = cur_val.wrapping_add(val);
                            } else {
                                cur_val = val;
                                cur_st = st;
                                is_delta = false;
                            }
                        }
                        if total_u > apply_u {
                            if c_marked {
                                let to_skip = plane_count_carries(c_plane, slot_pos, total_u - apply_u);
                                if to_skip > 0 {
                                    val_bytes.skip_varints(to_skip)?;
                                }
                            } else {
                                val_bytes.skip_varints(total_u - apply_u)?;
                            }
                            slot_pos += total_u - apply_u;
                        }
                        out_ords.push(key_counts[ki].0);
                        out_states.push(cur_st);
                        out_vals.push(cur_val);
                        out_is_delta.push(is_delta);
                    }
                }
                Ok((!out_ords.is_empty()).then_some((t_idx, out_ords, out_states, out_vals, out_is_delta)))
            } else {
                let evs = &hd_events[a_idx];
                if evs.is_empty() {
                    return Ok(None);
                }
                let c_plane = if c_marked { st_bytes.raw(evs.len().div_ceil(4))? } else { &[] };
                let last_ev = hd_last_applied[a_idx];
                let limit_ki = evs[last_ev].0;
                let cap = (limit_ki as usize + 1).min(active_keys);
                let mut out_ords = Vec::with_capacity(cap);
                let mut out_states = Vec::with_capacity(cap);
                let mut out_vals = Vec::with_capacity(cap);
                let mut out_is_delta = Vec::with_capacity(cap);
                let mut slot_pos = 0usize;
                while slot_pos < evs.len() {
                    let ki = evs[slot_pos].0;
                    if ki > limit_ki {
                        break;
                    }
                    let kord = key_counts[ki as usize].0;
                    let mut cur_st = VALUE;
                    let mut cur_val = 0i64;
                    let mut is_delta = true;
                    let mut applied_any = false;
                    let mut prev_val_h: Option<i64> = None;
                    while slot_pos < evs.len() && evs[slot_pos].0 == ki {
                        let h = evs[slot_pos].1;
                        let st = if c_marked { (c_plane[slot_pos / 4] >> ((slot_pos % 4) * 2)) & 3 } else { VALUE };
                        slot_pos += 1;
                        if h <= upto {
                            let val = if st == VALUE {
                                let h_i64 = i64::from(h);
                                let v = match prev_val_h {
                                    Some(ph) => h_i64 - ph,
                                    None => val_bytes.zigzag()?,
                                };
                                prev_val_h = Some(h_i64);
                                v
                            } else if carries(st) {
                                prev_val_h = None;
                                val_bytes.zigzag()?
                            } else {
                                prev_val_h = None;
                                0
                            };
                            if st == VALUE && cur_st == VALUE {
                                cur_val = cur_val.wrapping_add(val);
                            } else {
                                cur_val = val;
                                cur_st = st;
                                is_delta = false;
                            }
                            applied_any = true;
                        } else if st == VALUE {
                            if prev_val_h.is_none() {
                                val_bytes.skip_varint()?;
                            }
                            prev_val_h = Some(i64::from(h));
                        } else if carries(st) {
                            prev_val_h = None;
                            val_bytes.skip_varint()?;
                        } else {
                            prev_val_h = None;
                        }
                    }
                    if applied_any {
                        out_ords.push(kord);
                        out_states.push(cur_st);
                        out_vals.push(cur_val);
                        out_is_delta.push(is_delta);
                    }
                }
                Ok((!out_ords.is_empty()).then_some((t_idx, out_ords, out_states, out_vals, out_is_delta)))
            }
        };

        let chunk_outputs: Vec<SlotChunkOut> = if par_cols {
            use rayon::prelude::*;
            (0..n_act)
                .into_par_iter()
                .map(decode_col)
                .collect::<Result<Vec<_>, Refused>>()?
                .into_iter()
                .flatten()
                .collect()
        } else {
            let mut out = Vec::with_capacity(n_act);
            for a_idx in 0..n_act {
                if let Some(col_out) = decode_col(a_idx)? {
                    out.push(col_out);
                }
            }
            out
        };
        Ok(chunk_outputs)
    };

    let results: Vec<Vec<SlotChunkOut>> = if chunks_to_decode.len() >= 2 && total_union_events >= 8_192 && crate::allow_inner_par(total_union_events, 200_000) {
        use rayon::prelude::*;
        chunks_to_decode.par_iter().map(decode_chunk).collect::<Result<Vec<_>, Refused>>()?
    } else {
        chunks_to_decode.iter().map(decode_chunk).collect::<Result<Vec<_>, Refused>>()?
    };

    if targets.len() >= 4 && results.len() >= 2 && crate::allow_inner_par(total_union_events, 200_000) {
        use rayon::prelude::*;
        let mut per_target: Vec<Vec<(Vec<Ordinal>, Vec<u8>, Vec<i64>, Vec<bool>)>> =
            (0..targets.len()).map(|_| Vec::new()).collect();
        for chunk_out in results {
            for (t_idx, ords, states, vals, is_delta) in chunk_out {
                per_target[t_idx].push((ords, states, vals, is_delta));
            }
        }
        per_target
            .into_par_iter()
            .zip(targets.par_iter())
            .zip(metas.par_iter_mut())
            .zip(sinks.par_iter_mut())
            .try_for_each(|(((chunks, &(_, _, upto)), meta), sink)| -> Result<(), Refused> {
                let prior = &mut meta.5;
                for (ords, states, mut vals, is_delta) in chunks {
                    for i in 0..ords.len() {
                        if is_delta[i]
                            && let Some(p) = crate::epoch::prior_number_from(prior.as_ref(), sink, ords[i])
                        {
                            vals[i] = p.wrapping_add(vals[i]);
                        }
                    }
                    crate::epoch::update_prior_numbers(prior, &ords, &states, &vals);
                    sink.numbers(upto, &ords, &states, &vals)?;
                }
                Ok(())
            })?;
    } else {
        for chunk_out in results {
            for (t_idx, ords, states, mut vals, is_delta) in chunk_out {
                let upto = targets[t_idx].2;
                let prior = &mut metas[t_idx].5;
                let sink = &mut sinks[t_idx];
                for i in 0..ords.len() {
                    if is_delta[i]
                        && let Some(p) = crate::epoch::prior_number_from(prior.as_ref(), sink, ords[i])
                    {
                        vals[i] = p.wrapping_add(vals[i]);
                    }
                }
                crate::epoch::update_prior_numbers(prior, &ords, &states, &vals);
                sink.numbers(upto, &ords, &states, &vals)?;
            }
        }
    }

    Ok(Some(metas))
}
