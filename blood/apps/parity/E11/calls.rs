use engine_decisions::{border_effect_demand as border, cdecision_status as decisions, ctargeted_decision::TargetKind, decision_runtime as runtime};
use engine_events::{
    building_damage_sites as damage, ccountry_experience_status as experience, cevent_scope as scope, cnuke, equipment_destruction as destruction,
    event_feed_sites::{self as feed, provenance}, experience_gain_sites as gains, incoming_diplomatic_action_queue as offers, map_event_sites as map, nuclear_strike_sites as strikes, operation_outcome_sites as operations,
    politics_sites as politics, script_event_registry as registry,
};
use engine_focus::cnational_focus_progress as focus;
use engine_mutations::{country_input_mutations as inputs, raid_mutations as raids, railway_mutations as railways, script_flag_mutations as flags, script_variable_mutations as variables, air_wing_equipment_mutations as wings, building_mutations};
use engine_native::equipment_entry;
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, walk::{Buffer, Outcome}};
use engine_peace::{peace_action::{self, Form}, peace_conference, peace_settlement as settlement};
use engine_power_balance::{power_balance_definition::Token as Name, power_balance_manager as balances};
use engine_scripts::saved_event_targets as saved;

pub trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { use std::fmt::Write as _; let _ = write!(out, " {self}"); } })* } }
whole!(u8, i8, u16, i16, u32, i32, u64, i64, usize);
impl Put for bool { fn put(&self, out: &mut String) { u8::from(*self).put(out) } }
impl Put for () { fn put(&self, out: &mut String) { out.push_str(" done") } }
impl Put for &'static str { fn put(&self, out: &mut String) { out.push(' '); out.push_str(self) } }
impl<T: Put> Put for Option<T> { fn put(&self, out: &mut String) { match self { Some(value) => value.put(out), None => out.push_str(" -") } } }
impl<T: Put> Put for Result<T, &'static str> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(why) => { out.push_str(" !"); out.push_str(why) } } } }
impl<T: Put> Put for Result<T, raids::Unreadable> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(_) => out.push_str(" !") } } }
impl<T: Put, const N: usize> Put for [T; N] { fn put(&self, out: &mut String) { self.iter().for_each(|value| value.put(out)) } }
impl<T: Put> Put for Vec<T> { fn put(&self, out: &mut String) { self.len().put(out); out.push_str(" ["); self.iter().for_each(|value| value.put(out)); out.push_str(" ]") } }
impl<A: Put, B: Put> Put for (A, B) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out) } }
impl<A: Put, B: Put, C: Put> Put for (A, B, C) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out); self.2.put(out) } }
impl Put for Array { fn put(&self, out: &mut String) { self.data.put(out); self.count.put(out) } }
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
pub struct Text<'a>(pub &'a [u8]);
impl Put for Text<'_> { fn put(&self, out: &mut String) { use std::fmt::Write as _; out.push_str(" x"); for byte in self.0 { let _ = write!(out, "{byte:02x}"); } } }

