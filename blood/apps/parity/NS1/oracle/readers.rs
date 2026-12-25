//! What a battle is made from, asked by itself: how every country starts, and the light at a place.

use crate::asked::{Asked, Opened};
use crate::tell;
use game_naval::dice::Dice;
use naval_lab::navy::bookmarks;
use naval_loadout::history;
use replay_data::day_night::{Defines, EPOCH, HourOperands, ProvinceClock, SCALE};
use std::fmt::Write as _;
use std::path::PathBuf;

/// OUT/YEAR.starts for each start of the game: every country in the order of its tag, told like a plan, or `refused TAG WORDS`.
pub fn histories(asked: &Asked, opened: &Opened) -> Result<(), String> {
    let folder = PathBuf::from(asked.needs("out")?);
    let layers = opened.lab.starts.as_ref().ok_or("the mods of this recording are not installed")?;
    let failed = |error: std::io::Error| error.to_string();
    std::fs::create_dir_all(&folder).map_err(failed)?;
    opened.lab.scoped(|| {
        for date in bookmarks(layers).map_err(failed)? {
            let mut out = String::new();
            for (tag, _) in history::countries(layers).map_err(failed)? {
                match history::read(layers, &tag, date) {
                    Ok(start) => out.push_str(&tell::lines("start", &start)),
                    Err(why) => writeln!(out, "refused {tag} {why}").expect("writing to a String cannot fail"),
                }
            }
            std::fs::write(folder.join(format!("{}.starts", date.0)), out).map_err(failed)?;
        }
        Ok(())
    })
}

/// `clock WIDTH HEIGHT GMT SOUTH NORTH FEATHER COLUMN ROW PHASE LATITUDE`, all but the last two drawn, then for some hours ` HOUR LOCAL NIGHT`.
pub fn clocks(count: usize, seed: u32) -> String {
    let mut dice = Dice::new(seed);
    let mut between = |from: i64, to: i64| from + (dice.roll() * 100_000 + dice.roll()) % (to - from + 1);
    let mut out = String::new();
    for at in 0..count {
        let small = |held: i64| i32::try_from(held).unwrap_or(0);
        let map = [small(between(i64::from(at % 50 != 0), 5_632)), small(between(i64::from(at % 70 != 0), 2_048))];
        let defines = Defines { gmt_offset: small(between(-3_000, 3_000)), south_pole_offset: between(-SCALE, SCALE), north_pole_offset: between(-SCALE, 2 * SCALE), day_night_feather: between(i64::from(at % 30 != 0), 3 * SCALE) };
        let centre = [small(between(0, 6_000)), small(between(0, 3_000))];
        let [phase, latitude] = ProvinceClock::place(centre, map, &defines);
        let Defines { gmt_offset, south_pole_offset, north_pole_offset, day_night_feather } = defines;
        writeln!(out, "clock {} {} {gmt_offset} {south_pole_offset} {north_pole_offset} {day_night_feather} {} {} {phase} {latitude}", map[0], map[1], centre[0], centre[1]).expect("writing to a String cannot fail");
        let clock = ProvinceClock::at([phase, latitude]);
        for _ in 0..4 {
            let hour = EPOCH + small(between(0, 200_000));
            let Ok(now) = HourOperands::new(hour, &defines) else { continue };
            let held = clock.update(&now);
            writeln!(out, " {hour} {} {}", held.local_hour, held.night_factor).expect("writing to a String cannot fail");
        }
    }
    out
}
