"""Lays the Rust side of the comparison into a checkout of blood/Z6-recorder, as the example `changes` of trace-replay.

    python reference.py CHECKOUT

The collector's own callbacks run there. What is added: a note of every mark that a registry is given (`journal`), a door at the end of each module to its private callbacks, and a memory that isn't the
process's own (`parity::given`). What is replaced: three plain reads that need real memory, and what stands behind the marks in the store of wars and in the feed of events."""
from pathlib import Path
import re
import shutil
import sys

here = Path(__file__).resolve().parent
crates = Path(sys.argv[1]).resolve() / "crates"
observers = crates / "collector-observers" / "src"


def edit(path, *changes):
    text = path.read_text(encoding="utf-8")
    for old, new in changes:
        if new in text and old not in text.replace(new, ""):
            continue
        if text.count(old) != 1:
            raise SystemExit(f"{path}: {text.count(old)} places like {old[:90]!r}")
        text = text.replace(old, new)
    path.write_text(text, encoding="utf-8", newline="\n")


def door(path, body):
    text = path.read_text(encoding="utf-8").split("\npub mod parity {")[0].rstrip("\n")
    path.write_text(f"{text}\n\npub mod parity {{\n    use super::*;\n{body}}}\n", encoding="utf-8", newline="\n")


memory = crates / "engine-native-memory" / "src" / "memory.rs"
text = memory.read_text(encoding="utf-8")
if "pub mod parity" not in text:
    begins = text.index("impl Memory for LiveMemory {")
    ends = text.index("\n}\n", begins)
    body = text[begins:ends]

    def ask(match):
        head, name, args = match[0], match[1], match[2]
        names = [one.split(":")[0].replace("mut ", "").strip() for one in re.sub(r"<[^<>]*>", "", args).split(",") if ":" in one]
        return f"{head}\n        if let Some(given) = parity::given() {{\n            return given.{name}({', '.join(names)});\n        }}"
    body = re.sub(r"    fn (\w+)(?:<[^>]*>)?\(\s*&self,([^)]*(?:\([^)]*\)[^)]*)*)\)\s*(?:->[^{]*)?\{", ask, body)
    text = text[:begins] + body + text[ends:] + '''
pub mod parity {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static READER: AtomicUsize = AtomicUsize::new(0);
    pub struct Given(fn(usize, &mut [u8]) -> bool);
    impl Memory for Given {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            destination.is_empty() || (self.0)(address, destination)
        }
    }
    pub fn give(reader: fn(usize, &mut [u8]) -> bool) {
        READER.store(reader as usize, Ordering::SeqCst);
    }
    #[inline(always)]
    pub fn given() -> Option<Given> {
        let reader = READER.load(Ordering::Relaxed);
        (reader != 0).then(|| Given(unsafe { std::mem::transmute::<usize, fn(usize, &mut [u8]) -> bool>(reader) }))
    }
}
'''
    memory.write_text(text, encoding="utf-8", newline="\n")

