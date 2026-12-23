//! What the Rust readers of the world make of a recorded run of the game: clock, provinces, states, buildings, weather, supply,
//! theatres, threat, raids and modifiers.
//! usage: world GAME_EXE TRACE CAPTURES SEEDS RATE SHORT OUT
//! OUT gets one line for each row, hour by hour, for the first CAPTURES hours that were read whole. Then all of it is read
//! again SEEDS times from the last hour's memory with one word in RATE changed or taken away.
//! With SHORT 1 a line stands for 32 rows and holds a sum of them.
//! Standard error names every read that the trace cannot answer: in which hour from 0, where, and how many bytes.
//! `mod pages` and `mod trace` are those of the crate trace-replay.
mod pages;
mod trace;

use engine_native::{
    acclimatization_category, cbuilding, ccountry, ccountry_raid_status, ccountry_supply_system as supply, cdynamic_modifier, cdynamic_modifier_container,
    cfaction_theater_manager, cgame_date, cgame_state, cmodifier, corders_group, cprovince, craid_target, cstate, cstrategic_air, cstrategic_region,
    cstrategic_resource_pool, cterrain_database, ctheatre, cweather_manager, cworld_threat, dynamic_modifier_entry, modifier_accumulator as accumulator,
    modifier_definition as definition, raid_database,
};
use engine_native_memory::{Memory, memory::{RecordLayout, RecordSources}, country_identity::Country, cpdx_array::Array, modifier_cache::Value, read, walk::{Buffer, Outcome}};
use engine_native_parts::{cair_group, cair_theatre, ccontroller_area, cstatic_modifier, ctheater_group};
use engine_trace::format::Kind;
use std::{collections::HashMap, error::Error, io::Write as _};
use trace::{MORE, Reader, Replayed};

/// One value of a line. Nothing is `-`, a refusal `!why`, bytes are `x` and hexadecimal digits.
trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { use std::fmt::Write as _; let _ = write!(out, " {self}"); } })* } }
whole!(u8, u16, i16, u32, i32, u64, i64, usize);
impl Put for bool { fn put(&self, out: &mut String) { u8::from(*self).put(out) } }
impl<T: Put> Put for Option<T> { fn put(&self, out: &mut String) { match self { Some(value) => value.put(out), None => out.push_str(" -") } } }
impl<T: Put> Put for Result<T, &'static str> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(why) => { out.push_str(" !"); out.push_str(why) } } } }
impl<T: Put, const N: usize> Put for [T; N] { fn put(&self, out: &mut String) { self.iter().for_each(|value| value.put(out)) } }
impl<A: Put, B: Put> Put for (A, B) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out) } }
impl<A: Put, B: Put, C: Put> Put for (A, B, C) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out); self.2.put(out) } }
struct Text<'a>(&'a [u8]);
impl Put for Text<'_> { fn put(&self, out: &mut String) { use std::fmt::Write as _; out.push_str(" x"); for byte in self.0 { let _ = write!(out, "{byte:02x}"); } } }
struct Every<'a, T>(&'a [T]);
impl<T: Put> Put for Every<'_, T> { fn put(&self, out: &mut String) { self.0.len().put(out); out.push_str(" ["); self.0.iter().for_each(|value| value.put(out)); out.push_str(" ]") } }
impl Put for Array { fn put(&self, out: &mut String) { self.data.put(out); self.count.put(out) } }
impl Put for Country { fn put(&self, out: &mut String) { self.pointer.put(out); self.canonical_slot.put(out); self.id.put(out) } }
impl Put for Value { fn put(&self, out: &mut String) { self.raw.put(out); self.present.put(out) } }
impl Put for Outcome {
    fn put(&self, out: &mut String) {
        match self {
            Outcome::Rows { len } => len.put(out),
            Outcome::Truncated { len, unread_rows } => { len.put(out); out.push_str(" without"); unread_rows.put(out) }
            Outcome::Unavailable { reason } => { out.push_str(" !"); out.push_str(reason) }
        }
    }
}
macro_rules! line { ($out:expr, $tag:expr $(, $value:expr)* $(,)?) => {{ $out.push_str($tag); $($value.put($out);)* $out.push('\n'); }} }

fn count_of(outcome: Outcome) -> usize { match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 } }
fn done(result: Result<(), &'static str>) -> Result<u8, &'static str> { result.map(|()| 0) }

// ---- memory with damage ----

/// The memory of `inner` in which some words have changed or are gone, always the same ones for a seed.
struct Damaged<'a> { inner: &'a Replayed, seed: u64, rate: u64 }

fn mixed(word: u64, seed: u64) -> u64 {
    let mut h = word ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

impl Memory for Damaged<'_> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let (from, end) = (address as u64, (address as u64).wrapping_add(to.len() as u64));
        if end < from { return false }
        if self.seed == 0 { return self.asked(address, to) }
        let mut changes = Vec::new();
        for word in from / 8..=(end - 1) / 8 {
            let h = mixed(word, self.seed);
            if h % self.rate != 0 { continue }
            let (keep, set) = match (h >> 32) % 8 {
                0 | 1 => return false,
                2 => (0, 0),
                3 => (u64::MAX, 1 << ((h >> 40) % 64)),
                4 => (0, (h >> 40) & 0xff),
                5 => (0xffff_ffff, 0),
                6 => (u64::MAX, 1 << ((h >> 40) % 4 * 8)),
                _ => (!0xffff_ffff, 0xffff_ffff),
            };
            changes.push((word, keep, set));
        }
        if !self.inner.copy(address, to) { return false }
        for (word, keep, set) in changes {
            for (at, byte) in to.iter_mut().enumerate() {
                let place = from + at as u64;
                if place / 8 == word { let shift = place % 8 * 8; *byte = *byte & (keep >> shift) as u8 ^ (set >> shift) as u8; }
            }
        }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}

    /// As the readers of the game do it. When a field is missing, the undamaged trace is also asked for the rows behind it, because
    /// the Blood readers go on with those: what the trace lacks there has to be known as well.
    fn copy_records(&self, sources: RecordSources<'_>, layout: &RecordLayout<'_>, to: &mut [u8]) -> usize {
        let Some(count) = layout.count(sources, to.len()) else { return 0 };
        if count == 0 { return 0 }
        let place = |row, offset| sources.pointer(row).filter(|&at| at != 0).and_then(|at| at.checked_add(offset));
        let mut done = 0;
        for row in 0..sources.len() {
            for field in layout.fields() {
                let start = row * layout.stride() + field.destination_offset;
                if field.len != 0 && !place(row, field.source_offset).is_some_and(|at| self.copy(at, &mut to[start..start + field.len])) {
                    if self.seed == 0 { self.ask(sources, layout, row) }
                    return done;
                }
                done += 1;
            }
        }
        done
    }
}

impl Damaged<'_> {
    /// A read of the trace. When it fails, each byte is asked for as well, so that the Blood side knows which of them are missing:
    /// it may take in several reads what one read takes here.
    fn asked(&self, address: usize, to: &mut [u8]) -> bool {
        let is_there = self.inner.copy(address, to);
        if !is_there && to.len() <= 4_096 { for at in 0..to.len() { self.inner.copy(address.wrapping_add(at), &mut [0]); } }
        is_there
    }
    fn ask(&self, sources: RecordSources<'_>, layout: &RecordLayout<'_>, from: usize) {
        let rows: Vec<usize> = match sources {
            RecordSources::Strided { base, stride, count } => (from..count.max(from + 1_024)).filter_map(|row| row.checked_mul(stride)?.checked_add(base)).collect(),
            _ => (from..sources.len()).filter_map(|row| sources.pointer(row)).collect(),
        };
        for at in rows {
            for field in layout.fields() { if at != 0 && let Some(at) = at.checked_add(field.source_offset) { self.asked(at, &mut vec![0; field.len]); } }
        }
    }
}

// ---- what is kept between hours ----

struct Kept {
    provinces: cprovince::Capture,
    places: Vec<cprovince::buildings::Location>,
    infrastructure: cstate::infrastructure_map::Cache,
    held: Vec<(u32, cstate::infrastructure_map::Held, cstate::infrastructure_map::Proof)>,
    inputs: cstate::building_inputs::Keys,
    named: (Vec<cstate::Row>, Vec<u8>),
    key: definition::NamedKey,
    memo: definition::DefinitionMemo,
    arena: accumulator::SnapshotArena,
    globals: Option<cstate::Globals>,
    hours: u64,
}

