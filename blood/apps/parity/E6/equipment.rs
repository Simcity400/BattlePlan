//! What the Rust readers of equipment and the rest of the crate engine-native make of a recorded run of the game: designs,
//! production, orders, characters, advisors, variables, division templates, the registry, the lexer and small things.
//! usage: equipment GAME_EXE TRACE CAPTURES SEEDS RATE OUT
//!        equipment made GAMES SEEDS RATE OUT
//! OUT gets one line for each row, hour by hour, for the first CAPTURES hours that were read whole. Then all of it is read
//! again SEEDS times from the last hour's memory with one word in RATE changed or taken away.
//! With `made` the same goes for GAMES made-up games, which are written to `games` beside OUT.
//! Standard error names every read that the trace cannot answer: in which hour from 0, where, and how many bytes.
//! `mod pages` and `mod trace` are those of the crate trace-replay.
#[macro_use]
mod line;
mod made;
mod pages;
mod rows;
mod trace;

use engine_native::{
    cadvisor, ccharacter, ccountry, cequipment_type, cequipment_variant as designs, cflag_manager, cgame_state, cintelligence_agency_root as agency, corder_instance as orders,
    cpdx_lexer as lexer, cproduction_status as production, creference_registry as registry, creferenced_division_template as templates, cscientist, cstate, cvariables,
    equipment_entry, fixed_layout, game_score_country, nproject_cprogram_status as program_status, nproject_cproject_pool as project_pool,
};
use engine_native_memory::{Memory, memory::{RecordLayout, RecordSources}, country_identity::Country, cpdx_array::Array, read, walk::{Buffer, Outcome}};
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
impl Put for &'static str { fn put(&self, out: &mut String) { out.push(' '); out.push_str(self) } }
impl Put for Country { fn put(&self, out: &mut String) { self.pointer.put(out); self.canonical_slot.put(out); self.id.put(out) } }
impl Put for Outcome {
    fn put(&self, out: &mut String) {
        match self {
            Outcome::Rows { len } => len.put(out),
            Outcome::Truncated { len, unread_rows } => { len.put(out); out.push_str(" without"); unread_rows.put(out) }
            Outcome::Unavailable { reason } => { out.push_str(" !"); out.push_str(reason) }
        }
    }
}

fn count_of(outcome: Outcome) -> usize { match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 } }
/// A length that a walk gives, 0 after a failure: what it has counted until then matters to nobody.
fn whole(outcome: Outcome, len: usize) -> usize { if matches!(outcome, Outcome::Unavailable { .. }) { 0 } else { len } }
fn done(result: Result<(), &'static str>) -> Result<u8, &'static str> { result.map(|()| 0) }

// ---- memory with damage ----

/// The memory of `inner` in which some words have changed or are gone, always the same ones for a seed.
struct Damaged<'a, M: Memory> { inner: &'a M, seed: u64, rate: u64 }

fn mixed(word: u64, seed: u64) -> u64 {
    let mut h = word ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

impl<M: Memory> Memory for Damaged<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let (from, end) = (address as u64, (address as u64).wrapping_add(to.len() as u64));
        if end < from { return false }
        if self.seed == 0 { return self.inner.copy(address, to) }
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

impl<M: Memory> Damaged<'_, M> {
    fn ask(&self, sources: RecordSources<'_>, layout: &RecordLayout<'_>, from: usize) {
        let rows: Vec<usize> = match sources {
            RecordSources::Strided { base, stride, count } => (from..count.max(from + 1_024)).filter_map(|row| row.checked_mul(stride)?.checked_add(base)).collect(),
            _ => (from..sources.len()).filter_map(|row| sources.pointer(row)).collect(),
        };
        for at in rows {
            for field in layout.fields() { if at != 0 && let Some(at) = at.checked_add(field.source_offset) { self.inner.copy(at, &mut vec![0; field.len]); } }
        }
    }
}

type State = game_values::equipment::VariantDesignState;

impl Put for cvariables::Scope {
    fn put(&self, out: &mut String) {
        match *self {
            Self::Global => 0_u32.put(out),
            Self::Country(id) => (1_u32, id).put(out),
            Self::State(id) => (2_u32, id).put(out),
            Self::Character(id) => (3_u32, id).put(out),
        }
    }
}

// ---- what is kept between hours ----

struct Kept {
    modules: production::equipment_modules::Memo,
    entries: Vec<cvariables::Row>,
    classes: cequipment_type::CategoryCache,
    tables: registry::HeaderResolver,
    hours: u64,
}

fn hour<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    line!(out, "reader designs");
    let found = design(memory, base, state, kept, out);
    line!(out, "reader production");
    produce(memory, base, state, kept, out);
    line!(out, "reader orders");
    order(memory, base, state, out);
    line!(out, "reader characters");
    character(memory, base, state, out);
    line!(out, "reader variables");
    variable(memory, base, state, kept, out);
    line!(out, "reader templates");
    template(memory, base, state, out);
    line!(out, "reader the rest");
    small(memory, base, state, &found, kept, out);
    line!(out, "reader fixed words");
    fixed(memory, base, out);
    kept.hours += 1;
}

fn countries<M: Memory>(memory: &M, base: usize, state: usize) -> Vec<Country> {
    let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return Vec::new() };
    (1..reader.count()).filter_map(|slot| reader.at(slot).ok().flatten()).collect()
}
fn text(bytes: &[u8], start: usize, len: usize) -> Text<'_> { Text(&bytes[start..start + len]) }

// ---- designs ----