hooks = crates / "collector-hooks" / "src"
(hooks / "journal.rs").write_text('''use std::cell::RefCell;

pub const EVERY: u64 = u64::MAX;
thread_local! { static NOTES: RefCell<Option<Vec<(usize, u64)>>> = const { RefCell::new(None) }; }
pub fn start() {
    NOTES.set(Some(Vec::new()));
}
pub fn take() -> Vec<(usize, u64)> {
    NOTES.with_borrow_mut(|notes| notes.as_mut().map(std::mem::take).unwrap_or_default())
}
#[inline(always)]
pub fn note(registry: usize, key: usize) {
    NOTES.with_borrow_mut(|notes| {
        if let Some(notes) = notes {
            notes.push((registry, key as u64));
        }
    });
}
#[inline(always)]
pub fn every(registry: usize) {
    note(registry, usize::MAX);
}
''', encoding="utf-8", newline="\n")
edit(hooks / "lib.rs", ("pub mod hook;\n", "pub mod hook;\npub mod journal;\n"))
for name, functions in (("watch_registry.rs", {"touch(&self, receiver: usize)": "receiver", "touch_every(&self)": None, "notify(&self, receiver: usize) -> Notification<'_>": "receiver",
                                             "notify_watched(&self, receiver: usize) -> Notification<'_>": "receiver", "notify_every(&self) -> Notification<'_>": None, "poison(&self)": None,
                                             "notify_pair_watched(&self, first: usize, second: usize) -> NotificationPair<'_>": "pair", "touch_batch(&self, receivers: &[usize])": "batch"}),
                        ("dirty_set.rs", {"notify(&self, id: usize) -> Dirty<'_>": "id", "notify_every(&self) -> Dirty<'_>": None, "mark_in_flight(&self, id: usize) -> RawMark<'_>": "id",
                                         "mark_every_in_flight(&self) -> RawMark<'_>": None, "poison(&self)": None})):
    changes = []
    for head, key in functions.items():
        me = "std::ptr::from_ref(self) as usize"
        what = {None: f"crate::journal::every({me});", "pair": f"crate::journal::note({me}, first);\n        crate::journal::note({me}, second);",
                "batch": f"receivers.iter().for_each(|&one| crate::journal::note({me}, one));"}.get(key, f"crate::journal::note({me}, {key});")
        changes.append((f"    pub fn {head} {{\n", f"    pub fn {head} {{\n        {what}\n"))
    edit(hooks / name, *changes)


def callbacks(path, nth=0):
    text = path.read_text(encoding="utf-8").split("\npub mod parity {")[0]
    found = re.findall(r"let callbacks[^=]*= \[((?:\s*\w+ as \*const \(\) as usize,?)+\s*)\];", text)
    return [one.split()[0] for one in found[nth].split(",") if one.strip()]


def module(path, watches, original, sites, names=None, more="", every="ORIGINAL"):
    names = names or callbacks(path)
    listed = ", ".join(f"{name} as *const () as usize" for name in names)
    rows = "".join(f'            (std::ptr::from_ref({place}) as usize, "{name}"),\n' for place, name in watches)
    door(path, f'''    pub fn watches() -> Vec<(usize, &'static str)> {{
        vec![
{rows}        ]
    }}
    pub fn callbacks() -> Vec<(usize, usize)> {{
        let callbacks = [{listed}];
        {sites}.zip(callbacks).collect()
    }}
    pub fn open_door(base: usize, original: usize) {{
        let _ = base;
        {original}
    }}
{more}''')


ALL = "ORIGINAL.iter().for_each(|one| one.store(original, Ordering::SeqCst));"
TUPLES, PLAIN = "MUTATIONS.iter().map(|site| site.0.rva.0)", "MUTATIONS.iter().map(|site| site.rva.0)"
tables = ["CountryStability", "CountryResearch", "CountryTechnologies", "CountryFocuses", "CountryProjects", "CountryAppearances", "CountryCounters", "CountryVisibility", "CountryVisibility", "CountryCounters", "CountryStabilityLines"]
module(observers / "country_input_changes.rs", [(f"&DOMAIN.sets[{i}]", name) for i, name in enumerate(tables)] + [("&DOMAIN.sharing", "SharedResearch"), ("&DOMAIN.accumulator", "Accumulators"), ("&DOMAIN.names", "CountryNames")],
       ALL + "\n        BASE.store(base, Ordering::SeqCst);", TUPLES, more='''    pub fn counts() -> [u64; 2] {
        [DOMAIN.network_writes.load(Ordering::SeqCst), DOMAIN.weather_writes.load(Ordering::SeqCst)]
    }
''')
module(observers / "wargoal_changes.rs", [("&WATCHES[0]", "WarGoals"), ("&WATCHES[1]", "Justifications")], ALL + "\n        BASE.store(base, Ordering::SeqCst);\n        crate::occupation_changes::legitimacy_update_forwarder(Some(&DAILY_UPDATE_FORWARDER));",
       "mutations::SITES.iter().map(|site| site.rva.0)")
