#[path = "../src/pages.rs"]
mod pages;
#[path = "../src/trace.rs"]
mod trace;

use engine_equipment::{cequipment_upgrades_instance as upgrades, equipment_module_container as modules};
use engine_native::{ccountry, cequipment_variant as designs, cgame_state, cproduction_status as production, cscript_flag, cstate, cunit, cunit_supply_inputs, equipment_entry, fixed_layout};
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, memory::{RecordLayout, RecordSources}, read, walk::{Buffer, Outcome}};
use engine_production::{
    attrition_modifier_breakdown as trees, cbuilding_production_line as queues, construction_ic_sites as sites, cpurchase_contract as contracts, crailway_production_line as rail_lines,
    line_output_sites as output, market_ledger as ledger, nindustrial_organisation_corganisation as organisations, production_modifiers as modifiers,
};
use engine_railways::{
    cprovince_railway_info as info, crailway_manager as rails, crailway_manager::{fresh_inputs, selected_inputs}, disrupted_supply_bucket as disrupted, rail_neighbor,
    railway_gun_counter_inputs as guns, railway_gun_speed, sprovince_supply_data as supply,
};
use engine_resources::{ccountry_resources as amounts, clend_lease_exchange as lease, cresource_exchange as trades, cstrategic_resource as kinds, resource_map as map, state_resource_entry as deposits, trade_opinion};
use engine_trace::format::Kind;
use game_values::industrial_organisations as values;
use std::{cell::RefCell, collections::{BTreeSet, HashMap}, error::Error, io::Write as _};
use trace::{MORE, Reader, Replayed};

trait Put { fn put(&self, out: &mut String); }
macro_rules! whole { ($($of:ty),*) => { $(impl Put for $of { fn put(&self, out: &mut String) { use std::fmt::Write as _; let _ = write!(out, " {self}"); } })* } }
whole!(u8, u16, i16, u32, i32, u64, i64, usize);
impl Put for bool { fn put(&self, out: &mut String) { u8::from(*self).put(out) } }
impl Put for () { fn put(&self, out: &mut String) { out.push_str(" 0") } }
impl Put for &'static str { fn put(&self, out: &mut String) { out.push_str(" !"); out.extend(self.chars().map(|letter| if letter == ' ' { '_' } else { letter })) } }
impl<T: Put> Put for Option<T> { fn put(&self, out: &mut String) { match self { Some(value) => value.put(out), None => out.push_str(" -") } } }
impl<T: Put> Put for Result<T, &'static str> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(why) => why.put(out) } } }
impl<T: Put, const N: usize> Put for [T; N] { fn put(&self, out: &mut String) { self.iter().for_each(|value| value.put(out)) } }
impl<A: Put, B: Put> Put for (A, B) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out) } }
impl<A: Put, B: Put, C: Put> Put for (A, B, C) { fn put(&self, out: &mut String) { self.0.put(out); self.1.put(out); self.2.put(out) } }
struct Every<'a, T>(&'a [T]);
impl<T: Put> Put for Every<'_, T> { fn put(&self, out: &mut String) { self.0.len().put(out); out.push_str(" ["); self.0.iter().for_each(|value| value.put(out)); out.push_str(" ]") } }
impl<T: Put> Put for Vec<T> { fn put(&self, out: &mut String) { Every(self).put(out) } }
struct Text<'a>(&'a [u8]);
impl Put for Text<'_> { fn put(&self, out: &mut String) { use std::fmt::Write as _; out.push_str(" x"); for byte in self.0 { let _ = write!(out, "{byte:02x}"); } } }
impl Put for Array { fn put(&self, out: &mut String) { self.data.put(out); self.count.put(out) } }
impl Put for Outcome {
    fn put(&self, out: &mut String) {
        match self {
            Outcome::Rows { len } => len.put(out),
            Outcome::Truncated { len, unread_rows } => { len.put(out); out.push_str(" without"); unread_rows.put(out) }
            Outcome::Unavailable { reason } => reason.put(out),
        }
    }
}
impl Put for cunit_supply_inputs::Failure {
    fn put(&self, out: &mut String) {
        use cunit_supply_inputs::Failure::*;
        out.push_str(match self { Unreadable => " unreadable", InvalidOrigins => " invalid", OriginsChanged => " changed", OriginsCapacity { .. } | Allocation => " room" })
    }
}
impl Put for Result<usize, cunit_supply_inputs::Failure> { fn put(&self, out: &mut String) { match self { Ok(value) => value.put(out), Err(failure) => failure.put(out) } } }
macro_rules! fields { ($($of:ty { $($name:ident)* })*) => { $(impl Put for $of { fn put(&self, out: &mut String) { $(self.$name.put(out);)* } })* } }
fields! {
    kinds::Row { id token active factory_cost }
    amounts::Row { country resource produced adjustment imported used special_total production_demand to_export base_export exported }
    deposits::Row { state resource ordinal amount }
    lease::Row { giver exchange kind variant receiver amount_raw }
    lease::Identity { id giver receiver }
    lease::Term { variant amount_raw }
    lease::TermPool { allow_zero equipment }
    lease::Terms { identity monthly percentage once active_since fuel_daily_raw fuel_percentage_raw }
    lease::ScheduleHeader { counts allow_zero }
    lease::ScheduleItem { mode ordinal variant amount_raw }
    trades::Row { id exporter importer resource import_ordinal export_ordinal convoys_assigned convoys_required efficiency_a efficiency_b delivered required_factories assigned_factories no_trade_influence no_resources }
    map::RouteKey { class country other }
    map::OriginRow { state country list ordinal efficiency route_factor local_resources_factor bad convoys convoys_base route_address }
    map::RightsRow { ordinal state resource holder }
    map::OilRow { country factor }
    map::TemporaryRow { state resource amount }
    map::ClientRow { owner_ordinal other_ordinal address handle category owner other route bad convoys efficiency convoys_base route_address }
    map::RouteRow { key kind from to source_state destination_state path_start path_len }
    map::RegionWeightRow { region weight }
    map::RegionalRow { country region efficiency }
    modules::Row { variant source_ordinal slot definition_token definition_active definition_pointer }
    upgrades::Row { variant source_ordinal definition_token definition_pointer level }
    disrupted::Row { country bucket_index province node_type value }
    supply::Row { province controller_index capital_country_index supply_node_level naval_base_level flags }
    rails::RailHeader { manager rail provinces }
    info::Row { province cooldown_ticks building_bound }
    rail_neighbor::Row { from_province to_province level }
    fresh_inputs::RailwayBuildingRow { province building selection }
    fresh_inputs::RailwayBuildingState { building }
    fresh_inputs::RailwayBuildingHealth { level healthy partial }
    fresh_inputs::StateFractionRow { state fraction }
    selected_inputs::SelectionRow { levels pair_count building_level }
    selected_inputs::LevelSpan { first len positive }
    cunit::MapCombatReference { combat kind }
    cunit_supply_inputs::Demand { count value }
    cunit_supply_inputs::Origin { province requested received }
    cunit_supply_inputs::Inputs { asked received from_state air_drops disruption division_demand airplane_demand ship_demand origins_len }
    guns::EtaOperands { numerator current_speed }
    guns::FreshEta { sample_hour maximum_speed land_supply_factor orders_group }
    modifiers::Context { start cap gain balance factory_speed retention conversion module_mask bonus_keys }
    modifiers::Country { country accumulator power_raw slot }
    trees::Request { accumulator key }
    contracts::Row { id seller buyer speed convoys_assigned convoys_total route_efficiency_sum_raw route_days factory_cic_progress_raw equipment_transfer_progress_raw collected_raw completed_deliveries }
    ledger::Equipment { variant amount_raw }
    ledger::Pool { allow_zero equipment }
    ledger::PriceLevel { variant level }
    ledger::Subsidy { cic_raw archetype kind targets trigger }
    ledger::Country { country stockpile price_levels subsidies subsidy_total_raw auto_send_market_access }
    ledger::Draft { equipment price_levels subsidies }
    equipment_entry::Row { source_ordinal variant_handle amount_raw variant_pointer }
    queues::Row { id country queue_ordinal active_factories cost speed produced priority amount created_hour building_type target_flags target_location target_state target_country repair_levels }
    queues::FactoryUse { kind building_type repairing factories }
    rail_lines::Row { id country queue_ordinal active_factories cost speed produced priority amount created_hour base_level target_level completed current_segment remaining_cost }
    sites::Identity { country building_type target_flags target_location target_state target_country route_first route_last }
    sites::Completion { line identity hour cancelled }
    sites::AdvanceLevels { line amount repair_levels level healthy_level }
    sites::Operands { line identity bank cost speed repair partner instant }
    organisations::Row { reference country ordinal owner token }
    organisations::HistoryRow { organisation variant units design_hour }
    organisations::details::Row { organisation country state unlocked queued allowed_policies tasks variables flags }
    values::State { research_bonus_raw task_capacity research_assign_cost_raw production_assign_cost_raw design_team_change_cost funds_gain_factor_raw size_cost_factor_raw funds_raw size points upgrades queue_index policy cooldown_hour source_location }
    values::Policy { token cost days country name cached_score_raw }
    values::Technology { country handle index token }
    values::Task { technology line }
    values::Variable { name value_raw }
    values::Variables { seed entries }
    cscript_flag::Row { token set_hour value remaining_days }
}
impl Put for output::RocketTick { fn put(&self, out: &mut String) { self.country.put(out); self.variant.put(out); self.spent_raw.put(out); self.instant_raw.put(out); self.failure.reason().put(out) } }

