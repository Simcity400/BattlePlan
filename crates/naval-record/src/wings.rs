use crate::Notes;
use crate::country::design;
use crate::hour::{Held, recorded, text};
use crate::ships::{Afloat, Battle, deck};
use content_reader_defines::defines::{self, Defines};
use content_reader_key_names::equipment::Database;
use naval_loadout::planes::{self, Drawing, stat_index};
use naval_setup::SCALE;
use naval_setup::setup::AirGroup;
use recorded_content::RecordedStack;
use replay_data::rows::{AIR_MENU_FIGHTER_FLAGS, Recorded, VariantDefinitionRow, VariantStatsRow, tables};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub type Raids = BTreeMap<u64, i32>;
pub type Losses = BTreeMap<u64, i32>;
pub type Places = BTreeMap<(u64, bool), (i32, u32)>;

const STATS: [&str; 9] = [
    "naval_strike_attack",
    "naval_strike_targetting",
    "air_attack",
    "air_defence",
    "air_agility",
    "maximum_speed",
    "surface_detection",
    "sub_detection",
    "night_penalty",
];

fn indices(held: &Held<'_>) -> [Option<u32>; 9] {
    let definitions = &held.source.facts.definitions;
    let mut found = [None; 9];
    for (index, stat) in (0_u32..).zip(definitions.equipment_stats()) {
        if let Ok(Some(stat)) = stat
            && let Some(at) = STATS.iter().position(|name| *name == stat.keyword)
        {
            found[at] = Some(index);
        }
    }
    found
}

fn stat(held: &Held<'_>, plane: &VariantDefinitionRow, index: u32) -> Option<i64> {
    if let Some(lane) = VariantStatsRow::LANE_STATS.iter().position(|&held| held == index) {
        return held.row::<tables::VariantStats>(u128::from(plane.id))?.values[lane];
    }
    let Recorded::Value(state) = &plane.design else { return None };
    state.stat_cache.iter().find(|entry| entry.index == index).map(|entry| entry.value)
}

type Bonuses = Vec<(usize, i64)>;

fn bonuses(held: &Held<'_>, variant: u64, notes: &mut Notes) -> [Bonuses; 2] {
    let row = held.row::<tables::VariantDefinitions>(u128::from(variant));
    let Some(Recorded::Value(state)) = row.map(|row| &row.design) else {
        notes.add("Planes fly without their designer's and their country's improvements, which this recording does not hold.");
        return [Vec::new(), Vec::new()];
    };
    let mut given = Vec::new();
    for id in state.bonus_sources.iter().chain(&state.named_sources) {
        match held.row::<tables::VariantBonusSnapshots>(u128::from(*id)) {
            Some(row) => given.extend(row.source.stats.iter().map(|entry| (entry.index as usize, entry.value))),
            None => notes.add("Some planes fly without some of their country's improvements, which the recording does not hold at this hour."),
        }
    }
    let designer = state.design_team_bonus.iter().filter_map(|entry| {
        let name = held.token(entry.index)?.to_ascii_lowercase();
        Some((stat_index(name.as_bytes()).ok().flatten()?, entry.value))
    });
    [given, designer.collect()]
}

struct Works {
    stack: Arc<RecordedStack>,
    parts: (Arc<Database>, Defines),
}

impl Works {
    fn of(held: &Held<'_>) -> Option<Self> {
        let stack = RecordedStack::of(&held.source.facts.definitions)?;
        let layers = &stack.content.layers;
        let read = || Ok::<_, std::io::Error>((Database::shared_complete(layers, defines::read)?, defines::read(layers)?));
        let parts = engine_executable::executable_tables::scope(stack.tables, read).ok()?;
        Some(Self { stack, parts })
    }

    fn build(&self, held: &Held<'_>, variant: u64, sent: bool, notes: &mut Notes) -> Option<AirGroup> {
        let made = design(held, variant, notes)?;
        let (database, defines) = &self.parts;
        let build = || {
            let [bonuses, designer] = bonuses(held, variant, notes);
            let drawing = Drawing { key: &made.hull, modules: &made.modules, upgrades: &made.upgrades, bonuses: &bonuses, designer: &designer };
            planes::group(database, defines, &made.name, &drawing, sent)
        };
        engine_executable::executable_tables::scope(self.stack.tables, build).ok()
    }
}