door(observers / "crew_changes.rs", '''    pub fn watches() -> Vec<(usize, &'static str)> {
        vec![(std::ptr::from_ref(&WATCHES) as usize, "Crews")]
    }
''')
module(observers / "occupation_changes.rs", [("&WATCHES", "Occupation")], ALL, "SITES.iter().map(|site| site.rva.0)")
module(observers / "naval_tree_changes.rs", [("&WATCHES", "ModifierTrees")], ALL, "MUTATIONS[COUNTRY_SITES..].iter().map(|site| site.rva.0)")
for name, watches in (("retreat_ban_changes", [("&WATCHES", "RetreatBans")]), ("unit_leader_trait_changes", [("&WATCHES", "LeaderTraits")]), ("unit_history_changes", [("&WATCHES", "UnitHistories"), ("&EDITS", "HistoryEdits")]),
                      ("war_changes", [("&WARS", "Wars")]), ("division_panel_changes", [("&OPERANDS", "EquipmentPools"), ("&STATES", "PanelStates")]),
                      ("character_changes", [("&WATCHES.registry", "Characters"), ("&WATCHES.identity", "CharacterIdentities"), ("&WATCHES.ideology", "LeaderIdeologies")])):
    rows = "".join(f'            (std::ptr::from_ref({place}) as usize, "{label}"),\n' for place, label in watches)
    door(observers / f"{name}.rs", f"    pub fn watches() -> Vec<(usize, &'static str)> {{\n        vec![\n{rows}        ]\n    }}\n")
module(observers / "unit_leader_changes.rs", [("&WATCHES.registry", "Leaders")], ALL, PLAIN)
module(observers / "army_stat_changes.rs", [("&WATCHES.registry", "ArmyStats"), ("&WATCHES.experience", "ArmyExperience"), ("&WATCHES.progression", "ArmyProgression")], ALL, PLAIN)
module(observers / "panel_operand_hooks.rs", [], ALL, PLAIN)
module(observers / "orders_group_changes.rs", [("&WATCHES.registry", "OrderGroups")], ALL, TUPLES)
module(observers / "order_membership_changes.rs", [("&GROUPS", "OrderMembers")], ALL, TUPLES)
module(observers / "advisor_pool_changes.rs", [("&WATCHES.registry", "AdvisorPools")], ALL, "MUTATIONS[..UNAPPOINT].iter().map(|site| site.0.rva.0)")
module(observers / "roster_changes.rs", [("&ROSTER", "CharacterRoster"), ("&SCIENTISTS", "Scientists")], ALL, TUPLES)
module(observers / "census_changes.rs", [("&CENSUS", "RoleCensus")], ALL, PLAIN)
module(observers / "political_status_changes.rs", [("&STRUCTURE", "PoliticsStructure"), ("&POPULARITY", "Popularities")], ALL + "\n        SET_POPULARITY.store(original, Ordering::SeqCst);", TUPLES)
module(observers / "province_combat_changes.rs", [("&DOMAIN.provinces", "ProvinceCombats")], ALL, PLAIN)
module(observers / "rail_changes.rs", [("&WATCHES.set", "Railways")], ALL, TUPLES)
module(observers / "raid_changes.rs", [("&WATCHES.states", "RaidStates"), ("&WATCHES.countries", "ResourceCountries"), ("&WATCHES.sites", "AirSites"), ("&WATCHES.routes", "TradeRoutes")],
       ALL + "\n        BASE.store(base, Ordering::SeqCst);\n        NON_DAILY_LINKS.set((0, None));\n        DAILY_SLOT_GEN.set(DAILY_SLOT_GEN.get().wrapping_add(1).max(1));\n        REFRESHING_ORIGIN.set(None);", TUPLES, more='''    pub fn counts() -> [u64; 2] {
        [WATCHES.versions.total(VER_TEMP), AIR_CLEARS.load(Ordering::SeqCst)]
    }
''')
module(observers / "territory_changes.rs", [("&DOMAIN.states", "States"), ("&DOMAIN.provinces", "Provinces"), ("&DOMAIN.building_provinces", "BuildingProvinces"), ("&DOMAIN.province_states", "ProvinceStates"), ("&DOMAIN.modifier_states", "ModifierStates")],
       ALL, TUPLES, more='''    pub unsafe fn owner(args: [usize; 8], caller: usize) -> usize {
        unsafe { state_owner(args[0], args[1], args[2], args[3], caller) }
    }
''')
module(observers / "air_base_carry_changes.rs", [("&WATCHES.registry", "AirBases")], ALL, TUPLES)
module(observers / "wing_changes.rs", [("&WATCHES.registry", "WingPools"), ("&WATCHES.map_registry", "WingPlaces")], ALL + "\n        MAP_ORIGINAL.iter().for_each(|one| one.store(original, Ordering::SeqCst));\n        SUBTRACT.store(original, Ordering::SeqCst);\n        observe_kills(true);",
       "MUTATIONS.iter().map(|site| site.0.rva.0).chain(MAP_MUTATIONS.iter().map(|site| site.rva.0))", callbacks(observers / "wing_changes.rs") + callbacks(observers / "wing_changes.rs", 1))