macro_rules! line { ($out:expr, $tag:expr $(, $value:expr)* $(,)?) => {{ $out.push_str($tag); $($value.put($out);)* $out.push('\n'); }} }
macro_rules! table { ($out:expr, $many:expr, $one:expr, $outcome:expr, $rows:expr) => {{ let outcome = $outcome; line!($out, $many, outcome); for row in &$rows[..count_of(outcome)] { line!($out, $one, row); } }} }

fn count_of(outcome: Outcome) -> usize { match outcome { Outcome::Rows { len } | Outcome::Truncated { len, .. } => len, Outcome::Unavailable { .. } => 0 } }

struct Damaged<'a> { inner: &'a Replayed, seed: u64, rate: u64, made: &'a HashMap<u64, u64> }

fn mixed(word: u64, seed: u64) -> u64 {
    let mut h = word ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

impl Damaged<'_> {
    fn known(&self, address: usize, to: &mut [u8]) -> bool {
        if self.made.is_empty() {
            let is_there = self.inner.copy(address, to);
            if self.seed == 0 && !is_there && to.len() <= 4_096 { for at in 0..to.len() { self.inner.copy(address.wrapping_add(at), &mut [0]); } }
            return is_there;
        }
        let words = address as u64 / 8..=(address + to.len() - 1) as u64 / 8;
        if !self.inner.copy(address, to) {
            for (at, byte) in to.iter_mut().enumerate() {
                let place = address + at;
                if self.made.contains_key(&(place as u64 / 8)) { continue }
                let mut one = [0];
                if !self.inner.copy(place, &mut one) { return false }
                *byte = one[0];
            }
        }
        for word in words {
            let Some(value) = self.made.get(&word) else { continue };
            for (at, byte) in value.to_le_bytes().into_iter().enumerate() {
                if let Some(to) = (word as usize * 8 + at).checked_sub(address).and_then(|at| to.get_mut(at)) { *to = byte }
            }
        }
        true
    }

    fn ask(&self, sources: RecordSources<'_>, layout: &RecordLayout<'_>, from: usize) {
        let rows: Vec<usize> = match sources {
            RecordSources::Strided { base, stride, count } => (from..count.max(from + 1_024)).filter_map(|row| row.checked_mul(stride)?.checked_add(base)).collect(),
            _ => (from..sources.len()).filter_map(|row| sources.pointer(row)).collect(),
        };
        for at in rows {
            for field in layout.fields() { if at != 0 && let Some(at) = at.checked_add(field.source_offset) { self.known(at, &mut vec![0; field.len]); } }
        }
    }
}

