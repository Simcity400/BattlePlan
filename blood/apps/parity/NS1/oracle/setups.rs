//! The setups everything is compared with: starting navies against each other, recorded battles, and those that `made.rs` draws.

use crate::asked::{Asked, Opened, line};
use crate::made;
use naval_setup::catalogue::{Catalogue, Role};
use naval_setup::setup::{Convoys, Mission, Opening, Setup, Side};
use std::fmt::Write as _;

/// `starts`: every pair of the largest navies at each start, once in battle and once hunting; the ready-made enemies against the largest navy.
/// `recorded`: every recorded battle at its first hour and at one in its middle. `made`: `--count N` drawn from `--seed S`.
pub fn write(asked: &Asked, opened: &Opened) -> Result<String, String> {
    match asked.words.get(1).map(String::as_str) {
        Some("starts") => starts(opened, asked.number("navies", 7)?, asked.number("most", usize::MAX)?),
        Some("recorded") => recorded(opened, asked.part()?),
        Some("made") => made::write(opened, asked.number("count", 2_000)?, asked.number("seed", 1)?, asked.number("navies", 12)?),
        _ => Err("setups takes starts, recorded or made".into()),
    }
}

fn against(sides: [Side; 2], opening: Opening, year: i32) -> Setup {
    let mut setup = Setup { sides, ..Setup::default() };
    setup.conditions.opening = opening;
    setup.conditions.year = year;
    setup
}

/// A side that sets out: its first task force looks for the enemy, the others wait to be called.
fn looking(mut side: Side) -> Side {
    for (at, force) in side.nations.iter_mut().flat_map(|nation| &mut nation.forces).enumerate() {
        force.mission = if at % 3 == 0 { Mission::Patrol } else { Mission::StrikeForce };
        force.arrives = i32::try_from(at % 5).unwrap_or(0) * 3;
    }
    side
}

fn starts(opened: &Opened, navies: usize, most: usize) -> Result<String, String> {
    let (lab, catalogue) = (&opened.lab, &opened.catalogue()?);
    let mut out = String::new();
    let mut written = 0;
    for &year in &catalogue.years {
        let sides: Vec<(&str, Side)> = catalogue.countries.iter().filter_map(|country| Some((country.tag.as_str(), lab.navy(&country.tag, year).ok()?.side)))
            .filter(|(_, side)| side.nations.iter().flat_map(|nation| &nation.forces).any(|force| !force.ships.is_empty())).take(navies).collect();
        eprintln!("{year}: {}", sides.iter().map(|(tag, side)| format!("{tag} {}", ships(side))).collect::<Vec<_>>().join(", "));
        for (at, (own, first)) in sides.iter().enumerate() {
            for (enemy, second) in &sides[at + 1..] {
                if written < most {
                    written += 1;
                    out.push_str(&line(&format!("{own}-{enemy}-{year}"), &against([first.clone(), second.clone()], Opening::InBattle, year)));
                    out.push_str(&line(&format!("{own}-{enemy}-{year}-hunt"), &against([looking(first.clone()), looking(second.clone())], Opening::Hunting, year)));
                }
            }
        }
    }
    if let Some(&year) = catalogue.years.last().filter(|_| most == usize::MAX) {
        let mut sides: Vec<(&str, Side)> = catalogue.countries.iter().take(navies).filter_map(|country| Some((country.tag.as_str(), lab.navy(&country.tag, year).ok()?.side))).collect();
        sides.sort_by_key(|(_, side)| std::cmp::Reverse(ships(side)));
        for (name, at) in [("large", 0), ("middle", 3)] {
            if let [(own, first), (enemy, second), ..] = &sides[at.min(sides.len())..] {
                eprintln!("yard-{name}: {own} {} against {enemy} {} in {year}", ships(first), ships(second));
                out.push_str(&line(&format!("yard-{name}"), &against([first.clone(), second.clone()], Opening::InBattle, year)));
            }
        }
        if let [(_, first), (_, second), ..] = &sides[..] {
            out.push_str(&line("yard-small", &against([cut(catalogue, first.clone(), 1, 3), cut(catalogue, second.clone(), 2, 6)], Opening::InBattle, year)));
            let mut sailing = second.clone();
            for nation in &mut sailing.nations {
                nation.convoys = vec![Convoys { count: 60, ..Convoys::default() }];
                nation.forces.iter_mut().for_each(|force| force.mission = Mission::ConvoyEscort);
            }
            let mut raiding = looking(first.clone());
            for force in raiding.nations.iter_mut().flat_map(|nation| &mut nation.forces).skip(1).step_by(3) {
                force.mission = Mission::ConvoyRaiding;
            }
            out.push_str(&line("yard-hunt", &against([raiding, sailing], Opening::Hunting, year)));
        }
    }
    let largest = catalogue.countries.first().and_then(|country| Some((country.tag.clone(), *catalogue.years.first()?)));
    if let Some((tag, year)) = largest.filter(|_| most == usize::MAX) {
        let own = lab.navy(&tag, year).map_err(|error| error.to_string())?.side;
        for (at, (name, enemy)) in catalogue.enemies.iter().enumerate() {
            eprintln!("enemy {at}: {name}, {} ships, {} convoys", ships(enemy), enemy.convoys());
            out.push_str(&line(&format!("enemy-{at}"), &against([own.clone(), enemy.clone()], Opening::InBattle, year)));
            out.push_str(&line(&format!("enemy-{at}-hunt"), &against([looking(own.clone()), enemy.clone()], Opening::Hunting, year)));
        }
    }
    Ok(out)
}

