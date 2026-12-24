//! The hunt before a battle, hour by hour, and the hours after the sides have met, in which others are still called.

use crate::hours::{Row, Whole};
use crate::tell;
use game_naval::dice::Dice;
use game_naval::encounter::{self, BaseSpotting, Chase, Contact, Opening, Pursuit, Spotting, Trail};
use game_naval::operation;
use game_naval::outcome::Trial;
use std::fmt::Write as _;

fn outlook(row: &mut Row, held: &Spotting) {
    let Spotting { base, hourly, opening } = held;
    let BaseSpotting { base, control, ships, air, radar, decryption, weather_factor, total } = *base;
    row.all("base", [base, control, ships, air, radar, decryption, weather_factor, total]);
    let Pursuit { base, surface, submarine, speed, coordination_factor, chance_factor, total } = *hourly;
    row.all("hourly", [base, surface, submarine, speed, coordination_factor, chance_factor, total]);
    row.all("opening", opening.map_or([-1; 4], |Opening { gate, efficiency, chance }| [1, gate, efficiency, chance]));
}

fn state(row: &mut Row, chases: &[Chase], contact: &Contact, rolls: u32) {
    row.put("rolls", i64::from(rolls));
    for (at, chase) in chases.iter().enumerate() {
        let Chase { side, force, prey, group, cargo, outlook: seen, trail, answer } = chase;
        row.at(|| format!("chase {at} "));
        row.all("who", [*side as i64, *force as i64, prey.map_or(-1, |prey| prey as i64), *group as i64, *cargo as i64]);
        row.all("trail", match *trail {
            Trail::Cold => [0, 0],
            Trail::Warm(progress) => [1, progress],
            Trail::Found => [2, 0],
        });
        row.all("answer", answer.iter().map(|&force| force as i64));
        for (held, name) in seen.iter().zip(["day ", "night "]) {
            row.at(|| format!("chase {at} {name}"));
            outlook(row, held);
        }
    }
    row.at(String::new);
    row.put("mined", contact.mined.len() as i64);
    row.put("sightings", contact.sightings.len() as i64);
    row.put("reinforcements", contact.reinforcements.len() as i64);
}

/// `hunt NAME SEED`, a line ` HOUR ROLLS HASH` after every hour until the sides meet, ` after HOUR ROLLS HASH` for every hour in which others
/// are called to the battle, then ` contact ROLLS DIGEST` over the lines that `--whole end` writes. Nothing for a setup that starts in battle.
pub fn hunt(trial: &Trial<'_>, name: &str, seed: u32, whole: Whole, out: &mut String) {
    if !matches!(trial.operation.opening, operation::Opening::Hunting(_)) {
        return;
    }
    writeln!(out, "hunt {name} {seed}").expect("writing to a String cannot fail");
    let mut dice = Dice::new(seed);
    let contact = encounter::hunted(trial.rules, &trial.hunt, &mut dice, &mut |after, hour, chases, contact, dice| {
        let mut row = Row::new(whole.hour(hour));
        state(&mut row, chases, contact, dice.rolls);
        writeln!(out, " {}{hour} {} {:016x}", if after { "after " } else { "" }, dice.rolls, row.hash).expect("writing to a String cannot fail");
        out.push_str(row.text.as_deref().unwrap_or_default());
    });
    let told = tell::lines("contact", &contact);
    writeln!(out, " contact {} {:016x}", dice.rolls, tell::digest(&told)).expect("writing to a String cannot fail");
    if whole.end() {
        out.push_str(&told);
    }
}
