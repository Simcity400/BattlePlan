//! The readers of `engine-native-politics` and `engine-stability`.
use crate::{Put, Text, all, len, line, rows};
use engine_native::{ccharacter::manager, ccountry, cfaction, cfaction_member_status, cmodifier, ctechnology_sharing_faction, portrait_cache};
use engine_native_memory::{Memory, read, walk::{Buffer, Outcome}};
use engine_native_politics::{
    camera_root, ccountry_characters as characters, ccountry_leader, ccurrent_autonomy_status as autonomy, cfaction_program_status, cfaction_rule_status, character_portrait_entry, character_portraits,
    chuman, cpolitical_party as party, cpolitical_status as politics, modifier_breakdown as breakdown,
};
use engine_stability::{cfaction_upgrade_status as upgrades, country_roster, country_stability as stability, original_tag_lists, political_runtime_scalars};

impl Put for engine_native::crelation::subject::Name { fn put(&self, out: &mut String) { self.start.put(out); self.len.put(out) } }
impl Put for stability::Span { fn put(&self, out: &mut String) { self.start.put(out); self.len.put(out) } }
impl Put for stability::Kind { fn put(&self, out: &mut String) { (*self as u8).put(out) } }
rows! {
    politics::Row: last_election election_interval next_election_cache capital original_capital ruling_party has_elections;
    politics::IdeaRow: ordinal token_start token_len;
    politics::TimedIdeaRow: country ordinal token_start token_len days;
    politics::Parties: country status data count;
    politics::Ideas: country status data count;
    party::Row: id popularity is_ruling token_start token_len tag name_default name_start name_len long_name_start long_name_len;
    party::LeaderRow: country party ordinal character role leader_id;
    characters::Row: country ordinal character idea_start idea_len slot_start slot_len;
    characters::ActiveRow: country ordinal character;
    characters::Pool: country object data count;
    ccountry_leader::Row: character country ideology current_ideology current_ideology_failure;
    autonomy::Row: subject score lower_score upper_score last_modified_bits state previous next;
    character_portraits::PortraitRow: character portraits;
    chuman::Row: ordinal id country flags name_start name_len;
    chuman::ControllerRow: country count;
    cfaction_member_status::Upgrade: group token;
    cmodifier::Entry: key raw;
    breakdown::SourceValue: key raw;
    engine_native::ccountry_manpower::Row: ratio host legitimacy leaders exile_pool exile_cap;
    stability::InputRow: country manpower stability_raw war_support_raw at_war offensive_war defensive_war ruling_party_popularity_raw propaganda_stability_q15 coastal_protection_stability_raw bombing_q15 heroes_q15 convoys_q15 propaganda_war_support_q15 interception_sum_raw totals children;
    stability::LineRow: country line key kind identity identity_id secondary value text;
    camera_root::Camera: eye look_at viewport;
}