impl Memory for Damaged<'_> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let (from, end) = (address as u64, (address as u64).wrapping_add(to.len() as u64));
        if end < from || from < 0x1_0000 || end > 0x7fff_ffff_0000 { return false }
        if self.seed == 0 { return self.known(address, to) }
        let mut changes = Vec::new();
        for word in from / 8..=(end - 1) / 8 {
            let h = mixed(word, self.seed);
            if h % self.rate != 0 || !self.made.is_empty() && !self.made.contains_key(&word) { continue }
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
        if !self.known(address, to) { return false }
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
                    if self.seed == 0 && self.made.is_empty() { self.ask(sources, layout, row) }
                    return done;
                }
                done += 1;
            }
        }
        done
    }
}

struct Quiet;
impl designs::StatWitness for Quiet { fn quiet(&self) -> Result<designs::QuietToken, &'static str> { Ok(designs::QuietToken::new(1, 1)) } }

#[derive(Default)]
struct Places {
    countries: Vec<Country>,
    statuses: Vec<(u32, usize)>,
    queued: Vec<(usize, usize)>,
    products: Vec<(u32, usize)>,
    exchanges: Vec<usize>,
    stocks: Vec<usize>,
    manager: usize,
    contracts: Vec<(usize, u64)>,
    variants: Vec<designs::RegistryRow>,
    sources: Vec<cstate::Source>,
    organisations: Vec<(usize, u64, u32)>,
}

#[derive(Default)]
struct Heard { countries: Vec<(u32, usize)>, found: Vec<(usize, u64, u32)> }
impl organisations::Visitor for Heard {
    fn country(&mut self, country: &Country, status: usize) { self.countries.push((country.id, status)) }
    fn organisation(&mut self, pointer: usize, row: &organisations::Row) { self.found.push((pointer, row.reference, row.country)) }
}

fn listed(memory: &impl Memory, at: usize) -> Vec<usize> {
    let Some(list) = Array::read(memory, at, 8) else { return Vec::new() };
    (0..list.count.min(3_000)).filter_map(|index| read::<u64>(memory, list.element(index, 8)?)).filter(|&pointer| pointer != 0).map(|pointer| pointer as usize).collect()
}

fn places(memory: &impl Memory, base: usize, state: usize) -> Places {
    let mut found = Places::default();
    if let Ok(reader) = ccountry::Reader::new(memory, base, state) { found.countries = (1..reader.count()).filter_map(|slot| reader.at(slot).ok().flatten()).collect(); }
    for country in &found.countries {
        let pointer = |offset: usize| read::<u64>(memory, country.pointer + offset).filter(|&at| at != 0).map(|at| at as usize);
        if let Some(status) = pointer(ccountry::PRODUCTION_STATUS) {
            found.statuses.push((country.id, status));
            found.queued.extend(listed(memory, status + production::CONSTRUCTION_LINES).into_iter().map(|line| (status, line)));
            found.products.extend(listed(memory, status + production::LINES).into_iter().map(|line| (country.id, line)));
        }
        if let Some(resources) = pointer(ccountry::RESOURCES) { found.exchanges.extend(listed(memory, resources + lease::OUTGOING)) }
        if let Some(market) = pointer(ccountry::EQUIPMENT_MARKET_STATUS) && let Some(stock) = read::<u64>(memory, market).filter(|&at| at != 0) { found.stocks.push(stock as usize + ledger::STOCKPILE_EQUIPMENT) }
    }
    found.manager = read::<u64>(memory, state + cgame_state::MARKET_MANAGER).unwrap_or(0) as usize;
    if found.manager != 0 { found.contracts = listed(memory, found.manager).into_iter().map(|at| (at, read::<u64>(memory, at + contracts::ID_TYPE).unwrap_or(0))).collect(); }
    let outcome = designs::walk_registry(memory, base, state, &mut found.variants);
    found.variants.truncate(count_of(outcome));
    let mut sources = Vec::new();
    if matches!(cstate::walk_with(memory, base, state, &mut Vec::new(), |source| sources.push(source)), Outcome::Rows { .. }) { found.sources = sources }
    let mut heard = Heard::default();
    organisations::walk_with(memory, base, state, &mut Vec::new(), &mut Vec::new(), &mut Vec::new(), &mut heard);
    found.organisations = heard.found;
    found
}

#[derive(Default, Clone)]
struct Held { cooldowns: Vec<info::Row>, edges: Vec<rail_neighbor::Row>, buildings: Vec<fresh_inputs::RailwayBuildingRow>, levels: Vec<i32> }
struct One { location: rails::RailLocation, rows: Held }
#[derive(Default)]
struct Keep { header: Option<rails::RailHeader>, one: HashMap<u32, One>, batches: HashMap<u32, Held>, planned: HashMap<u32, rails::RailLocation>, now: Held, is_broken: bool, batch: u32, counts: [u64; 6] }

fn rebased(mut row: fresh_inputs::RailwayBuildingRow, first: usize) -> fresh_inputs::RailwayBuildingRow {
    if let Some(selection) = row.selection.as_mut() && let Ok(span) = selection.levels.as_mut() { span.first = first }
    row
}
impl Keep {
    fn add(&mut self, province: u32) {
        let Some(one) = self.one.get(&province) else { self.is_broken = true; return };
        let first = self.now.levels.len();
        self.now.cooldowns.extend(&one.rows.cooldowns);
        self.now.edges.extend(&one.rows.edges);
        self.now.buildings.push(rebased(one.rows.buildings[0], first));
        self.now.levels.extend(&one.rows.levels);
    }
}
impl rails::RailCarry for Keep {
    fn tables(&mut self, header: &rails::RailHeader) {
        self.counts[0] += 1;
        if self.header != Some(*header) { self.one.clear(); self.batches.clear(); }
        self.header = Some(*header);
        self.now = Held::default();
        self.is_broken = false;
    }
    fn quiet_batch(&mut self, first: u32, _count: u32) -> Option<rails::HeldBatch<'_>> {
        self.batch = first;
        if first % 192 != 0 { return None }
        self.batches.get(&first).map(|held| rails::HeldBatch { cooldowns: &held.cooldowns, edges: &held.edges, buildings: &held.buildings, levels: &held.levels })
    }
    fn carried_batch(&mut self) { self.counts[1] += 1 }
    fn plan(&mut self, location: &rails::RailLocation) -> (usize, bool) {
        self.counts[2] += 1;
        self.planned.insert(location.province, *location);
        (location.province as usize, location.province % 2 == 0 && self.one.get(&location.province).is_some_and(|one| one.location == *location))
    }
    fn held(&self, token: usize) -> Option<rails::InfoOutputs<'_>> {
        self.one.get(&(token as u32)).map(|one| rails::InfoOutputs { cooldown: one.rows.cooldowns[0].cooldown_ticks, edges: &one.rows.edges, building: one.rows.buildings[0], levels: &one.rows.levels })
    }
    fn carried(&mut self, token: usize) { self.counts[3] += 1; self.add(token as u32) }
    fn read(&mut self, token: usize, outputs: Option<rails::InfoOutputs<'_>>) {
        let province = token as u32;
        let location = self.planned[&province];
        match outputs {
            Some(outputs) => {
                self.counts[4] += 1;
                let cooldown = info::Row { province, cooldown_ticks: outputs.cooldown, building_bound: info::building_bound(&location.identity) };
                let rows = Held { cooldowns: vec![cooldown], edges: outputs.edges.to_vec(), buildings: vec![rebased(outputs.building, 0)], levels: outputs.levels.to_vec() };
                self.one.insert(province, One { location, rows });
            }
            None => { self.counts[5] += 1; self.one.remove(&province); }
        }
        self.add(province)
    }
    fn read_batch(&mut self) {
        let now = std::mem::take(&mut self.now);
        if self.is_broken { self.batches.remove(&self.batch); } else { self.batches.insert(self.batch, now); }
        self.is_broken = false;
    }
}