/// The first ships of a side, so many capital ships and so many screens, without planes.
fn cut(catalogue: &Catalogue, mut side: Side, capitals: u32, screens: u32) -> Side {
    side.nations.truncate(1);
    for nation in &mut side.nations {
        let (mut left, designs) = ([capitals, screens], nation.designs.clone());
        for force in &mut nation.forces {
            for group in &mut force.ships {
                let kind = match designs.get(group.design).and_then(|design| catalogue.role(design)) {
                    Some(Role::Capital) => Some(0),
                    Some(Role::Screen) => Some(1),
                    _ => None,
                };
                group.count = kind.map_or(0, |at: usize| group.count.min(left[at]));
                if let Some(at) = kind {
                    left[at] -= group.count;
                }
            }
            force.ships.retain(|group| group.count > 0);
        }
        nation.forces.retain(|force| !force.ships.is_empty());
        nation.planes.clear();
    }
    side
}

pub fn ships(side: &Side) -> u32 {
    side.nations.iter().flat_map(|nation| &nation.forces).flat_map(|force| &force.ships).map(|group| group.count).sum()
}

fn recorded(opened: &Opened, (part, of): (usize, usize)) -> Result<String, String> {
    let began = std::time::Instant::now();
    let battles = opened.recorded(naval_record::battles)?.value;
    eprintln!("{} battles, listed in {:.1} s", battles.len(), began.elapsed().as_secs_f64());
    let mut out = String::new();
    let mut refused = String::new();
    for (at, battle) in battles.iter().enumerate().filter(|(at, _)| at % of == part) {
        let middle = battle.start_hour + (battle.end_hour - battle.start_hour) / 2;
        for (which, hour) in [("first", battle.start_hour), ("middle", middle)].into_iter().take(if middle > battle.start_hour { 2 } else { 1 }) {
            match opened.recorded(|source| naval_record::battle(source, &battle.id, hour))? {
                Ok(mut fought) => {
                    opened.lab.settle(&mut fought.setup, &fought.bonuses);
                    out.push_str(&line(&format!("battle-{at}-{which}"), &fought.setup));
                }
                Err(why) => writeln!(refused, "battle {at} at hour {hour}: {why}").expect("writing to a String cannot fail"),
            }
        }
    }
    eprintln!("{} setups read in {:.1} s\n{refused}", out.lines().count(), began.elapsed().as_secs_f64());
    Ok(out)
}