/// Nobody writes designs while they are read. Hears why a figure is withheld.
#[derive(Default)]
struct Quiet { withheld: Vec<(usize, &'static str)> }
impl designs::StatWitness for Quiet {
    fn quiet(&self) -> Result<designs::QuietToken, &'static str> { Ok(designs::QuietToken::new(1, 1)) }
    fn record_withheld(&mut self, lane: usize, reason: &'static str) { self.withheld.push((lane, reason)) }
}
/// Reads the organisation of every design but each seventh, and keeps the figures of each third.
#[derive(Default)]
struct Some7 { asked: Vec<(u64, u64)>, kept: HashMap<u64, designs::CachedStatCheck> }
impl designs::OrganisationCarry for Some7 {
    fn fresh(&mut self, index: usize, _source: &designs::RegistryRow) -> Result<bool, &'static str> { Ok(index % 7 != 3) }
    fn stats_carried(&mut self, index: usize, source: &designs::RegistryRow, _before: designs::QuietToken, print: designs::VariantStatFingerprint, _raw: &[i64; 10], _readable: &[bool; 10]) -> Option<designs::CachedStatCheck> {
        self.asked.push((source.id, u64::from(print.modules) + u64::from(print.equipment_token)));
        if index % 3 == 0 { self.kept.get(&source.id).copied() } else { None }
    }
    fn remember_stats(&mut self, _index: usize, source: &designs::RegistryRow, print: designs::VariantStatFingerprint, _raw: &[i64; 10], _readable: &[bool; 10], values: [Option<i64>; 10], refusals: [Option<&'static str>; 10]) {
        self.asked.push((source.id, print.classifier_flags));
        self.kept.insert(source.id, (values, refusals));
    }
}

fn definition_rows(out: &mut String, tag: &str, walk: designs::TextOutcome, rows: &[designs::DefinitionRow<Option<State>>], bytes: &[u8]) {
    line!(out, tag, walk.outcome, whole(walk.outcome, walk.bytes_len));
    for r in &rows[..count_of(walk.outcome)] {
        line!(out, tag, r, text(bytes, r.display_name.start, r.display_name.len), text(bytes, r.variant_name.start, r.variant_name.len), text(bytes, r.explicit_entity.start, r.explicit_entity.len), text(bytes, r.icon.start, r.icon.len));
    }
}

fn figure_lines<M: Memory>(memory: &M, base: usize, variants: &[designs::RegistryRow], out: &mut String) {
    let (mut rows, mut carry, mut witness) = (Vec::new(), Some7::default(), Quiet::default());
    for tag in ["figures", "figures again"] {
        let outcome = designs::walk_stats_carried(memory, base, variants, &mut rows, &mut carry, &mut witness);
        line!(out, tag, outcome);
        for r in &rows[..count_of(outcome)] { line!(out, tag, r) }
        for (lane, why) in std::mem::take(&mut witness.withheld) { line!(out, "withheld", lane, why) }
        for asked in std::mem::take(&mut carry.asked) { line!(out, "asked", asked) }
    }
    for r in variants.iter().step_by(9) {
        for lane in [0, 4, 9, 10] { line!(out, "figure", lane, designs::verified_cached_stat(memory, base, r.pointer(), lane, &witness).map(|stat| (stat.variant_id, stat.classifier_flags, stat.value))) }
    }
}

/// Answers every design: its handle and where it lies.
fn design<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) -> Vec<designs::RegistryRow> {
    let mut variants = Vec::new();
    let outcome = designs::walk_registry(memory, base, state, &mut variants);
    line!(out, "designs", outcome);
    variants.truncate(count_of(outcome));
    for r in &variants { line!(out, "design", r.id, r.pointer()) }

    let (mut rows, mut bytes) = (Vec::new(), Vec::new());
    let walk = designs::walk_definitions_with(memory, base, &variants, &mut rows, &mut bytes, |design| Ok(Some(design)));
    definition_rows(out, "definition", walk, &rows, &bytes);
    let mut links: Vec<usize> = rows[..count_of(walk.outcome)].iter().filter_map(|row| row.source_links.as_ref()).flat_map(|links| links.direct.clone()).collect();
    links.sort_unstable();
    links.dedup();
    for &pointer in &links { line!(out, "bonus source", pointer, designs::bonus_source_size(memory, base, pointer), designs::read_bonus_source(memory, base, pointer)) }

    let (mut rows, mut bytes) = (Vec::new(), Vec::new());
    let known = |row: &designs::RegistryRow| Ok(((row.id >> 32) % 3 != 1).then_some(None));
    let walk = designs::walk_definitions_carried(memory, base, &variants, &mut rows, &mut bytes, known, |design| Ok(Some(design)));
    definition_rows(out, "known definition", walk, &rows, &bytes);

    figure_lines(memory, base, &variants, out);

    // Which kinds of equipment belong to a category, twice, so that the second answer comes from memory.
    kept.classes.prepare(Some((kept.hours, 1, 1)));
    for r in variants.iter().step_by(5).chain(variants.iter().step_by(25)) {
        let kind = read::<u64>(memory, r.pointer() + engine_sites::after_strength(designs::DEFINITION)).unwrap_or(0) as usize;
        for mask in [1, 2, 0xf0, 0x400, u64::MAX] { line!(out, "category", kept.classes.classify(memory, base, kind, mask)) }
    }
    variants
}

// ---- production ----

fn produce<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    let mut rows = Vec::new();
    let outcome = production::walk_available_equipment(memory, base, state, &mut rows);
    line!(out, "available", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "available", r) }
    let mut rows = Vec::new();
    let outcome = production::walk_lines_buffer(memory, base, state, Buffer::Growing(&mut rows));
    line!(out, "lines", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "line", r) }
    let mut rows = Vec::new();
    let outcome = production::walk_licenses_buffer(memory, base, state, Buffer::Growing(&mut rows));
    line!(out, "licences", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "licence", r) }
    let (mut rows, mut handles) = (Vec::new(), Vec::new());
    let walk = production::walk_license_records_buffer(memory, base, state, Buffer::Growing(&mut rows), Buffer::Growing(&mut handles));
    line!(out, "licence records", walk.outcome);
    for r in &rows[..count_of(walk.outcome)] { line!(out, "licence record", r, Every(&handles[r.equipment_start..r.equipment_start + r.equipment_len])) }
    let mut rows = Vec::new();
    let outcome = production::walk_factories(memory, base, state, &mut rows);
    line!(out, "factories", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "factories", r) }

    let changed = kept.modules.refresh(memory, base, state);
    line!(out, "modules", changed);
    if changed.is_ok() { for r in kept.modules.countries() { line!(out, "modules", r) } }

    for country in countries(memory, base, state) {
        let status = production::pointer(memory, country.pointer);
        line!(out, "production", status, production::manager(memory, base, country), status.and_then(|status| production::country_pointer(memory, base, status)));
        let Ok(status) = status else { continue };
        match production::design_templates::read_templates(memory, base, status) {
            Err(why) => line!(out, "budgets", Err::<u8, _>(why)),
            Ok(entries) => {
                line!(out, "budgets", Every(&entries));
                for entry in &entries { line!(out, "budget", production::design_templates::selected(&entries, &entry.equipment).map(|(place, _)| place)) }
            }
        }
        if let Some(list) = Array::read(memory, status + production::POLICIES, 8) {
            let mut tokens = vec![0; list.count as usize];
            let given = production::read_policies(memory, base, list, &mut tokens);
            if given.is_err() { tokens.clear() }
            line!(out, "policies", done(given), Every(&tokens));
        }
    }

    let mut rows = Vec::new();
    let outcome = designs::pool::walk_stockpiles_buffer(memory, base, state, Buffer::Growing(&mut rows));
    line!(out, "stockpiles", outcome);
    for r in &rows[..count_of(outcome)] { line!(out, "stockpile", r) }
}