#[derive(Default)]
struct Kept { rails: Keep, layout: Option<fixed_layout::Report> }

fn resource(memory: &impl Memory, base: usize, state: usize, at: &Places, out: &mut String) {
    let mut found = Vec::new();
    let outcome = kinds::walk(memory, base, &mut found);
    found.truncate(count_of(outcome));
    line!(out, "kinds", outcome);
    for row in &found { line!(out, "kind", row); }
    let mut rows = Vec::new();
    table!(out, "amounts", "amount", amounts::walk(memory, base, state, &found, &mut rows), rows);
    let (mut rows, mut heard) = (Vec::new(), Vec::new());
    let outcome = amounts::walk_buffer_with_country(memory, base, state, &found, Buffer::Growing(&mut rows), |country, resources| heard.push((country.id, resources)));
    line!(out, "heard amounts", outcome);
    if count_of(outcome) != 0 { line!(out, "heard amounts", heard); }
    let mut rows = Vec::new();
    table!(out, "deposits", "deposit", deposits::walk(memory, base, state, &mut rows), rows);
    let mut rows = Vec::new();
    table!(out, "leases", "lease", lease::walk(memory, base, state, &mut rows), rows);
    for &exchange in &at.exchanges {
        let identity = lease::identity(memory, base, exchange);
        line!(out, "lease identity", exchange, identity);
        let known = identity.unwrap_or_default();
        for id in [known.id, known.id ^ 1] {
            let mut terms = lease::Terms::default();
            let read = lease::terms(memory, base, exchange, lease::Identity { id, ..known }, &mut terms).map(|()| terms);
            line!(out, "lease terms", read);
        }
        line!(out, "lease dates", read::<i32>(memory, exchange + lease::LAST_DELIVERY_DATE), read::<i64>(memory, exchange + lease::FUEL_SENT), read::<i64>(memory, exchange + lease::FUEL_SUNK), read::<i64>(memory, exchange + lease::LAST_FUEL_DELIVERED));
        let said = RefCell::new(String::new());
        let read = lease::schedules(
            memory,
            base,
            [exchange + lease::MONTHLY_NEED, exchange + lease::PERCENTAGE_NEED, exchange + lease::ONCE_NEED],
            |header| { let mut text = said.borrow_mut(); let out = &mut *text; line!(out, "schedule", header); Ok(()) },
            |item| { let mut text = said.borrow_mut(); let out = &mut *text; line!(out, "scheduled", item); Ok(()) },
        );
        line!(out, "schedules", read);
        if read.is_ok() { out.push_str(&said.borrow()) }
    }
    let mut rows = Vec::new();
    table!(out, "trades", "trade", trades::walk(memory, base, state, &found, &mut rows, &mut Vec::new()), rows);
    match ccountry::Reader::new(memory, base, state) {
        Err(why) => line!(out, "opinions", Err::<(), _>(why)),
        Ok(reader) => for (i, source) in at.countries.iter().take(24).enumerate() {
            for (j, other) in at.countries.iter().take(24).enumerate() {
                line!(out, "opinion", source.id, other.id, trade_opinion::read_current(memory, base, state, &reader, source.id, other.id, if (i + j) % 3 == 0 { 0 } else { 1_234_567 }));
            }
        },
    }
}