/// What a carry has of a country: the list it was read from, its pointers, the rows and their text.
struct Held<R> { list: (usize, usize, u32), pointers: Vec<usize>, rows: Vec<R>, text: Vec<u8>, whole: bool }
struct Carry<R> { held: Vec<(u32, Held<R>)>, said: String }
impl<R> Default for Carry<R> { fn default() -> Self { Self { held: Vec::new(), said: String::new() } } }
impl<R> Carry<R> {
    /// Every third country is always read anew.
    fn plan(&mut self, country: u32, list: (usize, usize, u32)) -> (usize, Option<(usize, usize)>) {
        let token = match self.held.iter().position(|held| held.0 == country) {
            Some(token) => token,
            None => { self.held.push((country, Held { list: (0, 0, 0), pointers: Vec::new(), rows: Vec::new(), text: Vec::new(), whole: false })); self.held.len() - 1 }
        };
        let held = &mut self.held[token].1;
        let kept = (held.whole && held.list == list && country % 3 != 0).then_some((held.rows.len(), held.text.len()));
        if kept.is_none() { held.whole = false; held.pointers.clear() }
        held.list = list;
        line!(&mut self.said, "carry plan", country, list, token, kept);
        (token, kept)
    }
    fn same(&mut self, token: usize, first: usize, chunk: &[usize]) -> bool {
        let same = self.held[token].1.pointers.get(first..first + chunk.len()) == Some(chunk);
        line!(&mut self.said, "carry same", token, first, chunk.len(), same);
        if !same { self.held[token].1.pointers.clear() }
        same
    }
    fn store(&mut self, token: usize, rows: Vec<R>, text: &[u8]) {
        let held = &mut self.held[token].1;
        line!(&mut self.said, "carry read", token, held.pointers.len(), rows.len(), text.len());
        held.rows = rows; held.text = text.to_vec(); held.whole = true;
    }
}
impl politics::LeaderCarry for Carry<party::LeaderRow> {
    fn plan(&mut self, list: &politics::Parties) -> (usize, Option<usize>) { let (token, kept) = self.plan(list.country, (list.status, list.data, list.count)); (token, kept.map(|kept| kept.0)) }
    fn carry(&mut self, token: usize, rows: &mut [party::LeaderRow]) { rows.copy_from_slice(&self.held[token].1.rows) }
    fn party(&mut self, token: usize, pointer: usize) { self.held[token].1.pointers.push(pointer) }
    fn character(&mut self, token: usize, pointer: usize) { self.held[token].1.pointers.push(pointer) }
    fn read(&mut self, token: usize, rows: &[party::LeaderRow]) { self.store(token, rows.to_vec(), &[]) }
}
impl politics::PartyCarry for Carry<party::Row> {
    fn plan(&mut self, list: &politics::Parties) -> (usize, Option<(usize, usize)>) { self.plan(list.country, (list.status, list.data, list.count)) }
    fn same_parties(&mut self, token: usize, first: usize, chunk: &[usize]) -> bool { self.same(token, first, chunk) }
    fn carry(&mut self, token: usize, rows: &mut [party::Row], text: &mut [u8]) { rows.copy_from_slice(&self.held[token].1.rows); text.copy_from_slice(&self.held[token].1.text) }
    fn party(&mut self, token: usize, pointer: usize) { self.held[token].1.pointers.push(pointer) }
    fn read(&mut self, token: usize, _: Outcome, rows: &[party::Row], text: &[u8]) { self.store(token, rows.to_vec(), text) }
}
impl politics::IdeaCarry for Carry<politics::IdeaRow> {
    fn plan(&mut self, list: &politics::Ideas) -> (usize, Option<(usize, usize)>) { self.plan(list.country, (list.status, list.data, list.count)) }
    fn same_ideas(&mut self, token: usize, first: usize, chunk: &[usize]) -> bool { self.same(token, first, chunk) }
    fn carry(&mut self, token: usize, rows: &mut [politics::IdeaRow], text: &mut [u8]) { rows.copy_from_slice(&self.held[token].1.rows); text.copy_from_slice(&self.held[token].1.text) }
    fn idea(&mut self, token: usize, pointer: usize) { self.held[token].1.pointers.push(pointer) }
    fn read(&mut self, token: usize, _: Outcome, rows: &[politics::IdeaRow], text: &[u8]) { self.store(token, rows.to_vec(), text) }
}
impl characters::AvailableCarry for Carry<characters::Row> {
    fn plan(&mut self, pool: &characters::Pool) -> (usize, Option<(usize, usize)>) { self.plan(pool.country, (pool.object, pool.data, pool.count)) }
    fn carry(&mut self, token: usize, rows: &mut [characters::Row], bytes: &mut [u8], start: usize) {
        let held = &self.held[token].1;
        rows.copy_from_slice(&held.rows); bytes.copy_from_slice(&held.text);
        for row in rows { row.idea_start += start; row.slot_start += start }
    }
    fn advisor(&mut self, token: usize, character: usize) { self.held[token].1.pointers.push(character) }
    fn read(&mut self, token: usize, rows: &[characters::Row], bytes: &[u8], start: usize) {
        let own = rows.iter().map(|row| characters::Row { idea_start: row.idea_start - start, slot_start: row.slot_start - start, ..*row }).collect();
        self.store(token, own, bytes)
    }
}