macro_rules! cells { ($of:ty: $($field:ident)*) => { impl Put for $of { fn put(&self, out: &mut String) { $(self.$field.put(out);)* } } } }
macro_rules! numbered { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { (*self as u32).put(out) } })* } }
numbered!(decisions::Container, TargetKind, Form, feed::Source, game_values::building_damage::Cause, game_values::equipment_destruction::Cause, destruction::Disposition);
cells!(cnuke::Row: country nuke_type amount_raw ready);
cells!(experience::Row: country army_raw army_daily_raw army_daily_training_raw navy_raw navy_daily_raw navy_daily_training_raw air_raw air_daily_raw armies_for_training_raw);
cells!(offers::Row: country ordinal handle status action_type actor original_actor recipient original_recipient hour last_command_hour);
cells!(peace_conference::Row: id ordinal current_turn finalized);
cells!(decisions::Counts: taken re_enable remove timed targeted_timed targeted);
cells!(runtime::Record: pointer definition days lifecycle flags country_target numeric_target);
cells!(scope::Operands: country random bindings state references strategic_region combat_context_unrecorded target_storage_unrecorded tooltip_storage_unrecorded);
cells!(politics::Owner: pointer country instance politics);
cells!(feed::CountryIdentity: reference id instance);
cells!(feed::Operands: source hour actor target);
cells!(registry::Delayed: pointer definition scope originator remaining);
cells!(registry::Pending: instance definition scope originator due_hour);
cells!(equipment_entry::Row: source_ordinal variant_handle amount_raw variant_pointer);
cells!(damage::Snapshot: building health_raw attacker attribution_failed victim state province building_type native_cause cause game_hour);
cells!(map::Resistance: province controller overlord);
cells!(map::Building: building_type province controller);
cells!(strikes::Strike: launcher nuke_type province state owner controller);
cells!(strikes::Unit: handle class owner strength organisation manpower);
cells!(operations::Row: owner id target definition_token completion_hour terminal bonus detected);
cells!(gains::Owner: pointer country);
cells!(settlement::Transfer: state taker automatic);
cells!(settlement::Subject: overlord subject);
cells!(peace_action::Row: token taker giver negotiator status cost form state flags country_operand puppet_auxiliary ship ratio name_key);
cells!(engine_power_balance::power_balance_record::MemberRow: record ordinal country daily_raw weekly_raw daily_present weekly_present daily_flags weekly_flags);
impl Put for destruction::DeletionContext {
    fn put(&self, out: &mut String) { match self { Self::Ignore => out.push_str(" ignore"), Self::Queue => out.push_str(" queue"), Self::Loss(cause) => { out.push_str(" loss"); cause.put(out) } Self::Transfer(to) => { out.push_str(" transfer"); to.put(out) } } }
}
impl Put for destruction::QueuedContext {
    fn put(&self, out: &mut String) { match self { Self::Ignore => out.push_str(" ignore"), Self::Loss(cause) => { out.push_str(" loss"); cause.put(out) } Self::Transfer(to) => { out.push_str(" transfer"); to.put(out) } } }
}

pub const RECEIVERS: [inputs::Receiver; 28] = {
    use inputs::Receiver::*;
    [Country, Interception, Manpower, RelationStatus, WarRelation, CountryCharacters, PoliticalStatus, Party, Character, Scientist, ResearchSlot, SharedResearchSlot, TechnologyStatus, Technology, SharedTechnology,
     SharedTechnologyStatus, CompletedTechnology, ProgramStatus, FocusProgress, Project, FactionSharing, License, DiplomacyStatus, Subjects, StateOwner, StateController, TagPointer, Every]
};
pub const RAID_RECEIVERS: [raids::Receiver; 14] = {
    use raids::Receiver::*;
    [State, StatePool, OriginState, Origin, CountryResources, StrategicAir, CountryTag, EveryCountry, PoolCapacity, Province, Route, OriginRoute, RouteSender, EveryRoute]
};

#[derive(Default)]
pub struct Kept { war: Option<feed::WarPending>, damage: Option<damage::Snapshot> }

const ROOM: usize = 4096;