fn mapped(memory: &impl Memory, base: usize, state: usize, out: &mut String) {
    let (mut origins, mut rights, mut oil, mut clients) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let found = map::walk_buffer(memory, base, state, map::Outputs { origins: Buffer::Growing(&mut origins), rights: Buffer::Growing(&mut rights), oil: Buffer::Growing(&mut oil), clients: Buffer::Growing(&mut clients) });
    table!(out, "origins", "origin", found.origins, origins);
    table!(out, "rights", "right", found.rights, rights);
    table!(out, "oil", "oil", found.oil, oil);
    table!(out, "clients", "client", found.clients, clients);
    origins.truncate(count_of(found.origins));
    clients.truncate(count_of(found.clients));
    let mut path = Vec::new();
    for origin in &origins {
        let key = map::RouteKey { class: map::ORIGIN_ROUTE_CLASS, country: origin.country, other: origin.state };
        let route = map::read_route(memory, base, key, origin.route_address, None, &mut path);
        line!(out, "origin route", route);
        if let Ok(route) = route { line!(out, "way", Every(&path[route.path_start..route.path_start + route.path_len])); }
    }
    for client in &clients {
        let route = map::read_route(memory, base, client.route, client.route_address, (client.category == map::MARKET).then_some(state), &mut path);
        line!(out, "client route", route);
        if let Ok(route) = route { line!(out, "way", Every(&path[route.path_start..route.path_start + route.path_len])); }
    }
    let mut rows = Vec::new();
    table!(out, "regional", "regional", map::walk_regional(memory, base, state, &origins, &clients, &mut Vec::new(), Buffer::Growing(&mut rows)), rows);
    let mut rows = Vec::new();
    table!(out, "weights", "weight", map::walk_region_weights(memory, base, state, Buffer::Growing(&mut rows)), rows);
    let mut found = Vec::new();
    let outcome = kinds::walk(memory, base, &mut found);
    found.truncate(count_of(outcome));
    let mut rows = Vec::new();
    table!(out, "temporaries", "temporary", map::walk_temporary(memory, base, state, &found, Buffer::Growing(&mut rows)), rows);
}

fn equipment(memory: &impl Memory, base: usize, state: usize, at: &Places, out: &mut String) {
    let mut rows = Vec::new();
    table!(out, "modules", "module", modules::walk(memory, base, &at.variants, &mut rows), rows);
    let mut rows = Vec::new();
    table!(out, "upgrades", "upgrade", upgrades::walk(memory, base, &at.variants, &mut rows), rows);
    let mut rows = Vec::new();
    table!(out, "disrupted", "disrupted", disrupted::walk(memory, base, state, &mut rows), rows);
    let mut rows = Vec::new();
    table!(out, "supplies", "supply", supply::walk(memory, base, state, &mut rows), rows);
}

fn rail(memory: &impl Memory, base: usize, state: usize, at: &Places, kept: &mut Kept, out: &mut String) {
    line!(out, "rails", rails::read_header(memory, base, state));
    let mut ids = Vec::new();
    let read = rails::cooldown_list(memory, base, state, &mut ids);
    line!(out, "cooldowns", read);
    if read.is_ok() { line!(out, "cooldowns", ids); }
    let (mut cooldowns, mut edges, mut buildings, mut numbers) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut levels = selected_inputs::Levels { values: &mut numbers, len: 0, required: 0 };
    let found = rails::walk_with_selection(memory, base, state, &mut cooldowns, &mut edges, &mut buildings, &mut levels);
    table!(out, "rail provinces", "rail province", found.rows.provinces, cooldowns);
    table!(out, "rail edges", "rail edge", found.rows.edges, edges);
    table!(out, "rail buildings", "rail building", found.buildings, buildings);
    for row in &buildings[..count_of(found.buildings)] {
        if let Some(Ok(span)) = row.selection.map(|selection| selection.levels) && span.len != 0 { line!(out, "rail levels", Every(&numbers[span.first..span.first + span.len])); }
    }
    let (mut held_cooldowns, mut held_edges, mut held_buildings, mut held_numbers) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut levels = selected_inputs::Levels { values: &mut held_numbers, len: 0, required: 0 };
    let held = rails::walk_with_selection_carried(memory, base, state, &mut held_cooldowns, &mut held_edges, &mut held_buildings, &mut levels, &mut kept.rails);
    line!(out, "carried rails", held.rows.provinces, held.rows.edges, held.buildings);
    if [held.rows.provinces, held.rows.edges, held.buildings].iter().any(|outcome| matches!(outcome, Outcome::Unavailable { .. })) { kept.rails = Keep::default(); } else { line!(out, "carried rails", kept.rails.counts); }
    for (place, row) in held_cooldowns[..count_of(held.rows.provinces)].iter().enumerate() { if cooldowns.get(place) != Some(row) { line!(out, "carried province", place, row); } }
    for (place, row) in held_edges[..count_of(held.rows.edges)].iter().enumerate() { if edges.get(place) != Some(row) { line!(out, "carried edge", place, row); } }
    for (place, row) in held_buildings[..count_of(held.buildings)].iter().enumerate() {
        let levels = |row: &fresh_inputs::RailwayBuildingRow, numbers: &[i32]| row.selection.and_then(|selection| selection.levels.ok()).map(|span| numbers[span.first..span.first + span.len].to_vec());
        if buildings.get(place).is_none_or(|fresh| rebased(*fresh, 0) != rebased(*row, 0) || levels(fresh, &numbers) != levels(row, &held_numbers)) { line!(out, "carried building", place, rebased(*row, 0), levels(row, &held_numbers)); }
    }
    let mut rows = vec![fresh_inputs::StateFractionRow::default(); at.sources.len()];
    fresh_inputs::state_fractions_carried(memory, base, &at.sources, &mut rows, |place| if place % 11 == 7 { Some(Err("kept without")) } else if place % 5 == 3 { Some(Ok(77)) } else { None });
    for row in &rows { line!(out, "fraction", row); }
}