// ---- orders ----

#[derive(Default)]
struct Plans { rows: Vec<orders::PlanRow>, assigned: Vec<u64>, links: Vec<u32>, names: Vec<u8>, order: orders::PlanOrder, hosts: orders::AssignedSources }

fn plan_lines(out: &mut String, tag: &str, walk: orders::PlanWalk, plans: &Plans) {
    line!(out, tag, walk);
    for r in &plans.rows[..count_of(walk.outcome)] {
        line!(out, tag, r, Every(&plans.assigned[r.assigned_start..r.assigned_start + r.assigned_len]), Every(&plans.links[r.predecessors_start..r.predecessors_start + r.predecessors_len]),
            Every(&plans.links[r.successors_start..r.successors_start + r.successors_len]));
        for (start, len) in r.names { if len != 0 { line!(out, "order name", text(&plans.names, start, len)) } }
    }
    if count_of(walk.outcome) != 0 { line!(out, "hosts", plans.hosts.outcome(), Every(plans.hosts.pointers()), Every(plans.order.rows())) }
}
fn order_lines(out: &mut String, tag: &str, walk: orders::Walk, rows: &[orders::Row], geometry: &[u32], visits: &[orders::Visit], lists: &orders::SuccessorLists) {
    line!(out, tag, walk);
    for r in &rows[..count_of(walk.outcome)] { line!(out, tag, r, Every(&geometry[r.path_start..r.path_start + r.path_len]), Every(&geometry[r.target_start..r.target_start + r.target_len])) }
    let met: Vec<_> = lists.census().iter().map(|&slot| { let visit = &visits[slot as usize]; (visit.pointer, visit.owner, visit.instance()) }).collect();
    line!(out, "met", Every(&met));
}

