//! The Rust side of unit K4: today's own callbacks, played with made-up games. `scene.rs` makes the games and `reference.py` lays the doors.
//!
//! changes made GAME FIRST COUNT STEPS INPUT OUT | changes day GAME TRACE INPUT OUT MARKS WALKS
//!
//! INPUT is for our side (`main.blood` says what stands in it), OUT what was touched and told after each step.
#![allow(warnings)]
mod cost;
mod day;
mod pages;
mod trace;
mod world;

use collector_hooks::journal;
use collector_observers as observers;
use engine_events::event_feed_sites::provenance;
use std::{cell::Cell, collections::{BTreeMap, BTreeSet, HashMap}, error::Error, io::Write as _};
use world::with;

/// What the hooks of other units say to these observers, in the words of today's app: their functions are called here as those hooks call them. The number of the line, from 1, stands for the site.
const OTHERS: [&str; 17] = ["country_reset", "focus", "daily_politics", "diplomacy", "civil_war", "decision", "targeted_decision", "decision_timeout", "scripted_diplomacy", "on_action", "holder", "group_deleted", "history", "base_deleted",
    "land_destruction", "wing_destruction", "army_loss"];
/// Collector-politics (`entry_body`, `entry_forward`), collector-division-templates, collector-ship-models and collector-equipment-destruction.
unsafe fn other(index: usize, args: [usize; 8], caller: usize) -> usize {
    use observers::{country_input_changes::{Forward, forwarded}, nuclear_strikes, war_provenance::PoliticsScope};
    let a = args[0];
    let equipment = |wing: bool| {
        if args[2] & 1 != 0 { nuclear_strikes::equipment(wing, args[3] as u32, args[4] as u64, args[5] as i64) }
        if args[2] & 2 != 0 { nuclear_strikes::equipment_observed() }
    };
    unsafe {
        match index {
            0 => {
                let mut flight = observers::event_feed_observer::WriterFlight::enter();
                let result = {
                    let _status = observers::political_status_changes::forwarded(observers::political_status_changes::Forwarded::ResetCountry, a);
                    let _inputs = forwarded(Forward::ResetCountry, a, args[1]);
                    let _naval = observers::naval_tree_changes::forwarded(1, a);
                    original()
                };
                flight.returned();
                result
            }
            1 => { let _inputs = forwarded(Forward::Focus, a, 0); original() }
            2 => { let _status = observers::political_status_changes::forwarded(observers::political_status_changes::Forwarded::PoliticsDaily, a); original() }
            3..=9 => {
                let scope = [PoliticsScope::Diplomacy, PoliticsScope::CivilWar, PoliticsScope::Decision, PoliticsScope::TargetedDecision, PoliticsScope::DecisionTimeout, PoliticsScope::ScriptedDiplomacy, PoliticsScope::OnAction][index - 3];
                let _scope = observers::war_provenance::politics(scope, caller);
                original()
            }
            10 => { let _holder = observers::occupation_changes::holder_changed((a != 0).then_some(a)); original() }
            11 => { let _group = observers::orders_group_changes::forwarded(a); original() }
            12 => { let _history = observers::unit_history_changes::notify(a); original() }
            13 => { let _base = observers::air_base_carry_changes::base_destroyed(a); original() }
            14 => {
                let _experience = observers::army_stat_changes::experience_damage(a);
                let _nuclear = nuclear_strikes::equipment_call(None);
                let result = original();
                equipment(false);
                result
            }
            15 => {
                let _wing = observers::wing_changes::kill_airplanes(a);
                let _crew = observers::crew_changes::notify(a);
                let _nuclear = nuclear_strikes::equipment_call(Some(a));
                let result = original();
                equipment(true);
                result
            }
            _ => { let _experience = observers::army_stat_changes::experience_damage(a); original() }
        }
    }
}
const SET_STATE_OWNER: usize = 0xa2_9290;
type Function = unsafe extern "system-unwind" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> usize;