edit(observers / "wing_preferences.rs", ("fn retire(pointer: usize) {\n", "fn retire(pointer: usize) {\n    parity::note(pointer);\n"),
     ("pub(crate) fn invalidate() {\n", "pub(crate) const PREFERENCES: usize = 1;\npub(crate) fn invalidate() {\n    collector_hooks::journal::every(PREFERENCES);\n"),
     ("    fn retire_identity(&mut self, id: u64) {\n", "    fn retire_identity(&mut self, id: u64) {\n        collector_hooks::journal::note(PREFERENCES + 1, id as usize);\n"))
module(observers / "wing_preferences.rs", [], ALL + '''
        let mut cache = Cache::default();
        cache.values.insert(1, Value { id: 0, epoch: 0, setting: None });
        if let Some(lock) = CACHE.get() {
            *lock.write().unwrap() = cache;
        } else {
            let _ = CACHE.set(RwLock::new(cache));
        }
        AVAILABLE.store(true, Ordering::SeqCst);''', "MUTATIONS.iter().map(|site| site.rva.0)", ["deploy", "setting"], more='''    /// Today's collector knows a wing by its address, ours by its reference.
    pub fn note(pointer: usize) {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        match engine_native_memory::read::<u64>(&memory, pointer.wrapping_add(engine_native_parts::cair_wing_layout::REFERENCE_TYPE)) {
            Some(reference) => collector_hooks::journal::note(PREFERENCES, reference as usize),
            None => collector_hooks::journal::every(PREFERENCES),
        }
    }
''')
module(observers / "world_input_changes.rs", [(f"&WATCHES[{i}]", name) for i, name in enumerate(["ProvinceNames", "RegionAccess", "WorldTension", "DynamicModifiers", "OrganisationRosters", "OrganisationPolicies", "DesignOrganisations", "GameFog"])], ALL, TUPLES)
module(observers / "doctrine_changes.rs", [(f"&WATCHES[{i}]", f"Doctrines.{i}") for i in range(11)], ALL + "\n        GAIN_HANDLER.store(gained as *const () as usize, Ordering::SeqCst);", "SITES.iter().map(|site| site.rva.0)", more='''    pub const GAINED: usize = 3;
    unsafe fn gained(_: usize, pointer: usize, _: i64) {
        collector_hooks::journal::note(GAINED, pointer);
    }
    pub unsafe fn gain(rsi: usize, r14: usize) {
        let mut registers: crate::hook::Registers = unsafe { std::mem::zeroed() };
        registers.rsi = rsi;
        registers.r14 = r14;
        unsafe { gain_store(&registers, 0) };
    }
''')
edit(observers / "opinion_changes.rs", ("engine_trace::plain(address, unsafe { std::ptr::read_volatile(address as *const i32) })", "engine_native_memory::read::<i32>(&unsafe { engine_native_memory::memory::LiveMemory::new() }, address).unwrap_or(i32::MIN)"),
     ("engine_trace::plain(address, unsafe { std::ptr::read_volatile(address as *const usize) })", "engine_native_memory::read::<u64>(&unsafe { engine_native_memory::memory::LiveMemory::new() }, address).unwrap_or(0) as usize"),
     ("pub fn invalidate() {\n", "pub fn invalidate() {\n    collector_hooks::journal::every(parity::OPINIONS);\n"),
     ("fn publish(index: u64, status: usize, diplomacy: usize) -> bool {\n", "fn publish(index: u64, status: usize, diplomacy: usize) -> bool {\n    collector_hooks::journal::note(parity::OPINIONS, status);\n    if parity::OPINIONS != 0 {\n        return false;\n    }\n"))