fn order<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let (mut rows, mut geometry, mut groups, mut visits, mut lists) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), orders::SuccessorLists::default());
    let walk = orders::walk_listing_successors(memory, base, &mut rows, &mut geometry, &mut groups, &mut visits, &mut lists);
    order_lines(out, "order", walk, &rows, &geometry, &visits, &lists);
    let roots = &groups[..count_of(walk.root_outcome)];
    for root in roots { line!(out, "group", root.pointer, root.handle, root.country) }

    let mut plans = Plans::default();
    let planned = orders::walk_plans_ordered_with_sources(memory, base, roots, &visits, &lists, walk.outcome, &mut plans.rows, &mut plans.assigned, &mut plans.links, &mut plans.names, &mut plans.order, Some(&mut plans.hosts));
    plan_lines(out, "plan", planned, &plans);

    // The first divisions of the plans, with what they are equipped with.
    if count_of(planned.outcome) != 0 {
        let sources: Vec<_> = plans.hosts.pointers().iter().zip(&plans.assigned).step_by(11).map(|(&pointer, &division)| designs::pool::DivisionSource { pointer, division, template: division ^ 1, country: 7 }).collect();
        for tag in ["equipment", "some equipment"] {
            let mut rows = Vec::new();
            let outcome = designs::pool::walk_divisions_where(memory, base, &sources, |source| tag == "equipment" || (source.division >> 32) % 2 == 0, &mut rows);
            line!(out, tag, outcome);
            for r in &rows[..count_of(outcome)] { line!(out, tag, r) }
        }
        let counted = match designs::pool::count_divisions(memory, base, &sources) { Outcome::Truncated { len, unread_rows } => Outcome::Rows { len: len + unread_rows as usize }, other => other };
        line!(out, "equipment count", counted);
        for source in sources.iter().take(200) {
            let pool = source.pointer + engine_native::carmy::EQUIPMENT_POOL;
            line!(out, "pool", designs::pool::entries(memory, base, pool), designs::pool::allocation_entries(memory, base, pool), designs::pool::model_selection(memory, base, pool));
            if let Ok(list) = designs::pool::entries(memory, base, pool) {
                let mut rows = vec![equipment_entry::Row::default(); list.count.min(1_000) as usize];
                let outcome = equipment_entry::walk(memory, base, list, &mut rows);
                line!(out, "entries", outcome);
                for r in &rows[..count_of(outcome)] { line!(out, "entry", r) }
            }
        }
    }

    // The child fronts of the plans, once with what is known of where each lies and once without.
    for (tag, placement, census) in [("fronts", plans.order.rows(), lists.census()), ("fronts unguided", &[][..], &[][..])] {
        if count_of(planned.outcome) == 0 { continue }
        let mut plans = plans.rows[..count_of(planned.outcome)].to_vec();
        let (mut sections, mut scratch) = (Vec::new(), orders::child_fronts::Scratch::default());
        let areas = orders::child_fronts::walk_areas(memory, base, state, roots, &visits, &rows[..count_of(walk.outcome)], &geometry, planned.outcome, &mut plans, placement, census, &mut scratch);
        line!(out, tag, areas, scratch.needs_group_source());
        let groups = orders::child_fronts::walk_groups(memory, base, roots, &mut plans, &mut sections, &mut scratch, Some(memory), areas);
        line!(out, tag, groups);
        for r in &plans { line!(out, tag, r.child_fronts) }
        for r in &sections[..groups.sections] { line!(out, "section", r) }
    }

    // The same orders and plans walked in three parts and joined.
    let count = count_of(walk.root_outcome);
    let cuts = [0, count / 3, count / 3 * 2, count];
    let mut parts = Vec::new();
    for range in cuts.windows(2) {
        let (mut rows, mut geometry, mut visits, mut lists, mut plans) = (Vec::new(), Vec::new(), Vec::new(), orders::SuccessorLists::default(), Plans::default());
        let part = orders::walk_listing_successors_part(memory, base, &mut rows, &mut geometry, roots, walk.root_outcome, range[0]..range[1], &mut visits, &mut lists);
        let planned = orders::walk_plans_ordered_with_sources(memory, base, roots, &visits, &lists, part.walk.outcome, &mut plans.rows, &mut plans.assigned, &mut plans.links, &mut plans.names, &mut plans.order, Some(&mut plans.hosts));
        parts.push((part, rows, geometry, visits, planned, plans));
    }
    let views: Vec<_> = parts.iter().map(|(walk, rows, geometry, visits, ..)| orders::CensusPart { walk: *walk, rows, geometry, visits }).collect();
    let (mut rows, mut geometry, mut visits, mut lists) = (Vec::new(), Vec::new(), Vec::new(), orders::SuccessorLists::default());
    let joined = orders::stitch_census(&views, &mut rows, &mut geometry, &mut visits, &mut lists);
    order_lines(out, "joined order", joined, &rows, &geometry, &visits, &lists);
    let views: Vec<_> = parts.iter().map(|(part, rows, _, _, planned, plans)| orders::PlanPart { walk: *planned, rows: &plans.rows, assigned: &plans.assigned, links: &plans.links, names: &plans.names, order: &plans.order, hosts: Some(&plans.hosts), orders: &rows[..part.walk.visited.min(rows.len())] }).collect();
    let mut plans = Plans::default();
    let planned = orders::stitch_plans(&views, joined.outcome, &mut plans.rows, &mut plans.assigned, &mut plans.links, &mut plans.names, &mut plans.order, Some(&mut plans.hosts));
    plan_lines(out, "joined plan", planned, &plans);
}

// ---- characters ----

fn character<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    line!(out, "characters", ccharacter::demand(memory, base, state));
    line!(out, "advisors", cadvisor::definitions_demand(memory, base, state));
    line!(out, "advice", cadvisor::modifier_demand(memory, base, state));
    if let Ok(roster) = ccharacter::manager::Roster::read(memory, base, state) {
        for index in (0..roster.count()).step_by(301).chain([roster.count()]) { line!(out, "one character", index, roster.view(memory, index, [false; 4]).map(|view| view.reference())) }
        let (mut cursor, mut pointers) = (roster.cursor(), roster.cursor());
        loop {
            let (view, pointer) = (cursor.next(memory, [false; 4]), pointers.next_occurrence(memory));
            line!(out, "next character", view.as_ref().map(|view| view.as_ref().map(|view| view.reference())).map_err(|why| *why), pointer);
            if !matches!(view, Ok(Some(_))) { break }
        }
    }
    let mut entries = Vec::new();
    let visited = ccharacter::manager::visit(memory, base, state, |entry| { entries.push(entry); Ok(()) });
    line!(out, "roster", done(visited), entries.len());
    let mut files: HashMap<usize, (ccharacter::template::Identity, Vec<u8>)> = HashMap::new();
    for entry in entries {
        line!(out, "character", entry);
        let (mut rows, mut bytes) = (Vec::new(), Vec::new());
        // Every second template is known already.
        let walk = ccharacter::walk_entry(memory, base, entry, |at| files.get(&at).filter(|_| at % 32 == 0).map(|(identity, file)| ccharacter::template::Known { identity: *identity, file }), Buffer::Growing(&mut rows), Buffer::Growing(&mut bytes));
        line!(out, "named", walk.outcome, whole(walk.outcome, walk.bytes_len));
        for r in &rows[..count_of(walk.outcome)] {
            let file = text(&bytes, r.template_file_start, r.template_file_len);
            line!(out, "named", r, text(&bytes, r.name_start, r.name_len), text(&bytes, r.token_start, r.token_len), Text(file.0));
            files.insert(r.template as usize, (r.template_identity, file.0.to_vec()));
        }
        line!(out, "portraits", ccharacter::portrait_header(memory, entry.pointer).as_ref().map(|header| Text(header)).map_err(|why| *why), ccharacter::identity(memory, base, entry.pointer));
        for with_modifiers in [true, false] {
            let (mut rows, mut bytes) = (Vec::new(), Vec::new());
            let walk = if with_modifiers { cadvisor::walk_prefix_entry } else { cadvisor::walk_definitions_entry_buffer }(memory, base, entry, Buffer::Growing(&mut rows), Buffer::Growing(&mut bytes));
            if walk.outcome == (Outcome::Rows { len: 0 }) { continue }
            let len = count_of(walk.outcome);
            let walk = if with_modifiers { cadvisor::append_tooltips(memory, &mut rows[..len], Buffer::Growing(&mut bytes), walk) } else { walk };
            line!(out, "advisor", walk.outcome, whole(walk.outcome, walk.bytes_len));
            for r in &rows[..len] {
                line!(out, "advisor", r, text(&bytes, r.key_start, r.key_len), text(&bytes, r.idea_start, r.idea_len), text(&bytes, r.slot_start, r.slot_len), text(&bytes, r.modifier_start, r.modifier_len), text(&bytes, r.tooltip_start, r.tooltip_len));
            }
        }
        let scientist = read::<u64>(memory, entry.pointer + ccharacter::SCIENTIST).unwrap_or(0) as usize;
        if scientist != 0 {
            let (mut names, mut used) = (Vec::new(), 0);
            let seen = cscientist::visibility(memory, base, scientist, &mut Buffer::Growing(&mut names), &mut used);
            line!(out, "scientist", seen, used, Text(&names[..if seen.is_ok() { used.min(names.len()) } else { 0 }]));
        }
    }
}

