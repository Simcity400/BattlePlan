use crate::hour::{self, Held, rows};
use crate::interceptions::{self, Entries, Entry, Interceptions};
use crate::ships::{Afloat, Battle, nations};
use crate::sources::{Bonuses, Sources};
use crate::wings::{Losses, Places, Raids};
use crate::commander::{self, Rests};
use crate::{NavalBattleKey, Notes, Read, Source, conditions};
use content_reader_defines::defines;
use naval_setup::SCALE;
use naval_setup::setup::{Attacker, Conditions, Setup, Side};
use recorded_content::RecordedStack;
use recording::{At, Generation, HourRows, Refusal, TableId};
use replay_data::rows::{
    NavalBattleRow, NavalCombatParticipantRow, NavalCombatDetailsRow, NavalCombatPlane, NavalCombatShipRow, NavalResultObservationRow, Recorded, TableId as Table, tables,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

const WAITING: u32 = 1;
const ENGAGED: u32 = 2;
const ON_THE_WAY: u32 = 4;
const FLEEING: u32 = 8;
const ESCAPED: u32 = 16;
const SUNK: u32 = 32;
const BY_CHANCE: f64 = 0.001;

const COURSE: [Table; 5] =
    [Table::CountryLinks, Table::Countries, Table::NavalBattles, Table::NavalCombats, Table::NavalCombatParticipants];
const RESULT: [Table; 3] = [Table::NavalResultObservations, Table::NavalResultSources, Table::NavalCombatResultDetails];
const JOINING: [Table; 2] = [Table::NavalCombatParticipants, Table::NavalCombatShips];
const ORDERS: [Table; 4] = [Table::TaskForces, Table::NavalCombatDetails, Table::NavalMissionCommanders, Table::NavalCombatParticipants];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BattleChoice {
    pub id: NavalBattleKey,
    pub start_hour: i32,
    pub end_hour: i32,
    pub region: String,
    pub sides: [Vec<String>; 2],
    pub ships: [u32; 2],
    pub sunk: [u32; 2],
    pub convoys: bool,
}

fn counted(value: &Recorded<u32>, otherwise: u32, whole: &mut bool) -> u32 {
    match value {
        Recorded::Value(value) => *value,
        Recorded::NotRecorded => {
            *whole = false;
            otherwise
        }
    }
}

fn place(source: &Source<'_>, province: Option<u32>) -> String {
    let Some(province) = province.filter(|&province| province != 0) else { return "Unknown waters".into() };
    let name = dataset::definitions::province_region_name(province, &source.facts.names, &source.facts.definitions);
    name.unwrap_or_else(|_| format!("Sea zone {province}"))
}

fn tags(read: &HourRows, crew: &[&NavalCombatParticipantRow], side: u8) -> Vec<String> {
    let links = rows::<tables::CountryLinks>(read);
    let countries = rows::<tables::Countries>(read);
    let mut tags: Vec<String> = Vec::new();
    for member in crew.iter().filter(|member| member.side == side) {
        let slot = links.iter().find(|link| link.id == member.owner).map(|link| link.canonical_slot);
        let tag = countries.iter().find(|row| Some(row.canonical_slot) == slot).and_then(|row| hour::text(&row.tag));
        if let Some(tag) = tag
            && !tags.contains(&tag)
        {
            tags.push(tag);
        }
    }
    tags
}

fn choice(source: &Source<'_>, read: &HourRows, row: &NavalBattleRow, last: i32, result: Option<&NavalResultObservationRow>) -> (BattleChoice, bool) {
    let mut whole = true;
    let crew: Vec<&NavalCombatParticipantRow> =
        rows::<tables::NavalCombatParticipants>(read).iter().filter(|member| member.combat == row.combat).collect();
    let present = |side: u8, convoy: bool| {
        u32::try_from(crew.iter().filter(|member| member.side == side && (member.ship == 0) == convoy).count()).unwrap_or(u32::MAX)
    };
    let province = rows::<tables::NavalCombats>(read).iter().find(|combat| combat.id == row.combat).map(|combat| combat.province);
    let mut choice = BattleChoice {
        id: NavalBattleKey::Live { combat: row.combat, first_hour: row.first_hour },
        start_hour: row.first_hour,
        end_hour: last,
        region: place(source, province),
        sides: [0, 1].map(|side| tags(read, &crew, side)),
        ships: [0, 1].map(|side| present(side, false)),
        sunk: [&row.attacker_sunk, &row.defender_sunk].map(|sunk| counted(sunk, 0, &mut whole)),
        convoys: present(0, true) + present(1, true) > 0,
    };
    if let Some(result) = result {
        let [first, second] = choice.ships;
        choice.ships = [(&result.attacker_ships, first), (&result.defender_ships, second)].map(|(held, seen)| counted(held, seen, &mut whole));
        let [first, second] = choice.sunk;
        choice.sunk = [(&result.attacker_sunk, first), (&result.defender_sunk, second)].map(|(held, seen)| counted(held, seen, &mut whole));
        choice.convoys |= [&result.attacker_convoys, &result.defender_convoys].iter().any(|held| counted(held, 0, &mut whole) > 0);
    }
    (choice, whole)
}

pub fn battles(source: &Source<'_>) -> Read<Vec<BattleChoice>> {
    let mut notes = Notes::default();
    let (Some(first), Some(last)) = (source.line.stretches.first(), source.line.stretches.last()) else { return notes.with(Vec::new()) };
    let (first, last) = (first.first, last.last);
    if !source.reader.holds(TableId::from(Table::NavalBattles)) {
        return notes.with(Vec::new());
    }
    let generation = Generation::new(0);
    let mut batch = source.reader.batch(&generation);
    let asked = batch.lifetimes(source.line, TableId::from(Table::NavalBattles), first..=last);
    let lives = match batch.run(None).take(asked) {
        Ok(lives) => lives,
        Err(refusal) => {
            notes.add(hour::unread(&refusal));
            return notes.with(Vec::new());
        }
    };
    let mut ends: BTreeMap<i32, Vec<u64>> = BTreeMap::new();
    for lived in &lives.stretches {
        if !lived.unknown.is_empty() {
            notes.add("Some hours do not hold naval battles, so battles then are missing.");
        }
        for (key, spans) in &lived.keys {
            let Ok(combat) = u64::try_from(*key) else { continue };
            for &(_, end) in spans {
                ends.entry(end).or_default().push(combat);
            }
        }
    }
    let at = |hour: i32| At { revision: source.reader.revision(), line: source.line.id, hour };
    let hours: Vec<(i32, Vec<u64>)> = ends.into_iter().collect();
    let read = source.reader.spread(hours, |(end, combats)| {
        let generation = Generation::new(0);
        let mut batch = source.reader.batch(&generation);
        let course = batch.rows(&at(end), &COURSE.map(TableId::from));
        let after = batch.rows(&at(end.saturating_add(1)), &RESULT.map(TableId::from));
        let mut answers = batch.run(None);
        let course = answers.take(course)?;
        let after = answers.take(after).ok();
        let results = after.as_ref().map(rows::<tables::NavalResultObservations>).unwrap_or_default();
        let sources = after.as_ref().map(rows::<tables::NavalResultSources>).unwrap_or_default();
        let details = after.as_ref().map(rows::<tables::NavalCombatResultDetails>).unwrap_or_default();
        let ended = rows::<tables::NavalBattles>(&course).iter().filter(|row| combats.contains(&row.combat));
        let choices = ended.map(|row| {
            let result = results.iter().find(|held| {
                held.refusal == NavalResultObservationRow::OBSERVED && held.combat == row.combat && held.first_hour == Recorded::Value(row.first_hour)
            });
            let told = sources.iter().filter(|told| told.combat == row.combat && told.game_hour >= end.saturating_sub(1)).max_by_key(|told| told.game_hour);
            let told = told.and_then(|told| details.iter().find(|details| details.result == told.result));
            let (mut choice, whole) = choice(source, &course, row, end, result);
            for (sunk, side) in choice.sunk.iter_mut().zip(told.iter().flat_map(|told| &told.sides)) {
                let lost = side.ships.iter().filter(|ship| ship.is_convoy == 0 && !ship.sunk_by.is_empty()).count();
                *sunk = (*sunk).max(u32::try_from(lost).unwrap_or(u32::MAX));
            }
            (choice, whole)
        });
        Ok::<_, recording::Refusal>(choices.collect::<Vec<_>>())
    });
    let mut found: BTreeMap<NavalBattleKey, BattleChoice> = BTreeMap::new();
    for made in read {
        match made {
            Ok(choices) => {
                for (choice, whole) in choices {
                    if !whole {
                        notes.add("The recording does not hold every ship count for some battles, so those show what was seen.");
                    }
                    found.insert(choice.id.clone(), choice);
                }
            }
            Err(refusal) => notes.add(hour::unread(&refusal)),
        }
    }
    let mut choices: Vec<BattleChoice> = found.into_values().collect();
    choices.sort_by_key(|choice| (choice.start_hour, choice.end_hour));
    notes.with(choices)
}

fn spans(source: &Source<'_>, table: Table, hours: RangeInclusive<i32>) -> Result<BTreeMap<u128, Vec<(i32, i32)>>, Refusal> {
    let generation = Generation::new(0);
    let mut batch = source.reader.batch(&generation);
    let asked = batch.lifetimes(source.line, TableId::from(table), hours);
    let mut spans: BTreeMap<u128, Vec<(i32, i32)>> = BTreeMap::new();
    for (key, lived) in batch.run(None).take(asked)?.stretches.into_iter().flat_map(|lived| lived.keys) {
        spans.entry(key).or_default().extend(lived);
    }
    Ok(spans)
}

fn last_hour(source: &Source<'_>, combat: u64, hour: i32) -> Result<i32, Refusal> {
    let recorded = source.line.stretches.last().map_or(hour, |stretch| stretch.last);
    let mut fought = spans(source, Table::NavalBattles, hour..=recorded)?.remove(&u128::from(combat)).unwrap_or_default();
    fought.sort_unstable();
    Ok(fought.into_iter().fold(hour, |last, (from, to)| if from <= last.saturating_add(1) { last.max(to) } else { last }))
}

struct Member {
    row: NavalCombatParticipantRow,
    joins: i32,
    waits: Option<i32>,
}

impl Member {
    fn of(row: &NavalCombatParticipantRow, joins: i32, ships: &[NavalCombatShipRow]) -> Self {
        let waits = if row.state == ON_THE_WAY {
            let place = (row.combat, row.side, row.battle_slot);
            ships.iter().find(|ship| (ship.combat, ship.side, ship.battle_slot) == place).map(|ship| ship.arrival_hours)
        } else {
            Some(0)
        };
        Self { row: row.clone(), joins, waits }
    }
}

fn joining(source: &Source<'_>, combat: u64, hour: i32, last: i32) -> Result<(Vec<Member>, Sources), Refusal> {
    let mut hours: BTreeMap<i32, BTreeSet<u128>> = BTreeMap::new();
    for (key, lived) in spans(source, Table::NavalCombatParticipants, hour..=last)? {
        let first = lived.iter().map(|&(from, _)| from).min().filter(|&from| from > hour);
        if let Some(first) = first {
            hours.entry(first).or_default().insert(key);
        }
    }
    let read = source.reader.spread(hours.into_iter().collect(), |(first, keys)| {
        let generation = Generation::new(0);
        let mut batch = source.reader.batch(&generation);
        let asked = batch.rows(&At { revision: source.reader.revision(), line: source.line.id, hour: first }, &JOINING.map(TableId::from));
        let read = batch.run(None).take(asked)?;
        let members = rows::<tables::NavalCombatParticipants>(&read).iter().filter(|member| member.combat == combat && keys.contains(&member.key()));
        let ships = rows::<tables::NavalCombatShips>(&read);
        let members = members.map(|member| Member::of(member, first - hour, ships)).collect::<Vec<_>>();
        Ok::<_, Refusal>((members, Sources::of(ships, combat)))
    });
    let (mut members, mut sources) = (Vec::new(), Sources::default());
    for joined in read {
        let (joined, seen) = joined?;
        members.extend(joined);
        sources.merge(seen);
    }
    Ok((members, sources))
}

#[derive(Debug, Default)]
struct Told {
    ordered_out: BTreeMap<u64, u32>,
    rests: Rests,
    disengages: [Vec<u32>; 2],
    raids: [Raids; 2],
    places: [Option<Places>; 2],
    entries: Entries,
    lost: Losses,
}

type States = BTreeMap<u64, (u8, u32)>;

fn crowd(held: &Held<'_>) -> Option<usize> {
    let stack = RecordedStack::of(&held.source.facts.definitions)?;
    let chance = || defines::read(&stack.content.layers)?.fixed5("NNavy", "COMBAT_RETREAT_DECISION_CHANCE");
    let chance = engine_executable::executable_tables::scope(stack.tables, chance).ok()? as f64 / SCALE as f64;
    (chance < 1.0).then(|| (1..).find(|&ships| chance.max(0.0).powi(ships) < BY_CHANCE)).flatten().and_then(|ships| usize::try_from(ships).ok())
}

fn disengaged(side: u8, before: &States, now: &States, (submarines, crowd): (&BTreeSet<u64>, Option<usize>)) -> bool {
    let there = before.iter().filter(|(ship, (at, state))| *at == side && !submarines.contains(ship) && state & (WAITING | ENGAGED | ON_THE_WAY) != 0);
    let (mut turned, mut told) = (0, false);
    for (ship, &(_, was)) in there {
        match (was, now.get(ship).map_or(SUNK, |&(_, state)| state)) {
            (_, WAITING | ENGAGED | ON_THE_WAY) => return false,
            (WAITING, FLEEING) | (ON_THE_WAY, ESCAPED) => told = true,
            (ENGAGED, FLEEING) => turned += 1,
            _ => {}
        }
    }
    told || crowd.is_some_and(|crowd| turned >= crowd)
}

fn orders(source: &Source<'_>, combat: u64, hours: RangeInclusive<i32>, who: (&BTreeSet<u64>, Option<usize>)) -> Result<Told, Refusal> {
    let start = *hours.start();
    let read = source.reader.spread(hours.collect(), |hour| {
        let generation = Generation::new(0);
        let mut batch = source.reader.batch(&generation);
        let asked = batch.rows(&At { revision: source.reader.revision(), line: source.line.id, hour }, &ORDERS.map(TableId::from));
        let read = batch.run(None).take(asked)?;
        let forces = rows::<tables::TaskForces>(&read).iter().map(|force| (force.id, (force.mission, force.route_count > 0)));
        let details = rows::<tables::NavalCombatDetails>(&read).iter().find(|row| row.key() == u128::from(combat));
        let raids = [0, 1].map(|side| details.map(|row| ashore(&row.sides[side].planes, start)).unwrap_or_default());
        let places = [0, 1].map(|side| details.map(|row| places(&row.sides[side].planes, hour)));
        let sent = |row: &NavalCombatDetailsRow| row.sides.iter().flat_map(|side| flights(&side.planes)).map(|(wing, plane)| (wing, plane.initial_planes, plane.casualties)).collect::<Vec<_>>();
        let here = details.map(sent).unwrap_or_default();
        let elsewhere: Vec<_> = rows::<tables::NavalCombatDetails>(&read).iter().filter(|row| row.key() != u128::from(combat)).flat_map(sent).collect();
        let entries: Vec<_> = here.into_iter().map(|(wing, places, lost)| (wing, lost, Entry { places, elsewhere: elsewhere.iter().filter(|other| other.0 == wing).map(|other| other.1).collect() })).collect();
        let leaders: Vec<(u64, bool)> = commander::resting(rows::<tables::NavalMissionCommanders>(&read)).collect();
        let fighting = rows::<tables::NavalCombatParticipants>(&read).iter().filter(|row| row.combat == combat && row.ship != 0);
        let states: States = fighting.map(|row| (row.ship, (row.side, row.state))).collect();
        Ok::<_, Refusal>((hour - start, forces.collect::<BTreeMap<_, _>>(), leaders, states, raids, places, entries))
    });
    let mut before: BTreeMap<u64, (u32, bool)> = BTreeMap::new();
    let mut stood = States::new();
    let mut turned: BTreeMap<u32, States> = BTreeMap::new();
    let mut found = Told::default();
    for told in read {
        let (hour, now, leaders, states, raids, places, entries) = told?;
        for (wing, lost, entry) in entries {
            found.lost.entry(wing).or_insert(lost);
            found.entries.insert((wing, start + hour), entry);
        }
        for (side, given) in (0..).zip(&mut found.disengages) {
            if let (true, Ok(hour)) = (disengaged(side, &stood, &states, who), u32::try_from(hour)) {
                given.push(hour);
            }
        }
        if let Ok(hour) = u32::try_from(hour) {
            let fled = |ship: &u64| stood.get(ship).is_some_and(|&(_, was)| was & (WAITING | ENGAGED | ON_THE_WAY) != 0);
            turned.insert(hour, states.iter().filter(|&(ship, &(_, state))| state == FLEEING && fled(ship)).map(|(&ship, &held)| (ship, held)).collect());
        }
        stood = states;
        for (leader, resting) in leaders {
            let held = found.rests.entry(leader).or_insert_with(|| (!resting).then_some(0));
            *held = held.or_else(|| u32::try_from(hour).ok().filter(|_| !resting));
        }
        for (held, more) in found.raids.iter_mut().zip(raids) {
            for (wing, joins) in more {
                held.entry(wing).and_modify(|first| *first = joins.min(*first)).or_insert(joins);
            }
        }
        for (held, more) in found.places.iter_mut().zip(places) {
            for (wing, place) in more.into_iter().flatten() {
                held.get_or_insert_default().entry(wing).or_insert(place);
            }
        }
        for (force, &(mission, sails)) in &now {
            let told = before.get(force).is_some_and(|&(held, sailed)| sails && mission == 0 && (held != 0 || !sailed));
            if let (true, Ok(hour)) = (told, u32::try_from(hour)) {
                found.ordered_out.entry(*force).or_insert(hour);
            }
        }
        before = now;
    }
    let given: BTreeSet<u32> = found.disengages.iter().flatten().chain(found.ordered_out.values()).copied().collect();
    let runners = runners(source, combat, start, given)?;
    let untried = |hour: &u32, told: &dyn Fn(u8, u64) -> bool| {
        let (Some(fled), Some(runners)) = (turned.get(hour), runners.get(hour)) else { return false };
        let mut fled = fled.iter().filter_map(|(ship, &(side, _))| runners.get(ship).filter(|&&(force, _)| told(side, force))).peekable();
        fled.peek().is_some() && fled.all(|&(_, gained)| gained == 0)
    };
    for (side, hours) in (0..).zip(&mut found.disengages) {
        for hour in hours.iter_mut().filter(|hour| untried(hour, &|held, _| held == side)) {
            *hour += 1;
        }
    }
    for (&force, hour) in &mut found.ordered_out {
        if untried(hour, &|_, held| held == force) {
            *hour += 1;
        }
    }
    Ok(found)
}

type Runners = BTreeMap<u64, (u64, i64)>;

fn runners(source: &Source<'_>, combat: u64, start: i32, hours: BTreeSet<u32>) -> Result<BTreeMap<u32, Runners>, Refusal> {
    let read = source.reader.spread(hours.into_iter().collect(), |hour| {
        let generation = Generation::new(0);
        let mut batch = source.reader.batch(&generation);
        let at = At { revision: source.reader.revision(), line: source.line.id, hour: start + i32::try_from(hour).unwrap_or(0) };
        let asked = batch.rows(&at, &[Table::NavalCombatShips, Table::Ships].map(TableId::from));
        let read = batch.run(None).take(asked)?;
        let gained = rows::<tables::NavalCombatShips>(&read).iter().filter(|row| row.combat == combat && row.state == FLEEING);
        let gained: BTreeMap<u64, i64> = gained.map(|row| (row.ship, row.escape_progress)).collect();
        let runners = rows::<tables::Ships>(&read).iter().filter_map(|ship| gained.get(&ship.id).map(|&gained| (ship.id, (ship.task_force, gained))));
        Ok::<_, Refusal>((hour, runners.collect()))
    });
    read.into_iter().collect()
}

fn places(planes: &[NavalCombatPlane], hour: i32) -> Places {
    let flights = planes.iter().filter(|plane| plane.source == 0);
    flights.flat_map(|plane| plane.wings.iter().flatten().map(move |&wing| ((wing, plane.carrier_member_present == 0), (hour, plane.index)))).collect()
}

fn flights(planes: &[NavalCombatPlane]) -> impl Iterator<Item = (u64, &NavalCombatPlane)> {
    let ashore = planes.iter().filter(|plane| plane.source == 0 && plane.carrier_member_present == 0);
    ashore.flat_map(|plane| plane.wings.iter().flatten().collect::<BTreeSet<_>>().into_iter().map(move |&wing| (wing, plane)))
}

fn ashore(planes: &[NavalCombatPlane], start: i32) -> Raids {
    flights(planes).map(|(wing, plane)| (wing, plane.date - start)).collect()
}

fn fighting(held: &Held<'_>, (combat, region): (u64, Option<u32>), at: usize, later: &[Member], (interceptions, sources, told, joined): (Option<&Interceptions>, &Sources, &Told, &BTreeMap<i32, Held<'_>>)) -> Side {
    let mut notes = Notes::default();
    let notes = &mut notes;
    let side = u8::try_from(at).unwrap_or(0);
    let details = held.row::<tables::NavalCombatDetails>(u128::from(combat)).map(|row| &row.sides[at]);
    if details.is_none() {
        notes.add("The recording does not hold this battle's admirals or land-based planes at this hour.");
    }
    let commander = details.map(|side| side.commander).filter(|&commander| commander != 0).or_else(|| sources.commander(at));
    let present = held.noted::<tables::NavalCombatParticipants>("who fought in this battle", notes).iter().filter(|row| row.combat == combat);
    let present: Vec<Member> = present.map(|row| Member::of(row, 0, held.rows::<tables::NavalCombatShips>())).collect();
    let crew = present.iter().chain(later).filter(|member| member.row.side == side && member.row.state & (SUNK | ESCAPED) == 0);
    let (mut ships, mut convoys) = (Vec::new(), BTreeMap::<u32, BTreeMap<u32, u32>>::new());
    for member in crew {
        if member.row.ship == 0 {
            match held.slot(member.row.owner) {
                Some(slot) => *convoys.entry(slot).or_default().entry(u32::try_from(member.joins).unwrap_or(0)).or_default() += 1,
                None => notes.add("Some convoys are left out because the recording does not hold their country."),
            }
            continue;
        }
        if ships.iter().any(|ship: &Afloat| ship.id == member.row.ship) {
            continue;
        }
        let seen = joined.get(&member.joins).unwrap_or(held);
        let Some(mut ship) = seen.row::<tables::Ships>(u128::from(member.row.ship)).and_then(|row| Afloat::of(seen, row, notes)) else {
            notes.add("Some ships in this battle are left out because the recording does not hold them at this hour.");
            continue;
        };
        if member.waits.is_none() {
            notes.add("The recording does not hold how long some ships took to line up, so they join at once.");
        }
        ship.harm = sources.harm(seen, ship.id);
        (ship.joins, ship.lines_up) = (member.joins, Some(member.waits.and_then(|hours| u32::try_from(hours).ok()).unwrap_or(0)));
        ships.push(ship);
    }
    let countries = details.iter().flat_map(|side| &side.summary.countries).filter_map(|&country| held.slot(country)).collect();
    let mut side = Side {
        commander: commander::read(held, commander, &told.rests, notes),
        admirals: commander::roster(held, &ships.iter().map(|ship| ship.slot).collect(), notes),
        nations: nations(held, &ships, &Battle { countries, convoys, region, raids: told.raids[at].clone(), places: told.places[at].clone(), entries: Some(&told.entries), lost: told.lost.clone(), interceptions, sources: Some(sources), ordered_out: told.ordered_out.clone(), rests: told.rests.clone(), joined: Some(joined) }, commander, notes),
        disengages: told.disengages[at].clone(),
        ..Side::default()
    };
    side.gaps = std::mem::take(notes).into();
    side
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fought {
    pub setup: Setup,
    pub bonuses: [Bonuses; 2],
}

pub fn battle(source: &Source<'_>, id: &NavalBattleKey, hour: i32) -> Result<Fought, String> {
    let mut notes = Notes::default();
    let NavalBattleKey::Live { combat, first_hour } = *id else {
        return Err("The recording holds only this battle's result, not the ships in it.".into());
    };
    let held = Held::read(*source, hour, &[hour::SIDE, hour::BATTLE]).map_err(|refusal| hour::unread(&refusal))?;
    let live = held.row::<tables::NavalBattles>(u128::from(combat)).is_some_and(|row| row.first_hour == first_hour);
    let Some(province) = held.row::<tables::NavalCombats>(u128::from(combat)).filter(|_| live).map(|row| row.province) else {
        return Err("This battle was not being fought at this hour.".into());
    };
    let mut conditions = Conditions { attacker: Attacker::Own, ..conditions::read(&held, combat, province, &mut notes) };
    let last = last_hour(source, combat, hour);
    let last_seen = last.as_ref().ok().copied();
    if let Ok(last) = last {
        conditions.weather_changes = conditions::weather_changes(source, &conditions, hour, hour + 1..=last, &mut notes);
    }
    let (later, more) = last.and_then(|last| joining(source, combat, hour, last)).unwrap_or_else(|refusal| {
        notes.add(format!("Ships that joined this battle later are left out. {}", hour::unread(&refusal)));
        Default::default()
    });
    let mut sources = Sources::of(held.rows::<tables::NavalCombatShips>(), combat);
    sources.merge(more);
    let told = last_seen.map(|last| orders(source, combat, hour..=last, (&sources.submarines, crowd(&held)))).transpose().ok().flatten().unwrap_or_else(|| {
        notes.add("The recording does not hold every order given during this battle, so task forces stay until the game's own rules make them flee, and no planes come from land.");
        Told::default()
    });
    let attacks = told.raids.iter().flat_map(BTreeMap::values).copied();
    let joining: BTreeSet<i32> = later.iter().filter(|member| member.row.ship != 0).map(|member| member.joins).chain(attacks).filter(|&joins| joins > 0).collect();
    let mut joined = BTreeMap::new();
    for (joins, read) in source.reader.spread(joining.into_iter().collect(), |joins| (joins, Held::read(*source, hour + joins, &[hour::JOINING]))) {
        match read {
            Ok(mut held) => {
                held.borrow(hour + joins - 1, &[Table::WingEquipment]).ok();
                joined.insert(joins, held);
            }
            Err(refusal) => notes.add(format!("Some ships and planes that joined later are as they were at this hour. {}", hour::unread(&refusal))),
        }
    }
    let raids = told.raids.iter().flat_map(BTreeMap::keys).copied().collect();
    let aboard = told.places.iter().flatten().flat_map(BTreeMap::keys).filter(|(_, ashore)| !ashore).map(|&(wing, _)| wing).collect();
    let earliest = told.raids.iter().flat_map(BTreeMap::values).copied().min().unwrap_or(0).min(0);
    let interceptions = last_seen.and_then(|last| interceptions::read(source, hour + earliest..=last, &raids, &aboard).ok());
    if interceptions.is_none() {
        notes.add("The recording does not hold how much of each strike enemy fighters stopped, so every strike gets through.");
    }
    let first = held.rows::<tables::NavalCombatParticipants>().iter().find(|row| row.combat == combat && row.side == 0).and_then(|row| held.slot(row.owner));
    match conditions.region.zip(first).and_then(|(region, country)| conditions::dominance(&held, region, country)) {
        Some(share) => conditions.dominance = share,
        None => notes.add("The recording does not hold who controls this sea, so nobody does."),
    }
    let mut sides = [0, 1].map(|at| fighting(&held, (combat, conditions.region), at, &later, (interceptions.as_ref(), &sources, &told, &joined)));
    sides[0].gaps.splice(0..0, Vec::from(notes));
    let bonuses = [0, 1].map(|side| sources.bonuses(&held, side));
    Ok(Fought { setup: Setup { name: place(source, Some(province)), sides, conditions, edits: Vec::new() }, bonuses })
}