module(observers / "opinion_changes.rs", [], ALL + "\n        ENABLED.store(true, Ordering::SeqCst);", "MUTATIONS.iter().chain(RELATIONS.iter()).map(|site| site.rva.0)", more="    pub const OPINIONS: usize = 4;\n")
edit(observers / "world_input_changes.rs", ('''            engine_trace::plain(address, unsafe {
                std::ptr::read_volatile(address as *const usize)
            })''', '''            engine_native_memory::read::<u64>(&unsafe { engine_native_memory::memory::LiveMemory::new() }, address).map_or(usize::MAX, |at| at as usize)'''))
edit(observers / "project_variable_changes.rs", ("pub fn writing_project(project: usize) -> ProjectWrite {\n", "pub const PARTS: usize = 5;\npub fn writing_project(project: usize) -> ProjectWrite {\n    collector_hooks::journal::note(PARTS, project);\n"),
     ("pub(crate) fn resetting_owner(owner: Option<u32>) -> Reset {\n", "pub(crate) fn resetting_owner(owner: Option<u32>) -> Reset {\n    collector_hooks::journal::note(PARTS + 1, owner.map_or(usize::MAX, |owner| owner as usize));\n"))
text = (observers / "project_variable_changes.rs").read_text(encoding="utf-8")
if "every(PARTS)" not in text:
    text = text.replace("pub fn resetting() -> Reset {\n", "pub fn resetting() -> Reset {\n    collector_hooks::journal::every(PARTS);\n", 1)
    (observers / "project_variable_changes.rs").write_text(text, encoding="utf-8", newline="\n")

