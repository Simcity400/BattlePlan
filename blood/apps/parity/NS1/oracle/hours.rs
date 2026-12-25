//! A battle after every hour: how many rolls fell so far, and everything the battle holds, as two rows of whole numbers in a fixed order.
//!
//! `state` is what a battle is: ships, planes, admirals, both sides' standing. `inner` is what the engine keeps to work with: sums of bonuses,
//! stats after broken parts, who still comes. Another engine may keep less, so it can answer `state` alone.
//! Both are written as a hash; `--whole HOUR` writes the numbers themselves, one a line, with their names.

use crate::tell;
use game_naval::air::{Ace, Air, Flight, Log, Pilot};
use game_naval::battle::{Arrival, Battle, Cause, Journey, Member, Phase, Standing};
use game_naval::command::Admiral;
use game_naval::damage::Hull;
use game_naval::dice::Dice;
use game_naval::factors::{Factor, Factors};
use game_naval::outcome::Trial;
use game_naval::ship::Stats;
use game_naval::standing::{Cover, Fleet, Might, Position};
use game_naval::targeting::{Activity, Candidate, Role};
use std::fmt::Write as _;

/// Numbers in the order they are told. The hash is `h = (h ^ number) * 0x100000001b3; h ^= h >> 32` over all of them, from 0xcbf29ce484222325, wrapping.
pub struct Row {
    pub hash: u64,
    pub text: Option<String>,
    place: String,
}

impl Row {
    pub fn new(whole: bool) -> Self {
        Self { hash: 0xcbf2_9ce4_8422_2325, text: whole.then(String::new), place: String::new() }
    }

    pub fn at(&mut self, place: impl FnOnce() -> String) {
        if self.text.is_some() {
            self.place = place();
        }
    }

    pub fn put(&mut self, name: &str, value: i64) {
        self.mix(value);
        if let Some(text) = &mut self.text {
            writeln!(text, "  {}{name} {value}", self.place).expect("writing to a String cannot fail");
        }
    }

    pub fn all(&mut self, name: &str, values: impl IntoIterator<Item = i64>) {
        if let Some(text) = &mut self.text {
            write!(text, "  {}{name}", self.place).expect("writing to a String cannot fail");
        }
        for value in values {
            self.mix(value);
            if let Some(text) = &mut self.text {
                write!(text, " {value}").expect("writing to a String cannot fail");
            }
        }
        if let Some(text) = &mut self.text {
            text.push('\n');
        }
    }

    /// All 88 are told, in the order of `Factor::ALL`; the text leaves out those that are 0.
    fn factors(&mut self, name: &str, held: &Factors) {
        for &factor in Factor::ALL {
            self.mix(held[factor]);
            if let Some(text) = self.text.as_mut().filter(|_| held[factor] != 0) {
                writeln!(text, "  {}{name}.{} {}", self.place, factor.name(), held[factor]).expect("writing to a String cannot fail");
            }
        }
    }

    const fn mix(&mut self, value: i64) {
        let held = (self.hash ^ value as u64).wrapping_mul(0x0000_0100_0000_01b3);
        self.hash = held ^ (held >> 32);
    }
}

/// Tells every field of a struct under its own name. A field that is new in Rust stops the build here.
macro_rules! told {
    ($row:ident, $place:literal, $kind:ident { $($field:ident),+ $(,)? }, $held:expr) => {{
        let $kind { $($field),+ } = $held;
        $($row.put(concat!($place, stringify!($field)), i64::from(*$field));)+
    }};
}

const fn count(held: usize) -> i64 {
    held as i64
}

/// A place, or -1 for none.
fn place(held: Option<usize>) -> i64 {
    held.map_or(-1, count)
}

fn hour(held: Option<i32>) -> i64 {
    held.map_or(-1, i64::from)
}

const fn cause(held: Cause) -> i64 {
    held as i64
}

const fn phase(held: Phase) -> [i64; 2] {
    match held {
        Phase::Away => [0, 0],
        Phase::Arriving(hours) => [1, hours as i64],
        Phase::Waiting => [2, 0],
        Phase::Engaged => [3, 0],
        Phase::Escaping => [4, 0],
        Phase::Escaped => [5, 0],
        Phase::Sunk => [6, 0],
    }
}

fn pairs(held: &[(usize, i32)]) -> impl Iterator<Item = i64> + '_ {
    std::iter::once(count(held.len())).chain(held.iter().flat_map(|&(key, number)| [count(key), i64::from(number)]))
}