fn hour<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    clock(memory, base, state, out);
    threat(memory, base, state, out);
    weather(memory, base, state, out);
    let provinces = provinces(memory, base, state, kept, out);
    movement(memory, base, state, &provinces, out);
    buildings(memory, base, state, kept, out);
    states(memory, base, state, kept, out);
    systems(memory, base, state, out);
    theatres(memory, base, state, out);
    definitions(memory, base, kept, out);
    modifiers(memory, base, state, kept, out);
    raids(memory, base, state, out);
    small(memory, base, state, &provinces, out);
    kept.hours += 1;
}

fn countries<M: Memory>(memory: &M, base: usize, state: usize) -> Vec<Country> {
    let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return Vec::new() };
    (1..reader.count()).filter_map(|slot| reader.at(slot).ok().flatten()).collect()
}

// ---- clock, players and threat ----

fn clock<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    line!(out, "sites", done(cgame_state::clock_sites(base)));
    line!(out, "transfer", cgame_state::state_transfer_done(memory, base));
    match cgame_state::read_clock(memory, base) {
        None => line!(out, "clock", None::<u8>),
        Some(c) => line!(out, "clock", c.game_state, c.hour, c.start, c.play_time, c.play_session_started_at, c.seed, Text(c.campaign_id.as_bytes()), c.speed, c.tick_busy),
    }
    match cgame_state::read_country_registry_size(memory, base) {
        None => line!(out, "registry", None::<u8>),
        Some(size) => line!(out, "registry", size.countries, size.links, size.tags, size.slots()),
    }
    line!(out, "regions", cgame_state::read_strategic_region_count(memory, base));
    line!(out, "local", cgame_state::local_player(memory, state));
    line!(out, "date", cgame_date::read_raw(memory, base, state + cgame_state::START_DATE), cgame_date::read_raw(memory, base, state + cgame_state::START_DATE - 8), cgame_date::read_raw(memory, base, state));
    match cgame_state::AiControl::read(memory, state) {
        Err(why) => line!(out, "control", Err::<u8, _>(why)),
        Ok(mut control) => {
            let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return };
            for country in countries(memory, base, state) { line!(out, "control", country.id, control.autonomous(memory, base, &reader, country.id, country.canonical_slot)) }
            line!(out, "control", control.autonomous(memory, base, &reader, 0, 0), control.autonomous(memory, base, &reader, 70_000, 9_000));
        }
    }
}

fn threat<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let reader = match cworld_threat::Reader::new(memory, base, state) { Ok(reader) => reader, Err(why) => { line!(out, "threat", Err::<u8, _>(why)); return } };
    let mut row = [cworld_threat::ManagerRow::default()];
    reader.manager(&mut row);
    line!(out, "threat", row[0].total_raw, row[0].source_count, row[0].country_aggregate_count, reader.counts());
    let (mut rows, mut reasons) = (Vec::new(), Vec::new());
    let walk = reader.sources(memory, base, &mut rows, &mut reasons);
    line!(out, "threats", walk.outcome, walk.bytes_len, walk.required_bytes);
    for r in &rows[..count_of(walk.outcome)] {
        line!(out, "threat source", r.ordinal, r.country, r.second_country, r.current_raw, r.final_raw, r.daily_raw, r.date, Text(&reasons[r.reason_start..r.reason_start + r.reason_len]));
    }
    let mut rows = vec![cworld_threat::AggregateRow::default(); reader.counts()[1]];
    let outcome = reader.aggregates(memory, &mut rows);
    line!(out, "aggregates", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "aggregate", r.country_slot, r.total_raw) }
}

// ---- weather ----

fn weather<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    use cweather_manager::{province_weather, region_weather};
    line!(out, "grid size", cweather_manager::display_grid_size(memory, base));
    let reader = match cweather_manager::Reader::new(memory, base, state) { Ok(reader) => reader, Err(why) => { line!(out, "weather", Err::<u8, _>(why)); return } };
    line!(out, "weather", reader.max_snow(), reader.temperature_words(), reader.suspend_flags(), reader.daylight_direction(), reader.daylight_feather());
    line!(out, "weather lists", reader.region_count(), reader.province_count(), reader.display_arrays(), reader.province_clocks());
    let mut rows = vec![region_weather::Row::default(); reader.region_count().unwrap_or(0)];
    let outcome = reader.regions(&mut rows);
    line!(out, "region weather", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "region", r.id, r.max_snow, r.light_rain, r.heavy_rain, r.snow, r.blizzard, r.sandstorm, r.arctic_water) }
    let mut rows = vec![province_weather::Row::default(); reader.province_count().unwrap_or(0)];
    let outcome = reader.provinces(&mut rows);
    line!(out, "province weather", outcome);
    for r in &rows[..count_of(outcome)] {
        line!(out, "province", r.id, r.snow, r.permanent_snow, r.display_snow, r.display_mud, r.raw_mud, r.temperature, r.drift, r.staged_temperature, r.working_drift, r.local_hour, r.night_factor);
    }
    for id in [-1, 0, 1, 2, 17, 60, 100, 200, 5_000] {
        let record = reader.movement_record(id, true);
        line!(out, "region record", id, record);
        for count in [0, 1, 7, 40] { line!(out, "custom sea", reader.custom_sea(id, count).as_ref().map(|values| Every(values)).map_err(|why| *why)) }
    }
    let table = engine_sites::at(base, cstatic_modifier::VTABLE_RVA).unwrap_or(1);
    for id in (0..14_000).step_by(37).chain([-1, 100_000]) {
        let record = reader.movement_record(id, false);
        line!(out, "record", id, record);
        let Ok(record) = record else { continue };
        if record == 0 { continue }
        let list = read::<[u8; 16]>(memory, record + province_weather::STATIC_MODIFIERS).and_then(province_weather::static_modifier_list);
        line!(out, "statics", list);
        let Some(list) = list else { continue };
        let mut bytes = Vec::new();
        let given = province_weather::read_static_modifiers(memory, list, table, &mut bytes);
        if given.is_err() { bytes.clear() }
        line!(out, "static", done(given), Text(&bytes));
        let mut entries = Vec::new();
        let heard = accumulator::entries_at(memory, record + province_weather::MODIFIERS, &mut |key, value| entries.push((key, value)));
        if heard.is_err() { entries.clear() }
        line!(out, "weather entries", done(heard), Every(&entries));
    }
    match reader.display_grid() {
        Err(why) => line!(out, "grid", Err::<u8, _>(why)),
        Ok(grid) => {
            line!(out, "grid", grid.size, grid.refresh_interval, grid.refresh_identity, grid.edge_bytes());
            let mut edges = vec![0; grid.edge_bytes().unwrap_or(0)];
            let given = grid.read_edges(memory, &mut edges);
            if given.is_err() { edges.clear() }
            line!(out, "edges", done(given), Text(&edges));
        }
    }
}

// ---- provinces ----

fn province_rows(out: &mut String, tag: &str, capture: &cprovince::Capture, outcome: Outcome) {
    line!(out, tag, outcome, capture.conflict_walk.outcome, capture.conflict_walk.groups_len);
    let len = count_of(outcome);
    for (r, areas) in capture.rows[..len].iter().zip(&capture.areas) {
        line!(out, tag, r.id, r.state, r.owner, r.controller, r.victory_points, r.fort_positive, r.move_gate, r.port_sea, r.fort_bunker, r.controller_area, r.owner_area, r.area_node,
            areas.province, areas.definition, areas.controller, areas.owner);
    }
    for r in &capture.conflicts[..count_of(capture.conflict_walk.outcome)] { line!(out, "conflict", r.province, Every(&capture.groups[r.groups_start..r.groups_start + r.groups_len])) }
}
fn area_rows(out: &mut String, nodes: &cprovince::controller_areas::Output) {
    for node in &nodes.nodes { line!(out, "area", node.label, node.first_land, nodes.neighbours(node).map(Every)) }
}