/// Some lists of portraits are not watched, some change in every pass, and the others never do.
struct Watch { pass: u64 }
impl portrait_cache::Changes for Watch {
    fn revision(&self, array: usize) -> Option<(u64, u64)> { let kind = array >> 4; (kind % 4 != 0).then_some((array as u64, if kind % 5 == 1 { self.pass } else { 0 })) }
}

#[derive(Default)]
pub struct Kept {
    leaders: Carry<party::LeaderRow>, parties: Carry<party::Row>, ideas: Carry<politics::IdeaRow>, advisors: Carry<characters::Row>,
    pass: u64, portraits: Vec<(portrait_cache::Cache, Vec<character_portrait_entry::Row<engine_native_memory::capture_text::Owned>>)>,
}

pub fn hour<M: Memory>(memory: &M, base: usize, state: usize, at: i32, kept: &mut Kept, out: &mut String) {
    parties(memory, base, state, kept, out);
    people(memory, base, state, kept, out);
    portraits(memory, base, state, kept, out);
    factions(memory, base, state, out);
    stabilities(memory, base, state, out);
    breakdowns(memory, base, state, out);
    rest(memory, base, state, at, out);
}

fn countries<M: Memory>(memory: &M, base: usize, state: usize) -> Vec<engine_native_memory::country_identity::Country> {
    let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return Vec::new() };
    (1..reader.count()).filter_map(|slot| reader.at(slot).ok().flatten()).collect()
}

fn texts(out: &mut String, tag: &str, walk: &politics::TokenWalk, text: &[u8]) { line!(out, tag, Text(&text[..walk.bytes_len])) }

fn parties<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    for country in countries(memory, base, state) {
        let reader = politics::Reader::new(memory, base, country.pointer);
        line!(out, "politics", country.id, reader.as_ref().map(|_| 0u8).map_err(|why| *why));
        let Ok(reader) = reader else { continue };
        line!(out, "status", reader.row(), reader.row_with_election_cache(false));
        let (mut rows, mut text) = (Vec::new(), Vec::new());
        let walk = reader.parties(&mut rows, 0, &mut text, 0);
        all(out, "party", walk.outcome, &rows);
        texts(out, "party text", &walk, &text);
        let (mut rows, mut text) = (Vec::new(), Vec::new());
        let walk = reader.parties_carried(country.id, Buffer::Growing(&mut rows), 0, Buffer::Growing(&mut text), 0, &mut kept.parties);
        out.push_str(&std::mem::take(&mut kept.parties.said));
        all(out, "carried party", walk.outcome, &rows);
        texts(out, "carried party text", &walk, &text);
        let mut rows = Vec::new();
        let walk = reader.party_leaders(country.id, &mut rows);
        all(out, "leader", walk, &rows);
        let mut rows = Vec::new();
        let walk = reader.party_leaders_carried(country.id, Buffer::Growing(&mut rows), &mut kept.leaders);
        out.push_str(&std::mem::take(&mut kept.leaders.said));
        all(out, "carried leader", walk, &rows);
        let (mut rows, mut text) = (Vec::new(), Vec::new());
        let walk = reader.ideas(&mut rows, &mut text);
        all(out, "idea", walk.outcome, &rows);
        texts(out, "idea text", &walk, &text);
        let (mut rows, mut text) = (Vec::new(), Vec::new());
        let walk = reader.ideas_carried(country.id, Buffer::Growing(&mut rows), Buffer::Growing(&mut text), &mut kept.ideas);
        out.push_str(&std::mem::take(&mut kept.ideas.said));
        all(out, "carried idea", walk.outcome, &rows);
        texts(out, "carried idea text", &walk, &text);
        let (mut rows, mut text) = (Vec::new(), Vec::new());
        let walk = reader.timed_ideas(country.id, &mut rows, &mut text);
        all(out, "timed idea", walk.outcome, &rows);
        texts(out, "timed idea text", &walk, &text);
    }
    let (mut rows, mut text) = (Vec::new(), Vec::new());
    let walk = politics::walk_timed_ideas(memory, base, state, &mut rows, &mut text);
    all(out, "all timed idea", walk.outcome, &rows);
    texts(out, "all timed idea text", &walk, &text);
}