pub fn flown(held: &Held<'_>, ships: &[Afloat], battle: &Battle<'_>, notes: &mut Notes) -> BTreeMap<u32, Vec<AirGroup>> {
    let mut parties: BTreeMap<i32, Party<'_>> = BTreeMap::new();
    let mut homes = BTreeMap::new();
    for ship in ships {
        if let Some(deck) = deck(battle.seen(held, ship.joins), ship.id) {
            homes.insert(deck, ship.name.as_ref());
            parties.entry(ship.joins).or_default().decks.insert(deck, ship.name.as_ref());
        }
    }
    for (wing, joins) in &battle.raids {
        parties.entry((*joins).max(0)).or_default().raids.insert(*wing, *joins);
    }
    let mut flown = BTreeMap::new();
    if parties.is_empty() {
        return flown;
    }
    let mut hangar = Hangar { start: held.hour, region: battle.region, homes, indices: indices(held), works: Works::of(held), built: BTreeMap::new() };
    for (joins, party) in parties {
        hangar.fly(battle.seen(held, joins), (joins, &party), battle, &mut flown, notes);
    }
    for groups in flown.values_mut() {
        let place = |group: &AirGroup| battle.places.as_ref()?.get(&(group.identity?, !group.carrier));
        groups.sort_by_key(|group| place(group).map_or((true, Default::default()), |&place| (false, place)));
        for group in groups {
            group.flight = place(group).map(|&(_, index)| index);
        }
    }
    flown
}

#[derive(Default)]
struct Party<'a> {
    decks: BTreeMap<u64, Option<&'a String>>,
    raids: Raids,
}

struct Hangar<'a> {
    start: i32,
    region: Option<u32>,
    homes: BTreeMap<u64, Option<&'a String>>,
    indices: [Option<u32>; 9],
    works: Option<Works>,
    built: BTreeMap<(u64, bool), Option<AirGroup>>,
}