// ---- variables ----

/// Takes the variables of every second scope over from the scopes before it.
#[derive(Default)]
struct Half { kept: Vec<(Vec<cvariables::Row>, Vec<u8>)>, heard: Vec<(usize, usize, usize)> }
impl cvariables::VariableCarry for Half {
    fn plan(&mut self, store: &cvariables::Store) -> (usize, Option<(usize, usize)>) {
        let place = store.container % 64 / 16 + store.header[0] as usize % 3;
        (place, self.kept.get(place).filter(|_| store.container % 32 == 0).map(|(rows, names)| (rows.len(), names.len())))
    }
    fn carry(&mut self, token: usize, entries: &mut [cvariables::Row], names: &mut [u8]) {
        entries.copy_from_slice(&self.kept[token].0);
        names.copy_from_slice(&self.kept[token].1);
    }
    fn read(&mut self, token: usize, _outcome: Outcome, entries: &[cvariables::Row], names: &[u8]) {
        self.heard.push((token, entries.len(), names.len()));
        if self.kept.len() < 4 { self.kept.push((entries.to_vec(), names.to_vec())) }
    }
}

fn scope_lines(out: &mut String, tag: &str, walk: cvariables::ScopeWalk, scopes: &[cvariables::ScopeRow], rows: &[cvariables::Row], names: &[u8]) {
    line!(out, tag, walk.outcome, whole(walk.outcome, walk.entries_len), whole(walk.outcome, walk.bytes_len));
    for s in &scopes[..count_of(walk.outcome)] {
        line!(out, tag, s);
        for r in &rows[s.entries_start..s.entries_start + s.entries_len] { line!(out, "variable", r, text(names, r.name_start as usize, r.name_len as usize)) }
    }
}

fn variable<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    let walk = cvariables::count_scopes(memory, base, state);
    line!(out, "scope count", whole(walk.outcome, walk.required_entries), whole(walk.outcome, walk.required_bytes));
    let (mut scopes, mut rows, mut names) = (Vec::new(), Vec::new(), Vec::new());
    let walk = cvariables::walk_scopes(memory, base, state, &mut scopes, &mut rows, &mut names);
    scope_lines(out, "scope", walk, &scopes, &rows, &names);
    let (mut scopes, mut rows, mut names, mut half) = (Vec::new(), Vec::new(), Vec::new(), Half::default());
    let walk = cvariables::walk_scopes_carried(memory, base, state, Buffer::Growing(&mut scopes), Buffer::Growing(&mut rows), Buffer::Growing(&mut names), &mut half);
    scope_lines(out, "some scopes", walk, &scopes, &rows, &names);
    line!(out, "heard", Every(&half.heard));

    let global = read::<u64>(memory, state + cgame_state::GLOBAL_VARIABLES).unwrap_or(0) as usize;
    let mut containers = vec![global];
    containers.extend(countries(memory, base, state).iter().map(|country| read::<u64>(memory, country.pointer + ccountry::VARIABLES).unwrap_or(0) as usize));
    let mut heads = vec![cvariables::Head::default(); containers.len()];
    cvariables::read_heads(memory, &containers, &mut heads);
    for (&container, head) in containers.iter().zip(&heads) { line!(out, "head", Text(&head.header()), head.seed(), head.store(base, cvariables::Scope::Global, container)) }
    let before = std::mem::take(&mut kept.entries);
    let mut after = before.clone();
    let same = cvariables::walk_values_only(memory, base, heads[0], &before, &mut after);
    line!(out, "values", same);
    if same == Ok(true) { for r in &after { line!(out, "value", r) } }
    let mut names = Vec::new();
    let walk = cvariables::walk_head_buffer(memory, base, heads[0], Buffer::Growing(&mut kept.entries), Buffer::Growing(&mut names));
    let (mut rows, mut own_names) = (Vec::new(), Vec::new());
    let stored = cvariables::read_store_carried(memory, base, cvariables::Scope::Global, global, Buffer::Growing(&mut rows), Buffer::Growing(&mut own_names), &mut cvariables::Fresh);
    line!(out, "store", stored.map(|(walk, seed)| (count_of(walk.outcome), walk.bytes_len, seed)));
    line!(out, "globals", walk.outcome, whole(walk.outcome, walk.bytes_len));
    kept.entries.truncate(count_of(walk.outcome));
}