fn people<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    let (mut rows, mut text) = (Vec::new(), Vec::new());
    let walk = characters::walk(memory, base, state, &mut rows, &mut text);
    all(out, "advisor", walk.outcome, &rows);
    line!(out, "advisor text", Text(&text[..walk.bytes_len]));
    let (mut rows, mut text) = (Vec::new(), Vec::new());
    let walk = characters::walk_available_carried(memory, base, state, &mut rows, &mut text, &mut kept.advisors, &|country| country % 7 != 5);
    out.push_str(&std::mem::take(&mut kept.advisors.said));
    all(out, "available", walk.outcome, &rows);
    line!(out, "available text", Text(&text[..walk.bytes_len]));
    let (mut active, mut retired) = (Vec::new(), Vec::new());
    let walk = characters::walk_records(memory, base, state, &mut active, &mut retired);
    all(out, "active", walk[0], &active);
    all(out, "retired", walk[1], &retired);
    let mut rows = Vec::new();
    let walk = ccountry_leader::walk(memory, base, state, Buffer::Growing(&mut rows));
    all(out, "leader role", walk, &rows);
    let (mut rows, mut text) = (Vec::new(), Vec::new());
    let walk = autonomy::walk(memory, base, state, &mut rows, &mut text);
    all(out, "autonomy", walk.outcome, &rows);
    line!(out, "autonomy text", Text(&text[..walk.bytes_len]));
    let (mut rows, mut text) = (Vec::new(), Vec::new());
    let walk = chuman::walk(memory, base, state, &mut rows, &mut text);
    all(out, "human", walk.outcome, &rows);
    line!(out, "human text", Text(&text[..walk.bytes_len]));
    for unset in [vec![true, false, true, false, true, false, true, false], vec![false; 40], vec![true]] {
        let (mut rows, mut text) = (Vec::new(), Vec::new());
        let walk = chuman::walk_decided(memory, base, state, &mut rows, &mut text, &unset);
        all(out, "decided human", walk.outcome, &rows);
        line!(out, "decided human text", Text(&text[..walk.bytes_len]));
    }
    let mut rows = Vec::new();
    let walk = chuman::walk_controllers(memory, base, state, &mut rows);
    all(out, "controller", walk, &rows);
}

fn portraits<M: Memory>(memory: &M, base: usize, state: usize, kept: &mut Kept, out: &mut String) {
    let mut census = manager::PortraitCensus::try_new(1 << 16).unwrap();
    census.begin(base, state);
    let mut count = 0;
    let known = manager::visit(memory, base, state, |entry| { census.push(manager::PortraitIdentity { pointer: entry.pointer, character: entry.id }); count += 1; Ok(()) });
    census.finish(count);
    while kept.portraits.len() < 4 { kept.portraits.push((portrait_cache::Cache::new(1 << 16).unwrap(), Vec::new())) }
    // Whole without a census, then three parts with one, and each part again when nothing may have changed.
    for (index, part, parts, quiet) in [(0, 0, 1, false), (1, 0, 3, false), (1, 0, 3, true), (2, 1, 3, false), (2, 1, 3, true), (3, 2, 3, true)] {
        if !quiet { kept.pass += 1 }
        let watch = Watch { pass: kept.pass };
        let (cache, entries) = &mut kept.portraits[index];
        let mut rows = Vec::new();
        let walk = character_portraits::PortraitWalk { part, parts, observation: Some((cache, &watch)), census: (index != 0 && known.is_ok()).then_some(&census), quiet_unchanged: quiet };
        let walk = character_portraits::walk_portraits(memory, base, state, &mut rows, entries, walk);
        all(out, "portraits", walk.outcome, &rows);
        let counts = &kept.portraits[index].0.counts;
        line!(out, "portrait counts", counts.reused_characters, counts.reused_entries, counts.read_characters);
        if matches!(walk.outcome, Outcome::Unavailable { .. }) { continue }
        for entry in &kept.portraits[index].1[..walk.len] { line!(out, "portrait", entry.category, entry.size, entry.is_set, entry.kind, Text(entry.identity.as_bytes())) }
    }
}