fn ship(row: &mut Row, member: &Member) {
    let Member { phase: standing, hull, escape, revealed, dealt, received, criticals, shot_down, sunk_by, sunk_hour, rescued, charge, fired_at_convoy, level, base: _, harm: _, aid: _, now: _, own: _, stats: _ } = member;
    let Hull { strength, maximum_strength, organisation, maximum_organisation, reliability, part_vulnerability: _, experience, crew, full_crew: _, crew_loss_bonus: _, parts } = hull;
    row.all("phase", phase(*standing));
    row.put("strength", *strength);
    row.put("maximum_strength", *maximum_strength);
    row.put("organisation", *organisation);
    row.put("maximum_organisation", *maximum_organisation);
    row.put("reliability", *reliability);
    row.put("experience", *experience);
    row.put("level", *level);
    row.put("crew", i64::from(*crew));
    row.all("parts", std::iter::once(count(parts.len())).chain(parts.iter().map(|part| i64::from(part.hits))));
    row.put("escape", *escape);
    row.put("revealed", hour(*revealed));
    row.all("charge", *charge);
    row.put("fired_at_convoy", fired_at_convoy.map_or(-1, i64::from));
    row.all("dealt", *dealt);
    row.all("received", *received);
    row.put("criticals", i64::from(*criticals));
    row.all("shot_down", pairs(shot_down));
    row.all("sunk_by", sunk_by.map_or([-1, -1], |(killer, by)| [cause(killer), place(by)]));
    row.put("sunk_hour", hour(*sunk_hour));
    row.put("rescued", i64::from(*rescued));
}

fn planes(row: &mut Row, air: &Air<'_>, side: usize) {
    for (at, ((planes, pilot), log)) in air.planes[side].iter().zip(&air.pilots[side]).zip(&air.logs[side]).enumerate() {
        row.at(|| format!("{side} wing {at} "));
        row.put("planes", i64::from(*planes));
        row.all("pilot", match *pilot {
            Pilot::Unproven => [0; 6],
            Pilot::Ace(Ace { attack, targeting, agility, speed, wing_speed }) => [1, attack, targeting, agility, speed, wing_speed],
            Pilot::Fallen => [2, 0, 0, 0, 0, 0],
        });
        let Log { lost, kills, hits } = log;
        row.put("lost", i64::from(*lost));
        row.all("kills", pairs(kills));
        row.all("hits", std::iter::once(count(hits.len())).chain(hits.iter().flat_map(|&(ship, dealt, last)| [count(ship), dealt, i64::from(last)])));
    }
    for (at, flight) in air.flights[side].iter().enumerate() {
        let Flight { wings, carrier, joined, entered, places, readiness, let_in } = flight;
        row.at(|| format!("{side} flight {at} "));
        row.all("wings", std::iter::once(count(wings.len())).chain(wings.iter().map(|&wing| count(wing))));
        row.put("carrier", place(*carrier));
        row.put("joined", hour(*joined));
        row.put("entered", hour(*entered));
        row.put("places", i64::from(*places));
        row.put("readiness", *readiness);
        row.put("let_in", *let_in);
    }
    row.at(|| format!("{side} air "));
    row.put("searched", air.searched[side]);
    row.put("lost", i64::from(air.lost[side]));
}

pub fn state(battle: &Battle<'_>, row: &mut Row) {
    let Dice { seed: _, rolls } = battle.dice;
    row.put("rolls", i64::from(rolls));
    row.put("hours", i64::from(battle.hours));
    row.put("attacker", count(battle.attacker));
    for side in 0..2 {
        let Standing { position, cover, odds, fleet, anti_air, might, search, late_arrivals } = &battle.standing[side];
        row.at(|| format!("{side} "));
        row.put("commander", place(battle.commander[side]));
        row.all("present", std::iter::once(count(battle.present[side].len())).chain(battle.present[side].iter().map(|&admiral| count(admiral))));
        told!(row, "position.", Position { value, base, command, initial_defence, escort, detection, larger_fleet, carrier_air, late_arrivals }, position);
        told!(row, "cover.", Cover { capitals, rear }, cover);
        row.put("odds", *odds);
        told!(row, "fleet.", Fleet { ships, capitals, screens, carriers, convoys, submarines, surface_detection, carrier_planes, carrier_fill }, fleet);
        row.put("anti_air", *anti_air);
        told!(row, "might.", Might { ships, screens, submarines, light, heavy, depth_charges, torpedoes, strength, full_strength, organisation, full_organisation }, might);
        row.put("search", *search);
        row.put("late_arrivals", *late_arrivals);
        for (at, admiral) in battle.admirals[side].iter().enumerate() {
            let Admiral { level, effect: _, gained: _, experience, costs, skills, grades: _, weights: _, ships: _, task_forces: _, rests: _ } = admiral;
            row.at(|| format!("{side} admiral {at} "));
            row.put("level", i64::from(*level));
            row.put("experience", *experience);
            row.all("skills", skills.iter().map(|&skill| count(skill)));
            row.put("levels_left", count(costs.len()));
        }
        for (at, member) in battle.members[side].iter().enumerate() {
            row.at(|| format!("{side} ship {at} "));
            ship(row, member);
        }
        planes(row, &battle.air, side);
    }
}

fn candidate(held: Option<Candidate>) -> [i64; 4] {
    held.map_or([-1; 4], |Candidate { role, activity, strength_ratio, hidden }| {
        let role = match role {
            Role::Screen => 0,
            Role::Capital => 1,
            Role::Carrier => 2,
            Role::Support => 3,
            Role::Submarine => 4,
            Role::Convoy => 5,
        };
        let activity = match activity {
            Activity::Engaged => 0,
            Activity::Waiting => 1,
            Activity::Escaping => 2,
        };
        [role, activity, strength_ratio, i64::from(hidden)]
    })
}