// ---- division templates ----

/// Reads the templates with an odd place with their details. Hears what the walk says.
#[derive(Default)]
struct Odd { heard: Vec<[usize; 4]>, before: usize }
impl templates::DetailPolicy for Odd {
    fn before_country(&mut self, country: u32, deployment: Option<usize>) { self.heard.push([country as usize, deployment.unwrap_or(1), 0, 0]) }
    fn before_records(&mut self, templates: &[usize]) { self.before += templates.len() }
    fn demand(&mut self, _country: u32, _pointer: usize, _template: u64, ordinal: u32) -> templates::Acquire { templates::Acquire::Read { details: ordinal % 2 == 1 } }
    fn placed(&mut self, ends: [usize; 4]) { self.heard.push(ends) }
}

/// Keeps of every template what the collector keeps, and then gives back all but every third.
#[derive(Default)]
struct Keeps { kept: HashMap<u64, Core>, gives: bool, given: usize, heard: Vec<[usize; 4]> }
struct Core { row: templates::IconRow, bytes: Vec<u8>, counts: Vec<templates::SubunitCount>, variants: Vec<u64>, names: Vec<u8> }
fn kept_part<T: Copy>(to: &mut Vec<T>, from: &[T], span: templates::Span) -> templates::Span {
    let start = to.len();
    to.extend_from_slice(&from[span.start..span.start + span.len]);
    templates::Span { start, len: span.len }
}
impl templates::DetailPolicy for Keeps {
    fn demand(&mut self, _country: u32, pointer: usize, template: u64, ordinal: u32) -> templates::Acquire {
        if self.gives && ordinal % 3 != 1 && self.kept.get(&template).is_some_and(|core| core.row.pointer == pointer) { templates::Acquire::Held } else { templates::Acquire::Read { details: ordinal % 2 == 0 } }
    }
    fn held(&mut self, template: u64) -> Option<templates::IconCore<'_>> {
        let core = self.kept.get(&template)?;
        self.given += 1;
        Some(templates::IconCore { row: core.row, bytes: &core.bytes, counts: &core.counts, variants: &core.variants, names: &core.names })
    }
    fn remember(&mut self, row: &templates::IconRow, bytes: &[u8], counts: &[templates::SubunitCount], variants: &[u64], names: &[u8]) {
        if self.gives || row.model_failure.is_some() || row.unit_type_failure.is_some() { return }
        let (Some(shown), Some(key)) = (row.display_name, row.name_key) else { return };
        let mut core = Core { row: *row, bytes: Vec::new(), counts: Vec::new(), variants: Vec::new(), names: Vec::new() };
        core.row.priority_unit_name = kept_part(&mut core.bytes, bytes, row.priority_unit_name);
        core.row.model_entity = kept_part(&mut core.bytes, bytes, row.model_entity);
        core.row.counts = kept_part(&mut core.counts, counts, row.counts);
        for (to, from) in core.row.grids.iter_mut().zip(row.grids) { *to = kept_part(&mut core.counts, counts, from) }
        core.row.excluded_variants = kept_part(&mut core.variants, variants, row.excluded_variants);
        let literal = kept_part(&mut core.names, names, shown.literal);
        let key = kept_part(&mut core.names, names, key);
        core.row.display_name = Some(templates::DisplayName { literal, fallback_key: shown.fallback_key.map(|_| key) });
        core.row.name_key = Some(key);
        (core.row.names_group, core.row.cells, core.row.forbidden_equipment, core.row.details_fresh) = (None, Default::default(), Default::default(), false);
        self.kept.insert(row.template, core);
    }
    fn placed(&mut self, ends: [usize; 4]) { self.heard.push(ends) }
}

fn icons<M: Memory, P: templates::DetailPolicy>(memory: &M, base: usize, state: usize, tag: &str, range: Option<std::ops::Range<u32>>, policy: &mut P, out: &mut String) -> (Vec<templates::IconRow>, Vec<Country>) {
    let (mut rows, mut bytes, mut counts, mut variants, mut names) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut database, mut globals, mut locals) = (vec![0; 4_096], vec![templates::GlobalSlot::default(); 4_096], vec![templates::LocalSlot::default(); 65_536]);
    let slots = templates::DefinitionSlots { database: &mut database, globals: &mut globals, locals: &mut locals };
    let mut seen = Vec::new();
    let mut countries = |country: Country| seen.push(country);
    let walk = match range {
        None => templates::walk_icons_with_selected_details(memory, base, state, &mut rows, &mut bytes, &mut counts, &mut variants, slots, &mut names, &mut countries, policy),
        Some(range) => templates::walk_icons_range(memory, base, state, range, &mut rows, &mut bytes, &mut counts, &mut variants, slots, &mut names, &mut countries, policy),
    };
    icon_lines(out, tag, walk, &rows, &bytes, &counts, &variants, &names);
    rows.truncate(count_of(walk.outcome));
    (rows, seen)
}

fn icon_lines(out: &mut String, tag: &str, walk: templates::IconWalk, rows: &[templates::IconRow], bytes: &[u8], counts: &[templates::SubunitCount], variants: &[u64], names: &[u8]) {
    line!(out, tag, walk);
    if count_of(walk.outcome) == 0 { return }
    for r in &rows[..count_of(walk.outcome)] { line!(out, tag, r) }
    line!(out, "icon parts", Text(&bytes[..walk.bytes_len]), Text(&names[..walk.name_bytes_len]), Every(&variants[..walk.variants_len]));
    for c in &counts[..walk.counts_len] { line!(out, "battalions", c) }
}