fn factions<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let mut pointers = Vec::new();
    let _ = cfaction::walk_with(memory, base, state, &mut Vec::new(), &mut Vec::new(), |pointer, _| pointers.push(pointer));
    for faction in pointers {
        let mut programs = Vec::new();
        let done = cfaction_program_status::read_into(memory, base, faction, &mut programs);
        line!(out, "programmes", done.map(|()| programs.len()));
        if done.is_ok() { for program in &programs { line!(out, "programme", program) } }
        let mut rules = Vec::new();
        let done = cfaction_rule_status::read_into(memory, base, faction, &mut rules);
        line!(out, "rules", done.map(|()| rules.len()));
        if done.is_ok() { for rule in &rules { line!(out, "rule", rule) } }
        let status = upgrades::authenticate(memory, base, faction);
        line!(out, "upgrades", status.as_ref().map(|_| 0u8).map_err(|why| *why));
        let Ok(status) = status else { continue };
        let mut own = Vec::new();
        let done = status.member_upgrades_into(memory, &mut own);
        line!(out, "member upgrades", done.map(|()| own.len()));
        if done.is_ok() { for row in &own { line!(out, "member upgrade", row) } }
        let mut research = ctechnology_sharing_faction::Snapshot::default();
        let done = status.research_into(memory, &mut research);
        line!(out, "research", done.map(|()| (research.base_raw, research.countries.len(), research.bonuses.len())));
        if done.is_ok() { for country in &research.countries { line!(out, "research country", country) } for bonus in &research.bonuses { line!(out, "research bonus", bonus) } }
        let mut doctrines = Vec::new();
        let done = status.doctrine_into(memory, &mut doctrines);
        line!(out, "doctrines", done.map(|()| doctrines.len()));
        if done.is_ok() { for doctrine in &doctrines { line!(out, "doctrine", doctrine) } }
        let slots = status.slots(memory);
        line!(out, "seats", slots);
        let Ok(slots) = slots else { continue };
        for ordinal in 0..slots.count.min(20) + 1 {
            let mut slot = upgrades::Slot::default();
            let done = status.slot_into(memory, slots, ordinal, &mut slot);
            line!(out, "seat", done.map(|()| (slot.owner_country, slot.advisor_character, slot.spymaster_change_hour)));
            if done.is_err() { continue }
            for modifier in [&slot.spymaster, &slot.modifier] { line!(out, "seat modifier", Text(&modifier.name)); for entry in &modifier.entries { line!(out, "seat entry", entry) } }
        }
    }
}

fn stabilities<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let keys = stability::Keys::resolve(memory, base);
    line!(out, "stability keys", keys.map(|keys| (keys.keys, keys.table, keys.current(memory, base))));
    let Ok(keys) = keys else { return };
    let context = stability::Context::read(memory, base, state, keys);
    if let Err(why) = &context { line!(out, "stability context", *why) }
    let Ok(context) = context else { return };
    line!(out, "stability context", context.manpower_enabled, context.defines, context.world_tension_raw, Text(&context.language));
    line!(out, "stability digest", context.digest());
    let Ok(reader) = ccountry::Reader::new(memory, base, state) else { return };
    let (mut memo, mut scratch) = (stability::Memo::default(), stability::Scratch::vacant());
    for country in countries(memory, base, state) {
        let (mut input, mut lines, mut text) = (stability::InputRow::default(), Vec::new(), Vec::new());
        let mut timing = stability::WalkTiming::new(0);
        let walk = stability::walk_country_memo_timed_or_carry(memory, base, &reader, country, &context, &mut memo, &mut scratch, &mut input, &mut lines, &mut text, 0, 0, None, &mut timing);
        match walk {
            Err(why) => line!(out, "stability", country.id, why),
            Ok(walk) => {
                line!(out, "stability", country.id, walk.line_fingerprint);
                line!(out, "stability input", input);
                all(out, "stability line", walk.walk.lines, &lines);
                line!(out, "stability text", Text(&text[..walk.walk.bytes_len]));
            }
        }
    }
}