/// Answers the provinces that were read: where each lies, its number and its state.
fn provinces<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) -> Vec<(usize, u32, u32)> {
    use cprovince::{carry, controller_areas};
    let mut fresh = cprovince::Capture::default();
    let outcome = fresh.walk(memory, base, state);
    province_rows(out, "fresh", &fresh, outcome);
    let found: Vec<_> = fresh.rows[..count_of(outcome)].iter().zip(&fresh.areas).map(|(row, areas)| (areas.province, row.id, row.state)).collect();
    if matches!(outcome, Outcome::Rows { .. }) {
        let mut store = controller_areas::Store::new();
        let (mut nodes, mut rows, areas) = (controller_areas::Output::default(), fresh.rows.clone(), fresh.areas.clone());
        let counts = store.capture(memory, base, &mut rows, &areas, &mut nodes, None);
        line!(out, "areas", counts.map(|c| [u64::from(c.full), u64::from(c.quiet), c.changed, c.read, c.carried]));
        if counts.is_ok() {
            area_rows(out, &nodes);
            for r in &rows { line!(out, "place", r.id, r.controller_area, r.owner_area, r.area_node) }
        }
    }

    // The same provinces taken over from the hour before. Every third hour nothing stands, and some hours nothing is marked.
    let hours = kept.hours;
    let take = Some([hours / 3, 5]);
    let capture = &mut kept.provinces;
    {
        let store = capture.province_store.get_or_insert_with(|| Box::new(carry::RowStore::new()));
        let marked = |id: &u32| hours % 3 != 2 && u64::from(*id) % 97 == hours % 97;
        let (marks, state_marks) = store.marks_mut();
        *marks = (1..14_000).filter(marked).collect();
        *state_marks = (1..900).filter(marked).collect();
        let (modifier_marks, modifier_take) = store.modifier_marks_mut();
        *modifier_marks = (1..14_000).filter(|id| hours % 2 == 0 && id % 53 == 1).collect();
        *modifier_take = (hours % 5 != 4).then_some(hours / 5);
        store.set_building_take(Some(hours / 4));
    }
    let outcome = capture.walk_carrying(memory, base, state, take);
    province_rows(out, "kept", capture, outcome);
    let store = capture.province_store.as_deref().unwrap();
    let c = store.counts();
    line!(out, "kept counts", store.holds(), c.carried, c.read, c.refreshed, c.quiet, c.full, capture.carried_rows());
    let refreshed = capture.refresh_carried_areas(memory, &|id| id % 5 == 0);
    line!(out, "refreshed", done(refreshed));
    if matches!(outcome, Outcome::Rows { .. }) && refreshed.is_ok() {
        for (r, areas) in capture.rows.iter().zip(&capture.areas) { line!(out, "refreshed", r.id, areas.province, areas.definition, areas.controller, areas.owner) }
        let (rows, areas) = (&mut capture.rows, &capture.areas);
        let store = capture.area_store.get_or_insert_with(|| Box::new(controller_areas::Store::new()));
        *store.marks() = (1..14_000).filter(|id| hours % 3 != 2 && u64::from(*id) % 501 == hours % 501).collect();
        line!(out, "quietly", store.carries_quietly(take, rows.len()));
        let mut scope = Vec::new();
        // A refusal and a no both mean that every area is read.
        let may = store.repointable(memory, rows, &mut scope) == Ok(true);
        line!(out, "repointable", may.then_some(Every(&scope)));
        let counts = store.capture(memory, base, rows, areas, &mut capture.area_nodes, take);
        line!(out, "kept areas", counts.map(|c| [u64::from(c.full), u64::from(c.quiet), c.changed, c.read, c.carried]));
        if counts.is_ok() {
            area_rows(out, &capture.area_nodes);
            for r in rows { line!(out, "kept place", r.id, r.controller_area, r.owner_area, r.area_node) }
        } else { store.forget() }
    }

    let (mut rows, mut bytes) = (Vec::new(), Vec::new());
    let names = cprovince::walk_names(memory, base, state, &mut rows, &mut bytes);
    line!(out, "names", names.outcome, matches!(names.outcome, Outcome::Rows { .. }).then_some((names.bytes_len, names.required_bytes)));
    for r in &rows[..count_of(names.outcome)] { line!(out, "name", r.province, Text(&bytes[r.start..r.start + r.len])) }

    let listed: Vec<u32> = (1..3_000).step_by(3).collect();
    for way in 0..3 {
        let (mut rows, mut handles, mut heard) = (Vec::new(), Vec::new(), Vec::new());
        let land = |province: u32, handle: u64| { heard.push((province, handle)); if way == 2 && heard.len() == 400 { Err("heard enough") } else { Ok(()) } };
        let walk = match way {
            0 => cprovince::walk_unit_order_with_land(memory, base, state, &mut rows, &mut handles, land),
            1 => cprovince::walk_unit_order_listed(memory, base, state, &listed, &mut rows, &mut handles, |_| None, land),
            _ => cprovince::walk_unit_order_with_known(memory, base, state, &mut rows, &mut handles, |unit| {
                let field = |offset| (unit % 64 == 0).then(|| read::<u64>(memory, unit + offset)).flatten();
                Some(cprovince::KnownUnit { handle: field(engine_native::cunit::HANDLE)?, location: field(engine_native::cunit::LOCATION)? as usize })
            }, land),
        };
        line!(out, "order", way, walk.outcome, matches!(walk.outcome, Outcome::Rows { .. }).then_some((walk.len, walk.required)));
        for r in &rows[..count_of(walk.outcome)] { line!(out, "order", r.province, Every(&handles[r.mixed[0]..r.mixed[0] + r.mixed[1]]), Every(&handles[r.naval[0]..r.naval[0] + r.naval[1]])) }
        if matches!(walk.outcome, Outcome::Rows { .. }) { for (province, handle) in &heard { line!(out, "heard", province, handle) } }
        let (mut rows, mut handles, mut kinds) = (Vec::new(), Vec::new(), Vec::new());
        let walk = cprovince::walk_direct_combats(memory, base, state, &mut rows, &mut handles, &mut kinds, (way == 1).then_some(&listed[..]));
        line!(out, "combats", walk.outcome, walk.required);
        for r in &rows[..count_of(walk.outcome)] {
            let span = r.combats[0]..r.combats[0] + r.combats[1];
            line!(out, "combats", r.province, Every(&handles[span.clone()]), Every(&kinds[span]));
        }
    }
    let header = cprovince::unit_order_header(memory, state);
    line!(out, "order header", header.as_ref().map(|header| Text(header)));
    if let Some(header) = header {
        let mut slots = Vec::new();
        let given = cprovince::unit_order_slots(memory, header, &mut slots);
        if given.is_err() { slots.clear() }
        line!(out, "order slots", done(given), Every(&slots));
    }
    line!(out, "invasion", cprovince::invasion_provinces(memory, state));
    found
}

impl Put for cprovince::MovementProvince {
    fn put(&self, out: &mut String) { self.state.put(out); self.controller.put(out); self.controller_area.put(out); self.strategic_region.put(out); self.terrain_flags.put(out); self.land().put(out) }
}

fn movement<M: Memory>(memory: &M, base: usize, state: usize, provinces: &[(usize, u32, u32)], out: &mut String) {
    match cprovince::definition::read_movement_census(memory, base) {
        Err(why) => line!(out, "census", Err::<u8, _>(why)),
        Ok(census) => {
            line!(out, "census", census.records, census.provinces.len());
            for province in &census.provinces {
                match province {
                    Err(why) => line!(out, "definition", Err::<u8, _>(*why)),
                    Ok(d) => {
                        let near: Vec<_> = d.neighbours.iter().map(|n| ((n.id, u32::from(n.crossing_kind), u32::from(n.flag)), n.distance, n.crossing)).collect();
                        line!(out, "definition", d.terrain_flags, d.terrain_index, Every(&near));
                    }
                }
            }
        }
    }
    let Ok(list) = cprovince::invasion_provinces(memory, state) else { return };
    let ids: Vec<u32> = (0..700).chain((700..14_100).step_by(13)).chain([3_000_000_000, 5, 5]).collect();
    cprovince::movement_provinces(memory, base, list, &ids, |id, row| line!(out, "moving", id, row));
    cprovince::movement_provinces_with_pointers(memory, base, list, &ids[..200], |id, pointer, row| line!(out, "moving at", id, pointer, row));
    let mut pointers: Vec<usize> = provinces.iter().step_by(5).map(|p| p.0).collect();
    pointers.extend([0, 1, base]);
    let mut controllers = vec![Ok(7); pointers.len()];
    cprovince::movement_province_controllers_only(memory, &pointers, &mut controllers);
    let mut areas = vec![Ok(7); pointers.len()];
    cprovince::movement_province_controller_areas(memory, &pointers, &mut areas);
    for ((pointer, controller), area) in pointers.iter().zip(controllers).zip(areas) { line!(out, "controlled", *pointer, controller, area) }

    let mut batch = cprovince::IdentityBatch::default();
    for some in pointers.chunks(64).take(6).chain([&pointers[pointers.len() - 3..]]) {
        batch.capture(memory, base, list, some, |id| id % 3 != 0);
        for pointer in some {
            let found = batch.identity(*pointer);
            line!(out, "identity", *pointer, found, found.and_then(|(_, id)| batch.slot(id)));
        }
    }
    for hold in [None, Some(1), Some(1), Some(2)] {
        let mut packet = cprovince::GeometryPacket::vacant();
        line!(out, "geometry", done(packet.ready()));
        for _ in 0..2 {
            if let Some(world) = hold { packet.hold_identities(world) }
            line!(out, "geometry", done(packet.begin(memory, base, state)), done(packet.ready()), packet.province_count());
            for from in (1..14_000).step_by(211) { for to in [from + 1, from + 2, from, 0, 90_000] { line!(out, "crossing", from, to, packet.acquire_crossing(memory, from, to)) } }
        }
    }
    let mut packet = cprovince::GeometryPacket::vacant();
    let _ = packet.begin(memory, base, state);
    let Ok(census) = cprovince::definition::read_movement_census(memory, base) else { return };
    for (from, province) in census.provinces.iter().enumerate().step_by(23) {
        let Ok(province) = province else { continue };
        for near in &province.neighbours { line!(out, "crossing near", from, near.id, packet.acquire_crossing(memory, from as u32, near.id)) }
    }
}

