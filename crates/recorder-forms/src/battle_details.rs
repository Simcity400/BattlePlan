use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::sync::Arc;

use dataset::log::{Entry, Filter, Occurrence, Run};
use dataset::log_read::{Ask, Cost, Page, Row};
use dataset::stream::Dark;
use dataset::{Facts, Instance, Registration};
use native_land::battle_link;
use native_land::detail::land_battle;
use recording::{At, Cell, ColumnId, Field, Generation, Line, Moves, Reader, Refusal, RunId, Standing, Stood, Stretch, TableId};
use replay_columnar::manifest::Status;
use replay_data::rows::TableId as RecordedTable;
use widget_data::model::Cell as ShownCell;

use crate::back::{NOT_ASSEMBLED, Work, apply_move_cell, ask_tables, fill, refused, store, took};
use crate::decl::decl_of;
use crate::drive::{Driver, Folding, GAP};
use crate::windows::{log_form, page_with_cursor_shallow};

fn decode_end_combat(key: u128) -> u64 {
    (key >> 33) as u64
}

fn parse_battle_key(text: &str) -> Option<(u64, i32, Option<i32>)> {
    let rest = text.strip_prefix("land:")?;
    let mut parts = rest.split(':');
    let combat = parts.next()?.parse::<u64>().ok()?;
    let start = parts.next()?.parse::<i32>().ok()?;
    let result_only = match parts.next() {
        Some(written) => Some(written.parse::<i32>().ok()?),
        None => None,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((combat, start, result_only))
}

fn dark_of(stood: &Stood) -> Option<Dark> {
    match stood {
        Stood::Gap(_) => Some(Dark::Gap(Arc::from(GAP))),
        Stood::NotHeld { .. } => Some(Dark::Blind(Arc::from(dataset::fold::refusal_of(Status::NotRecorded).as_str()))),
        Stood::Held { standing, .. } => match standing {
            Standing::Complete => None,
            Standing::Truncated { missing } => Some(Dark::Blind(Arc::from(dataset::fold::refusal_of(Status::Truncated { missing: *missing }).as_str()))),
            Standing::NotRecorded(_) => Some(Dark::Blind(Arc::from(dataset::fold::refusal_of(Status::NotRecorded).as_str()))),
            Standing::Unavailable(_) => Some(Dark::Blind(Arc::from(dataset::fold::refusal_of(Status::Unavailable { reason: 0 }).as_str()))),
            Standing::Withheld(why) => Some(Dark::Blind(Arc::clone(why))),
        },
    }
}

fn collect_gaps(reader: &Reader, line: &Line, generation: &Generation, head: i32, hour: i32) -> Result<(Vec<Run>, Vec<(i32, i32, RunId)>), Refusal> {
    let (s_battles, s_ends) = {
        let mut batch = reader.batch(generation);
        let b = batch.standings(line, TableId::from(RecordedTable::LandBattles), head..=hour);
        let e = batch.standings(line, TableId::from(RecordedTable::LandBattleEnds), head..=hour);
        let mut answers = batch.run(None);
        (answers.take(b)?, answers.take(e)?)
    };
    let loads = reader.loads(line);
    let mut gaps = Vec::new();
    let mut lit: Vec<(i32, i32, RunId)> = Vec::new();
    let (mut bi, mut ei) = (0usize, 0usize);
    while bi < s_battles.runs.len() && ei < s_ends.runs.len() {
        let br = &s_battles.runs[bi];
        let er = &s_ends.runs[ei];
        let first = br.first.max(er.first);
        let last = br.last.min(er.last);
        if first <= last {
            let dark = match (dark_of(&br.stood), dark_of(&er.stood)) {
                (Some(Dark::Gap(why)), _) | (_, Some(Dark::Gap(why))) => Some(Dark::Gap(why)),
                (Some(d), _) => Some(d),
                (None, Some(d)) => Some(d),
                (None, None) => None,
            };
            match dark {
                Some(d) => dataset::log::dark_run(&mut gaps, first, last, d, &loads),
                None => {
                    if let Stood::Held { run, .. } = br.stood {
                        if let Some(prev) = lit.last_mut()
                            && prev.2 == run
                            && prev.1.checked_add(1) == Some(first)
                        {
                            prev.1 = last;
                        } else {
                            lit.push((first, last, run));
                        }
                    }
                }
            }
        }
        if br.last == last {
            bi += 1;
        }
        if er.last == last {
            ei += 1;
        }
    }
    Ok((gaps, lit))
}

fn replay_combat_span(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    registration: Registration,
    instance: &Instance,
    facts: &Facts,
    combat: u64,
    first: i32,
    last: i32,
) -> Result<Vec<Occurrence>, Refusal> {
    let at = |hour: i32| At { revision: reader.revision(), line: line.id, hour };
    let mut driver = Driver::new_serial(&[registration], facts);
    let mut fold = Folding::open(registration, instance, facts);
    let tables: Vec<(RecordedTable, Vec<usize>, bool)> = driver.tables().to_vec();
    let assembled = |err: io::Error| refused(NOT_ASSEMBLED, format!("land.battle-details could not assemble: {err}"));

    let mut local_store = store().map_err(assembled)?;
    local_store.begin_run(first);
    for table in driver.keyed() {
        local_store.index(table.index());
    }
    let mut slots: Vec<Vec<u32>> = vec![Vec::new(); tables.len()];
    let mut work = Work::default();

    let mut move_specs: Vec<(usize, Option<usize>)> = Vec::new();
    let mut batch = reader.batch(generation);
    batch.follow(recording::Follow::Own);
    let first_asks = ask_tables(&mut batch, &at(first), &tables);
    let mut move_slots = Vec::new();
    if last > first {
        let first_at = at(first);
        let last_at = at(last);
        for (t_idx, (table, cols, _)) in tables.iter().enumerate() {
            let tid = TableId::from(*table);
            move_slots.push(batch.moves(&first_at, &last_at, ColumnId { table: tid, field: Field::Alive }));
            move_specs.push((t_idx, None));
            for &col in cols {
                move_slots.push(batch.moves(&first_at, &last_at, ColumnId { table: tid, field: Field::Value(col as u16) }));
                move_specs.push((t_idx, Some(col)));
            }
        }
    }
    let mut answers = batch.run(None);
    let first_read = took(&mut answers, first_asks)?;

    let mut occs: BTreeMap<(i32, u64), (bool, Occurrence)> = BTreeMap::new();
    let mut bytes = Vec::new();
    let apply_entries = |fold: &mut Folding, hour: i32, bytes: &mut Vec<u8>, occs: &mut BTreeMap<(i32, u64), (bool, Occurrence)>| -> Result<(), Refusal> {
        bytes.clear();
        if let Folding::Stream(stream) = fold {
            stream.take(bytes);
        }
        let entries = dataset::log::decode(hour, bytes).map_err(|e| refused(NOT_ASSEMBLED, format!("land.battle-details decode failed at hour {hour}: {e:?}")))?;
        for entry in entries {
            match entry {
                Entry::Born(birth) => {
                    let keep = birth.index.iter().any(|&(c, v)| c == land_battle::COL_COMBAT as u8 && v == combat);
                    let id = birth.id;
                    if keep {
                        occs.insert((hour, id), (true, Occurrence::of(hour, birth)));
                    }
                }
                Entry::Amend(amend) => {
                    if let Some((_, occ)) = occs.get_mut(&(amend.born, amend.id)) {
                        occ.cells = amend.cells;
                        occ.children.extend(amend.children);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    };

    local_store.begin_hour(first, &[]).map_err(assembled)?;
    for (t_idx, ((table, declared, _), read)) in tables.iter().zip(&first_read).enumerate() {
        fill(&mut local_store, table.index(), declared, read, &mut slots[t_idx], true, &mut work).map_err(assembled)?;
    }
    local_store.settle();
    driver.hour(first, true, &mut local_store, &mut [&mut fold]).map_err(assembled)?;
    local_store.clear_run_first();
    apply_entries(&mut fold, first, &mut bytes, &mut occs)?;

    if last <= first {
        return Ok(occs.into_values().map(|(_, occ)| occ).collect());
    }

    let mut move_events: Vec<(i32, usize, Option<usize>, u128, Cell<'static>)> = Vec::new();
    let mut is_whole = vec![false; tables.len()];
    for ((t_idx, col), slot) in move_specs.into_iter().zip(move_slots) {
        if is_whole[t_idx] {
            let _ = answers.take(slot);
            continue;
        }
        match answers.take(slot)? {
            Moves::Set(set) => {
                for (hour, key, cell) in set {
                    if hour > first && hour <= last {
                        move_events.push((hour, t_idx, col, key, cell));
                    }
                }
            }
            Moves::Whole(_) => {
                is_whole[t_idx] = true;
            }
        }
    }

    let whole_indices: Vec<usize> = (0..tables.len()).filter(|&i| is_whole[i]).collect();
    if !whole_indices.is_empty() {
        move_events.retain(|e| !is_whole[e.1]);
        move_events.sort_unstable_by_key(|&(hour, t_idx, col, key, _)| (hour, t_idx, col.is_some(), key));
        let mut key_to_slot: Vec<HashMap<u128, u32>> = tables
            .iter()
            .enumerate()
            .map(|(t_idx, (table, ..))| {
                let mut map = HashMap::new();
                if !is_whole[t_idx]
                    && let Some(state) = local_store.table_state(table.index())
                {
                    for slot in state.live().ones() {
                        if let Some(key) = state.key(slot) {
                            map.insert(key, slot);
                        }
                    }
                }
                map
            })
            .collect();
        let whole_spec: Vec<(RecordedTable, Vec<usize>, bool)> = whole_indices.iter().map(|&i| tables[i].clone()).collect();
        const FALLBACK_CHUNK: i32 = 32;
        let mut cur = first + 1;
        let mut mv_idx = 0usize;
        while cur <= last {
            let end = (cur + FALLBACK_CHUNK - 1).min(last);
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let asks: Vec<_> = (cur..=end).map(|h| (h, ask_tables(&mut batch, &at(h), &whole_spec))).collect();
            let mut answers = batch.run(None);
            for (h, table_asks) in asks {
                let read = took(&mut answers, table_asks)?;
                local_store.begin_hour(h, &[]).map_err(assembled)?;
                for (t_idx, (table, ..)) in tables.iter().enumerate() {
                    if !is_whole[t_idx]
                        && let Some(st) = local_store.table_state(table.index())
                    {
                        let status = st.status();
                        if matches!(status, Status::Complete | Status::Truncated { .. }) {
                            local_store.status(table.index(), status, false, None, false).map_err(assembled)?;
                        }
                    }
                }
                while mv_idx < move_events.len() && move_events[mv_idx].0 == h {
                    let (_, t_idx, col, key, ref cell) = move_events[mv_idx];
                    let tidx = tables[t_idx].0.index();
                    match col {
                        None => {
                            if matches!(cell, Cell::Absent) {
                                if let Some(slot) = key_to_slot[t_idx].remove(&key) {
                                    local_store.table(tidx).map_err(assembled)?.delete(slot).map_err(assembled)?;
                                }
                            } else if let std::collections::hash_map::Entry::Vacant(e) = key_to_slot[t_idx].entry(key) {
                                let slot = local_store.table(tidx).map_err(assembled)?.insert(key).map_err(assembled)?;
                                e.insert(slot);
                            }
                        }
                        Some(col_id) => {
                            if let Some(&slot) = key_to_slot[t_idx].get(&key) {
                                let kind = local_store.kinds(tidx)[col_id];
                                apply_move_cell(&mut local_store, tidx, col_id, kind, slot, cell).map_err(assembled)?;
                            }
                        }
                    }
                    mv_idx += 1;
                }
                for (&t_idx, rd) in whole_indices.iter().zip(&read) {
                    let (table, declared, _) = &tables[t_idx];
                    fill(&mut local_store, table.index(), declared, rd, &mut slots[t_idx], false, &mut work).map_err(assembled)?;
                }
                local_store.settle();
                driver.hour(h, false, &mut local_store, &mut [&mut fold]).map_err(assembled)?;
                apply_entries(&mut fold, h, &mut bytes, &mut occs)?;
            }
            cur = end + 1;
        }
        return Ok(occs.into_values().map(|(_, occ)| occ).collect());
    }

    let mut key_to_slot: Vec<HashMap<u128, u32>> = tables
        .iter()
        .map(|(table, ..)| {
            let mut map = HashMap::new();
            if let Some(state) = local_store.table_state(table.index()) {
                for slot in state.live().ones() {
                    if let Some(key) = state.key(slot) {
                        map.insert(key, slot);
                    }
                }
            }
            map
        })
        .collect();

    move_events.sort_unstable_by_key(|&(hour, t_idx, col, key, _)| (hour, t_idx, col.is_some(), key));

    let mut idx = 0;
    for h in (first + 1)..=last {
        local_store.begin_hour(h, &[]).map_err(assembled)?;
        for (table, ..) in &tables {
            if let Some(st) = local_store.table_state(table.index()) {
                let status = st.status();
                if matches!(status, Status::Complete | Status::Truncated { .. }) {
                    local_store.status(table.index(), status, false, None, false).map_err(assembled)?;
                }
            }
        }
        while idx < move_events.len() && move_events[idx].0 == h {
            let (_, t_idx, col, key, ref cell) = move_events[idx];
            let tidx = tables[t_idx].0.index();
            match col {
                None => {
                    if matches!(cell, Cell::Absent) {
                        if let Some(slot) = key_to_slot[t_idx].remove(&key) {
                            local_store.table(tidx).map_err(assembled)?.delete(slot).map_err(assembled)?;
                        }
                    } else if let std::collections::hash_map::Entry::Vacant(e) = key_to_slot[t_idx].entry(key) {
                        let slot = local_store.table(tidx).map_err(assembled)?.insert(key).map_err(assembled)?;
                        e.insert(slot);
                    }
                }
                Some(col_id) => {
                    if let Some(&slot) = key_to_slot[t_idx].get(&key) {
                        let kind = local_store.kinds(tidx)[col_id];
                        apply_move_cell(&mut local_store, tidx, col_id, kind, slot, cell).map_err(assembled)?;
                    }
                }
            }
            idx += 1;
        }
        local_store.settle();
        driver.hour(h, false, &mut local_store, &mut [&mut fold]).map_err(assembled)?;
        apply_entries(&mut fold, h, &mut bytes, &mut occs)?;
    }
    Ok(occs.into_values().map(|(_, occ)| occ).collect())
}

fn combat_span_in_stretch(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    stretch: &Stretch,
    limit_hour: i32,
    lit: &[(i32, i32, RunId)],
    combat: u64,
    link_occs: &[&Occurrence],
) -> Result<Vec<(i32, i32)>, Refusal> {
    let at = |hour: i32| At { revision: reader.revision(), line: line.id, hour };
    let s_last = stretch.last.min(limit_hour);
    let mut intervals: Vec<(i32, i32)> = Vec::new();
    let mut need_ends_scan = false;
    let mut need_edges_scan = false;
    let mut max_result_only = i32::MIN;
    let mut min_born = i32::MAX;
    let mut hint_end = i32::MIN;
    for occ in link_occs {
        min_born = min_born.min(occ.born);
        hint_end = hint_end.max(occ.born);
        if let Some(ShownCell::Text(widget_data::TextValue::Known(spans_text))) = occ.cells.get(battle_link::COL_LIVE_SPANS)
            && let Some(spans) = game_model::battle_link::parse_spans(spans_text.as_str())
        {
            for span in spans {
                hint_end = hint_end.max(span.last);
            }
        }
        let key_str = occ.cells.get(battle_link::COL_KEY).and_then(ShownCell::key).map(|k| k.as_str()).unwrap_or("");
        let parsed = parse_battle_key(key_str);
        if let Some((_, _, Some(ro_hour))) = parsed {
            need_edges_scan = true;
            max_result_only = max_result_only.max(ro_hour);
            intervals.push((occ.born, occ.born));
        } else {
            let end_seen = matches!(occ.cells.get(battle_link::COL_END_SEEN), Some(ShownCell::Int(1)));
            if !end_seen {
                intervals.push((occ.born, s_last));
            } else {
                need_ends_scan = true;
                let end_h = match occ.cells.get(battle_link::COL_END) {
                    Some(ShownCell::Int(h)) => i32::try_from(*h).ok(),
                    _ => None,
                };
                if let Some(eh) = end_h {
                    hint_end = hint_end.max(eh);
                }
                intervals.push((occ.born, end_h.unwrap_or(occ.born).min(s_last)));
            }
        }
    }

    if need_ends_scan && min_born < s_last {
        let probe_end = hint_end.max(min_born).saturating_add(48).min(s_last);
        let mut scan_hi = probe_end;
        let mut last_seen = min_born;
        loop {
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let b_moves = batch.moves(&at(min_born), &at(scan_hi), ColumnId { table: TableId::from(RecordedTable::LandBattles), field: Field::Alive });
            let e_moves = batch.moves(&at(min_born), &at(scan_hi), ColumnId { table: TableId::from(RecordedTable::LandBattleEnds), field: Field::Alive });
            let still_alive = (scan_hi < s_last).then(|| batch.alive(&at(scan_hi), TableId::from(RecordedTable::LandBattles), recording::Keys::All));
            let mut answers = batch.run(None);
            let mut whole = false;
            if let Ok(Moves::Set(set)) = answers.take(b_moves) {
                for (h, k, _) in set {
                    if (k as u64) == combat {
                        last_seen = last_seen.max(h);
                    }
                }
            } else {
                whole = true;
            }
            if let Ok(Moves::Set(set)) = answers.take(e_moves) {
                for (h, k, _) in set {
                    if decode_end_combat(k) == combat {
                        last_seen = last_seen.max(h);
                    }
                }
            } else {
                whole = true;
            }
            let alive_at_probe = still_alive
                .and_then(|slot| answers.take(slot).ok())
                .is_some_and(|alive| alive.keys.iter().any(|(k, _)| (k as u64) == combat));
            if whole {
                last_seen = s_last;
                break;
            }
            if !alive_at_probe || scan_hi >= s_last {
                break;
            }
            scan_hi = s_last;
        }
        let close_bound = last_seen.saturating_add(1).min(s_last);
        for interval in &mut intervals {
            interval.1 = interval.1.max(close_bound).min(s_last);
        }
    }

    if need_edges_scan && max_result_only >= stretch.first {
        let lit_start = lit
            .iter()
            .filter(|&&(f, l, r)| r == stretch.run && f <= max_result_only && l >= max_result_only)
            .map(|&(f, _, _)| f)
            .next()
            .unwrap_or(stretch.first);
        if lit_start < max_result_only {
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let e_alive = batch.alive(&at(lit_start), TableId::from(RecordedTable::LandCombatEdges), recording::Keys::All);
            let e_moves = batch.moves(&at(lit_start), &at(max_result_only), ColumnId { table: TableId::from(RecordedTable::LandCombatEdges), field: Field::Alive });
            let mut answers = batch.run(None);
            let mut edge_first: Option<i32> = None;
            if let Ok(alive) = answers.take(e_alive)
                && alive.keys.iter().any(|(k, _)| ((k >> 64) as u64) == combat)
            {
                edge_first = Some(lit_start);
            }
            if edge_first.is_none()
                && let Ok(Moves::Set(set)) = answers.take(e_moves)
            {
                for (h, k, _) in set {
                    if ((k >> 64) as u64) == combat {
                        edge_first = Some(edge_first.map_or(h, |prev| prev.min(h)));
                    }
                }
            }
            if let Some(ef) = edge_first {
                intervals.push((ef, max_result_only.min(s_last)));
            }
        }
    }

    intervals.sort_unstable();
    let mut merged: Vec<(i32, i32)> = Vec::new();
    for (f, l) in intervals {
        let f = f.max(stretch.first);
        let l = l.min(s_last);
        if f > l {
            continue;
        }
        if let Some(prev) = merged.last_mut()
            && f <= prev.1.saturating_add(1)
        {
            prev.1 = prev.1.max(l);
        } else {
            merged.push((f, l));
        }
    }
    Ok(merged)
}

pub fn page(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    registration: Registration,
    instance: &Instance,
    facts: &Facts,
    hour: i32,
    ask: &Ask,
) -> Result<Page, Refusal> {
    let head = line.stretches.first().map_or(hour, |s| s.first);
    let (all_gaps, lit) = collect_gaps(reader, line, generation, head, hour)?;

    let link_reg = catalogue::dataset(battle_link::BATTLE_LINKS.name)
        .ok_or_else(|| refused(NOT_ASSEMBLED, "land.battle-links is not registered".to_owned()))?;
    let link_decl = decl_of(battle_link::BATTLE_LINKS.name)
        .ok_or_else(|| refused(NOT_ASSEMBLED, "land.battle-links has no form declaration".to_owned()))?;
    let link_params = battle_link::BATTLE_LINKS
        .params([])
        .map_err(|why| refused(NOT_ASSEMBLED, format!("land.battle-links params: {why}")))?;
    let link_inst = battle_link::BATTLE_LINKS.instance(link_params);
    let link_form = log_form(reader, link_decl, link_reg, &link_inst, facts)?;

    let combat_filter = ask.filter.as_ref().and_then(|f| {
        (f.column == land_battle::COL_COMBAT as u8 && f.values().len() == 1).then(|| f.values()[0])
    });

    if let Some(combat) = combat_filter
        && ask.sift.is_plain()
    {
        let link_ask = Ask {
            offset: 0,
            limit: u32::MAX,
            filter: Some(Filter::one(battle_link::COL_COMBAT as u8, combat)),
            sift: Default::default(),
        };
        let link_cursor = page_with_cursor_shallow(reader, line, generation, &link_form, hour, &link_ask, None, false)?;
        let link_rows = link_cursor.page.rows;
        if link_rows.is_empty() {
            let gaps = all_gaps;
            let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
            return Ok(Page { hour, ask: ask.clone(), total: 0, bounded: !gaps.is_empty(), rows: Vec::new(), gaps, light, cost: Cost::default() });
        }

        let mut by_stretch: BTreeMap<usize, Vec<&Occurrence>> = BTreeMap::new();
        for row in &link_rows {
            if let Some(si) = line.stretches.iter().position(|s| s.first <= row.occurrence.born && row.occurrence.born <= s.last) {
                by_stretch.entry(si).or_default().push(&row.occurrence);
            }
        }

        let mut replayed: Vec<Occurrence> = Vec::new();
        for (si, occs_in_s) in by_stretch {
            let stretch = &line.stretches[si];
            let spans = combat_span_in_stretch(reader, line, generation, stretch, hour, &lit, combat, &occs_in_s)?;
            for (f, l) in spans {
                replayed.extend(replay_combat_span(reader, line, generation, registration, instance, facts, combat, f, l)?);
            }
        }
        replayed.sort_by_key(|occ| (occ.born, occ.id));
        let total = replayed.len() as u64;
        let ordered: Vec<Row> = replayed
            .into_iter()
            .enumerate()
            .rev()
            .skip(usize::try_from(ask.offset).unwrap_or(usize::MAX))
            .take(usize::try_from(ask.limit).unwrap_or(usize::MAX))
            .map(|(pos, occurrence)| Row { position: pos as u64, occurrence })
            .collect();
        let reaches_head = total.saturating_sub(ask.offset) <= u64::from(ask.limit);
        let from = if reaches_head { head } else { ordered.last().map_or(hour, |r| r.occurrence.born) };
        let mut gaps = all_gaps;
        gaps.retain(|run| run.last >= from);
        let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
        return Ok(Page { hour, ask: ask.clone(), total, bounded: !gaps.is_empty(), rows: ordered, gaps, light, cost: Cost::default() });
    }

    if ask.filter.is_none() && ask.sift.is_plain() {
        let link_cursor = page_with_cursor_shallow(reader, line, generation, &link_form, hour, ask, None, false)?;
        let total = link_cursor.page.total;
        let link_rows = link_cursor.page.rows;
        if link_rows.is_empty() {
            let gaps = all_gaps;
            let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
            return Ok(Page { hour, ask: ask.clone(), total, bounded: !gaps.is_empty(), rows: Vec::new(), gaps, light, cost: Cost::default() });
        }
        let mut wanted_keys: HashSet<(i32, String)> = HashSet::new();
        let mut combats_by_stretch: BTreeMap<(usize, u64), Vec<&Occurrence>> = BTreeMap::new();
        for row in &link_rows {
            if let Some(key_str) = row.occurrence.cells.get(battle_link::COL_KEY).and_then(ShownCell::key).map(|k| k.as_str())
                && let Some((combat, _, _)) = parse_battle_key(key_str)
                && let Some(si) = line.stretches.iter().position(|s| s.first <= row.occurrence.born && row.occurrence.born <= s.last)
            {
                wanted_keys.insert((row.occurrence.born, key_str.to_owned()));
                combats_by_stretch.entry((si, combat)).or_default().push(&row.occurrence);
            }
        }
        let jobs: Vec<(usize, u64, Vec<(i32, i32)>)> = {
            let mut out = Vec::with_capacity(combats_by_stretch.len());
            for ((si, combat), occs_in_s) in combats_by_stretch {
                let stretch = &line.stretches[si];
                let spans = combat_span_in_stretch(reader, line, generation, stretch, hour, &lit, combat, &occs_in_s)?;
                out.push((si, combat, spans));
            }
            out
        };
        let results: Vec<Result<Vec<Occurrence>, Refusal>> = reader.spread(jobs, |(_, combat, spans)| {
            let mut local = Vec::new();
            for (f, l) in spans {
                local.extend(replay_combat_span(reader, line, generation, registration, instance, facts, combat, f, l)?);
            }
            Ok(local)
        });
        let mut by_key: HashMap<(i32, String), Occurrence> = HashMap::new();
        for res in results {
            for occ in res? {
                if let Some(key_str) = occ.cells.get(land_battle::COL_KEY).and_then(ShownCell::key).map(|k| k.as_str()) {
                    let k = (occ.born, key_str.to_owned());
                    if wanted_keys.contains(&k) {
                        by_key.insert(k, occ);
                    }
                }
            }
        }
        let mut rows = Vec::with_capacity(link_rows.len());
        for link_row in link_rows {
            if let Some(key_str) = link_row.occurrence.cells.get(battle_link::COL_KEY).and_then(ShownCell::key).map(|k| k.as_str())
                && let Some(occ) = by_key.remove(&(link_row.occurrence.born, key_str.to_owned()))
            {
                rows.push(Row { position: link_row.position, occurrence: occ });
            }
        }
        let reaches_head = total.saturating_sub(ask.offset) <= u64::from(ask.limit);
        let from = if reaches_head { head } else { rows.last().map_or(hour, |r| r.occurrence.born) };
        let mut gaps = all_gaps;
        gaps.retain(|run| run.last >= from);
        let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
        return Ok(Page { hour, ask: ask.clone(), total, bounded: !gaps.is_empty(), rows, gaps, light, cost: Cost::default() });
    }

    let _ = BTreeSet::<u64>::new();
    Err(refused(NOT_ASSEMBLED, "land.battle-details supports combat-filtered and unfiltered pages".to_owned()))
}
