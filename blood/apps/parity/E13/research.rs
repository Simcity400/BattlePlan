#![allow(warnings)]
#[macro_use]
mod line;
mod aimed;
mod made;
mod pages;
mod projects;
mod rows;
mod trace;

use engine_deployment::{carmy_upgrades_status as upgrades, cdeployment_status as deployment, subunit_designs as designs, unit_bonuses as bonuses};
use engine_native::{ccountry, cequipment_variant::pool::DivisionSource, creferenced_division_template::Span, cunit};
use engine_native_memory::{Memory, memory::{RecordLayout, RecordSources}, country_identity::Country, cpdx_array::Array, read, walk::{Buffer, Outcome}};
use engine_research::{ctechnology, ctechnology_sharing_group as sharing, ctechnology_status as status, ctechnology_template as template, research_inputs as inputs, research_modifiers as modifiers};
use engine_trace::format::Kind;
use std::{error::Error, io::Write as _};
use trace::{MORE, Reader, Replayed};

trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { use std::fmt::Write as _; let _ = write!(out, " {self}"); } })* } }
whole!(u8, i8, u16, i16, u32, i32, u64, i64, usize);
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
fn done(result: Result<(), &'static str>) -> Result<u8, &'static str> { result.map(|()| 0) }


struct Damaged<'a, M: Memory> { inner: &'a M, seed: u64, rate: u64, aims: &'a [u64] }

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
        let words = from / 8..=(end - 1) / 8;
        let hit: Vec<u64> = if self.rate == 0 { self.aims.iter().copied().filter(|word| words.contains(word)).collect() } else { words.filter(|&word| mixed(word, self.seed) % self.rate == 0).collect() };
        for word in hit {
            let h = mixed(word, self.seed);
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

impl Put for Span { fn put(&self, out: &mut String) { self.start.put(out); self.len.put(out) } }
impl Put for ccountry::RosterSpan { fn put(&self, out: &mut String) { self.start.put(out); self.count.put(out) } }

fn digest<T>(of: &[T], bytes: impl Fn(&T, &mut Vec<u8>)) -> u64 {
    let mut all = Vec::new();
    for one in of { bytes(one, &mut all) }
    all.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

fn countries<M: Memory>(memory: &M, base: usize, state: usize) -> Vec<Country> {
    let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return Vec::new() };
    (1..reader.count()).filter_map(|slot| reader.at(slot).ok().flatten()).collect()
}
fn text(bytes: &[u8], start: usize, len: usize) -> Text<'_> { Text(&bytes[start..start + len]) }


fn definitions(out: &mut String, tag: &str, dictionary: &template::Dictionary<'_>) {
    let outcome = dictionary.outcome();
    line!(out, tag, outcome);
    if count_of(outcome) == 0 { return }
    let mut rows: Vec<_> = dictionary.entries.iter().filter(|entry| entry.copied).map(|entry| entry.row).collect();
    rows.sort_by_key(|row| row.database_index);
    for r in &rows { line!(out, tag, r, text(dictionary.names, r.id_start, r.id_len)) }
}

fn research<M: Memory>(memory: &M, base: usize, state: usize, every: &[Country], out: &mut String) {
    let input_settings = inputs::Context::read(memory, base);
    let modifier_settings = modifiers::Context::read(memory, base);
    line!(out, "settings", input_settings.map(|settings| settings.digest()), modifier_settings.map(|settings| settings.digest()));
    let (mut groups, mut members) = (Vec::new(), Vec::new());
    let walk = sharing::walk(memory, base, state, &mut groups, &mut members);
    line!(out, "sharing", walk.groups);
    for r in &groups[..count_of(walk.groups)] { line!(out, "sharing group", r) }
    for r in &members[..count_of(walk.members)] { line!(out, "sharing member", r) }

    let (mut entries, mut names) = (Vec::new(), Vec::new());
    let mut dictionary = template::Dictionary::new(&mut entries, &mut names);
    let (mut rows, mut pointers, mut end) = (Vec::new(), Vec::new(), 0);
    for country in every {
        let outcome = status::walk_technologies(memory, base, country.pointer, country.id, (&mut rows, &mut pointers), end, &mut dictionary);
        line!(out, "technologies", country.id, outcome, status::land_doctrine_level(memory, base, country.pointer));
        for i in end..end + count_of(outcome) { line!(out, "technology", rows[i], pointers[i]) }
        end += count_of(outcome);
    }
    definitions(out, "definition", &dictionary);

    let (mut entries, mut names) = (Vec::new(), Vec::new());
    let mut whole = template::Dictionary::new(&mut entries, &mut names);
    for part in every.chunks(every.len() / 3 + 1) {
        let (mut entries, mut names, mut admissions) = (Vec::new(), Vec::new(), Vec::new());
        let mut dictionary = template::Dictionary::instances(&mut entries, &mut names, &mut admissions);
        for country in part {
            let outcome = status::walk_technologies(memory, base, country.pointer, country.id, (&mut Vec::<ctechnology::Row>::new(), &mut Vec::new()), 0, &mut dictionary);
            line!(out, "technologies of a part", outcome);
        }
        let merged = whole.merge_attempts(memory, &admissions);
        line!(out, "merged", done(merged), admissions.len());
    }
    definitions(out, "merged definition", &whole);

    let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return };
    modifiers::scripted_sharing_roster(true);
    let mut witnesses = modifiers::Witnesses::default();
    for (i, &country) in every.iter().enumerate() {
        let mut rows = Vec::new();
        let outcome = status::walk_slots(memory, base, country.pointer, country.id, &mut rows);
        line!(out, "slots", country.id, outcome);
        for r in &rows[..count_of(outcome)] { line!(out, "slot", r) }

        let (mut rows, mut spent) = (Vec::new(), Vec::new());
        let (slots, applied, at) = inputs::walk_country_buffer_with_status(memory, base, country.pointer, country.id, input_settings, Buffer::Growing(&mut rows), Buffer::Growing(&mut spent));
        line!(out, "inputs", slots, applied, at);
        rows.truncate(count_of(slots));
        spent.truncate(count_of(applied));
        for r in &rows { line!(out, "input", r) }
        for r in &spent { line!(out, "bonus", r) }
        if !matches!(slots, Outcome::Rows { .. }) { continue }

        let mut found = Vec::new();
        let known = if i % 3 == 0 { 0 } else { at };
        let outcome = modifiers::grants::walk_country_with_applied_certified_with_witnesses(memory, base, &reader, country, modifier_settings, &rows, known, &spent, Buffer::Growing(&mut found), i % 2 == 0, &mut witnesses);
        line!(out, "modifiers", outcome);
        for r in &found[..count_of(outcome)] { line!(out, "modifier", r) }
        if i % 5 != 0 { continue }
        let mut found = Vec::new();
        let outcome = modifiers::walk_country_buffer_certified(memory, base, &reader, country, modifier_settings, &rows, Buffer::Growing(&mut found), i % 2 == 1);
        line!(out, "modifiers alone", outcome);
        for r in &found[..count_of(outcome)] { line!(out, "modifier alone", r) }
        let mut found = Vec::new();
        let outcome = modifiers::walk_country_buffer_certified(memory, base, &reader, country, modifier_settings, &[], Buffer::Growing(&mut found), true);
        line!(out, "groups alone", outcome);
        for r in &found[..count_of(outcome)] { line!(out, "group alone", r) }
    }
}


#[derive(Default)]
struct Designs { rows: Vec<designs::Row>, values: Vec<i64>, requirements: Vec<deployment::LocalRequirement>, tokens: Vec<u32>, grants: Vec<bonuses::Grant>, stats: Vec<bonuses::Stat>, needs: Vec<designs::ModuleNeed> }
impl Designs {
    fn buffers(&mut self) -> designs::Buffers<'_> { designs::Buffers::growing(&mut self.rows, &mut self.values, &mut self.requirements, &mut self.tokens, &mut self.grants, &mut self.stats, &mut self.needs) }
    fn lines(&self, out: &mut String, tag: &str, walk: designs::Walk) {
        line!(out, tag, walk.outcome);
        if count_of(walk.outcome) == 0 { return }
        for r in &self.rows[..count_of(walk.outcome)] { line!(out, tag, r) }
        let w = walk.written;
        line!(out, "design lists",
            digest(&self.values[..w.values], |v, to| to.extend(v.to_le_bytes())),
            digest(&self.requirements[..w.requirements], |v, to| { to.extend(v.archetype_token.to_le_bytes()); to.extend(v.amount_raw.to_le_bytes()) }),
            digest(&self.tokens[..w.tokens], |v, to| to.extend(v.to_le_bytes())),
            digest(&self.grants[..w.grants], |v, to| { to.extend(v.category_token.to_le_bytes()); to.extend([v.add, v.display_as_percentage]); to.extend((v.stats.start as u64).to_le_bytes()); to.extend((v.stats.len as u64).to_le_bytes()) }),
            digest(&self.stats[..w.grant_stats], |v, to| { to.extend(v.selector.to_le_bytes()); to.extend(v.value_raw.to_le_bytes()) }),
            digest(&self.needs[..w.module_needs], |v, to| { to.extend(v.group.to_le_bytes()); to.extend(v.token.to_le_bytes()); to.extend(v.amount.to_le_bytes()) }));
    }
}

fn divisions<M: Memory>(memory: &M, every: &[Country]) -> Vec<(DivisionSource, u32)> {
    let mut found = Vec::new();
    for country in every {
        let Some(list) = Array::read(memory, country.pointer + ccountry::DIVISIONS, 8) else { continue };
        for i in 0..list.count.min(2_000) {
            let Some(pointer) = list.element(i, 8).and_then(|at| read::<u64>(memory, at)).filter(|&at| at != 0) else { continue };
            let Some(division) = read::<u64>(memory, (pointer as usize).wrapping_add(cunit::HANDLE)) else { continue };
            found.push((DivisionSource { pointer: pointer as usize, division, template: 0, country: country.id }, country.canonical_slot));
        }
    }
    found
}

fn changed(before: deployment::Deployment, i: usize) -> deployment::Deployment {
    if i % 8 == 7 { deployment::Deployment { clones: Array { data: before.clones.data, count: before.clones.count + 1 }, ..before } } else { before }
}

fn training<M: Memory>(memory: &M, base: usize, state: usize, every: &[Country], armies: &[(DivisionSource, u32)], out: &mut String) {
    for &country in every { line!(out, "templates", deployment::template_state(memory, base, country)) }
    let (mut conveyors, mut lines, mut manpower, mut equipment, mut names, mut custom) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = deployment::walk(memory, base, state, &mut conveyors, &mut lines, &mut manpower, &mut equipment, &mut names, &mut custom);
    line!(out, "training", walk.conveyors);
    for r in &conveyors[..count_of(walk.conveyors)] { line!(out, "conveyor", r, text(&names, r.name_start, r.name_len)) }
    for r in &lines[..count_of(walk.lines)] { line!(out, "line", r, text(&custom, r.custom_name_start, r.custom_name_len)) }
    for r in &manpower[..count_of(walk.manpower)] { line!(out, "line manpower", r) }
    for r in &equipment[..count_of(walk.equipment)] { line!(out, "line equipment", r) }

    let (mut rows, mut targets, mut grants, mut stats, mut labels) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = bonuses::walk(memory, base, state, bonuses::Buffers::growing(&mut rows, &mut targets, &mut grants, &mut stats, &mut labels));
    line!(out, "unit bonuses", walk.outcome);
    if count_of(walk.outcome) != 0 {
        for r in &rows[..count_of(walk.outcome)] { line!(out, "unit bonus", r, text(&labels, r.label.start, r.label.len)) }
        for r in &targets[..walk.written.targets] { line!(out, "bonus target", r) }
        for r in &grants[..walk.written.grants] { line!(out, "bonus grant", r) }
        for r in &stats[..walk.written.stats] { line!(out, "bonus stat", r) }
    }

    let (mut all, mut before) = (Designs::default(), Vec::new());
    let mut globals = 0;
    let walk = designs::walk_selected(memory, base, state, all.buffers(), None, |range| globals = range.end, |_| designs::DesignSelection::Read, |visit| before.push(visit));
    all.lines(out, "design", walk);
    line!(out, "global designs", if count_of(walk.outcome) == 0 { 0 } else { globals });
    let place = |visits: &[designs::DesignVisit], country: Country| visits.iter().position(|visit| visit.country == country);
    let (mut some, mut visits) = (Designs::default(), Vec::new());
    let walk = designs::walk_selected(memory, base, state, some.buffers(), None, |_| {}, |country| match place(&before, country) {
        Some(i) if i % 4 == 1 => designs::DesignSelection::Share { confirm: None },
        Some(i) if i % 4 >= 2 => designs::DesignSelection::Share { confirm: before[i].deployment.map(|before| changed(before, i)) },
        _ => designs::DesignSelection::Read,
    }, |visit| visits.push(visit));
    some.lines(out, "some design", walk);
    for visit in &visits { line!(out, "design visit", visit.country, visit.deployment, visit.rows.start, visit.read) }
    let same = |expected: &[Country]| designs::countries_match(memory, base, state, expected.len(), |i, country| expected[i] == country);
    let mut other = every.to_vec();
    if let Some(last) = other.last_mut() { last.id += 1 }
    line!(out, "same countries", same(every), same(&other), same(&every[every.len().min(1)..]));

    let (mut rows, mut requirements, mut before) = (Vec::new(), Vec::new(), Vec::new());
    let walk = deployment::walk_local_subunits_selected(memory, base, state, &mut rows, &mut requirements, |_| deployment::LocalSelection::Read, |visit| before.push(visit));
    let local = |out: &mut String, tag: &str, walk: deployment::LocalSubunitWalk, rows: &[deployment::LocalSubunitRow], requirements: &[deployment::LocalRequirement]| {
        line!(out, tag, walk.outcome);
        for r in &rows[..count_of(walk.outcome)] { line!(out, tag, r, Every(&requirements[r.requirements.start..r.requirements.start + r.requirements.len])) }
    };
    local(out, "local battalion", walk, &rows, &requirements);
    let held = |i: usize| deployment::HeldLocalSubunits { rows: &rows[before[i].rows.clone()], requirements: &requirements };
    let (mut some, mut wanted, mut visits) = (Vec::new(), Vec::new(), Vec::new());
    let walk = deployment::walk_local_subunits_selected(memory, base, state, &mut some, &mut wanted, |country| match before.iter().position(|visit| visit.country == country) {
        Some(i) if i % 4 == 1 => deployment::LocalSelection::Carry(held(i)),
        Some(i) if i % 4 >= 2 => deployment::LocalSelection::Confirm { deployment: changed(before[i].deployment.unwrap(), i), held: held(i) },
        _ => deployment::LocalSelection::Read,
    }, |visit| visits.push(visit));
    local(out, "some battalion", walk, &some, &wanted);
    for visit in &visits { line!(out, "battalion visit", visit.country, visit.deployment, visit.rows.start, visit.read) }

    let sources: Vec<_> = armies.iter().map(|(source, _)| *source).collect();
    let (mut groups, mut requests, mut deliveries, mut produced) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let walk = upgrades::walk(memory, base, &sources, &mut groups, &mut requests, &mut deliveries, &mut produced);
    line!(out, "upgrades", walk.groups, walk.requests, walk.deliveries, walk.produced);
    for r in &groups[..count_of(walk.groups)] { line!(out, "upgrade group", r) }
    for r in &requests[..count_of(walk.requests)] { line!(out, "upgrade request", r) }
    for r in &deliveries[..count_of(walk.deliveries)] { line!(out, "upgrade delivery", r) }
    for r in &produced[..count_of(walk.produced)] { line!(out, "upgrade design", r) }
}


fn hour<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let every = countries(memory, base, state);
    let armies = divisions(memory, &every);
    line!(out, "countries", every.len(), armies.len());
    aimed::group(0);
    research(memory, base, state, &every, out);
    aimed::group(1);
    training(memory, base, state, &every, &armies, out);
    aimed::group(2);
    projects::projects(memory, base, state, &every, out);
    aimed::group(3);
    projects::occupation(memory, base, state, &every, out);
    aimed::group(4);
    projects::characters(memory, base, state, out);
    aimed::group(5);
    projects::visibility(memory, base, state, &armies, out);
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [exe, trace, captures, seeds, rate, out, games] = &args[..] else { return Err("usage: research GAME_EXE TRACE CAPTURES SEEDS RATE OUT GAMES".into()) };
    let (captures, seeds, rate, games): (u32, u64, u64, u64) = (captures.parse()?, seeds.parse()?, rate.parse()?, games.parse()?);
    let beside = std::path::Path::new(out).with_file_name("edits");
    let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(exe)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    engine_executable::executable_tables::enter(Some(engine_executable::executable_tables::initialize_executable(std::path::Path::new(exe))?));
    let mut memory = Replayed::default();
    let (mut captured, mut holes) = (0, std::collections::BTreeSet::new());
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        let state = step.long(0) as usize;
        if games == 0 {
            let mut text = format!("hour {}\n", step.hour);
            hour(&Damaged { inner: &memory, seed: 0, rate, aims: &[] }, base, state, &mut text);
            to.write_all(text.as_bytes())?;
        }
        for hole in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert((captured, hole)); }
        captured += 1;
        if captured == captures {
            for game in 1..=games {
                let every = countries(&memory, base, state);
                let stay = if rate == 0 { made::few(&every, game) } else { every };
                let mut edits = made::make(&memory, base, state, game, &stay);
                if rate == 0 { made::leave(&memory, state, &stay, &mut edits) }
                std::fs::write(beside.with_extension(game.to_string()), made::write(&edits))?;
                let edited = made::Edited { inner: &memory, edits };
                let mut aims = Vec::new();
                if rate == 0 {
                    let watched = aimed::Watched::new(&edited);
                    hour(&Damaged { inner: &watched, seed: 0, rate, aims: &[] }, base, state, &mut String::new());
                    aims = (1..=seeds).map(|seed| watched.aims(seed)).collect();
                    let lines: Vec<String> = aims.iter().map(|words| words.iter().map(u64::to_string).collect::<Vec<_>>().join(" ") + "\n").collect();
                    std::fs::write(beside.with_file_name(format!("aims.{game}")), lines.concat())?;
                }
                for seed in 0..=seeds {
                    let mut text = format!("seed {}\n", game * 1_000 + seed);
                    let aims = (seed as usize).checked_sub(1).and_then(|at| aims.get(at)).map_or(&[][..], Vec::as_slice);
                    hour(&Damaged { inner: &edited, seed, rate, aims }, base, state, &mut text);
                    to.write_all(text.as_bytes())?;
                }
                memory.told.borrow_mut().holes.clear();
            }
            if games != 0 { break }
            for seed in 1..=seeds {
                let mut text = format!("seed {seed}\n");
                hour(&Damaged { inner: &memory, seed, rate, aims: &[] }, base, state, &mut text);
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