// ---- buildings ----

fn building(out: &mut String, tag: &str, r: &cbuilding::Row) { line!(out, tag, r.location, r.building_type, r.ordinal, r.status_flags, r.country, r.level, r.healthy_level, r.partial_health, r.active) }

/// Takes over every fifth place, with rows that tell which place it was.
#[derive(Default)]
struct Some5 { places: Vec<cprovince::buildings::Location>, read: Vec<(usize, usize)> }
impl cprovince::buildings::Carry for Some5 {
    fn plan(&mut self, place: &cprovince::buildings::Location) -> (usize, bool) { self.places.push(*place); (self.places.len() - 1, self.places.len() % 5 == 0) }
    fn carry(&mut self, token: usize, output: &mut [cbuilding::Row]) { for (at, row) in output.iter_mut().enumerate() { *row = cbuilding::Row { location: token as u32, ordinal: at as u32, ..Default::default() } } }
    fn read(&mut self, token: usize, rows: &[cbuilding::Row]) { self.read.push((token, rows.len())) }
}

fn buildings<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    use cprovince::buildings as b;
    let (mut states, mut provinces) = (Vec::new(), Vec::new());
    let walk = b::walk(memory, base, state, &mut states, &mut provinces);
    line!(out, "buildings", walk.states, walk.provinces);
    for r in &states[..count_of(walk.states)] { building(out, "state building", r) }
    for r in &provinces[..count_of(walk.provinces)] { building(out, "province building", r) }
    let (mut states, mut provinces, mut carry) = (Vec::new(), Vec::new(), Some5::default());
    let walk = b::walk_carried(memory, base, state, &mut states, &mut provinces, &mut carry);
    line!(out, "carried buildings", walk.states, walk.provinces);
    for r in &states[..count_of(walk.states)] { building(out, "carried state", r) }
    for r in &provinces[..count_of(walk.provinces)] { building(out, "carried province", r) }
    for p in &carry.places { line!(out, "building place", p.province, p.status, Text(&p.header), p.buildings) }
    if matches!((walk.states, walk.provinces), (Outcome::Rows { .. }, Outcome::Rows { .. })) { carry.read.sort_unstable(); line!(out, "building reads", Every(&carry.read)) }
    line!(out, "building roots", b::roots(memory, state).map(|[a, b]| (Every(&a.map(u32::from)).0.len(), a.map(u32::from), b.map(u32::from))));
    let held = if matches!((walk.states, walk.provinces), (Outcome::Rows { .. }, Outcome::Rows { .. })) { std::mem::replace(&mut kept.places, carry.places) } else { std::mem::take(&mut kept.places) };
    for held in [&held[..], &held[..held.len().min(90)]] {
        let mut fresh = held.to_vec();
        let mut rows = Vec::new();
        let given = b::refresh(memory, base, held, &mut fresh, &mut rows);
        line!(out, "refreshed buildings", given);
        if given.is_err() { continue }
        for p in &fresh { line!(out, "refreshed place", p.province, p.status, Text(&p.header), p.buildings) }
        for r in &rows { building(out, "refreshed building", r) }
    }
    match b::Locations::new(memory, state) {
        Err(why) => line!(out, "locations", Err::<u8, _>(why)),
        Ok(locations) => {
            line!(out, "locations", 0u8);
            for status in kept.places.iter().step_by(41).map(|place| place.status).chain([0, 8, base]) {
                line!(out, "location", status, locations.resolve(memory, base, status).map(|(i, slot)| ((i.location, i.flags, i.country), slot)));
            }
        }
    }
}

// ---- states ----

fn state_row(out: &mut String, tag: &str, r: &cstate::Row, names: &[u8]) {
    let span = |span: cstate::NameSpan| names.get(span.start..span.start + span.len).map(Text);
    line!(out, tag, r.id, r.owner, r.controller, r.movement_infrastructure, r.manpower_available, r.manpower_locked, r.population, r.best_vp_index, r.category, r.single_controller, r.continent,
        r.infrastructure.map(|i| (i.building_type, i.level, i.maximum)), span(r.custom_name), span(r.owner_name), r.marked_owners.and_then(span));
}