fn template<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    line!(out, "digest", templates::clean_roster_digest(memory, base, state));
    let mut lengths = Vec::new();
    let heard = templates::roster_lengths(memory, base, state, |country, count| lengths.push((country, count)));
    line!(out, "roster lengths", done(heard), Every(&lengths));
    let count = templates::count(memory, base, state);
    let found = match count.outcome { Outcome::Truncated { len, unread_rows } => Outcome::Rows { len: len + unread_rows as usize }, other => other };
    line!(out, "template count", found, whole(found, count.required_bytes));
    let (mut rows, mut bytes) = (Vec::new(), Vec::new());
    let mut memo = vec![(0, 0); count.required_memo.max(1_024)];
    let walk = templates::walk(memory, base, state, &mut rows, &mut bytes, &mut memo);
    line!(out, "template", walk.outcome, whole(walk.outcome, walk.bytes_len));
    for r in &rows[..count_of(walk.outcome)] { line!(out, "template", r, text(&bytes, r.name.start, r.name.len), text(&bytes, r.name_key.start, r.name_key.len)) }

    let mut every = Vec::new();
    for (tag, range) in [("icon part", Some(3..40)), ("icon", None)] {
        let mut odd = Odd::default();
        let (rows, seen) = icons(memory, base, state, tag, range, &mut odd, out);
        if !rows.is_empty() { line!(out, "icon walk", Every(&seen), Every(&odd.heard), odd.before) }
        every = rows;
    }
    let mut keeps = Keeps::default();
    for tag in ["icon to keep", "kept icon"] {
        let (rows, _) = icons(memory, base, state, tag, None, &mut keeps, out);
        if !rows.is_empty() { line!(out, "kept walk", Every(&keeps.heard), keeps.kept.len(), keeps.given) }
        keeps.heard.clear();
        keeps.gives = true;
    }
    for (slot, ordinal, details) in [(1, 0, true), (2, 1, false), (5, 2, true), (9, 90, true), (60_000, 0, true)] {
        let (mut rows, mut bytes, mut counts, mut variants, mut names) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let walk = templates::read_icon_occurrence(memory, base, state, slot, ordinal, details, &mut rows, &mut bytes, &mut counts, &mut variants, &mut names);
        icon_lines(out, "one icon", walk, &rows, &bytes, &counts, &variants, &names);
    }
    for r in every.iter().step_by(7) {
        let mut bytes = Vec::new();
        let named = templates::copy_names(memory, r.pointer, &mut bytes, 0);
        line!(out, "names", templates::identity(memory, base, r.pointer), named, Text(if named.is_ok() { &bytes } else { &[] }));
    }
}

// ---- the rest ----

fn small<M: Memory>(memory: &M, base: usize, state: usize, designs: &[designs::RegistryRow], kept: &mut Kept, out: &mut String) {
    let mut flags = |tag: &str, manager: usize, out: &mut String| {
        let mut rows = Vec::new();
        let outcome = cflag_manager::walk(memory, base, manager, &mut rows);
        line!(out, tag, outcome, cflag_manager::daily_expiry_writes(memory, manager), cflag_manager::read_header(memory, manager).as_ref().map(|header| Text(header)));
        for r in &rows[..count_of(outcome)] { line!(out, "flag", r.token, r.set_hour, r.value, r.remaining_days) }
    };
    flags("global flags", state + cgame_state::GLOBAL_FLAGS, out);
    let every = countries(memory, base, state);
    for country in &every { flags("country flags", country.pointer + ccountry::FLAG_MANAGER, out) }
    if let Some(states) = Array::read(memory, state + cgame_state::STATES, 8) {
        for slot in 1..states.count.min(2_000) {
            let Some(at) = states.element(slot, 8).and_then(|at| read::<u64>(memory, at)) else { continue };
            if at != 0 { flags("state flags", at as usize + cstate::FLAGS, out) }
        }
    }
    let _ = ccharacter::manager::visit(memory, base, state, |entry| { flags("character flags", entry.pointer + ccharacter::FLAGS, out); Ok(()) });

    // The registry of references. The second pass knows its tables already.
    let handles: Vec<u64> = designs.iter().step_by(4).map(|r| r.id).chain([0, 70, u64::MAX, (3 << 32) | 0x1269, (3 << 32) | 0x1268, (1 << 32) | 99, (2 << 32) | 52]).collect();
    let mut scoped = registry::ScopedResolver::new(base);
    for &handle in &handles {
        line!(out, "reference", handle, registry::resolve(memory, base, handle), registry::entry_count(memory, base, handle as u32), scoped.resolve(memory, handle));
        line!(out, "reference held", kept.tables.holds(base, handle), kept.tables.resolve(memory, base, handle), kept.tables.holds(base, handle));
        let Ok(Some((header, cell, _))) = kept.tables.first_cell(memory, base, handle) else { continue };
        let first = read::<[u8; 24]>(memory, cell);
        line!(out, "reference cell", cell, first.map(|first| kept.tables.resolve_gathered(memory, header, handle, first)));
    }
    if kept.hours % 5 == 4 { kept.tables.clear() }

    match lexer::TokenNames::witnessed(memory, base) {
        Err(why) => line!(out, "lexer", Err::<u8, _>(why)),
        Ok((names, witness)) => {
            line!(out, "lexer", witness.maximum(), witness.static_maximum(), witness.table());
            let maximum = witness.maximum();
            for token in (1..4_000).step_by(13).chain([0, maximum, maximum.saturating_add(1), u32::MAX]) {
                let word = names.text(memory, token);
                line!(out, "word", token, word.map(|word| (word.source(), word.len(), word.is_empty())));
                let Ok(word) = word else { continue };
                let mut bytes = vec![0; word.len()];
                let given = word.copy(memory, &mut bytes);
                line!(out, "word", done(given), Text(if given.is_ok() { &bytes } else { &[] }));
            }
            line!(out, "unchanged", done(lexer::unchanged(memory, base, witness)));
        }
    }

    let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return };
    line!(out, "slot zero", game_score_country::read_slot_zero(memory, base, reader.arrays()[0]));
    for &country in &every {
        line!(out, "agency", agency::root(memory, base, country));
        let status = program_status::from_country(memory, base, country, &reader);
        line!(out, "programs", status, status.and_then(|status| program_status::programs(memory, status)));
        let Ok(status) = status else { continue };
        line!(out, "projects", project_pool::from_status(memory, base, status));
        for token in [0, 1, 500] { line!(out, "project", project_pool::active_definition(memory, base, status, token), project_pool::active_pointer(memory, base, status, token)) }
    }
    for batch in every.chunks(program_status::BATCH) {
        let mut found = [program_status::BatchedStatus::EMPTY; program_status::BATCH];
        let (count, refused) = program_status::read_batch(memory, base, &reader, batch, &mut found);
        line!(out, "program batch", count, refused);
        for one in &found[..count] {
            // A batch that stops early leaves the rest to be read one by one.
            let block = one.block.or_else(|| read::<[u8; 0x68]>(memory, one.status));
            line!(out, "program", one.country, one.status, block.as_ref().map(|block| Text(block)));
            if let Some(block) = &block { line!(out, "program block", program_status::programs_from_block(block), program_status::pool_from_block(block)) }
        }
    }
}