pub fn call<M: Memory>(memory: &M, base: usize, line: &str, kept: &mut Kept, out: &mut String) {
    let words: Vec<&str> = line.split(' ').collect();
    let wide = |i: usize| words[i].parse::<u64>().unwrap();
    let at = |i: usize| wide(i) as usize;
    let small = |i: usize| wide(i) as u32;
    macro_rules! say { ($($value:expr),*) => {{ out.push_str(line); out.push_str(" ="); $($value.put(out);)* out.push('\n'); }} }
    macro_rules! row { ($($value:expr),*) => {{ out.push_str(words[0]); out.push_str(" :"); $($value.put(out);)* out.push('\n'); }} }
    macro_rules! table { ($outcome:expr, $rows:expr) => {{ let outcome = $outcome; say!(outcome); for r in &$rows[..count(outcome)] { row!(r) } }} }
    match words[0] {
        "nukes" => { let mut rows = Vec::new(); table!(cnuke::walk(memory, base, at(1), &mut rows), rows) }
        "experience" => { let mut rows = Vec::new(); table!(experience::walk(memory, base, at(1), &mut rows), rows) }
        "offers" => { let mut rows = Vec::new(); table!(offers::walk(memory, base, at(1), &mut rows), rows) }
        "conferences" => { let mut rows = Vec::new(); table!(peace_conference::walk(memory, base, at(1), &mut rows), rows) }
        "saved" => {
            let (mut rows, mut text) = (Vec::new(), Vec::new());
            let walk = saved::walk(memory, base, at(1), &mut rows, &mut text);
            say!(walk.outcome);
            for r in &rows[..count(walk.outcome)] { row!(r.ordinal, Text(&text[r.name_start..r.name_start + r.name_len]), r.state, r.country, r.character, r.live, r.character_leader) }
        }
        "random" => {
            let (mut rows, mut text) = (Vec::new(), Vec::new());
            let walk = decisions::walk_random_items(memory, base, at(1), &mut rows, &mut text);
            say!(walk.outcome);
            for r in &rows[..count(walk.outcome)] { row!(r.country, r.ordinal, Text(&text[r.token_start..r.token_start + r.token_len]), r.count, r.target) }
        }
        "border" => {
            let (mut tokens, mut stack, mut events) = (Vec::new(), Vec::new(), Vec::new());
            let walk = border::walk(memory, base, at(1), &mut tokens, &mut stack, &mut events);
            let found = match walk.outcome {
                Outcome::Unavailable { reason } => Err(reason),
                _ => {
                    let tokens = &tokens[..walk.len];
                    let (mut names, mut bytes) = (vec![border::Name::default(); tokens.len()], vec![0; tokens.iter().map(|token| token.len).sum()]);
                    border::copy_names(memory, tokens, &mut names, &mut bytes).map(|_| (names, bytes))
                }
            };
            match found {
                Err(why) => say!(Err::<(), _>(why)),
                Ok((names, bytes)) => { say!(names.len()); for n in names { row!(Text(&bytes[n.start..n.start + n.len])) } }
            }
        }
        "balances" => {
            let (mut records, mut members, mut ranges, mut overrides, mut text) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
            let census = balances::walk(memory, base, at(1), balances::Buffers { records: Buffer::Growing(&mut records), members: Buffer::Growing(&mut members), ranges: Buffer::Growing(&mut ranges), overrides: Buffer::Growing(&mut overrides), text: Buffer::Growing(&mut text) });
            let name = |of: Name| Text(of.bytes(&text).unwrap());
            if let Outcome::Unavailable { reason } = census.records { say!(Err::<(), _>(reason)); return }
            say!(census.records, census.members, census.ranges, census.overrides);
            for r in &records[..count(census.records)] { row!(r.ordinal, r.value_raw, name(r.balance), name(r.left), name(r.right), name(r.trending), name(r.active_range)) }
            for r in &members[..count(census.members)] { row!(r) }
            for r in &ranges[..count(census.ranges)] { row!(r.record, r.ordinal, name(r.identity)) }
            for r in &overrides[..count(census.overrides)] { row!(r.record, r.ordinal, name(r.side), name(r.gfx)) }
        }
        "focus" => {
            let (mut rows, mut completed, mut text) = (Vec::new(), Vec::new(), Vec::new());
            let walk = focus::walk(memory, base, at(1), small(2), &mut rows, &mut completed, &mut text);
            let name = |of: Option<focus::TokenSpan>| of.map(|of| Text(&text[of.start..of.start + of.len]));
            say!(walk.outcome, walk.completed_outcome);
            for r in &rows[..count(walk.outcome)] { row!(r.country, name(r.tree), name(r.current), name(r.continuous), r.progress, r.paused, r.completed_count) }
            for r in &completed[..count(walk.completed_outcome)] { row!(r.country, r.ordinal, name(Some(r.token))) }
        }
        "decisions" | "wanted" => {
            let (mut rows, mut text) = (Vec::new(), Vec::new());
            let walk = if words[0] == "decisions" {
                decisions::walk(memory, base, at(1), &mut rows, &mut text)
            } else {
                let (mut names, mut bytes) = (Vec::new(), Vec::new());
                for word in &words[3..] { let name = unhex(word); names.push(border::Name { start: bytes.len(), len: name.len() }); bytes.extend(name) }
                decisions::walk_with_description_demand_buffer(memory, base, at(1), at(2), Buffer::Growing(&mut rows), Buffer::Growing(&mut text), border::Demand { names: &names, bytes: &bytes })
            };
            say!(walk.outcome, walk.counts);
            for r in &rows[..count(walk.outcome)] {
                row!(r.container, r.ordinal, Text(&text[r.token_start..r.token_start + r.token_len]), r.days, r.lifecycle, r.target_kind, r.country_target, r.numeric_target, r.ignore, r.description_seed)
            }
        }
        "runtime_list" => say!(runtime::array(memory, at(1), wide(2) as u8)),
        "runtime" => say!(runtime::record(memory, base, at(1), wide(2) as u8)),
        "settlement" | "bids" => {
            let (mut winners, mut losers, mut actions, mut transfers, mut subjects, mut names) =
                (vec![0; ROOM], vec![0; ROOM], vec![settlement::Action::default(); ROOM], vec![settlement::Transfer::default(); ROOM], vec![settlement::Subject::default(); ROOM], vec![0; ROOM * 16]);
            let output = settlement::Output { winners: Buffer::Growing(&mut winners), losers: Buffer::Growing(&mut losers), actions: Buffer::Growing(&mut actions), transfers: Buffer::Growing(&mut transfers), subjects: Buffer::Growing(&mut subjects), name_bytes: Buffer::Growing(&mut names) };
            let got = if words[0] == "bids" { settlement::copy_bids(memory, base, at(1), output) } else { settlement::copy(memory, base, at(1), output) };
            assert_eq!(got.omitted, 0);
            say!(got.id, got.failure, got.winners, got.losers, got.actions, got.transfers, got.subjects);
            row!(winners[..got.winners].to_vec(), losers[..got.losers].to_vec());
            for a in &actions[..got.actions] {
                let name = if a.name_len <= 15 { &a.name_inline[..a.name_len] } else { &names[a.name_start..a.name_start + a.name_len] };
                row!(a.country, a.turn, a.ordinal, a.operands, Text(name))
            }
            for t in &transfers[..got.transfers] { row!(t) }
            for s in &subjects[..got.subjects] { row!(s) }
        }
        "demand" => say!(politics::daily_record_demand(memory, base, at(1))),
        "lexical" => say!(politics::lexical_key_demand(memory, base)),
        "buildings" => say!(damage::building_count(memory, base)),
        "pending" => { let mut rows = Vec::new(); let walk = registry::walk_pending(memory, at(1), |row| { rows.push(row); Ok(()) }); say!(walk, rows) }
        "pending_last" => say!(registry::pending_last(memory, at(1), small(2))),
        "fired" => { let mut rows = Vec::new(); let walk = registry::walk_fired(memory, at(1), |row| { rows.push(row); Ok(()) }); say!(walk, rows) }
        "delayed" => {
            let list = registry::delayed_array(memory, at(1));
            say!(list);
            if let Ok(list) = list { for i in 0..=list.count.min(200) { row!(registry::delayed_at(memory, base, list, i)) } }
        }
        "scope" => {
            let mut room = 1;
            loop {
                let (mut nodes, mut index) = (vec![scope::Node::default(); room], vec![scope::IndexSlot::default(); room * 2 + 1]);
                let graph = scope::copy_graph(memory, base, at(1), &mut nodes, &mut index);
                if graph.failure.is_some() && graph.required > room { room *= 2; continue }
                match graph.failure { Some(why) => say!(Err::<(), _>(why)), None => { say!(graph.len); for node in &nodes[..graph.len] { row!(node.operands) } } }
                break
            }
        }
        "command_owner" => say!(politics::command_owner(memory, base, at(1))),
        "country_owner" => say!(politics::country_owner(memory, base, at(1))),
        "status_owner" => say!(politics::status_owner(memory, base, at(1))),
        "party" => {
            let party = politics::party_literal(memory, base, at(1));
            let text = party.map(|party| party.map(|(_, literal)| { let mut bytes = vec![0; literal.len]; literal.copy(memory, &mut bytes).map(|()| bytes) }));
            say!(party.map(|party| party.map(|(id, literal)| (id, literal.address, literal.len))));
            if let Ok(Some(text)) = text { row!(text.as_deref().map(Text).map_err(|why| *why)) }
        }
        "blockade" => say!(politics::blockade_cost(at(1), wide(2) as i64)),
        "war_before" => {
            let pending = feed::war_before(memory, base, feed::WarFrame { rsp_before_call: at(1), rcx: at(2), rdx: at(3), rdi: at(4) });
            say!(pending.as_ref().map(feed::WarPending::operands).map_err(|why| *why));
            kept.war = pending.ok();
        }
        "war_returned" => match kept.war.take() { Some(pending) => say!(feed::war_returned(memory, base, pending)), None => say!("nothing") },
        "annex" => say!(feed::annex_before(memory, base, feed::AnnexFrame { rbp: at(1), r8: at(2), r9: wide(3) })),
        "world_hour" => say!(provenance::World::new(memory, base).and_then(|world| world.hour().map(|hour| (world.state_pointer(), hour)))),
        "world_country" => say!(provenance::World::new(memory, base).and_then(|world| world.country_and_object(small(1)))),
        "world_country_at" => say!(provenance::World::new(memory, base).and_then(|world| world.country_at(at(1)))),
        "world_object" => say!(provenance::World::new(memory, base).and_then(|world| world.country_record(at(1)))),
        "world_prefetched" => {
            let state = at(1);
            let arrays = [0x310, 0x340].map(|offset| Array::read(memory, state.wrapping_add(offset), if offset == 0x310 { 8 } else { 4 }));
            let arrays = if let [Some(one), Some(two)] = arrays { Some([one, two]) } else { None };
            say!(provenance::World::from_prefetched(memory, base, state, arrays).and_then(|world| world.country_object(at(2))))
        }
        "world_verify" => say!(provenance::World::new(memory, base).and_then(|world| world.verify_country_identity(at(1), small(2), small(3)))),
        "world_war" => say!(provenance::World::new(memory, base).and_then(|world| world.war_endpoints(at(1)))),
        "world_conference" => say!(provenance::World::new(memory, base).and_then(|world| world.conference(at(1)))),
        "state_owner" => say!(provenance::state_owner(memory, base, at(1))),
        "route" => {
            let callers: &[provenance::Caller] = match at(1) { 8 => &provenance::DIPLOMACY_CALLERS, 9 => &provenance::CIVIL_WAR_CALLERS, 10 => &provenance::STATE_OWNER_CALLERS, i => provenance::ENTRIES[i].callers };
            say!(provenance::route(base, callers, at(2)))
        }
        "deletion" => say!(destruction::deletion_context(base, at(1)), destruction::queued_context(base, at(1)), destruction::land_cause(base, at(1)), destruction::air_cause(base, at(1))),
        "places" => say!(destruction::classification_sites(base).is_ok(), feed::war_source_sites(base).is_ok()),
        "cleanup" => say!(destruction::cleanup(memory, base)),
        "current_state" => say!(destruction::current_state(memory, base, at(1))),
        "army" => {
            say!(destruction::army_identity(memory, base, at(1)));
            row!(destruction::is_army(memory, base, at(1)));
            row!(destruction::army_owner(memory, at(1)));
            row!(destruction::army_expeditionary_owner(memory, at(1)));
            row!(destruction::merge_owner(memory, at(1)));
            row!(destruction::fake_intel_division(memory, at(1)));
        }
        "air_owner" => say!(destruction::air_owner(memory, at(1))),
        "garrison_owner" => say!(destruction::garrison_owner(memory, at(1))),
        "pools" => {
            let ids: Vec<_> = destruction::SITES.iter().map(|site| destruction::pool(at(1), site.id)).collect();
            say!(ids, destruction::reserve_pool(at(1)))
        }
        "reserve_owner" => say!(destruction::reserve_owner(memory, base, at(1))),
        "snapshot" => { let mut rows = vec![equipment_entry::Row::default(); ROOM]; let read = destruction::snapshot(memory, base, at(1), &mut rows); say!(read.map(|len| rows[..len].to_vec())) }
        "amount" => say!(destruction::variant_amount(memory, base, at(1), at(2), &mut vec![0; ROOM * 16])),
        "touched" => {
            let mut rows = vec![equipment_entry::Row::default(); ROOM];
            let read = destruction::touched_reserves_if(memory, base, at(1), |variant| variant / 16 % 3 != 0, &mut rows);
            say!(read.map(|len| rows[..len].to_vec()))
        }
        "removals" => {
            let mut some = [1, 2].map(|i| { let mut rows = vec![equipment_entry::Row::default(); ROOM]; let len = destruction::snapshot(memory, base, at(i), &mut rows).unwrap_or(0); rows.truncate(len); rows });
            let [before, after] = &mut some;
            let mut gone = Vec::new();
            let result = destruction::removals(before, after, |design, loss| gone.push((design, loss)));
            say!(result, gone)
        }
        "merge" => {
            say!(destruction::merge_input_count(memory, at(1)));
            let mut armies = vec![0; ROOM];
            let merged = destruction::merge_armies(memory, base, at(1), &mut armies);
            row!(merged.map(|(survivor, len)| (survivor, armies[..len].to_vec())));
        }
        "merge_reserves" => say!(destruction::merge_reserves(memory, base, at(1))),
        "deliveries" => { let mut pools = Vec::new(); let read = destruction::canceled_delivery_pools(memory, base, at(1), wide(2) != 0, |pool| { pools.push(pool); Ok(()) }); say!(read, pools) }
        "damage" => {
            let before = damage::snapshot(memory, base, at(1), at(2), at(3), at(4), wide(5) as i32);
            say!(before);
            if let Ok(before) = &before { row!(damage::attribution(memory, base, before)); row!(damage::applied_damage(memory, base, before)) }
            kept.damage = before.ok();
        }
        "damaged" => match kept.damage.take() { Some(before) => say!(damage::applied_damage(memory, base, &before), damage::attribution(memory, base, &before)), None => say!("nothing") },
        "map_world" => say!(map::game_state(memory, base), map::hour(memory, at(1)), map::fog(memory, base), map::scripted_map_mode(memory, base)),
        "map_fields" => say!(map::province_id(memory, at(1)), map::unit_owner(memory, at(1)), map::general_owner(memory, at(1)), map::reference(memory, at(1))),
        "intel" => {
            let list = map::intel(memory, at(1));
            say!(list);
            if let Ok(list) = list { let mut some = vec![(0, 0); at(3)]; let read = map::intel_entries(memory, list, at(2), &mut some); row!(read.map(|()| some)) }
        }
        "unit_province" => say!(map::unit_province(memory, base, at(1), at(2))),
        "resistance" => say!(map::resistance(memory, base, at(1), at(2))),
        "activity" => say!(map::activity_key(memory, at(1))),
        "level_health" => say!((-2..=12).map(|level| map::level_health(memory, at(1), level)).collect::<Vec<_>>()),
        "map_building" => say!(map::building(memory, at(1), at(2))),
        "strike" => say!(strikes::strike(memory, base, at(1), at(2), at(3))),
        "struck" => { let mut units = Vec::new(); let read = strikes::units(memory, base, at(1), |unit| units.push(unit)); say!(read, units) }
        "operation" => {
            let seen = operations::observe(memory, base, at(1));
            say!(seen.as_ref().map(|seen| (seen.row, seen.description_len())).map_err(|why| *why));
            if let Ok(seen) = seen { let mut bytes = vec![0; seen.description_len()]; let read = seen.copy_description(memory, &mut bytes); row!(read.map(|()| Text(&bytes))) }
        }
        "gain" => say!(gains::owner(memory, base, at(1)).map(|(owner, _)| owner)),
        "countries" => {
            let mut ids = Vec::new();
            let named = inputs::countries(memory, base, RECEIVERS[at(1)], at(2), at(3), &mut |id| ids.push(id));
            say!(named.then_some(ids))
        }
        "link" => say!(inputs::of_link(memory, base, small(1))),
        "rosters" => say!(inputs::slot_roster(memory, at(1)), inputs::unit_leader_counts(memory, at(1)), inputs::faction_sharing_base(memory, at(1))),
        "raid" => {
            let receiver = RAID_RECEIVERS[at(1)];
            say!(raids::state(memory, receiver, at(2), at(4)), raids::site_country(memory, receiver, at(2), at(3), at(4)), raids::route_country(memory, receiver, at(2), at(3)), raids::country(memory, at(2)), raids::origin_route_kind(memory, at(2)))
        }
        "railway" => say!(railways::province(memory, at(1))),
        "context" => say!(variables::context_store(memory, at(1))),
        "arguments" => {
            use variables::Receiver as V;
            say!([V::First, V::Second, V::Table, V::Context].map(|receiver| variables::store(receiver, at(1), at(2))), [flags::Receiver::Manager, flags::Receiver::Rows].map(|receiver| flags::manager(receiver, at(1))),
                [wings::Receiver::Wing, wings::Receiver::Wings, wings::Receiver::Pool].map(|receiver| wings::pools(receiver, at(1), at(2))))
        }
        "building_sites" => say!(building_mutations::sites().map(|(i, site)| (i, site.name, site.rva.0)).collect::<Vec<_>>()),
        other => panic!("no such call: {other}"),
    }
}

fn count(outcome: Outcome) -> usize { match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 } }
pub fn unhex(word: &str) -> Vec<u8> { (1..word.len()).step_by(2).map(|i| u8::from_str_radix(&word[i..i + 2], 16).unwrap()).collect() }