LEDGER = '''    pub fn hour(hour: i32) {
        LEDGER.parity_hour(hour);
    }
    pub fn told() -> Result<Vec<Entry>, &'static str> {
        let mut rows = Vec::new();
        unsafe { LEDGER.drain(&mut rows) }.map(|_| rows)
    }
'''
edit(observers / "event_ledger.rs", ("    pub unsafe fn boundary(&self, clock: Option<Clock>) {\n", '''    pub fn parity_hour(&self, hour: i32) {
        self.advance_boundary(Some(Clock { game_state: 0, hour, start: None, play_time: 0, play_session_started_at: 0, seed: 0, campaign_id: 0, speed: 0, tick_busy: 0 }));
    }
    pub unsafe fn boundary(&self, clock: Option<Clock>) {
'''))
door(observers / "air_losses.rs", LEDGER + '''    pub fn open_door(base: usize, original: usize) {
        BASE.store(base, Ordering::SeqCst);
        ORIGINAL.store(original, Ordering::SeqCst);
        ENABLED.store(true, Ordering::SeqCst);
    }
    pub unsafe fn call(args: [usize; 8], tags: [usize; 2], original: unsafe extern "system-unwind" fn() -> usize) -> usize {
        if args[4] == 0 || args[3] as u8 == 1 && args[6] as i32 == 3 {
            return unsafe { original() };
        }
        let mut context = CallContext { tags, observation: None };
        unsafe {
            pre(&raw mut context, args[0], args[1], args[2], args[3], args[4], args[5], args[6]);
            let result = original();
            post(&raw mut context);
            result
        }
    }
''')
door(observers / "building_bombing.rs", LEDGER + '''    pub fn open_door(base: usize, original: usize) {
        BASE.store(base, Ordering::SeqCst);
        ORIGINAL.store(original, Ordering::SeqCst);
        ENABLED.store(true, Ordering::SeqCst);
    }
    pub unsafe fn call(args: [usize; 8], caller: usize, original: unsafe extern "system-unwind" fn() -> usize) -> usize {
        let mut observation = std::mem::MaybeUninit::<Observation>::uninit();
        unsafe {
            let token = before(args[0], args[1], args[2], args[3], args[4], args[5], caller, observation.as_mut_ptr());
            let result = original();
            after(token, observation.as_mut_ptr(), result);
            result
        }
    }
''')
STRIKES = LEDGER + '''    pub fn open_door(base: usize, original: usize) {
        BASE.store(base, Ordering::SeqCst);
        ORIGINAL.iter().for_each(|one| one.store(original, Ordering::SeqCst));
        ENABLED.store(true, Ordering::SeqCst);
'''
door(observers / "nuclear_strikes.rs", STRIKES + '''        for part in [Part::WarSupport, Part::Buildings, Part::Equipment] {
            forwarder(part, true);
        }
    }
    pub fn callbacks() -> Vec<(usize, usize)> {
        native::SITES.iter().map(|site| site.rva.0).zip([impact as *const () as usize, notify as *const () as usize, unit_damage as *const () as usize]).collect()
    }
    pub fn others(all: [bool; 3]) {
        for (part, is_there) in [Part::WarSupport, Part::Buildings, Part::Equipment].into_iter().zip(all) {
            forwarder(part, is_there);
        }
    }
''')
listed = ", ".join(f"{name} as *const () as usize" for name in callbacks(observers / "combat_engagement_refreshes.rs"))
door(observers / "combat_engagement_refreshes.rs", STRIKES + f'''    }}
    pub fn callbacks() -> Vec<(usize, usize)> {{
        native::MUTATIONS.iter().map(|site| site.rva.0).zip([{listed}]).collect()
    }}
''')