/// A callback of a hook: where it stands in the reference build, and what is known of it.
struct Hook { module: &'static str, index: usize, site: usize, callback: usize, receiver: String }

macro_rules! modules {
    ($($name:literal $module:path),* $(,)?) => {{
        let mut hooks: Vec<Hook> = vec![];
        let mut watches: Vec<(usize, &'static str)> = vec![];
        $({
            use $module as module;
            watches.extend(module::parity::watches());
            hooks.extend(module::parity::callbacks().into_iter().enumerate().map(|(index, (site, callback))| Hook { module: $name, index, site, callback, receiver: String::new() }));
        })*
        (hooks, watches)
    }};
}
macro_rules! start { ($base:expr, $original:expr; $($module:path),* $(,)?) => { $({ use $module as module; module::parity::open_door($base, $original); })* }; }

fn hooks() -> (Vec<Hook>, HashMap<usize, &'static str>) {
    let (mut hooks, mut watches) = modules!("inputs" observers::country_input_changes, "war_goals" observers::wargoal_changes, "occupation" observers::occupation_changes, "trees" observers::naval_tree_changes, "leaders" observers::unit_leader_changes,
        "armies" observers::army_stat_changes, "pools" observers::panel_operand_hooks, "groups" observers::orders_group_changes, "members" observers::order_membership_changes, "advisers" observers::advisor_pool_changes,
        "rosters" observers::roster_changes, "census" observers::census_changes, "politics" observers::political_status_changes, "combats" observers::province_combat_changes, "rails" observers::rail_changes, "raids" observers::raid_changes,
        "territory" observers::territory_changes, "bases" observers::air_base_carry_changes, "wings" observers::wing_changes, "preferences" observers::wing_preferences, "world" observers::world_input_changes, "doctrines" observers::doctrine_changes,
        "opinions" observers::opinion_changes, "fleets" observers::fleet_region_changes, "relations" collector_air_relations::relation_changes, "parties" collector_governance::party_leader_changes,
        "buildings" collector_construction::building_changes, "roles" collector_characters::advisor_changes);
    // `DeployWing` marks nothing: it only keeps readers away while it runs, which the gate does for us.
    hooks.retain(|hook| hook.module != "preferences" || hook.index != 0);
    for (module, callbacks) in [("strikes", observers::nuclear_strikes::parity::callbacks()), ("engagements", observers::combat_engagement_refreshes::parity::callbacks())] {
        hooks.extend(callbacks.into_iter().enumerate().map(|(index, (site, callback))| Hook { module, index, site, callback, receiver: String::new() }));
    }
    for (index, site) in observers::war_provenance::parity::sites().into_iter().enumerate() { hooks.push(Hook { module: "causes", index, site, callback: 0, receiver: String::new() }) }
    hooks.push(Hook { module: "bombing", index: 0, site: 0x116_3cd0, callback: 0, receiver: String::new() });
    for (index, site) in [0xcb_99b9, 0xcb_9a09].into_iter().enumerate() { hooks.push(Hook { module: "losses", index, site, callback: 0, receiver: String::new() }) }
    for (index, site) in [0x104_c825, 0x104_c82c].into_iter().enumerate() { hooks.push(Hook { module: "gains", index, site, callback: 0, receiver: String::new() }) }
    for (index, name) in OTHERS.into_iter().enumerate() { hooks.push(Hook { module: "others", index, site: index + 1, callback: 0, receiver: name.to_owned() }) }
    for (name, receivers) in [("inputs", engine_mutations::country_input_mutations::MUTATIONS.iter().map(|site| (site.0.rva.0, format!("{:?}", site.1))).collect::<Vec<_>>()),
        ("raids", engine_mutations::raid_mutations::MUTATIONS.iter().map(|site| (site.0.rva.0, format!("{:?}", site.1))).collect())] {
        for hook in hooks.iter_mut().filter(|hook| hook.module == name) { hook.receiver = receivers.iter().find(|one| one.0 == hook.site).unwrap().1.clone() }
    }
    for watches_of in [observers::crew_changes::parity::watches(), observers::retreat_ban_changes::parity::watches(), observers::unit_leader_trait_changes::parity::watches(), observers::unit_history_changes::parity::watches(),
        observers::war_changes::parity::watches(), observers::division_panel_changes::parity::watches(), observers::character_changes::parity::watches()] { watches.extend(watches_of) }
    watches.extend([(1, "WingPreferences"), (2, "WingPreferences"), (3, "Doctrines"), (4, "Opinions"), (5, "ProjectParts"), (6, "CountryResets"), (7, "WarRelations"), (8, "WarHistories")]);
    (hooks, watches.into_iter().collect())
}
fn start_all(base: usize) { start_with(base, original as *const () as usize) }
fn start_with(base: usize, function: usize) {
    start!(base, function; observers::country_input_changes, observers::wargoal_changes, observers::occupation_changes, observers::naval_tree_changes, observers::unit_leader_changes, observers::army_stat_changes, observers::panel_operand_hooks,
        observers::orders_group_changes, observers::order_membership_changes, observers::advisor_pool_changes, observers::roster_changes, observers::census_changes, observers::political_status_changes, observers::province_combat_changes,
        observers::rail_changes, observers::raid_changes, observers::territory_changes, observers::air_base_carry_changes, observers::wing_changes, observers::wing_preferences, observers::world_input_changes, observers::doctrine_changes,
        observers::opinion_changes, observers::fleet_region_changes, collector_air_relations::relation_changes, collector_governance::party_leader_changes, collector_construction::building_changes, collector_characters::advisor_changes,
        observers::nuclear_strikes, observers::combat_engagement_refreshes, observers::war_provenance, observers::building_bombing, observers::air_losses);
    observers::event_feed_observer::parity::open_door(base);
    collector_war_overview::participation::parity::open_door();
}

struct Playing { hooks: Vec<Hook>, base: usize, depth: Cell<u32>, inner: Cell<Option<usize>>, met: std::cell::RefCell<Vec<usize>> }
static PLAYING: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn playing() -> &'static Playing { unsafe { &*(*PLAYING.get().unwrap() as *const Playing) } }

static IS_COST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static IS_DAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The game's function: it changes some of what the hook has looked at, calls others that are hooked, and gives something back.
unsafe extern "system-unwind" fn original() -> usize {
    if IS_COST.load(std::sync::atomic::Ordering::Relaxed) { return 0 }
    if IS_DAY.load(std::sync::atomic::Ordering::Relaxed) { return day::original() }
    let playing = playing();
    let outer = playing.inner.take();
    let is_loss = outer.is_some_and(|which| playing.hooks[which].module == "losses");
    let amount = LOSS.get();
    with(|play| play.change(if is_loss && amount != 0 { Some(amount as i64 as u64) } else { None }));
    if let Some(which) = outer { with(|play| damage(play, &playing.hooks[which])) }
    if playing.depth.get() < 3 {
        for _ in 0..4 {
            let next = with(|play| inside(play, &playing.hooks, outer));
            let Some(next) = next else { break };
            playing.call(next);
        }
    }
    with(|play| {
        play.forget_reads();
        let result = match play.below(8) { 0 => 0, 1 => 1, 2 => play.of("any"), 3 => play.of("room"), _ => RESULT.get() };
        play.say(format!("E {result:x}"));
        result as usize
    })
}
/// The keys of `WingPlaces` that today's callbacks have used, and ours for the same.
static PLACES: std::sync::Mutex<BTreeMap<u64, u64>> = std::sync::Mutex::new(BTreeMap::new());
fn places() -> HashMap<u64, u64> { PLACES.lock().unwrap().clone().into_iter().collect() }
thread_local! {
    static LOSS: Cell<i64> = const { Cell::new(0) };
    static RESULT: Cell<u64> = const { Cell::new(0) };
    static HIT: Cell<u64> = const { Cell::new(0) };
}
/// A building that was hit: levels and what a level has left.
fn damage(play: &mut world::Play, hook: &Hook) {
    if (hook.module != "bombing" && hook.site != 0x116_3a90) || play.one_in(5) { return }
    let building = HIT.get();
    let (healthy, partial) = (play.below(3) as u16, play.below(20_000_000));
    play.put(building + 0x42, &healthy.to_le_bytes());
    play.put(building + 0x48, &partial.to_le_bytes());
}
/// Which hooked function this one calls.
fn inside(play: &mut world::Play, hooks: &[Hook], outer: Option<usize>) -> Option<usize> {
    let all = |play: &mut world::Play, module: &str, some: &[usize]| { let of: Vec<usize> = (0..hooks.len()).filter(|&i| hooks[i].module == module && (some.is_empty() || some.contains(&hooks[i].index))).collect(); Some(of[play.below(of.len() as u64) as usize]) };
    let site = outer.map_or(0, |which| hooks[which].site);
    match site {
        0x111_fdf0 if !play.one_in(4) => match play.below(6) { 0..=2 => all(play, "strikes", &[2]), 3 => all(play, "strikes", &[1]), 4 => if play.one_in(2) { hooks.iter().position(|hook| hook.site == 0x71_b0b0) } else { hooks.iter().position(|hook| hook.site == 0x116_3a90) }, _ => if play.one_in(4) { all(play, "bombing", &[]) } else { all(play, "others", &[14, 15]) } },
        0xda_4e70 | 0xc1_2630 | 0xeb_e3e0 | 0xeb_0ce0 | 0x71_ba50 | 0x75_4b10 if play.one_in(2) => if play.one_in(2) { all(play, "causes", &[]) } else { hooks.iter().position(|hook| hook.site == SET_STATE_OWNER) },
        _ if play.one_in(8) => Some(play.below(hooks.len() as u64) as usize),
        _ => None,
    }
}

impl Playing {
    fn call(&self, which: usize) -> usize {
        let hook = &self.hooks[which];
        let (args, caller, tags) = with(|play| arguments(play, hook, self.base));
        with(|play| {
            play.now = hook.site;
            if std::env::var_os("LOUD").is_some() { eprintln!("{} {} {:x} {args:x?}", hook.module, hook.index, hook.site) }
            play.forget_reads();
            play.say(format!("C {:x} {caller:x} {:x} {:x} {}", hook.site, tags[0], tags[1], args.map(|arg| format!("{arg:x}")).join(" ")));
        });
        LOSS.set(if hook.module == "losses" { i64::from(args[2] as i32) * 100_000 } else { 0 });
        RESULT.set(if hook.module == "bombing" { args[1] } else { args[0] });
        HIT.set(args[0]);
        self.met.borrow_mut().push(which);
        self.depth.set(self.depth.get() + 1);
        self.inner.set(Some(which));
        let is_part = (0xd7_6610..=0xd7_8bb0).contains(&hook.site);
        if is_part { with(|play| play.settled.push(args[0].wrapping_add(0x1f0))) }
        let result = self.run(which, args, caller, tags);
        self.depth.set(self.depth.get() - 1);
        self.inner.set(None);
        with(|play| {
            play.forget_reads();
            if is_part { play.settled.pop(); }
        });
        result
    }
    /// The same with a callback that does nothing, for the cost of the way to it.
    fn run_nothing(&self, which: usize, args: [u64; 8], caller: u64, tags: [u64; 2]) -> usize {
        let hook = &self.hooks[which];
        self.note_places(hook, args);
        let given = args.map(|arg| arg as usize);
        unsafe {
            match hook.module {
                "bombing" => cost::nothing().wrapping_add(caller as usize),
                "losses" => cost::nothing().wrapping_add(tags[0] as usize),
                "causes" => cost::nothing().wrapping_add(hook.index),
                "territory" if hook.site == SET_STATE_OWNER => cost::nothing(),
                "gains" => cost::nothing().wrapping_add(given[0]),
                "others" => cost::nothing().wrapping_add(given[1]),
                _ => std::mem::transmute::<usize, Function>(std::hint::black_box(cost::nothing as *const () as usize))(given[0], given[1], given[2], given[3], given[4], given[5], given[6], given[7]),
            }
        }
    }
    /// The callback alone.
    fn run(&self, which: usize, args: [u64; 8], caller: u64, tags: [u64; 2]) -> usize {
        let hook = &self.hooks[which];
        self.note_places(hook, args);
        let given = args.map(|arg| arg as usize);
        unsafe {
            match hook.module {
                "bombing" => observers::building_bombing::parity::call(given, caller as usize, original),
                "gains" => { observers::doctrine_changes::parity::gain(tags[0] as usize, given[0]); original() }
                "others" => other(hook.index, given, caller as usize),
                "losses" => observers::air_losses::parity::call(given, tags.map(|tag| tag as usize), original),
                "causes" => observers::war_provenance::parity::call(hook.index, given, caller as usize),
                "territory" if hook.site == SET_STATE_OWNER => observers::territory_changes::parity::owner(given, caller as usize),
                _ => std::mem::transmute::<usize, Function>(hook.callback)(given[0], given[1], given[2], given[3], given[4], given[5], given[6], given[7]),
            }
        }
    }
    /// Today's keys for where a wing is are addresses of fields, ours are the object's address and a small number.
    fn note_places(&self, hook: &Hook, args: [u64; 8]) {
        use engine_mutations::air_wing_equipment_mutations as wings;
        if hook.module != "wings" || hook.index < 6 { return }
        let after = |offset: usize| engine_sites::after_strength(offset) as u64;
        if hook.index == 6 {
            for (at, tag) in [(wings::TRAINING_STOP as u64, 1), (after(wings::ATTACHMENT_COVERAGE), 2), (after(wings::RAID_REFERENCE), 3)] { PLACES.lock().unwrap().insert(args[0].wrapping_add(at), args[0].wrapping_add(tag)); }
            return
        }
        let (theirs, ours) = match hook.index - 7 {
            0 => (args[0].wrapping_sub(wings::MISSION as u64).wrapping_add(wings::TRAINING_STOP as u64), args[0].wrapping_sub(wings::MISSION as u64).wrapping_add(1)),
            1 => (args[2].wrapping_add(after(wings::ATTACHMENT_COVERAGE)), args[2].wrapping_add(2)),
            2 => (args[0].wrapping_add(after(wings::RAID_REFERENCE)), args[0].wrapping_add(3)),
            3 => (args[0].wrapping_add(wings::RAID_LIFETIME_KEY as u64), args[0].wrapping_add(4)),
            _ => (args[0].wrapping_add(engine_native_air::cair_base::INCOMING_WINGS as u64), args[0].wrapping_add(5)),
        };
        PLACES.lock().unwrap().insert(theirs, ours);
    }
}

/// What the function is called with: something that fits where it is known what does, or else anything.
fn arguments(play: &mut world::Play, hook: &Hook, base: usize) -> ([u64; 8], u64, [u64; 2]) {
    let mut args = [0; 8];
    for arg in &mut args {
        *arg = match play.below(20) { 0..=6 => play.of("room"), 7 => play.of("fresh"), 8..=12 => play.object(), 13 | 14 => play.of("link"), 15 => play.of("number"), 16 | 17 => play.of("small"), 18 => 0, _ => play.of("any") };
    }
    let mut caller = play.site(0x100_0000) + 7;
    let mut tags = [play.of("room"), play.of("room")];
    if play.one_in(10) { return (args, caller, tags) }
    let lines = |play: &mut world::Play, name: &str, first: Option<u64>, args: &mut [u64; 8]| if let Some(words) = play.line(name, first) { for (i, word) in words.into_iter().take(8).enumerate() { args[i] = word } };
    let caller_of = |play: &mut world::Play, callers: &[provenance::Caller]| if callers.is_empty() { 7 } else { let which = play.below(callers.len() as u64) as usize; play.site(callers[which].return_rva.0) };
    let mut first = |play: &mut world::Play, kinds: &[&str], args: &mut [u64; 8]| { let which = play.below(kinds.len() as u64) as usize; args[0] = play.of(kinds[which]) };
    match hook.module {
        "inputs" => {
            const NAMES: [&str; 28] = ["Country", "Interception", "Manpower", "RelationStatus", "WarRelation", "CountryCharacters", "PoliticalStatus", "Party", "Character", "Scientist", "ResearchSlot", "SharedResearchSlot", "TechnologyStatus", "Technology", "SharedTechnology",
                "SharedTechnologyStatus", "CompletedTechnology", "ProgramStatus", "FocusProgress", "Project", "FactionSharing", "License", "DiplomacyStatus", "Subjects", "StateOwner", "StateController", "TagPointer", "Every"];
            let which = NAMES.iter().position(|&name| name == hook.receiver).unwrap() as u64;
            let kept = args;
            lines(play, "countries", Some(which), &mut args);
            if hook.receiver != "SharedResearchSlot" && hook.receiver != "CompletedTechnology" { args[1] = kept[1] }
            if hook.site == 0xf5_2040 && play.one_in(2) { args[2] = u64::from(engine_mutations::country_input_mutations::EFFECT_PROGRESS_SOURCE) }
        }
        "raids" => {
            const NAMES: [&str; 14] = ["State", "StatePool", "OriginState", "Origin", "CountryResources", "StrategicAir", "CountryTag", "EveryCountry", "PoolCapacity", "Province", "Route", "OriginRoute", "RouteSender", "EveryRoute"];
            let which = NAMES.iter().position(|&name| name == hook.receiver).unwrap() as u64;
            lines(play, "raid", Some(which), &mut args);
        }
        "strikes" => match hook.index { 0 => { if let Some(words) = play.line("strike", None) { (args[0], args[1]) = (words[1], words[2]) } } _ => args[1] = play.of("province") },
        "bombing" => {
            if let Some(words) = play.line("damage", None) { (args[0], args[4], caller) = (words[1], words[2], words[3]) }
            args[1] = play.of("fresh");
            args[2] = play.below(3_000_000);
        }
        "losses" => {
            args = [play.of("air"), play.of("wing"), play.below(40), play.below(2), play.of("area"), 0, play.below(7), 0];
            if play.one_in(3) { args[4] = play.of("room") }
            if play.one_in(3) { args[0] = play.of("room") }
            tags = [play.of("room"), play.of("link")];
            if !play.one_in(4) { if let Some(words) = play.line("sky", None) { (args[0], args[1], args[4]) = (words[0], words[1], words[2]) } }
        }
        "causes" => {
            caller = caller_of(play, provenance::ENTRIES[hook.index].callers);
            match hook.index {
                0 => args[1] = play.of("link"),
                1 => lines(play, "world_war", None, &mut args),
                3 => lines(play, "world_conference", None, &mut args),
                4 => lines(play, "world_conference", None, &mut args),
                6 | 7 => { args[0] = play.of("country"); args[1] = play.of("link") }
                _ => {}
            }
            for arg in &mut args[2..] { if play.one_in(3) { *arg = play.below(2) } }
        }
        "territory" => {
            if hook.site == SET_STATE_OWNER { caller = caller_of(play, &provenance::STATE_OWNER_CALLERS) }
            first(play, &["state", "state", "province", "room"], &mut args);
            args[1] = if play.one_in(2) { play.of("number") } else { play.of("link") };
        }
        "war_goals" => first(play, &["diplomacy", "country", "room", "fresh"], &mut args),
        "occupation" => { first(play, &["state", "country", "diplomacy", "room", "fresh"], &mut args); if play.one_in(2) { lines(play, "resistance", None, &mut args); args[0] = args[1] } }
        "trees" => first(play, &["country", "room", "fresh"], &mut args),
        "armies" | "pools" => first(play, &["army", "army", "pool", "room", "fresh"], &mut args),
        "advisers" | "rosters" => { if !play.one_in(3) { lines(play, "rosters", None, &mut args) } }
        "politics" => first(play, &["politics", "politics", "country", "party", "room"], &mut args),
        "rails" => { if !play.one_in(3) { lines(play, "railway", None, &mut args) } }
        "bases" => first(play, &["room", "fresh", "state", "province"], &mut args),
        "wings" | "preferences" => { first(play, &["wing", "wing", "room", "pool"], &mut args); if play.one_in(2) { args[2] = play.of("wing") } }
        "opinions" => { if !play.one_in(3) { lines(play, "countries", Some(3), &mut args) } }
        "relations" => first(play, &["diplomacy", "diplomacy", "room"], &mut args),
        "parties" => first(play, &["party", "politics", "room"], &mut args),
        "buildings" => first(play, &["building", "building", "state", "province", "room"], &mut args),
        "engagements" => {
            first(play, &["room", "fresh", "army"], &mut args);
            if hook.index < 3 && !play.one_in(3) { if let Some(words) = play.line("battle", if hook.index == 2 { Some(1) } else { None }) { args[0] = *words.last().unwrap() } }
        }
        "others" => {
            let kinds: &[&str] = match hook.index { 0 => &["country", "country", "room"], 1 => { lines(play, "countries", Some(18), &mut args); return (args, caller, tags) } 2 => &["politics", "politics", "room"], 14 | 16 => &["army", "room"], 15 => &["wing", "wing", "room"], _ => &["room", "fresh", "zero"] };
            first(play, kinds, &mut args);
            match hook.index { 3 => caller = caller_of(play, &provenance::DIPLOMACY_CALLERS), 4 => caller = caller_of(play, &provenance::CIVIL_WAR_CALLERS), 14 | 15 => args[2] = play.below(4) | 2 * play.below(2), _ => {} }
        }
        _ => {}
    }
    (args, caller, tags)
}

fn put_game(to: &mut impl std::io::Write, pages: &pages::Pages, list: &str) -> std::io::Result<()> {
    let stretches = pages.stretches();
    to.write_all(&(stretches.len() as u64).to_le_bytes())?;
    to.write_all(&(list.len() as u64).to_le_bytes())?;
    for (address, bytes) in &stretches { to.write_all(&address.to_le_bytes())?; to.write_all(&(bytes.len() as u64).to_le_bytes())?; to.write_all(bytes)? }
    to.write_all(list.as_bytes())
}

/// What the step has touched, by the names and keys of our watches.
struct Answers { watches: HashMap<usize, &'static str>, unknown: BTreeMap<usize, u64>, counts: [u64; 4], hour: BTreeMap<String, Option<BTreeSet<u64>>> }
fn counts() -> [u64; 4] {
    let ([intelligence, weather], [timed, clears]) = (observers::country_input_changes::parity::counts(), observers::raid_changes::parity::counts());
    [intelligence, weather, timed, clears]
}
impl Answers {
    fn step(&mut self, out: &mut String, places: &HashMap<u64, u64>, hour: i32) -> (usize, bool) { self.step_of(out, places, hour, journal::take(), observers::event_feed_observer::parity::take()) }
    fn step_of(&mut self, out: &mut String, places: &HashMap<u64, u64>, hour: i32, notes: Vec<(usize, u64)>, facts: Vec<String>) -> (usize, bool) {
        let mut touched: BTreeMap<String, Option<BTreeSet<u64>>> = BTreeMap::new();
        for (registry, key) in notes {
            let Some(&name) = self.watches.get(&registry) else { *self.unknown.entry(registry).or_default() += 1; continue };
            if name == "-" { continue }
            let (name, key) = match name.strip_prefix("Doctrines.") { Some(domain) if key != journal::EVERY => ("Doctrines", domain.parse::<u64>().unwrap() << 56 | key), Some(_) => ("Doctrines", key), None if registry == 3 => (name, 3 << 56 | key), None => (name, key) };
            let key = match name {
                "WingPlaces" => places.get(&key).copied().unwrap_or(key),
                "WarGoals" | "Justifications" if key != journal::EVERY => key / 8 - 1,
                _ => key,
            };
            let keys = touched.entry(name.to_owned()).or_insert_with(|| Some(BTreeSet::new()));
            if key == journal::EVERY { *keys = None } else if let Some(keys) = keys { keys.insert(key); }
        }
        let now = counts();
        for (i, name) in ["IntelNetworks", "Weather", "TimedResources", "AirClears"].into_iter().enumerate() { if now[i] != self.counts[i] { touched.insert(name.to_owned(), Some(BTreeSet::from([0]))); } }
        self.counts = now;
        let is_every = touched.values().any(Option::is_none);
        let count = touched.len();
        for (name, keys) in touched {
            if ["Provinces", "ProvinceStates", "BuildingProvinces", "ModifierStates"].contains(&&*name) {
                let all = self.hour.entry(name.clone()).or_insert_with(|| Some(BTreeSet::new()));
                match (&mut *all, &keys) { (Some(all), Some(keys)) => all.extend(keys), _ => *all = None }
            }
            match keys { None => *out += &format!("touched {name} every\n"), Some(keys) => *out += &format!("touched {name} {}\n", keys.iter().map(u64::to_string).collect::<Vec<_>>().join(" ")) }
        }
        for line in facts { *out += &format!("event {line}\n") }
        fn tell<T>(out: &mut String, name: &str, told: Result<Vec<T>, &'static str>, line: fn(&T) -> String) {
            match told { Ok(rows) => for row in &rows { *out += &format!("{name} {}\n", line(row)) }, Err(why) => *out += &format!("{name} refused {why}\n") }
        }
        fn or_not<T: ToString>(value: Option<T>) -> String { value.map_or("-".into(), |value| value.to_string()) }
        tell(out, "loss", observers::air_losses::parity::told(), |row| format!("{} {} {} {} {} {} {} {} {} {}", row.id, row.game_hour, row.country, row.region, row.native_cause, row.family_base, u8::from(row.credited_enemy), row.amount_raw, or_not(row.opponent), row.daily_slot));
        tell(out, "bombing", observers::building_bombing::parity::told(), |row| format!("{} {} {} {} {} {} {} {} {} {} {}", row.id, row.game_hour, or_not(row.attacker), row.victim, row.state, or_not(row.province), row.building_type, row.native_cause, row.cause as u8, row.amount_raw, row.credited_raw));
        tell(out, "engagement", observers::combat_engagement_refreshes::parity::told(), |row| format!("{} {} {} {} {}", row.kind, row.target, row.side, row.viewer, row.triggers));
        tell(out, "strike", observers::nuclear_strikes::parity::told(), |row| {
            use observers::nuclear_strikes::{Item, Phase};
            let what = match row.item {
                Item::Strike { hour, strike } => format!("falls {hour} {} {} {} {} {} {} {} {} {} {}", strike.launcher.reference, strike.launcher.id, strike.launcher.instance, strike.nuke_type, strike.province, strike.state, strike.owner.reference, strike.owner.id, strike.owner.instance, strike.controller),
                Item::WarSupport { country, before, after } => format!("war_support {country} {before} {after}"),
                Item::Building { state, province, controller, building_type, amount_raw } => format!("building {state} {} {controller} {building_type} {amount_raw}", or_not(province)),
                Item::Unit { phase, call, unit } => format!("unit {} {call} {} {} {} {} {} {}", u8::from(phase == Phase::After), unit.handle, unit.class, unit.owner, unit.strength, or_not(unit.organisation), unit.manpower),
                Item::Equipment { wing, country, variant, amount_raw } => format!("equipment {} {country} {variant} {amount_raw}", u8::from(wing)),
                Item::Crew { country, before, after } => format!("crew {country} {before} {after}"),
                Item::Refused { part, reason } => format!("refused {} {reason}", part as u8),
            };
            format!("{} {what}", row.id)
        });
        self.go_on(hour);
        (count, is_every)
    }
    /// The next hour begins, for the books of events. An hour that was refused makes today's collector give up the next one as well, so it goes on three times.
    fn go_on(&self, hour: i32) {
        for hour in hour * 3..hour * 3 + 3 {
            observers::air_losses::parity::hour(hour);
            observers::building_bombing::parity::hour(hour);
            observers::nuclear_strikes::parity::hour(hour);
            observers::combat_engagement_refreshes::parity::hour(hour);
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*const [*const u64; 2]) -> i32) -> usize;
    fn GetModuleHandleW(name: *const u16) -> usize;
}
/// Says where a callback has read memory that isn't the game's.
unsafe extern "system" fn crashed(about: *const [*const u64; 2]) -> i32 {
    let record = unsafe { (*about)[0] };
    let (code, at, from, to) = unsafe { (*record as u32, *record.add(2), *record.add(4), *record.add(5)) };
    if code == 0xc000_0005 {
        let context = unsafe { (*about)[1] }.cast::<u8>();
        let registers: Vec<u64> = (0..17).map(|i| unsafe { context.add(0x78 + i * 8).cast::<u64>().read_unaligned() }).collect();
        eprintln!("access violation at {:x} of the program, {} {to:x}, registers {registers:x?}", at - unsafe { GetModuleHandleW(std::ptr::null()) } as u64, ["reads", "writes"].get(from as usize).unwrap_or(&"runs"));
        std::process::exit(3);
    }
    0
}

fn main() -> Result<(), Box<dyn Error>> {
    unsafe { AddVectoredExceptionHandler(1, crashed) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (game, how) = match words[..] { ["made", game, _, _, _, _, _] => (game, None), ["day", game, trace, input, out, marks, walks] => (game, Some((trace, input, out, marks, walks))), ["cost", game, day, hour, rounds, out] => (game, Some((day, hour, rounds, out, ""))), _ => return Err("usage: changes made GAME FIRST COUNT STEPS INPUT OUT | day GAME TRACE INPUT OUT MARKS WALKS | cost GAME DAY HOUR ROUNDS OUT".into()) };
    let base = if let Some((trace, ..)) = how { let head = std::fs::read(trace)?; let from = if words[0] == "cost" { 0 } else { 8 }; u64::from_le_bytes(head[from..from + 8].try_into()?) as usize } else { 0x7ff6_0000_0000 };
    let file = std::fs::read(game)?;
    let build = engine_executable::build::hash_executable(file.as_slice())?;
    engine_sites::install_file(&file, &build.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())?;
    engine_executable::executable_tables::enter(Some(engine_executable::executable_tables::initialize_executable(std::path::Path::new(game))?));
    if words[0] != "cost" { engine_native_memory::memory::parity::give(if how.is_some() { day::read } else { world::read }) }
    let (hooks, watches) = hooks();
    let playing = Box::leak(Box::new(Playing { hooks, base, depth: Cell::new(0), inner: Cell::new(None), met: Default::default() }));
    let _ = PLAYING.set(std::ptr::from_ref(playing) as usize);
    if let Some((trace, input, out, marks, walks)) = how {
        if words[0] == "cost" {
            IS_COST.store(true, std::sync::atomic::Ordering::Relaxed);
            start_with(base, cost::nothing as *const () as usize);
            return cost::run(trace, input.parse()?, out.parse()?, marks)
        }
        IS_DAY.store(true, std::sync::atomic::Ordering::Relaxed);
        return day::run(trace, input, out, marks, walks, Answers { watches, unknown: BTreeMap::new(), counts: [0; 4], hour: BTreeMap::new() })
    }
    let [_, _, first, count, steps, input, out] = words[..] else { unreachable!() };
    let (first, count, steps): (u64, u64, u64) = (first.parse()?, count.parse()?, steps.parse()?);
    let (mut input, mut out) = (std::io::BufWriter::new(std::fs::File::create(input)?), std::io::BufWriter::new(std::fs::File::create(out)?));
    input.write_all(&(base as u64).to_le_bytes())?;
    let mut seen: Vec<[u64; 4]> = vec![[0; 4]; playing.hooks.len()];
    let mut answers = Answers { watches, unknown: BTreeMap::new(), counts: [0; 4], hour: BTreeMap::new() };
    engine_sites::parity::listen(world::asks);
    for seed in first..first + count {
        start_all(base);
        world::begin(base, seed);
        journal::start();
        answers.counts = counts();
        answers.go_on(1);
        let mut text = format!("game {seed}\n");
        for step in 0..steps {
            playing.met.borrow_mut().clear();
            PLACES.lock().unwrap().clear();
            with(|play| { play.asked_for = 0; play.say(format!("S {step}")) });
            let which = with(|play| if play.one_in(3) { let some: Vec<usize> = (0..playing.hooks.len()).filter(|&i| ["strikes", "bombing", "losses", "causes", "engagements", "others"].contains(&playing.hooks[i].module)).collect(); some[play.below(some.len() as u64) as usize] } else { play.below(playing.hooks.len() as u64) as usize });
            playing.call(which);
            text += &format!("step {step} {} {}\n", playing.hooks[which].module, playing.hooks[which].index);
            text += &format!("calls {}\n", playing.met.borrow().iter().map(|&which| format!("{:x}", playing.hooks[which].site)).collect::<Vec<_>>().join(" "));
            let from = text.len();
            let (touched, is_every) = answers.step(&mut text, &places(), step as i32 + 2);
            if playing.met.borrow().len() == 1 {
                let seen = &mut seen[which];
                seen[0] += 1;
                if is_every { seen[1] += 1 } else if touched != 0 { seen[2] += 1 }
                if text[from..].lines().any(|line| !line.starts_with("touched") && !line.contains("refused")) { seen[3] += 1 }
            }
        }
        out.write_all(text.as_bytes())?;
        let play = world::end();
        put_game(&mut input, play.initial(), &format!("game {seed}\n{}", play.text))?;
    }
    for (hook, seen) in playing.hooks.iter().zip(seen) { eprintln!("{} {} {:x} {} alone {} every {} named {} told {}", hook.module, hook.index, hook.site, hook.receiver, seen[0], seen[1], seen[2], seen[3]) }
    eprintln!("unknown registries {:?}", answers.unknown);
    Ok(())
}