fn nodes(out: &mut String, tag: &str, nodes: &Result<Vec<breakdown::Node>, &'static str>) {
    match nodes {
        Err(why) => line!(out, tag, *why),
        Ok(nodes) => { line!(out, tag, nodes.len()); for node in nodes { line!(out, "node", node.children, node.value, Text(&node.name)) } }
    }
}
fn sources(out: &mut String, tag: &str, done: Result<(), &'static str>, nodes: &[breakdown::SourceNode]) {
    line!(out, tag, done.map(|()| nodes.len()));
    if done.is_err() { return }
    for node in nodes { line!(out, "source", node.children, Text(&node.name)); for value in &node.values { line!(out, "source value", value) } }
}

const POWER_BALANCE_RECORDS: usize = 8;
const POWER_BALANCE_STRIDE: usize = 0x190;
fn breakdowns<M: Memory>(memory: &M, base: usize, state: usize, out: &mut String) {
    let mut keys: Vec<u32> = stability::Keys::resolve(memory, base).map(|keys| keys.keys.iter().flatten().copied().collect()).unwrap_or_default();
    keys.extend([0x98, 0x99, 0x20e, 0x213]);
    for country in countries(memory, base, state).into_iter().step_by(4) {
        let root = country.pointer + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR;
        nodes(out, "tree", &breakdown::tree(memory, base, root, keys[0]));
        nodes(out, "printed", &breakdown::printed_nodes(memory, base, root, keys[country.id as usize % keys.len()]));
        match breakdown::printed_keys(memory, base, root, &keys) {
            Err(why) => line!(out, "printed keys", why),
            Ok(trees) => for tree in &trees { nodes(out, "printed key", tree) },
        }
        let mut own = Vec::new();
        let done = breakdown::source_nodes(memory, root, |ordinal, node| { if ordinal as usize != own.len() { return Err("out of order") } own.push(node); Ok(()) });
        sources(out, "sources", done, &own);
        let mut own = Vec::new();
        let done = breakdown::source_nodes_filtered(memory, root, |key| key % 3 == 1, |ordinal, node| { if ordinal as usize != own.len() { return Err("out of order") } own.push(node); Ok(()) });
        sources(out, "filtered sources", done, &own);
    }
    let Some(manager) = read::<u64>(memory, state + engine_native::cgame_state::POWER_BALANCE_MANAGER).filter(|&manager| manager != 0) else { return };
    let Some(records) = engine_native_memory::cpdx_array::Array::read(memory, manager as usize + POWER_BALANCE_RECORDS, POWER_BALANCE_STRIDE) else { return };
    for ordinal in 0..records.count.min(40) {
        let record = records.element(ordinal, POWER_BALANCE_STRIDE).unwrap();
        for balance in [breakdown::balance(memory, base, record), breakdown::balance_sources(memory, record).map(|sources| breakdown::Balance { sources, ..Default::default() })] {
            match balance {
                Err(why) => line!(out, "balance", why),
                Ok(balance) => {
                    line!(out, "balance", balance.sources.len());
                    for source in &balance.sources { line!(out, "balance source", Text(source)) }
                    nodes(out, "daily", &Ok(balance.daily));
                    nodes(out, "weekly", &Ok(balance.weekly));
                }
            }
        }
    }
}

fn rest<M: Memory>(memory: &M, base: usize, state: usize, at: i32, out: &mut String) {
    let mut ids = Vec::new();
    let roster = country_roster::capture(memory, base, state, &mut ids);
    line!(out, "roster", roster.len);
    if let Ok(count) = roster.len { for id in &ids[..count] { line!(out, "slot", id) } }
    let (mut buckets, mut members) = (Vec::new(), Vec::new());
    let tags = original_tag_lists::capture(memory, state, &mut buckets, &mut members);
    line!(out, "original tags", tags.len);
    if let Ok(count) = tags.len {
        for bucket in &buckets[..count] { line!(out, "tag list", bucket.start, bucket.len) }
        for member in &members[..tags.demand.members] { line!(out, "tag", member) }
    }
    let scalars = political_runtime_scalars::capture(memory, base, at);
    line!(out, "scalars", scalars.sample_hour, scalars.values);
    let idler = engine_sites::at(base, engine_native_parts::cin_game_idler::SINGLETON_A_RVA).and_then(|at| read::<u64>(memory, at));
    line!(out, "camera", idler, idler.and_then(|idler| camera_root::read_camera(memory, idler as usize)));
    let _ = len;
}