fn states<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    use cstate::{building_inputs, infrastructure_map as map};
    let (mut rows, mut sources) = (Vec::new(), Vec::new());
    let census = cstate::walk_with(memory, base, state, &mut rows, |source| sources.push(source));
    line!(out, "states", census);
    rows.truncate(count_of(census));
    if !matches!(census, Outcome::Rows { .. }) { sources.clear() }
    for (row, source) in rows.iter().zip(&sources) { state_row(out, "state", row, &[]); line!(out, "state source", source.pointer, source.id, cstate::read_country_tags(memory, source.pointer)) }
    let header = cstate::header(memory, state);
    line!(out, "state header", header.as_ref().map(|header| Text(header)));
    if let Some(array) = header.and_then(|header| Array::from_header(header, 8)) {
        let mut slots = vec![0; (array.count as usize).saturating_sub(1)];
        let given = cstate::read_slots(memory, array, &mut slots);
        line!(out, "state slots", done(given), given.is_ok().then_some(Every(&slots)));
    }
    let mut pointers: Vec<usize> = sources.iter().map(|source| source.pointer).collect();
    let ids: Vec<u32> = sources.iter().map(|source| source.id).collect();
    let mut manpower = vec![cstate::Manpower::default(); pointers.len()];
    let given = cstate::read_manpower(memory, base, &pointers, &ids, &mut manpower);
    line!(out, "manpower", done(given));
    if given.is_ok() { for m in &manpower { line!(out, "manpower", m.available, m.locked, m.population, m.category, cstate::category_token(memory, base, m.category)) } }
    pointers.extend([0, 8, base]);
    let mut found = Vec::new();
    cstate::ids_and_controllers(memory, &pointers, &mut found);
    for (pointer, answer) in &found { line!(out, "controller", *pointer, *answer) }

    let outcome = cstate::read_movement_infrastructure(memory, base, state, census, &mut rows);
    line!(out, "infrastructure", outcome);
    if matches!(outcome, Outcome::Rows { .. }) { for r in &rows { line!(out, "infrastructure", r.id, r.movement_infrastructure) } }
    for r in &mut rows { r.movement_infrastructure = 9 }
    let outcome = cstate::read_movement_infrastructure_selected(memory, base, state, census, &mut rows, |at| at % 3 == 0);
    line!(out, "infrastructure of some", outcome);
    if matches!(outcome, Outcome::Rows { .. }) { for r in &rows { line!(out, "infrastructure", r.id, r.movement_infrastructure) } } else { for r in &mut rows { r.movement_infrastructure = 0 } }
    cstate::read_continents_selected(memory, base, state, census, &mut rows, |at| at % 4 == 1);
    for r in &rows { line!(out, "continent", r.id, r.continent) }
    cstate::read_continents(memory, base, state, census, &mut rows);
    map::snapshot(memory, base, state, census, &mut rows);

    // Names: once all of them, and once with every state but each seventh taken over from the hour before.
    let mut bytes = Vec::new();
    let scripted = |id: u32| (id % 2 == 0, id % 3 == 0);
    let walk = cstate::read_names_carried_scripted(memory, state, census, &mut rows, Buffer::Growing(&mut bytes), |_| None, scripted);
    line!(out, "state names", walk.outcome, walk.bytes_len);
    let named = matches!(walk.outcome, Outcome::Rows { .. });
    for r in &mut rows { if !named { (r.best_vp_index, r.single_controller, r.marked_owners) = (None, None, None); (r.custom_name, r.owner_name) = Default::default() } state_row(out, "whole state", r, &bytes) }
    let mut again = rows.clone();
    let mut carried_bytes = Vec::new();
    {
        let (held, held_bytes) = &kept.named;
        let text = |span: cstate::NameSpan| &held_bytes[span.start..span.start + span.len];
        let walk = cstate::read_names_carried_scripted(memory, state, census, &mut again, Buffer::Growing(&mut carried_bytes), |at| {
            let row = held.get(at).filter(|_| at % 7 != 0)?;
            Some(([text(row.custom_name), text(row.owner_name)], row.single_controller, row.best_vp_index, row.marked_owners.map(text)))
        }, scripted);
        line!(out, "kept names", walk.outcome, walk.bytes_len);
        if matches!(walk.outcome, Outcome::Rows { .. }) { for r in &again { state_row(out, "kept name", r, &carried_bytes) } }
    }
    if named { kept.named = (rows, bytes) }

    let mut flags = vec![cstate::FlagRow::default(); sources.len()];
    let outcome = cstate::read_flags(memory, base, state, &sources, census, &mut flags);
    line!(out, "flags", outcome);
    if matches!(outcome, Outcome::Rows { .. }) { for f in &flags { line!(out, "flag", f.state, f.demilitarized, f.border_conflict_active, Every(&f.border_conflict_countries)) } }

    let mut inputs = Vec::new();
    let outcome = building_inputs::walk(memory, base, state, &mut kept.inputs, &mut inputs);
    line!(out, "building inputs", outcome);
    for r in &inputs[..count_of(outcome)] { line!(out, "building input", r.state, r.owner, r.controller, r.extra_shared_slots, r.owner_state, r.owner_country, r.controller_state, r.controller_country, r.energy_factor) }

    let globals = cstate::globals(memory, base);
    line!(out, "globals", globals.is_some(), kept.globals.is_some() && globals == kept.globals);
    if kept.hours == 0 { kept.globals = globals }

    // Infrastructure, state by state, and whether what the hour before read still stands.
    let earlier = std::mem::take(&mut kept.held);
    match map::Hour::new(memory, base, state, &mut kept.infrastructure, kept.hours % 3 != 0) {
        Err(why) => line!(out, "map", Err::<u8, _>(why)),
        Ok(mut hour) => {
            line!(out, "map", hour.proves());
            for (id, held, proof) in &earlier {
                let category = kept.named.0.iter().find(|row| row.id == *id).map_or(0, |_| proof_category(memory, state, *id));
                let mut queues = [0; 34];
                let mut complete = [false];
                let queue = held.instance().and_then(|instance| { map::gather_queues(memory, &[instance], &mut queues, &mut complete); complete[0].then_some(queues) });
                line!(out, "map quiet", *id, held.instance(), queue.as_ref().map(|queue| Text(queue)), hour.quiet(held, proof, queue.as_ref(), category));
                let at = hour.state_of(*id);
                line!(out, "map again", at.and_then(|at| hour.carried(at, *held)).map(|proof| shown(&proof)));
            }
            for id in ids.iter().copied().chain([0, 1_000_000]) {
                let at = hour.state_of(id);
                line!(out, "map state", id, at);
                let Ok(at) = at else { continue };
                match hour.fresh(at) {
                    Err(why) => line!(out, "map fresh", Err::<u8, _>(why)),
                    Ok((held, proof)) => { line!(out, "map fresh", held.instance(), shown(&proof)); kept.held.push((id, held, proof)) }
                }
            }
        }
    }

    let keys = [0, 1, 2, 40, 77, 140, 300, 5_000];
    for (at, source) in sources.iter().enumerate().filter(|(at, _)| at % 6 == 0) {
        let owner = kept.named.0.get(at).map_or(1, |row| row.owner);
        for key in [keys[at % 8], keys[at / 6 % 8]] {
            line!(out, "moved", source.id, key, cstate::movement_modifier(memory, base, state, source.pointer, owner, key),
                cstate::movement_modifier_with(memory, base, state, source.pointer, owner, key, |at, key| if key == 1 { Err("not this one") } else { Ok(at as i64) }));
        }
        let links = Array::read(memory, state + cgame_state::COUNTRY_LINKS, 4);
        line!(out, "accumulator", cstate::country_modifier_accumulator(memory, state, source.pointer, owner), cstate::country_modifier_accumulator_with_links(memory, links, source.pointer, owner + 1),
            cstate::country_modifier_accumulator_with_links(memory, None, source.pointer, owner), cstate::country_modifier_accumulator(memory, state, source.pointer, 0));
        if let Some(header) = read::<[u8; 17]>(memory, source.pointer + cstate::COUNTRY_MODIFIERS) {
            line!(out, "accumulator by header", cstate::country_modifier_accumulator_with_canonical(memory, source.pointer, owner, header, |raw| if raw % 7 == 0 { Err("not this country") } else { Ok(raw) }));
        }
    }
}
fn shown(proof: &cstate::infrastructure_map::Proof) -> (u32, i32, i32) { let value = proof.value(); (value.building_type, value.level, value.maximum) }
/// Where the category of a state lies.
fn proof_category<M: Memory>(memory: &M, state: usize, id: u32) -> u64 {
    Array::read(memory, state + cgame_state::STATES, 8).and_then(|list| list.element(id, 8)).and_then(|at| read::<u64>(memory, at)).and_then(|at| read::<u64>(memory, (at as usize).checked_add(cstate::CATEGORY)?)).unwrap_or(0)
}

// ---- supply ----

fn systems<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let mut rows = Vec::new();
    let outcome = supply::walk_floating_harbor_deployments(memory, base, state, &mut rows);
    line!(out, "harbors", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "harbor", r.country, r.ordinal, r.province, r.status) }
    let mut rows = Vec::new();
    let outcome = supply::walk(memory, base, state, &mut rows);
    line!(out, "supply", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "node", r.owner, r.actor, r.node_index, r.map_entry_index, r.province, r.node_type, r.level) }
    for way in 0..2 {
        let (mut rows, mut entries, mut access, mut runs) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let walk = if way == 0 { supply::walk_trains(memory, base, state, &mut rows, &mut entries, &mut access, &mut runs) } else { supply::walk_trains_selected(memory, base, state, &mut rows, &mut entries, &mut access, &mut runs, &|id| id % 3 == 1) };
        line!(out, "trains", walk.outcome, walk.vehicle_failures, walk.required_trucks_withheld.map(|why| Err::<u8, _>(why)));
        for r in &rows[..count_of(walk.outcome)] {
            let own: Vec<_> = entries[r.entries_start..r.entries_start + r.entries_len].iter().map(|entry| (entry.variant, entry.count)).collect();
            line!(out, "train", r.country, r.node_count, r.access_count, r.allocated_trucks, r.required_trucks_raw, r.required_trains, Every(&own), Every(&runs[r.runs_start..r.runs_start + r.runs_len]),
                Text(&access[r.values_start..r.values_start + r.values_len]));
        }
    }
    line!(out, "supply root", supply::world::read_root(memory, base, state));
    match supply::world::Reader::new(memory, base, state) {
        Err(why) => line!(out, "systems", Err::<u8, _>(why)),
        Ok(reader) => {
            line!(out, "systems", reader.count());
            for slot in 0..reader.count() + 1 { line!(out, "system", slot, reader.country(slot), reader.at(slot).map(|found| found.map(|system| (system.pointer, system.country, system.companion)))) }
        }
    }
}

// ---- theatres ----

fn text<'a>(names: &'a [u8], start: usize, len: usize) -> Text<'a> { Text(&names[start..start + len]) }