feed = observers / "event_feed_observer.rs"
edit(feed, ('''    ) -> Result<Option<Fact>, &'static str>,
) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
''', '''    ) -> Result<Option<Fact>, &'static str>,
) {
    if let Some(base) = parity::base() {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let fact = native::provenance::World::new(&memory, base).and_then(|world| {
            let hour = world.hour()?;
            Ok(observe(&world, &memory, base)?.map(|fact| (hour, fact)))
        });
        match fact {
            Ok(Some((hour, fact))) => parity::put(Ok((hour, fact))),
            Ok(None) => {}
            Err(reason) => parity::put(Err(reason)),
        }
        return;
    }
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
'''), ('''pub fn refuse(reason: &'static str) {
''', '''pub fn refuse(reason: &'static str) {
    if parity::base().is_some() {
        parity::put(Err(reason));
        return;
    }
'''))
door(feed, '''    use std::cell::{Cell, RefCell};
    type Told = Result<(i32, Fact), &'static str>;
    thread_local! {
        static BASE_OF_GAME: Cell<Option<usize>> = const { Cell::new(None) };
        static FACTS: RefCell<Vec<Told>> = const { RefCell::new(Vec::new()) };
    }
    pub fn base() -> Option<usize> {
        BASE_OF_GAME.get()
    }
    pub fn open_door(base: usize) {
        BASE_OF_GAME.set(Some(base));
    }
    pub fn put(fact: Told) {
        FACTS.with_borrow_mut(|facts| facts.push(fact));
    }
    pub fn take() -> Vec<String> {
        FACTS.with_borrow_mut(std::mem::take).into_iter().map(|told| match told {
            Err(reason) => format!("refused {reason}"),
            Ok((hour, fact)) => {
                let who = |country: &replay_data::event_feed_rows::EventFeedCountry| format!("{}/{}/{}", country.reference, country.id, country.instance);
                let cause = &fact.cause;
                format!("hour {hour} source {} actor {} target {} route {} within {} conference {} state {} ally {} reason {} flags {}", fact.source as u8, who(&crate::war_provenance::country(fact.actor)), who(&crate::war_provenance::country(fact.target)),
                    cause.route.name(), cause.within.name(), cause.conference.unwrap_or(0), cause.state.map_or(-1, i64::from), cause.ally.as_ref().map_or("-".to_owned(), who), cause.reason.map_or(-1, i64::from), cause.flags)
            }
        }).collect()
    }
''')
door(observers / "war_provenance.rs", '''    pub fn open_door(base: usize, original: usize) {
        BASE.store(base, Ordering::SeqCst);
        ORIGINAL.iter().for_each(|one| one.store(original, Ordering::SeqCst));
        CONTEXT.set(Context { route: EventFeedRoute::None, within: EventFeedRoute::None, conference: None, ally: None, reason: None, flags: 0 });
        RESOLVED_TABLES.set(None);
    }
    pub fn sites() -> Vec<usize> {
        native::ENTRIES.iter().map(|entry| entry.rva.0).collect()
    }
    pub unsafe fn call(index: usize, args: [usize; 8], caller: usize) -> usize {
        unsafe { body(args[0], args[1], args[2], args[3], args[4], args[5], args[6], args[7], index, caller) }
    }
''')

participation = crates / "collector-war-overview" / "src" / "participation.rs"
edit(participation, ('''    let Some(store) = slot.as_mut() else {
        return;
    };
    if store.held.is_empty() && store.history_owners.is_empty() {
        return;
    }
    if matches!(''', '''    let Some(_store) = slot.as_mut() else {
        return;
    };
    if matches!('''), ('''            | war_changes::Site::StatusLoad
    ) && !store.held.is_empty()
    {''', '''            | war_changes::Site::StatusLoad
    ) {'''), ('''            Some(relation) if relation != 0 => replace_held(store, relation as usize),
            Some(_) => (),
            None => refuse(),
        }
    }
    if store.history_owners.is_empty() {
        return;
    }
''', '''            Some(relation) if relation != 0 => collector_hooks::journal::note(parity::RELATIONS, relation as usize),
            Some(_) => (),
            None => collector_hooks::journal::every(parity::RELATIONS),
        }
    }
'''), ('''    let Some(diplomacy) = diplomacy else {
        refuse();
        return;
    };
    let Some(&(owner, _)) = store.history_owners.get(&diplomacy) else {
        return;
    };
''', '''    let Some(diplomacy) = diplomacy else {
        collector_hooks::journal::every(parity::HISTORIES);
        return;
    };
    collector_hooks::journal::note(parity::HISTORIES, diplomacy);
    if parity::HISTORIES != 0 {
        return;
    }
    let store = _store;
    let Some(&(owner, _)) = store.history_owners.get(&diplomacy) else {
        return;
    };
'''))
door(participation, '''    pub const RELATIONS: usize = 7;
    pub const HISTORIES: usize = 8;
    pub fn open_door() {
        *STORE.lock().unwrap() = Some(Store::default());
        ENABLED.store(true, Ordering::SeqCst);
        war_changes::observe_participation(Some(lifetime_changed));
    }
''')