fn gun(memory: &impl Memory, base: usize, state: usize, hour: Option<i32>, kept: &mut Kept, out: &mut String) {
    let (mut rows, mut paths, mut roots, mut observed, mut named, mut origins) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut letters, mut battles, mut buffer) = (Vec::new(), Vec::new(), vec![0; fixed_layout::longest_name()]);
    let mut names = guns::NameArena { bytes: Buffer::Growing(&mut letters), used: 0, required: 0, failures: 0 };
    let mut references = guns::CombatReferencesArena { entries: Buffer::Growing(&mut battles), used: 0, required: 0 };
    let mut scratch = guns::TooltipScratch {
        guns: Buffer::Growing(&mut roots),
        fresh_observations: Buffer::Growing(&mut observed),
        sample_hour: hour,
        named: railway_gun_speed::NamedBonuses { pointers: Buffer::Growing(&mut named), required: 0 },
        layout: &mut kept.layout,
        layout_buffer: &mut buffer,
        supply_origins: Buffer::Growing(&mut origins),
        supply_origins_len: 0,
        required_supply_origins: 0,
    };
    let walk = guns::walk_with_tooltip_and_combat_references(memory, base, state, &mut rows, &mut paths, &mut cunit::FirstCombatMemo::default(), &mut names, &mut scratch, &mut references);
    let failures = names.failures;
    line!(out, "guns", walk.outcome);
    if count_of(walk.outcome) != 0 { line!(out, "gun names", failures); }
    for row in &rows[..count_of(walk.outcome)] {
        line!(
            out, "gun", row.gun, row.roster_owner, row.expeditionary_owner, row.logical_owner, row.province, row.naval_transfer, row.transfer_action_status, row.exiled, row.retreat, row.strategic_redeployment,
            row.reference_entry_count, row.assignee_group, row.subunit_token, row.current_strength, row.maximum_strength, row.received_supply_ratio, row.railway_building_level,
            row.target, row.combat_role, row.combat_province, row.combat_count, row.attacking, row.theatre, row.queued_actions, row.withdrawal,
        );
        line!(out, "gun way", Every(&paths[row.ordinary_start..row.ordinary_start + row.ordinary_len]), Every(&paths[row.alternate_start..row.alternate_start + row.alternate_len]));
        line!(out, "gun name", row.name.map(|(start, len)| Text(&letters[start..start + len])));
        line!(out, "gun speed", row.eta);
        line!(out, "gun fresh", row.fresh);
        line!(out, "gun fresh fault", row.fresh_failure, row.fresh_failures);
        line!(out, "gun supply", row.supply, row.supply_failure);
        if let Some(Ok(len)) = row.supply.map(|supply| supply.origins_len) { line!(out, "gun origins", Every(&origins[row.supply_origins_start..row.supply_origins_start + len])); }
        line!(out, "gun battles", row.combat_references.map(|(start, len)| battles[start..start + len].to_vec()), row.combat_references_failure);
    }
}

fn modifier(memory: &impl Memory, base: usize, state: usize, at: &Places, out: &mut String) {
    let context = modifiers::Context::read(memory, base);
    line!(out, "context", context);
    let half = at.countries.get(at.countries.len() / 2).map_or(2, |country| country.canonical_slot);
    let mut asked: Vec<trees::Request> = Vec::new();
    for (tag, slots, provided) in [("modified", 1..u32::MAX, None), ("modified first", 1..half, Some(context)), ("modified rest", half..u32::MAX, Some(context))] {
        let (mut countries, mut lines, mut efficiencies, mut requests, mut archetypes, mut known) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), None);
        let mut buffers = modifiers::Buffers {
            countries: &mut countries, country_len: 0, country_required: 0, lines: &mut lines, line_len: 0, line_required: 0, efficiencies: &mut efficiencies, efficiency_len: 0, efficiency_required: 0,
            requests: &mut requests, request_len: 0, request_required: 0, archetypes: &mut archetypes, archetype_required: 0,
        };
        let read = modifiers::capture_slots(memory, base, state, slots, provided, &mut known, &mut buffers);
        let (country_len, line_len, request_len) = (buffers.country_len, buffers.line_len, buffers.request_len);
        line!(out, tag, read, known);
        if read.is_err() { continue }
        for row in &countries[..country_len] { line!(out, "modified country", row); }
        for row in &lines[..line_len] {
            line!(
                out, "modified line", row.handle, row.country, row.variant, row.organisation, row.kind, row.active_factories, row.resource_penalty, row.organisation_dirty, row.conversion, row.licensed,
                row.conversion_output, row.refit_output, row.naval_efficiency, row.naval_output, row.bonuses, Every(&efficiencies[row.efficiencies[0]..row.efficiencies[0] + row.efficiencies[1]]),
            );
        }
        for row in &requests[..request_len] { line!(out, "asked", row); }
        if tag == "modified" {
            asked = requests[..request_len].to_vec();
            asked.extend(countries[..country_len].iter().step_by(3).flat_map(|row| [1, 0xffff].map(|key| trees::Request { accumulator: row.accumulator, key })));
        }
    }
    let (mut roots, mut nodes, mut text, mut stack) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let count = asked.len();
    let mut buffers = trees::Buffers {
        requests: Buffer::Growing(&mut asked), request_len: count, request_required: count, roots: Buffer::Growing(&mut roots), root_len: 0, root_required: 0, nodes: Buffer::Growing(&mut nodes), node_len: 0, node_required: 0,
        text: Buffer::Growing(&mut text), text_len: 0, text_required: 0, stack: Buffer::Growing(&mut stack), stack_required: 0, repeats: None,
    };
    let read = trees::capture(memory, base, &mut buffers);
    let len = buffers.root_len;
    line!(out, "trees", read, len);
    if read.is_err() { return }
    for root in &roots[..len] {
        line!(out, "tree", root.accumulator, root.key, root.nodes[1], root.failure);
        for node in &nodes[root.nodes[0]..root.nodes[0] + root.nodes[1]] { line!(out, "tree node", node.children, node.value, Text(&text[node.name[0]..node.name[0] + node.name[1]])); }
    }
}