fn theatres<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    for detailed in [true, false] {
        let (mut land, mut land_groups, mut land_members): (Vec<ctheatre::Row>, Vec<ctheater_group::Row>, Vec<ctheater_group::MemberRow>) = Default::default();
        let (mut air, mut air_groups, mut air_members): (Vec<cair_theatre::Row>, Vec<cair_group::Row>, Vec<cair_group::MemberRow>) = Default::default();
        let mut names = Vec::new();
        let walk = ctheatre::walk(memory, base, state, detailed, ctheatre::Buffers {
            land: &mut land, land_groups: &mut land_groups, land_members: &mut land_members, air: &mut air, air_groups: &mut air_groups, air_members: &mut air_members, names: &mut names,
        });
        line!(out, "theatres", walk.land, walk.land_groups, walk.land_members, walk.air, walk.air_groups, walk.air_members, walk.names_len, walk.names_required);
        for r in &land[..count_of(walk.land)] { line!(out, "theatre", r.id, r.owner, r.volunteers_theatre, r.ordinal) }
        for r in &land_groups[..count_of(walk.land_groups)] { line!(out, "theatre group", r.id, r.theatre, r.ordinal, r.priority, text(&names, r.name_start, r.name_len)) }
        for r in &land_members[..count_of(walk.land_members)] { line!(out, "theatre member", r.orders_group, r.theater_group, r.ordinal) }
        for r in &air[..count_of(walk.air)] { line!(out, "air theatre", r.id, r.owner, r.ordinal, text(&names, r.name_start, r.name_len)) }
        for r in &air_groups[..count_of(walk.air_groups)] { line!(out, "air group", r.id, r.theatre, r.ordinal, text(&names, r.name_start, r.name_len)) }
        for r in &air_members[..count_of(walk.air_members)] { line!(out, "air member", r.wing, r.group, r.ordinal) }

        let (mut areas, mut area_provinces, mut units): (Vec<ccontroller_area::Row>, _, _) = (Vec::new(), Vec::new(), Vec::new());
        let walk = ctheatre::walk_stationed(memory, base, state, ctheatre::StationedBuffers { areas_active: detailed, areas: &mut areas, area_provinces: &mut area_provinces, units: &mut units });
        line!(out, "stationed", walk.areas, walk.units, walk.provinces_len, walk.required_provinces);
        for r in &areas[..count_of(walk.areas)] { line!(out, "stationed area", r.theatre, r.ordinal, r.representative, Every(&area_provinces[r.provinces_start..r.provinces_start + r.provinces_len])) }
        for r in &units[..count_of(walk.units)] { line!(out, "stationed unit", r.theatre, r.ordinal, r.unit) }
    }
    let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return };
    let roots = [reader.reserved(), Err("no reserved country"), reader.at(1).and_then(|country| country.ok_or("no first country"))];
    for (at, root) in roots.into_iter().enumerate() {
        let (mut rows, mut heard) = (Vec::new(), 0);
        let walk = ctheatre::walk_reserved_land_headers_buffer(memory, base, root, Buffer::Growing(&mut rows), |_, _| { heard += 1; if at == 2 && heard == 2 { Err("heard enough") } else { Ok(()) } });
        line!(out, "reserved", walk.len, walk.native_count, heard);
        for r in &rows[..walk.len.unwrap_or(0)] { line!(out, "reserved", r.id, r.owner, r.volunteers_theatre, r.ordinal) }
    }
    let mut roots = Vec::new();
    let outcome = corders_group::walk_roots(memory, base, &mut roots);
    line!(out, "groups", outcome);
    for root in &roots[..count_of(outcome)] { line!(out, "membership", root.handle, ctheatre::read_orders_membership(memory, base, root).map(|m| (m.orders_group, m.theater_group))) }
    let mut memo = ctheatre::UnitTheatres::default();
    for country in countries(memory, base, state) {
        let list = Array::read(memory, country.pointer + ccountry::THEATRES, 8);
        let mut wanted = vec![0, 8];
        if let Some(list) = list { for at in 0..list.count.min(3) { wanted.push(read::<u64>(memory, list.data + at as usize * 8).unwrap_or(0) as usize) } }
        for theatre in wanted { line!(out, "unit theatre", country.id, ctheatre::unit_theatre(memory, base, country.pointer, theatre), memo.handle(memory, base, country.pointer, theatre)) }
    }
    let (mut rows, mut icons, mut names, mut members, mut regions, mut hidden) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = cfaction_theater_manager::walk(memory, base, state, cfaction_theater_manager::Storage { rows: &mut rows, icons: &mut icons, names: &mut names, countries: &mut members, regions: &mut regions, hidden: &mut hidden });
    line!(out, "faction theatres", walk.outcome);
    for r in &rows[..count_of(walk.outcome)] {
        line!(out, "faction theatre", r.faction, r.ordinal, text(&icons, r.icon_start, r.icon_len), text(&names, r.name_start, r.name_len), r.owner, r.commander, r.country_count,
            Every(&members[r.countries_start..r.countries_start + r.countries_len]), Every(&regions[r.regions_start..r.regions_start + r.regions_len]), Every(&hidden[r.hidden_start..r.hidden_start + r.hidden_len]));
    }
}

// ---- modifiers ----

/// The keys that the comparison asks for: some that are used, some that are not, and some that do not exist.
const KEYS: [u32; 12] = [0, 1, 2, 5, 40, 77, 140, 199, 300, 412, 777, 60_000];

fn definitions<M: Memory>(memory: &M, base: usize, kept: &mut Kept, out: &mut String) {
    line!(out, "table", definition::table(memory, base));
    let (mut rows, mut words) = (Vec::new(), Vec::new());
    let walk = definition::walk(memory, base, &mut rows, &mut words);
    line!(out, "modifiers", walk.outcome, walk.text_len, walk.text_required);
    let len = count_of(walk.outcome);
    for r in &rows[..len] {
        let span = |span: definition::Span| Text(&words[span.start..span.start + span.len]);
        line!(out, "modifier", r.index, r.token, span(r.name_key), span(r.postfix_key), span(r.argument), r.flags, r.category_mask, r.feature_selector, r.precision, r.eligibility);
    }
    if kept.hours % 4 == 0 { kept.memo.clear() }
    for key in KEYS.into_iter().chain((3..900).step_by(29)) {
        for raw in [0, 1, -250_000, i64::MAX] {
            line!(out, "effective", key, raw, definition::effective(memory, base, key, raw), definition::effective_memo(memory, base, key, raw, &kept.memo), definition::effective_observed_memo(memory, base, key, raw, &kept.memo));
        }
        line!(out, "enabled", key, definition::enabled(memory, base, key), definition::operands(memory, base, key).map(|o| (o.flags, o.selector, o.eligibility_flags)));
    }
    let names: [&[u8]; 6] = [b"stability_factor", b"army_speed_factor", b"no such modifier", b"", b"industrial_capacity_factory", b"stability_factor"];
    line!(out, "named", definition::keys_by_names_at(memory, base, &names).map(|(keys, list)| (keys, list)));
    line!(out, "named", kept.key.get(memory, base), kept.key.get(memory, base));
    for (mask, extra) in [(0, &[][..]), (1, &[3, 60_000]), (0x40, &[77]), (u32::MAX, &[])] {
        let filter = definition::CategoryFilter::read(memory, base, mask, extra);
        line!(out, "filter", mask, filter.as_ref().map(|_| 0u8).map_err(|why| *why));
        if let Ok(filter) = filter { let kept: Vec<u32> = (0..2_000).filter(|key| filter.keep(*key)).collect(); line!(out, "filter", Every(&kept)) }
    }
}