module(observers / "fleet_region_changes.rs", [("&WATCHES", "FleetRegions")], ALL + "\n        ENABLED.store(true, Ordering::SeqCst);", "SITES.iter().map(|site| site.rva.0)")
edit(observers / "lib.rs", ("\nmod panel_operand_hooks;", "\npub mod panel_operand_hooks;"))
sites = crates / "engine-sites" / "src" / "lib.rs"
edit(sites, ("pub fn at(base: usize, key: Rva) -> Option<usize> {\n    match resolve(base, key) {\n        Ok(address) => Some(address),", "pub fn at(base: usize, key: Rva) -> Option<usize> {\n    match resolve(base, key) {\n        Ok(address) => {\n            parity::tell(address);\n            Some(address)\n        }"))
door(sites, '''    use std::sync::atomic::AtomicUsize;
    static LISTENER: AtomicUsize = AtomicUsize::new(0);
    pub fn listen(to: fn(usize)) {
        LISTENER.store(to as usize, Ordering::SeqCst);
    }
    pub fn tell(site: usize) {
        let listener = LISTENER.load(Ordering::Relaxed);
        if listener != 0 {
            let listener = unsafe { std::mem::transmute::<usize, fn(usize)>(listener) };
            listener(site);
        }
    }
''')
module(crates / "collector-air-relations" / "src" / "relation_changes.rs", [("&WATCHES", "-")], ALL, PLAIN)
module(crates / "collector-governance" / "src" / "party_leader_changes.rs", [("&WATCHES.registry", "-")], ALL, TUPLES)
module(crates / "collector-construction" / "src" / "building_changes.rs", [("&WATCHES.registry", "-")], ALL + """
        if engine_sites::postern_1_20_2() {
            let _ = building_bombing::watch_damage(|building| changed(DAMAGE_STEP, building));
        }""", TUPLES)
advisers = crates / "collector-characters" / "src" / "advisor_changes.rs"
module(advisers, [], ALL + "\n        ROLE_ORIGINAL.iter().for_each(|one| one.store(original, Ordering::SeqCst));", "MUTATIONS.iter().chain(engine_mutations::character_role_mutations::MUTATIONS.iter()).map(|site| site.rva.0)", callbacks(advisers) + callbacks(advisers, 1))

example = crates / "trace-replay" / "examples" / "changes"
example.mkdir(parents=True, exist_ok=True)
for name in ("changes.rs", "scene.rs", "day.rs", "cost.rs"):
    shutil.copyfile(here / name, example / {"changes.rs": "main.rs"}.get(name, name))
world = (here.parent / "E11" / "world.rs").read_text(encoding="utf-8")
for old, new in (("s: Scene }\n", "s: Scene, blanks: Vec<(u64, u64)>, gone: Vec<u64> }\n"), ("s: Scene::default() }", "s: Scene::default(), blanks: vec![], gone: vec![] }"),
                 ("        self.next += len.div_ceil(16) * 16 + 16;\n        self.pages.put(at, &vec![0; len as usize], |_| ());", "        self.next += len.div_ceil(16) * 16 + 16;\n        self.blanks.push((at, at + len));"),
                 ("self.pages.forget(at, 8); continue", "self.pages.forget(at, 8); self.gone.push(at); continue")):
    if world.count(old) != 1:
        raise SystemExit(f"E11's world.rs: {world.count(old)} places like {old!r}")
    world = world.replace(old, new)
(example / "world.rs").write_text(world + "\n" + (here / "scene.rs").read_text(encoding="utf-8"), encoding="utf-8", newline="\n")
(example / "scene.rs").unlink()
for name in ("pages.rs", "trace.rs"):
    shutil.copyfile(crates / "trace-replay" / "src" / name, example / name)
manifest = crates / "trace-replay" / "Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "[dev-dependencies]" not in text:
    names = ("collector-air-relations", "collector-characters", "collector-construction", "collector-governance", "collector-hooks", "collector-observers", "collector-war-overview", "engine-events", "engine-native-air", "engine-native-naval",
             "engine-native-parts", "engine-resources", "engine-scripts", "game-values")
    manifest.write_text(text.replace("[lints]", "[dev-dependencies]\n" + "".join(f"{name}.workspace = true\n" for name in names) + "\n[lints]"), encoding="utf-8", newline="\n")