/// The words of the program that the readers rely on by their number.
fn fixed<M: Memory>(memory: &M, base: usize, out: &mut String) {
    let mut buffer = vec![0; fixed_layout::longest_name()];
    match fixed_layout::check(memory, base, &mut buffer) {
        Err(why) => line!(out, "fixed", Err::<u8, _>(why)),
        Ok(report) => {
            line!(out, "fixed", report.static_token_maximum, report.is_verified(), done(report.gap), report.modifiers.len(), report.modifiers.iter().filter(|row| row.is_err()).count());
            for token in report.tokens { line!(out, "fixed word", done(token)) }
            for failure in report.failures().take(200) { line!(out, "fixed fault", Text(failure.to_string().as_bytes())) }
        }
    }
}

// ---- the run ----

/// The made-up games go to the other side as numbers: how many, and for each whether it is laid out like Postern 1.20.2, the
/// places of its objects and its stretches.
fn made_games(games: u64, seeds: u64, rate: u64, out: &str) -> Result<(), Box<dyn Error>> {
    let (mut text, mut file) = (String::new(), games.to_le_bytes().to_vec());
    for game in 0..games {
        let is_postern = game % 2 == 1;
        file.extend(u64::from(is_postern).to_le_bytes());
        let mut one = || made_game(game, seeds, rate, &mut text, &mut file);
        if is_postern { engine_sites::with_postern_1_20_2(one) } else { one() }
    }
    std::fs::write(std::path::Path::new(out).with_file_name("games"), file)?;
    std::fs::write(out, text)?;
    Ok(())
}

fn made_game(game: u64, seeds: u64, rate: u64, text: &mut String, file: &mut Vec<u8>) {
    let (made, places) = made::game(game + 1);
    file.extend((places.all.len() as u64).to_le_bytes());
    for place in &places.all { file.extend(place.to_le_bytes()) }
    file.extend((made.stretches.len() as u64).to_le_bytes());
    for (at, bytes) in &made.stretches {
        file.extend((*at as u64).to_le_bytes());
        file.extend((bytes.len() as u64).to_le_bytes());
        file.extend(bytes);
    }
    for seed in 0..=seeds {
        line!(text, if seed == 0 { "hour" } else { "seed" }, if seed == 0 { game } else { game * 1000 + seed });
        made::objects(&Damaged { inner: &made, seed: if seed == 0 { 0 } else { game * 1000 + seed }, rate }, &places, text);
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [what, games, seeds, rate, out] = &args[..] && what == "made" { return made_games(games.parse()?, seeds.parse()?, rate.parse()?, out) }
    let [exe, trace, captures, seeds, rate, out] = &args[..] else { return Err("usage: equipment GAME_EXE TRACE CAPTURES SEEDS RATE OUT".into()) };
    let (captures, seeds, rate): (u32, u64, u64) = (captures.parse()?, seeds.parse()?, rate.parse()?);
    let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(exe)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    engine_executable::executable_tables::enter(Some(engine_executable::executable_tables::initialize_executable(std::path::Path::new(exe))?));
    let mut memory = Replayed::default();
    let mut kept = Kept { modules: Default::default(), entries: Vec::new(), classes: Default::default(), tables: Default::default(), hours: 0 };
    let (mut captured, mut holes) = (0, std::collections::BTreeSet::new());
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        let state = step.long(0) as usize;
        let mut text = format!("hour {}\n", step.hour);
        hour(&Damaged { inner: &memory, seed: 0, rate }, base, state, &mut kept, &mut text);
        to.write_all(text.as_bytes())?;
        for hole in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert((captured, hole)); }
        captured += 1;
        if captured == captures {
            for seed in 1..=seeds {
                let mut text = format!("seed {seed}\n");
                hour(&Damaged { inner: &memory, seed, rate }, base, state, &mut kept, &mut text);
                to.write_all(text.as_bytes())?;
                memory.told.borrow_mut().holes.clear();
            }
            break;
        }
    }
    to.flush()?;
    if captured != captures { return Err(format!("the trace has {captured} captures").into()) }
    for (hour, (address, len)) in &holes { eprintln!("{hour} {address} {len}") }
    Ok(())
}