fn modifiers<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    kept.arena.clear();
    let sorted = &KEYS[1..];
    let mixed = [777, 5, 1, 412, 140, 2, 60_000, 77];
    for (nth, country) in countries(memory, base, state).into_iter().enumerate().filter(|(nth, _)| nth % 9 == 0) {
        let (country, id) = (country.pointer, country.id);
        let at = country + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR;
        let mut entries = Vec::new();
        let read_entries = accumulator::entries_at(memory, at, &mut |key, value| entries.push((key, value)));
        if read_entries.is_err() { entries.clear() }
        line!(out, "entries", id, done(read_entries), Every(&entries));
        for key in KEYS {
            line!(out, "looked up", key, accumulator::lookup(memory, country, key), accumulator::lookup_at(memory, at, key), accumulator::lookup_requested_at(memory, at, key), accumulator::lookup_key_at(memory, at, key));
            line!(out, "effect", key, accumulator::lookup_effective_at(memory, base, at, key).map(|v| (v.raw, v.present, v.effective)), accumulator::requested_effective_at(memory, base, at, key),
                accumulator::requested_effective_memo(memory, base, at, key, &kept.memo));
            line!(out, "operand", key, accumulator::requested_operand_at(memory, base, at, key).map(|o| (o.raw, o.present, o.effective)));
        }
        for way in 0..5_u8 {
            let mut values = vec![Value::default(); if way == 2 { mixed.len() } else { sorted.len() }];
            let mut heard = 0;
            let given = match way {
                0 => accumulator::lookup_many(memory, country, sorted, &mut values),
                1 => accumulator::lookup_many_at(memory, at, sorted, &mut values),
                2 => accumulator::lookup_requested_many_at(memory, at, &mixed, &mut values),
                3 => accumulator::lookup_many_at_keeping(memory, at, sorted, &mut values, &mut |bytes| heard += bytes.len()),
                _ => match Array::read(memory, at, 16) { Some(list) => accumulator::lookup_many_in(memory, list, sorted, &mut values), None => Err("no list") },
            };
            line!(out, "looked up many", way, done(given), given.is_ok().then(|| (Every(&values), heard)));
        }
        let (mut heard, mut scratch) = (Vec::new(), Vec::new());
        accumulator::requested_effective_many_with_census_memo(memory, base, at, &KEYS, &[1, 6, 9, 141, 300], &[9], &mut scratch, &kept.memo, |key, value| heard.push((key, value)));
        line!(out, "requested", Every(&heard));

        if let Some(list) = Array::read(memory, at, 16) {
            let mut bytes = vec![0; list.count as usize * 16];
            if engine_native_memory::read_slice(memory, list.data, &mut bytes) {
                line!(out, "snapshot", done(accumulator::validate_snapshot(&bytes)), accumulator::lookup_snapshot(&bytes, 77), accumulator::lookup_snapshot(&bytes, entries.first().map_or(1, |entry| entry.0)));
                kept.arena.hold(at + 4, bytes.as_chunks::<16>().0);
                line!(out, "held", kept.arena.existing_at(at + 4, 77), kept.arena.observed(at + 4).map(|entries| Text(entries.as_flattened())));
            }
        }
        let captured = [accumulator::SnapshotArena::capture(&mut kept.arena, memory, country, 77), kept.arena.capture_at(memory, at, 5)];
        for observation in captured { line!(out, "observed", observation.and_then(|observation| kept.arena.value(observation))) }
        line!(out, "observed", kept.arena.existing_at(at, 1), kept.arena.existing_at(at + 8, 1), kept.arena.observe(memory, at).map(|entries| Text(entries.as_flattened())), kept.arena.observed(at + 8).map(|entries| Text(entries.as_flattened())));
        let need = kept.arena.required_capacity();
        if nth % 90 == 0 { line!(out, "arena", need.nodes, need.entries) }
    }
    let (mut rows, mut words, mut values) = (Vec::new(), Vec::new(), Vec::new());
    for country in countries(memory, base, state) {
        let starts = (rows.len(), words.len(), values.len());
        let walk = cdynamic_modifier_container::walk(memory, base, country.pointer, country.id, &mut rows, starts.0, &mut words, starts.1, &mut values, starts.2);
        line!(out, "dynamic", country.id, walk.outcome, walk.token_bytes, walk.values_len);
        let len = count_of(walk.outcome);
        rows.truncate(starts.0 + len);
        words.truncate(starts.1 + walk.token_bytes);
        values.truncate(starts.2 + walk.values_len);
        for r in &rows[starts.0..] {
            line!(out, "dynamic row", r.country, r.ordinal, r.scope_country, r.scope_state, r.days_remaining, r.enabled, text(&words, r.token_start, r.token_len), Every(&values[r.value_start..r.value_start + r.value_len]));
        }
        let container = country.pointer + ccountry::DYNAMIC_MODIFIERS;
        for at in [Some(container), read::<u64>(memory, container).map(|at| at as usize)].into_iter().flatten() {
            let Some(list) = Array::read(memory, at + cdynamic_modifier_container::ENTRIES, 8) else { continue };
            for nth in 0..list.count.min(4) {
                let Some(entry) = read::<u64>(memory, list.data + nth as usize * 8) else { continue };
                match dynamic_modifier_entry::header(memory, base, entry as usize) {
                    Err(why) => line!(out, "dynamic entry", Err::<u8, _>(why)),
                    Ok(h) => {
                        line!(out, "dynamic entry", h.scope_country, h.scope_state, h.days_remaining, h.definition, h.enabled, h.values);
                        line!(out, "dynamic kind", cdynamic_modifier::value_count(memory, h.definition), cdynamic_modifier::token(memory, base, h.definition), cdynamic_modifier::literal(memory, h.definition + 0x10));
                    }
                }
            }
        }
    }
}

// ---- raids ----

fn raid_target(out: &mut String, tag: &str, r: &craid_target::Row) {
    line!(out, tag, r.province, r.leader_province, r.state, r.building_type, r.building_location, r.building_flags, r.building_country, r.leader_reference, r.leader_country, r.leader_refused);
}

fn raids<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    use ccountry_raid_status as status;
    let mut tokens = status::TypeTokens::empty();
    tokens.begin(memory, base);
    let database = engine_sites::at(base, raid_database::SINGLETON_RVA).and_then(|at| read::<u64>(memory, at)).unwrap_or(0) as usize;
    let kinds = Array::read(memory, database.wrapping_add(raid_database::DEFINITIONS), 8);
    line!(out, "raid kinds", kinds);
    for nth in 0..kinds.map_or(0, |list| list.count.min(200)) {
        let kind = read::<u64>(memory, kinds.unwrap().data.wrapping_add(nth as usize * 8)).unwrap_or(0) as usize;
        line!(out, "raid kind", kind, status::type_token(memory, base, kind), tokens.token(memory, base, kind));
        for offset in [raid_database::ESSENTIAL_EQUIPMENT, raid_database::ADDITIONAL_EQUIPMENT] {
            let (mut size, mut nodes) = (0, Vec::new());
            let given = raid_database::equipment_map(memory, kind.wrapping_add(offset), "raid equipment unreadable", |count| { size = count; if count > 100 { Err("too much equipment") } else { Ok(()) } },
                |node| { nodes.push(node); if nodes.len() == 3 && nth % 7 == 3 { Err("heard enough") } else { Ok(()) } });
            line!(out, "raid equipment", done(given), size, Every(&nodes));
        }
    }
    let Ok(countries) = ccountry::Reader::new(memory, base, state) else { return };
    for raw in [-1, 0, 1, 2, 9, 40_000] { line!(out, "raid country", raw, status::authenticate_country(&countries, raw)) }
    let system = read::<u64>(memory, state + cgame_state::RAID_SYSTEM).unwrap_or(0) as usize;
    let Some(roster) = Array::read(memory, system.wrapping_add(COUNTRY_STATUSES), status::STRIDE) else { return };
    line!(out, "raid roster", roster);
    let mut records = [0; status::PARENT_BYTES * 16];
    for first in (0..roster.count).step_by(16) {
        let count = (roster.count - first).min(16) as usize;
        let given = status::copy_parents(memory, roster, first, count, &mut records);
        line!(out, "raid parents", first, done(given));
        if given.is_err() { continue }
        for at in 0..count {
            let ordinal = first + at as u32;
            match status::parse_row(&records[at * status::PARENT_BYTES..][..status::PARENT_BYTES], base, ordinal, &countries) {
                Err(why) => line!(out, "raid parent", ordinal, Err::<u8, _>(why)),
                Ok((row, children)) => {
                    line!(out, "raid parent", row.canonical_slot, row.country, children.instances, children.eligible, children.used, children.cooldowns);
                    for list in [children.eligible, children.used] {
                        let mut kinds = vec![0; list.count.min(4_000) as usize];
                        let given = status::copy_type_tokens(memory, base, list, &mut kinds, &mut tokens);
                        line!(out, "raid types", done(given), given.is_ok().then_some(Every(&kinds)));
                    }
                    let mut record = [0; status::COOLDOWN_BYTES];
                    for nth in 0..children.cooldowns.count.min(40) {
                        let given = status::copy_cooldowns(memory, children.cooldowns, nth, 1, &mut record);
                        line!(out, "raid cooldown", done(given));
                        if given.is_err() { continue }
                        match status::parse_cooldown(memory, base, &record, &mut tokens) {
                            Err(why) => line!(out, "raid cooldown", Err::<u8, _>(why)),
                            Ok((kind, target, days)) => { line!(out, "raid cooldown", kind, days); raid_target(out, "raid target", &target) }
                        }
                        match craid_target::read_row(memory, base, children.cooldowns.data + nth as usize * status::TARGET_COOLDOWN_STRIDE + status::COOLDOWN_SCOPE) {
                            Err(why) => line!(out, "raid target", Err::<u8, _>(why)),
                            Ok(target) => raid_target(out, "raid target", &target),
                        }
                    }
                    for nth in 0..children.instances.count.min(40) {
                        let Some(raid) = read::<u64>(memory, children.instances.data + nth as usize * 8) else { continue };
                        let Some(target) = read::<u64>(memory, raid as usize + RAID_TARGET) else { continue };
                        for at in [raid as usize + RAID_TARGET, target as usize] {
                            match craid_target::read_row(memory, base, at) { Err(why) => line!(out, "raid at", Err::<u8, _>(why)), Ok(target) => raid_target(out, "raid at", &target) }
                        }
                    }
                }
            }
        }
    }
    for (building, province, state) in [(true, 0, 0), (false, 5, 0), (false, 0, 9), (false, 0, 0), (true, 5, 9)] { line!(out, "reads leader", craid_target::reads_leader(building, province, state)) }
    for handle in [0, 1, (1 << 32) | 71, (3 << 32) | 71, u64::MAX] { line!(out, "captor", handle, craid_target::leader_captor(memory, base, handle).map_err(|()| "refused")) }
}
const COUNTRY_STATUSES: usize = 0xd8;
const RAID_TARGET: usize = 0xa0;

