use crate::fleets::unmeasured;
use crate::hour::{self, Held, rows};
use crate::ships::{Afloat, nations};
use crate::{NavalBattleKey, Notes, Read, Source, commander, conditions};
use naval_setup::setup::{Attacker, Conditions, Setup, Side};
use recording::{At, Generation, HourRows, Refusal, TableId};
use replay_data::rows::{
    NavalBattleRow, NavalCombatParticipantRow, NavalCombatShipRow, NavalResultObservationRow, Recorded, TableId as Table, tables,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

const ON_THE_WAY: u32 = 4;
const ESCAPED: u32 = 16;
const SUNK: u32 = 32;

const COURSE: [Table; 5] =
    [Table::CountryLinks, Table::Countries, Table::NavalBattles, Table::NavalCombats, Table::NavalCombatParticipants];
const RESULT: [Table; 3] = [Table::NavalResultObservations, Table::NavalResultSources, Table::NavalCombatResultDetails];
const JOINING: [Table; 2] = [Table::NavalCombatParticipants, Table::NavalCombatShips];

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

fn joining(source: &Source<'_>, combat: u64, hour: i32, last: i32) -> Result<Vec<Member>, Refusal> {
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
        Ok::<_, Refusal>(members.map(|member| Member::of(member, first - hour, rows::<tables::NavalCombatShips>(&read))).collect::<Vec<_>>())
    });
    read.into_iter().collect::<Result<Vec<_>, _>>().map(|joined| joined.into_iter().flatten().collect())
}

fn fighting(held: &Held<'_>, combat: u64, at: usize, later: &[Member], notes: &mut Notes) -> Side {
    let side = u8::try_from(at).unwrap_or(0);
    let details = held.row::<tables::NavalCombatDetails>(u128::from(combat)).map(|row| &row.sides[at]);
    if details.is_none() {
        notes.add("The recording does not hold this battle's admirals or land-based planes at this hour.");
    }
    let present = held.noted::<tables::NavalCombatParticipants>("who fought in this battle", notes).iter().filter(|row| row.combat == combat);
    let present: Vec<Member> = present.map(|row| Member::of(row, 0, held.rows::<tables::NavalCombatShips>())).collect();
    let crew = present.iter().chain(later).filter(|member| member.row.side == side && member.row.state & (SUNK | ESCAPED) == 0);
    let (mut ships, mut convoys, mut owners) = (Vec::new(), 0, BTreeSet::new());
    for member in crew {
        if member.row.ship == 0 {
            convoys += 1;
            owners.extend(held.slot(member.row.owner));
            if member.joins > 0 {
                notes.add("Some convoys joined this battle later, but a setup holds one convoy group, so they are there from the start.");
            }
            continue;
        }
        if ships.iter().any(|ship: &Afloat| ship.id == member.row.ship) {
            continue;
        }
        let Some(mut ship) = held.row::<tables::Ships>(u128::from(member.row.ship)).and_then(|row| Afloat::of(held, row, notes)) else {
            notes.add("Some ships in this battle are left out because the recording does not hold them at this hour.");
            continue;
        };
        if member.waits.is_none() {
            notes.add("The recording does not hold how long some ships took to line up, so they join at once.");
        }
        ship.arrives = member.joins + member.waits.unwrap_or(0);
        ships.push(ship);
    }
    let planes = details.map(|side| side.planes.as_slice()).unwrap_or_default();
    let landed: BTreeSet<u64> = planes
        .iter()
        .filter(|plane| plane.source == 0 && plane.carrier_member_present == 0 && plane.current_planes > 0)
        .flat_map(|plane| plane.wings.iter().flatten().copied())
        .collect();
    let landed: Vec<u64> = landed.into_iter().collect();
    Side {
        commander: commander::read(held, details.map(|side| side.commander), notes),
        admirals: commander::roster(held, &ships.iter().map(|ship| ship.slot).collect(), notes),
        nations: nations(held, &ships, &owners, &landed, notes),
        convoys,
        ..Side::default()
    }
}

pub fn battle(source: &Source<'_>, id: &NavalBattleKey, hour: i32) -> Read<Setup> {
    let mut notes = Notes::default();
    let NavalBattleKey::Live { combat, first_hour } = *id else {
        notes.add("The recording holds only this battle's result, not the ships in it.");
        return notes.with(Setup::default());
    };
    let held = match Held::read(*source, hour, &[hour::SIDE, hour::BATTLE]) {
        Ok(held) => held,
        Err(refusal) => {
            notes.add(hour::unread(&refusal));
            return notes.with(Setup::default());
        }
    };
    let live = held.row::<tables::NavalBattles>(u128::from(combat)).is_some_and(|row| row.first_hour == first_hour);
    let Some(row) = held.row::<tables::NavalCombats>(u128::from(combat)).filter(|_| live) else {
        notes.add("This battle was not being fought at this hour.");
        return notes.with(Setup::default());
    };
    let mut conditions = Conditions { attacker: Attacker::Own, ..conditions::read(&held, combat, row.province, &mut notes) };
    let last = last_hour(source, combat, hour);
    if let Ok(last) = last {
        conditions.weather_changes = conditions::weather_changes(source, &conditions, hour, hour + 1..=last, &mut notes);
    }
    let later = last.and_then(|last| joining(source, combat, hour, last)).unwrap_or_else(|refusal| {
        notes.add(format!("Ships that joined this battle later are left out. {}", hour::unread(&refusal)));
        Vec::new()
    });
    let sides = [0, 1].map(|at| fighting(&held, combat, at, &later, &mut notes));
    unmeasured(&mut notes);
    notes.with(Setup { name: place(source, Some(row.province)), sides, conditions, edits: Vec::new() })
}