pub fn inner(battle: &Battle<'_>, row: &mut Row) {
    let Battle { rules: _, plan: _, attacker: _, start, searched, escort, arrivals, dice: _, hours: _, members, standing: _, admirals, forces, present: _, commander: _, candidates, options: _, air } = battle;
    let Air { rules: _, wings: _, phase, attacker: _, hours, darkness, traffic_change, strike_change, fight_change, planes: _, pilots: _, flights: _, searched: _, lost: _, logs: _ } = air;
    row.put("start", i64::from(*start));
    row.put("searched", i64::from(*searched));
    row.all("escort", *escort);
    row.put("strike_phase", i64::from(*phase));
    row.put("strike_hours", i64::from(*hours));
    row.put("darkness", *darkness);
    row.put("traffic_change", *traffic_change);
    row.put("strike_change", *strike_change);
    row.all("fight_change", *fight_change);
    for (at, Arrival { hour, side, ships, journey }) in arrivals.iter().enumerate() {
        row.at(|| format!("arrival {at} "));
        row.put("hour", i64::from(*hour));
        row.put("side", count(*side));
        row.put("journey", match journey {
            Journey::Hunting => 0,
            Journey::Coming => 1,
            Journey::Seen => 2,
        });
        row.all("ships", pairs(ships));
    }
    for side in 0..2 {
        row.at(|| format!("{side} "));
        row.all("forces", forces[side].iter().flat_map(|&(admiral, squad)| [place(admiral), count(squad)]));
        for (at, admiral) in admirals[side].iter().enumerate() {
            row.at(|| format!("{side} admiral {at} "));
            row.factors("effect", &admiral.effect);
            row.factors("gained", &admiral.gained);
        }
        for (at, (member, held)) in members[side].iter().zip(&candidates[side]).enumerate() {
            row.at(|| format!("{side} ship {at} "));
            row.all("candidate", candidate(*held));
            told!(row, "stats.", Stats {
                strength, organisation, morale, reliability, light_attack, heavy_attack, torpedo_attack, depth_charges, anti_air, light_piercing, heavy_piercing, armour, speed, surface_detection,
                submarine_detection, surface_visibility, submarine_visibility, profile_factor, light_hit_chance, heavy_hit_chance, torpedo_hit_chance, torpedo_reduction, torpedo_critical,
                carrier_size, carrier_surface_detection, carrier_submarine_detection, mine_sweeping, crew, cost,
            }, &member.stats);
            for (name, held) in [("base", &member.base), ("harm", &member.harm), ("aid", &member.aid), ("now", &member.now), ("own", member.own())] {
                row.factors(name, held);
            }
        }
    }
}

/// Which rows of one battle are written out in numbers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Whole {
    Nothing,
    Hour(i32),
    End,
    Everything,
}

impl Whole {
    pub fn read(text: Option<&str>) -> Result<Self, String> {
        match text {
            None => Ok(Self::Nothing),
            Some("end") => Ok(Self::End),
            Some("all") => Ok(Self::Everything),
            Some(hour) => hour.parse().map(Self::Hour).map_err(|_| format!("--whole takes an hour, `end` or `all`, not {hour}")),
        }
    }

    pub fn hour(self, hour: i32) -> bool {
        self == Self::Everything || self == Self::Hour(hour)
    }

    pub fn end(self) -> bool {
        matches!(self, Self::Everything | Self::End)
    }
}

/// `battle NAME SEED`, a line ` HOUR ROLLS STATE INNER` for the moment before the first hour (0) and after each, then
/// ` end FOUGHT HOURS WINNER OUTCOME`, where OUTCOME is the digest of the lines `navy hours --whole end` writes.
/// `inner` says whether the second hash is made; a `-` stands for it when not.
pub fn fight(trial: &Trial<'_>, name: &str, seed: u32, whole: Whole, with_inner: bool, out: &mut String) {
    writeln!(out, "battle {name} {seed}").expect("writing to a String cannot fail");
    let outcome = trial.play(seed, |battle| {
        let (mut held, mut kept) = (Row::new(whole.hour(battle.hours)), Row::new(whole.hour(battle.hours) && with_inner));
        state(battle, &mut held);
        write!(out, " {} {} {:016x}", battle.hours, battle.dice.rolls, held.hash).expect("writing to a String cannot fail");
        if with_inner {
            inner(battle, &mut kept);
            writeln!(out, " {:016x}", kept.hash).expect("writing to a String cannot fail");
        } else {
            out.push_str(" -\n");
        }
        out.push_str(held.text.as_deref().unwrap_or_default());
        if let Some(text) = kept.text {
            out.push_str("  -- inner\n");
            out.push_str(&text);
        }
    });
    let told = tell::lines("outcome", &outcome);
    writeln!(out, " end {} {} {} {:016x}", u8::from(outcome.fought), outcome.hours, place(outcome.winner), tell::digest(&told)).expect("writing to a String cannot fail");
    if whole.end() {
        out.push_str(&told);
    }
}