impl Hangar<'_> {
    fn fly(&mut self, held: &Held<'_>, (arrives, party): (i32, &Party<'_>), battle: &Battle<'_>, flown: &mut BTreeMap<u32, Vec<AirGroup>>, notes: &mut Notes) {
        let Self { start, region, homes, indices, works, built } = self;
        let interceptions = battle.interceptions;
        let mut missing: BTreeSet<u64> = party.raids.keys().copied().collect();
        held.noted::<tables::WingEquipment>("the planes in each air wing", notes);
        for wing in held.noted::<tables::AirWings>("air wings", notes) {
            let deck = party.decks.get(&wing.air_base);
            let sent = party.raids.get(&wing.id).copied();
            missing.remove(&wing.id);
            if wing.planes <= 0 || (deck.is_none() && sent.is_none()) {
                continue;
            }
            let Some(slot) = held.slot(wing.owner) else {
                notes.add("Some air wings are left out because the recording does not name their country.");
                continue;
            };
            let flying = held.first::<tables::WingEquipment>(|row| row.wing == wing.id && row.amount_raw > 0);
            if flying.is_empty() {
                notes.add("Some air wings are left out because the recording does not hold their planes.");
            }
            let ace = held.row::<tables::AirAces>(u128::from(wing.ace)).filter(|ace| wing.ace != 0 && ace.alive != 0).and_then(|ace| recorded(&ace.presentation)?.definition);
            let ace = ace.and_then(|key| text(&key)).map(|key| key.to_ascii_lowercase());
            let mut planes: Vec<(&VariantDefinitionRow, i64)> = Vec::new();
            for row in &flying {
                match held.row::<tables::VariantDefinitions>(u128::from(row.variant)) {
                    Some(plane) => planes.push((plane, row.amount_raw)),
                    None => notes.add("Some planes are left out because the recording does not hold their design."),
                }
            }
            let Some(&(most, _)) = planes.iter().max_by_key(|(_, amount)| *amount) else { continue };
            for raids in [deck.map(|_| None), sent.map(Some)].into_iter().flatten() {
                let sent = raids.is_some();
                let home = held.row::<tables::AirBases>(u128::from(wing.air_base)).and_then(|base| held.source.facts.definitions.province_strategic_region(base.province?).ok().flatten());
                let count = wing.planes + raids.filter(|joins| *joins >= 0).and_then(|_| battle.lost.get(&wing.id)).copied().unwrap_or(0);
                let leaves = interceptions.filter(|_| sent).and_then(|interceptions| interceptions.stands_down(wing.id));
                let reaching = works.as_ref().zip(interceptions).and_then(|(works, interceptions)| interceptions.getting_through(&works.parts.1, *region, (wing.id, count), (*start, *start + raids.unwrap_or(arrives)), leaves, battle.entries.filter(|_| sent)));
                let fighter = !sent && most.classifier_flags & AIR_MENU_FIGHTER_FLAGS != 0;
                let reaching = reaching.filter(|_| !fighter);
                if !sent && !fighter && battle.places.as_ref().is_some_and(|places| !places.contains_key(&(wing.id, false))) {
                    continue;
                }
                let all: i64 = planes.iter().map(|(_, amount)| amount).sum();
                let mut stats = [0; 9];
                let mut unhelped: BTreeMap<String, i64> = BTreeMap::new();
                for &(plane, amount) in &planes {
                    let part = amount * SCALE / all;
                    let made = built.entry((plane.id, sent)).or_insert_with(|| works.as_ref()?.build(held, plane.id, sent, notes)).as_ref();
                    for (name, value) in made.into_iter().flat_map(|made| &made.unhelped) {
                        *unhelped.entry(name.clone()).or_default() += value * part / SCALE;
                    }
                    let made = made.map(|made| {
                        let AirGroup { strike_attack, strike_targeting, air_attack, air_defence, agility, speed, surface_detection, submarine_detection, night_penalty, .. } = made;
                        [strike_attack, strike_targeting, air_attack, air_defence, agility, speed, surface_detection, submarine_detection, night_penalty].map(|value| *value)
                    });
                    for (at, sum) in stats.iter_mut().enumerate() {
                        let seen = indices[at].and_then(|index| stat(held, plane, index));
                        let worked = made.map(|made| made[at]);
                        let value = if fighter { seen.or(worked) } else { worked.or(seen) };
                        if value.is_none() {
                            notes.add("Some planes' stats are neither in the recording nor in these files, so those stats are zero.");
                        }
                        *sum += value.unwrap_or_default() * part / SCALE;
                    }
                }
                let [strike_attack, strike_targeting, air_attack, air_defence, agility, speed, surface_detection, submarine_detection, night_penalty] = stats;
                let name = recorded(&wing.name).and_then(|name| text(&name)).or_else(|| held.design_name(most));
                flown.entry(slot).or_default().push(AirGroup {
                    name: name.unwrap_or_else(|| "Unnamed air wing".into()),
                    identity: Some(wing.id),
                    flight: None,
                    planes: count,
                    fighter,
                    carrier: !sent,
                    aboard: homes.get(&wing.air_base).copied().flatten().cloned(),
                    patrol: false,
                    surface_detection,
                    submarine_detection,
                    equipment: held.token(most.equipment_token),
                    strike_attack,
                    strike_targeting,
                    air_attack,
                    air_defence,
                    agility,
                    speed,
                    night_penalty,
                    ace: ace.clone(),
                    unhelped,
                    helped: BTreeMap::new(),
                    flown: reaching.as_ref().and_then(|reaching| reaching.stats),
                    away: sent && home.zip(*region).is_some_and(|(home, region)| home != region),
                    joins: raids,
                    leaves: leaves.map(|hour| (hour - *start).max(raids.unwrap_or(0) + 1)),
                    idle: interceptions.filter(|_| !sent).map(|held| held.idle(wing.id, *start)).unwrap_or_default(),
                    let_in: reaching.as_ref().filter(|_| sent).map(|reaching| reaching.let_in),
                    getting_through: reaching.as_ref().map_or(SCALE, |reaching| reaching.through),
                    intercepted: reaching.map_or_else(Vec::new, |reaching| reaching.intercepted),
                });
            }
        }
        if !missing.is_empty() {
            notes.add("Some air wings that attacked later are left out because the recording does not hold them at this hour.");
        }
    }
}