// ---- the rest ----

fn small<M: Memory>(memory: &M, base: usize, state: usize, provinces: &[(usize, u32, u32)], out: &mut String) {
    let mut seen = 0;
    let visited = cstrategic_air::visit(memory, base, state, |root| { seen += 1; line!(out, "air root", root.address, root.country, root.canonical_slot); if seen == 40 { Err("heard enough") } else { Ok(()) } });
    line!(out, "air roots", done(visited));
    let (mut slots, mut seen) = (Vec::new(), 0);
    let visited = cstrategic_air::visit_with_slots(memory, base, state, |_| { seen += 1; Ok(()) }, |slot| slots.push(match slot {
        cstrategic_air::SlotObservation::Domain(count) => (count, None),
        cstrategic_air::SlotObservation::Slot { slot, root } => (slot, root.map(|root| (root.address, root.country, root.canonical_slot))),
    }));
    line!(out, "air slots", done(visited), seen, Every(&slots));

    let regions = Array::read(memory, state + cgame_state::STRATEGIC_REGIONS, 8);
    for at in 0..regions.map_or(0, |list| list.count) {
        let pointer = read::<u64>(memory, regions.unwrap().data + at as usize * 8).unwrap_or(0) as usize;
        line!(out, "strategic region", at, cstrategic_region::id(memory, base, pointer));
    }
    line!(out, "strategic region", cstrategic_region::id(memory, base, 0), cstrategic_region::id(memory, base, base), [0, 0x60, 0x68, 0xe8].map(cstrategic_region::postern_offset));
    for (pointer, id, _) in provinces.iter().step_by(150) {
        line!(out, "blown", *id, cweather_manager::movement_modifiers(memory, base, state, *pointer));
    }
    let mut attacks = Vec::new();
    let read_attacks = cterrain_database::terrain_attacks(memory, base, &mut attacks);
    if read_attacks.is_err() { attacks.clear() }
    line!(out, "terrain attacks", done(read_attacks), Every(&attacks));
    let mut categories = acclimatization_category::Categories::default();
    let mut required = 0;
    let loaded = categories.load(memory, base, &mut required);
    line!(out, "acclimatization", done(loaded), required);
    if let Some(list) = engine_sites::at(base, acclimatization_category::REGISTRY_RVA).and_then(|at| read::<u64>(memory, at)).and_then(|at| Array::read(memory, at as usize, 8)) {
        for at in 0..list.count.min(30) { let pointer = read::<u64>(memory, list.data + at as usize * 8).unwrap_or(0) as usize; line!(out, "acclimatization", categories.token(pointer)) }
    }
    line!(out, "acclimatization", categories.token(0), categories.token(8));

    for country in countries(memory, base, state).into_iter().step_by(11) {
        let Some(resources) = read::<u64>(memory, country.pointer + ccountry::RESOURCES) else { continue };
        for offset in RESOURCE_POOLS {
            let pool = (resources as usize).wrapping_add(offset);
            let mut amounts = Vec::new();
            let read_amounts = cstrategic_resource_pool::read_into(memory, base, pool, &mut amounts);
            // How many there are is known only when all of them were read.
            if read_amounts.is_err() { amounts.clear() }
            line!(out, "pool", country.id, done(read_amounts), read_amounts.is_ok().then(|| amounts.iter().map(|a| (a.token, a.raw)).collect::<Vec<_>>()).as_ref().map(|all| Every(all)));
            let Some(header) = read::<[u8; 24]>(memory, pool) else { continue };
            for count in [0, 6, amounts.len() as u32] { line!(out, "pool header", cstrategic_resource_pool::from_header(base, header, count)) }
        }
    }
    for token in [5, 6] { line!(out, "pool record", cstrategic_resource_pool::from_record([1, 2, 3, 4, 5, 6, 7, 255, 5, 0, 0, 0], token)) }

    let system = read::<u64>(memory, state + cgame_state::FACTION_SYSTEM).unwrap_or(0) as usize;
    let factions = Array::read(memory, system.wrapping_add(FACTIONS), 8);
    line!(out, "factions", factions);
    for at in 0..factions.map_or(0, |list| list.count) {
        let faction = read::<u64>(memory, factions.unwrap().data + at as usize * 8).unwrap_or(0) as usize;
        let Some(slots) = Array::read(memory, faction.wrapping_add(engine_native::cfaction::ADVISOR_SLOTS), engine_native::cfaction::ADVISOR_SLOT_STRIDE) else { continue };
        for slot in 0..slots.count.min(20) {
            for offset in [0x28, 0xe8] {
                let mut snapshot = cmodifier::Snapshot::default();
                let given = cmodifier::read_into(memory, base, slots.data + slot as usize * engine_native::cfaction::ADVISOR_SLOT_STRIDE + offset, &mut snapshot);
                let entries: Vec<_> = snapshot.entries.iter().map(|entry| (entry.key, entry.raw)).collect();
                line!(out, "faction modifier", done(given), given.is_ok().then_some((Text(&snapshot.name), Every(&entries))));
            }
        }
    }
}
const FACTIONS: usize = engine_native::cfaction::system::FACTIONS;
const RESOURCE_POOLS: [usize; 3] = [0x28, 0x188, 0x80];

// ---- the run ----

/// A line for each 32 lines: which ones, a sum of them, and how the first begins.
fn shortened(text: &str) -> String {
    use std::fmt::Write as _;
    let mut short = String::new();
    let lines: Vec<&str> = text.lines().collect();
    for (at, some) in lines.chunks(32).enumerate() {
        let mut sum = 0xcbf2_9ce4_8422_2325_u64;
        for line in some { for byte in line.bytes().chain([10]) { sum = (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3) } }
        let _ = writeln!(short, "{} from {} sum {sum}", some[0].split_once(|c: char| c == '!' || c == '-' || c.is_ascii_digit()).map_or(some[0], |(tag, _)| tag).trim_end(), at * 32);
    }
    short
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [exe, trace, captures, seeds, rate, short, out] = &args[..] else { return Err("usage: world GAME_EXE TRACE CAPTURES SEEDS RATE SHORT OUT".into()) };
    let (captures, seeds, rate): (u32, u64, u64) = (captures.parse()?, seeds.parse()?, rate.parse()?);
    let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(exe)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    let mut memory = Replayed::default();
    let mut kept = Kept {
        provinces: Default::default(), places: Vec::new(), infrastructure: Default::default(), held: Vec::new(), inputs: Default::default(), named: Default::default(),
        key: definition::NamedKey::new(b"stability_factor"), memo: definition::DefinitionMemo::try_with_capacity(2_000)?,
        arena: accumulator::SnapshotArena::try_new(accumulator::SnapshotCapacity { nodes: 2_000, entries: 1_000_000 })?, globals: None, hours: 0,
    };
    let (mut done, mut holes, mut tally) = (0, std::collections::BTreeSet::new(), HashMap::<String, u64>::new());
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        let state = step.long(0) as usize;
        let mut write = |title: String, text: String| -> std::io::Result<()> {
            for line in text.lines() { *tally.entry(line.split(|c: char| c == '!' || c == '-' || c.is_ascii_digit()).next().unwrap().trim_end().to_string()).or_default() += 1 }
            to.write_all(title.as_bytes())?;
            to.write_all(if short == "1" { shortened(&text) } else { text }.as_bytes())
        };
        let mut text = String::new();
        hour(&Damaged { inner: &memory, seed: 0, rate }, base, state, &mut kept, &mut text);
        write(format!("hour {}\n", step.hour), text)?;
        for hole in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert((done, hole)); }
        done += 1;
        if done == captures {
            for seed in 1..=seeds {
                let mut text = String::new();
                hour(&Damaged { inner: &memory, seed, rate }, base, state, &mut kept, &mut text);
                write(format!("seed {seed}\n"), text)?;
                memory.told.borrow_mut().holes.clear();
            }
            break;
        }
    }
    to.flush()?;
    if done != captures { return Err(format!("the trace has {done} captures").into()) }
    let mut tally: Vec<_> = tally.into_iter().collect();
    tally.sort();
    println!("rows: {}", tally.iter().map(|(_, count)| count).sum::<u64>());
    println!("{}", tally.iter().map(|(tag, count)| format!("{tag}:{count}")).collect::<Vec<_>>().join(", "));
    for (hour, (address, len)) in &holes { eprintln!("{hour} {address} {len}") }
    Ok(())
}