fn market(memory: &impl Memory, base: usize, state: usize, at: &Places, out: &mut String) {
    let mut rows = Vec::new();
    table!(out, "contracts", "contract", contracts::walk(memory, base, state, &mut rows, &mut Vec::new()), rows);
    let mut output = ledger::Country::default();
    for (place, &country) in at.countries.iter().enumerate() {
        let read = ledger::country(memory, base, country, at.manager, ledger::Demand::ALL, &mut output);
        line!(out, "market", country.id, read);
        if read.is_err() { output = ledger::Country::default(); continue }
        line!(out, "market country", output);
        let part = ledger::Demand { stockpile: place % 2 == 0, price_levels: place % 3 == 0, subsidies: place % 5 == 0, automation: place % 7 == 0 };
        let mut output = ledger::Country::default();
        let read = ledger::country(memory, base, country, at.manager + place % 9 / 8, part, &mut output);
        line!(out, "market part", read, part.any());
        if read.is_ok() { line!(out, "market part", output); }
    }
    let mut pools = at.stocks.clone();
    for (place, &(pointer, id)) in at.contracts.iter().enumerate() {
        let (mut terms, mut agreed) = (ledger::Draft::default(), ledger::Pool::default());
        let read = ledger::contract_terms(memory, base, pointer, id ^ u64::from(place % 8 == 7), &mut terms, &mut agreed);
        line!(out, "terms", id, read);
        if read.is_ok() { line!(out, "terms", terms, agreed); }
        let mut draft = ledger::Draft::default();
        let read = ledger::draft(memory, base, pointer + ledger::DRAFT, &mut draft);
        line!(out, "draft", read);
        if read.is_ok() { line!(out, "draft", draft); }
        pools.extend([pointer + ledger::DRAFT, pointer + ledger::DRAFT + ledger::DRAFT_EQUIPMENT]);
    }
    pools.extend(at.statuses.iter().take(20).map(|&(_, status)| status + production::STOCKPILE_POOL));
    for pool in pools {
        let mut output = ledger::Pool::default();
        let read = ledger::pool(memory, base, pool, &mut output);
        line!(out, "pool", pool, read);
        if read.is_ok() { line!(out, "pool", output); }
        let mut wanted: Vec<usize> = at.variants.iter().step_by(at.variants.len() / 4 + 1).map(|variant| variant.pointer()).collect();
        if let Ok(list) = designs::pool::entries(memory, base, pool) {
            for ordinal in 0..list.count.min(6) { if let Some(at) = list.element(ordinal, equipment_entry::STRIDE) && let Ok(row) = equipment_entry::read(memory, base, at, ordinal) { wanted.push(row.variant_pointer) } }
        }
        for variant in wanted { line!(out, "offered", ledger::selected::item(memory, base, pool, variant)); }
    }
}

fn construction(memory: &impl Memory, base: usize, state: usize, at: &Places, out: &mut String) {
    let (mut buildings, mut railways, mut provinces) = (Vec::new(), Vec::new(), Vec::new());
    let walk = queues::walk(memory, base, state, queues::Buffers { buildings: &mut buildings, railways: &mut railways, route_provinces: &mut provinces });
    table!(out, "building lines", "building line", walk.buildings, buildings);
    line!(out, "railway lines", walk.railways);
    for row in &railways[..count_of(walk.railways)] { line!(out, "railway line", row, Every(&provinces[row.route_start..row.route_start + row.route_len])); }
    line!(out, "construction events", sites::events_per_pass(memory, base, state));
    line!(out, "output events", output::output_events_per_pass(memory, base, state));
    for &(country, status) in &at.statuses {
        let mut used = Vec::new();
        let read = queues::factory_use(memory, base, status, &mut used);
        line!(out, "factories", country, read);
        if read.is_ok() { line!(out, "factories", used); }
        line!(out, "at once", sites::railway_instant_owned(memory, base, country));
    }
    for (place, &(status, queued)) in at.queued.iter().enumerate() {
        let of_building = sites::operands(memory, base, queued, false);
        let of_railway = sites::operands(memory, base, queued, true);
        line!(out, "site reset", sites::count_reset(memory, base, queued));
        line!(out, "site building", sites::completion(memory, base, queued, false));
        line!(out, "site railway", sites::completion(memory, base, queued, true));
        line!(out, "site levels", sites::advance_levels(memory, base, queued));
        line!(out, "site linked", sites::linked_completion(memory, base, status, queued));
        line!(out, "site instant", sites::railway_instant(memory, base, queued));
        line!(out, "site spends", of_building);
        line!(out, "site rails spend", of_railway);
        let other = at.queued[(place + 1) % at.queued.len()].1;
        let next = read::<u64>(memory, other + 8).unwrap_or(0);
        for partner in [of_building.ok().and_then(|found| found.partner).unwrap_or(5), next] { line!(out, "site partner", sites::linked_partner_amount(memory, base, queued, partner)); }
        line!(out, "rocket", output::read_rocket_spending(memory, base, queued, &Quiet));
    }
    for (place, &(country, producing)) in at.products.iter().enumerate() {
        line!(out, "line source", output::conversion_source(memory, producing));
        line!(out, "line converts", output::converting(memory, producing));
        line!(out, "line country", output::producing_country(memory, base, producing));
        let speed = read::<i64>(memory, producing + 0x60).unwrap_or(9_999);
        line!(out, "line spends", output::applied_spending(memory, base, country, place % 5, speed));
        if place % 9 == 0 { line!(out, "rocket", output::read_rocket_spending(memory, base, producing, &Quiet)); }
    }
}

fn organisation(memory: &impl Memory, base: usize, state: usize, at: &Places, out: &mut String) {
    let slots = organisations::country_slots(memory, base, state);
    line!(out, "slots", slots);
    let half = slots.unwrap_or(2) / 2;
    for (tag, range) in [("organisations", None), ("first organisations", Some(0..half)), ("other organisations", Some(half..u32::MAX))] {
        let (mut rows, mut history, mut bytes, mut heard) = (Vec::new(), Vec::new(), Vec::new(), Heard::default());
        let (found, has_country) = match range {
            None => (organisations::walk_with(memory, base, state, &mut rows, &mut history, &mut bytes, &mut heard), true),
            Some(range) => organisations::walk_slots_with(memory, base, state, range, &mut rows, &mut history, &mut bytes, &mut heard),
        };
        line!(out, tag, found.organisations, found.history, has_country);
        for row in &rows[..count_of(found.organisations)] { line!(out, "organisation", row, Text(&bytes[row.name.start..row.name.start + row.name.len]), Text(&bytes[row.icon.start..row.icon.start + row.icon.len])); }
        for row in &history[..count_of(found.history)] { line!(out, "designed", row); }
        if count_of(found.organisations) != 0 { line!(out, "heard organisations", heard.countries, heard.found); }
    }
    for (place, &(pointer, reference, country)) in at.organisations.iter().enumerate() {
        let mut row = organisations::details::Row::default();
        let all = organisations::details::Freshness { rosters: true, variables: true, flags: true };
        let some = organisations::details::Freshness { rosters: place % 2 == 0, variables: place % 3 == 0, flags: place % 5 == 0 };
        for fresh in [all, some] {
            let read = organisations::details::capture_selected(memory, base, pointer, reference, country, &mut row, &mut Default::default(), fresh);
            line!(out, "details", reference, read);
            if read.is_ok() { line!(out, "details", row); } else { row = organisations::details::Row::default(); }
        }
    }
    let mut policies = Vec::new();
    for (&country, &(_, status)) in at.countries.iter().zip(&at.statuses) {
        for fresh in [false, true] {
            let read = organisations::details::capture_policies_selected(memory, base, status, &mut policies, fresh);
            line!(out, "policies", country.id, read);
            if read.is_ok() { line!(out, "policies", policies); } else { policies.clear(); }
        }
        line!(out, "policy cost", organisations::details::policy_cost_modifier(memory, base, country.pointer));
    }
}

fn hour(memory: &impl Memory, base: usize, state: usize, now: i32, at: &Places, kept: &mut Kept, out: &mut String) {
    resource(memory, base, state, at, out);
    mapped(memory, base, state, out);
    equipment(memory, base, state, at, out);
    rail(memory, base, state, at, kept, out);
    for sample in [Some(now), None] { gun(memory, base, state, sample, kept, out) }
    modifier(memory, base, state, at, out);
    market(memory, base, state, at, out);
    construction(memory, base, state, at, out);
    organisation(memory, base, state, at, out);
}

fn shown(text: &str, known: &HashMap<&str, usize>) -> String {
    let (mut out, mut count) = (String::new(), 0_usize);
    let (mut first, mut run) = (0_usize, 0_usize);
    for line in text.lines() {
        count += 1;
        let place = known.get(line).copied();
        if run != 0 && place != Some(first + run) {
            line!(&mut out, "same", first, run);
            run = 0;
        }
        if let Some(at) = place {
            if run == 0 { first = at; }
            run += 1;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if run != 0 { line!(&mut out, "same", first, run); }
    line!(&mut out, "lines", count);
    out
}

fn plans(text: &str) -> Vec<(String, HashMap<u64, u64>)> {
    let mut found: Vec<(String, HashMap<u64, u64>)> = Vec::new();
    for line in text.lines() {
        let (first, second) = line.split_once(' ').unwrap();
        if first == "plant" { found.push((second.to_owned(), HashMap::new())) } else { found.last_mut().unwrap().1.insert(first.parse().unwrap(), second.parse().unwrap()); }
    }
    found
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [exe, trace, captures, seeds, rate, made_seeds, made_rate, made, out] = &args[..] else { return Err("usage: production GAME_EXE TRACE CAPTURES SEEDS RATE MADE_SEEDS MADE_RATE MADE OUT".into()) };
    let (captures, seeds, rate, made_seeds, made_rate): (u32, u64, u64, u64, u64) = (captures.parse()?, seeds.parse()?, rate.parse()?, made_seeds.parse()?, made_rate.parse()?);
    let made = plans(&std::fs::read_to_string(made).unwrap_or_default());
    let mut to = std::io::BufWriter::new(std::fs::File::create(out)?);
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = reader.base as usize;
    let game = std::fs::read(exe)?;
    let build = engine_executable::build::hash_executable(game.as_slice())?;
    engine_sites::install_file(&game, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    engine_executable::executable_tables::enter(Some(engine_executable::executable_tables::initialize_executable(std::path::Path::new(exe))?));
    let mut memory = Replayed::default();
    let mut kept = Kept::default();
    let nothing = HashMap::new();
    let (mut captured, mut holes) = (0, BTreeSet::new());
    let mut next = reader.next()?;
    while let Some(step) = next {
        memory.apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE) { memory.apply(&more); next = reader.next()?; }
        if step.kind != Kind::GateClosed as u32 || step.what != 1 { continue }
        let state = step.long(0) as usize;
        let mut text = format!("hour {}\n", step.hour);
        let whole = Damaged { inner: &memory, seed: 0, rate, made: &nothing };
        let at = places(&whole, base, state);
        hour(&whole, base, state, step.hour, &at, &mut kept, &mut text);
        to.write_all(text.as_bytes())?;
        for hole in std::mem::take(&mut memory.told.borrow_mut().holes) { holes.insert((captured, hole)); }
        captured += 1;
        if captured == captures {
            let known: HashMap<_, _> = text.lines().enumerate().map(|(index, line)| (line, index)).collect();
            for seed in 1..=seeds {
                let mut text = format!("seed {seed}\n");
                hour(&Damaged { inner: &memory, seed, rate, made: &nothing }, base, state, step.hour, &at, &mut kept, &mut text);
                to.write_all(shown(&text, &known).as_bytes())?;
                memory.told.borrow_mut().holes.clear();
            }
            for (name, words) in &made {
                let at = places(&Damaged { inner: &memory, seed: 0, rate: made_rate, made: words }, base, state);
                for seed in 0..=made_seeds {
                    let mut text = format!("plant {name} {seed}\n");
                    hour(&Damaged { inner: &memory, seed, rate: made_rate, made: words }, base, state, step.hour, &at, &mut Kept::default(), &mut text);
                    to.write_all(shown(&text, &known).as_bytes())?;
                    memory.told.borrow_mut().holes.clear();
                }
            }
            break;
        }
    }
    to.flush()?;
    if captured != captures { return Err(format!("the trace has {captured} captures").into()) }
    for (hour, (address, len)) in &holes { eprintln!("{hour} {address} {len}") }
    Ok(())
}
