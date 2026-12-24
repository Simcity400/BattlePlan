use crate::catalogue::Catalogue;
use crate::setup::{AirGroup, Cargo, Commander, Conditions, Design, Edit, Group, Headquarters, Nation, Opening, Reach, Setup, Side, TaskForce};
use crate::wording;

const NONE: &str = "None";

type Fact = (String, String);

fn on(held: bool) -> String {
    if held { "On" } else { "Off" }.to_owned()
}

fn share(value: i64) -> String {
    wording::typed_percent(wording::shares(value))
}

fn facts(setup: &Setup, catalogue: &Catalogue) -> Vec<Fact> {
    let mut out = conditions(&setup.conditions, catalogue);
    for (at, side) in setup.sides.iter().enumerate() {
        let whose = if at == 0 { "Yours" } else { "Enemy" };
        out.extend(self::side(side, catalogue).into_iter().map(|(name, value)| (format!("{whose}: {name}"), value)));
    }
    for edit in &setup.edits {
        let (name, value) = match edit {
            Edit::Setting { key, values, .. } => {
                (wording::setting(key), values.iter().map(|value| wording::fixed(*value)).collect::<Vec<_>>().join(", "))
            }
            Edit::Factor { reach, name, value } | Edit::Stat { reach, name, value } => {
                let whose = |side: &u8| if *side == 0 { "Yours" } else { "Enemy" };
                let whose = match reach {
                    Reach::Everyone => String::new(),
                    Reach::Side(side) => format!("{}: ", whose(side)),
                    Reach::Design(side, tag, design) => format!("{}: {tag} {design}: ", whose(side)),
                };
                (format!("{whose}{}", catalogue.label(name)), wording::fixed(*value))
            }
        };
        out.push((name, value));
    }
    let names: Vec<String> = out.iter().map(|(name, _)| name.clone()).collect();
    for (at, (name, _)) in out.iter_mut().enumerate() {
        let before = names[..at].iter().filter(|held| *held == name).count();
        if before > 0 {
            *name = format!("{name} ({})", before + 1);
        }
    }
    out
}

fn conditions(held: &Conditions, catalogue: &Catalogue) -> Vec<Fact> {
    let Conditions { terrain, region: _, game_hour: _, place: _, weather, weather_changes, arctic_water, year: _, month: _, day: _, start_hour, sunrise, sunset, decryption, dominance, search_days, opening, attacker } = held;
    let hour = |hour: &u8| wording::clock(f64::from(*hour));
    vec![
        ("Sea".into(), catalogue.named(terrain).to_owned()),
        ("Weather".into(), weather.name().to_owned()),
        ("Weather Changes".into(), weather_changes.last().map_or(NONE.into(), |(last, _)| format!("{}, the last after {last} h", weather_changes.len()))),
        ("Arctic Water".into(), on(*arctic_water)),
        ("Start Hour".into(), hour(start_hour)),
        ("Sunrise".into(), hour(sunrise)),
        ("Sunset".into(), hour(sunset)),
        ("Begin With".into(), if *opening == Opening::InBattle { "Start In Battle" } else { "Whole Encounter" }.to_owned()),
        ("Days To Search".into(), search_days.to_string()),
        ("Attacker".into(), wording::attacker(*attacker, ["You", "Enemy"])),
        ("Naval Dominance".into(), share(*dominance)),
        ("Codebreaking Lead".into(), share(*decryption)),
    ]
}

fn side(held: &Side, catalogue: &Catalogue) -> Vec<Fact> {
    let Side { nations, commander, radar, mines, air_superiority, disengages, admirals: _, gaps: _ } = held;
    let Commander { token: _, name: _, portrait: _, level, experience, fleet_ships, fleet_task_forces, rests, attack, defence, maneuvering, coordination, traits } = commander;
    let mut out: Vec<Fact> = vec![
        ("Admiral".into(), commander.title().unwrap_or(NONE).to_owned()),
        ("Admiral Level".into(), level.to_string()),
        ("Admiral Experience".into(), wording::fixed(*experience)),
        ("Admiral's Fleet".into(), format!("{fleet_ships} ships in {fleet_task_forces} task forces")),
        ("Admiral's Bonuses Start After".into(), format!("{rests} hours")),
        ("Admiral Skills".into(), format!("{attack} / {defence} / {maneuvering} / {coordination}")),
        ("Radar Cover".into(), share(*radar)),
        ("Air Superiority".into(), share(*air_superiority)),
        ("Mines Laid".into(), share(*mines)),
        ("Disengages After".into(), if disengages.is_empty() { "Never".into() } else { disengages.iter().map(|hour| format!("{hour} hours")).collect::<Vec<_>>().join(", ") }),
    ];
    out.extend(traits.iter().map(|held| (catalogue.named(held).to_owned(), on(true))));
    for nation in nations {
        let whose = if nations.len() > 1 { format!("{}: ", wording::country(&nation.tag, catalogue)) } else { String::new() };
        out.extend(self::nation(nation, catalogue).into_iter().map(|(name, value)| (format!("{whose}{name}"), value)));
    }
    out
}

fn design(held: &Design, catalogue: &Catalogue) -> Vec<Fact> {
    let Design { name, hull: key, modules, upgrades, maker, built_as, apart, drawn: _ } = held;
    let hull = catalogue.hull(key);
    let mut out = vec![(format!("{name} Hull"), catalogue.named(key).to_owned())];
    if let Some(class) = built_as {
        let known = hull.and_then(|hull| hull.classes.iter().find(|held| held.key == *class));
        out.push((format!("{name} Built As"), known.map_or(class, |held| &held.name).clone()));
    }
    for (slot, module) in modules {
        let place = hull.and_then(|hull| hull.slots.iter().find(|held| held.key == *slot)).map_or(slot, |held| &held.name);
        out.push((format!("{name}: {place}"), catalogue.named(module).to_owned()));
    }
    for (upgrade, level) in upgrades {
        let title = catalogue.upgrades.get(upgrade).map_or(upgrade, |held| &held.item.name);
        out.push((format!("{name}: {title}"), level.to_string()));
    }
    out.extend(apart.iter().map(|(stat, value)| (format!("{name}: {} Bonus", catalogue.label(stat)), wording::fixed(*value))));
    if let Some(maker) = maker {
        let known = catalogue.designers.iter().find(|held| held.item.key == maker.organisation);
        out.push((format!("{name} Designer"), known.map_or(&maker.organisation, |held| &held.item.name).clone()));
        for held in &maker.traits {
            let title = known.and_then(|known| known.traits.iter().find(|item| item.key == *held)).map_or(held, |item| &item.name);
            out.push((format!("{name}: {title}"), on(true)));
        }
    }
    out
}

fn force(held: &TaskForce, designs: &[Design], catalogue: &Catalogue) -> Vec<Fact> {
    let TaskForce { name, mission, risk, stance, fuel, supply, arrives, lines_up, repair, efficiency, admiral, leaving, ordered_out, identity: _, ships } = held;
    let stance = wording::STANCES.get(usize::from(*stance)).copied().unwrap_or_default();
    let mut out = vec![
        (format!("{name}: Mission"), mission.name().to_owned()),
        (format!("{name}: Engagement Risk"), risk.name().to_owned()),
        (format!("{name}: Carrier Planes"), stance.to_owned()),
        (format!("{name}: Fuel"), share(*fuel)),
        (format!("{name}: Supply"), share(*supply)),
        (format!("{name}: Mission Efficiency"), share(*efficiency)),
        (format!("{name}: Hours Away"), arrives.to_string()),
        (format!("{name}: Admiral"), admiral.as_ref().map_or(wording::SIDE_ADMIRAL, |admiral| admiral.title().unwrap_or(NONE)).to_owned()),
        (format!("{name}: Lines Up"), lines_up.map_or_else(|| wording::GAME_RULES.into(), |hours| format!("{hours} hours after it arrives"))),
        (format!("{name}: Leaving The Region"), on(*leaving)),
        (format!("{name}: Ordered Out After"), ordered_out.map_or_else(|| "Never".into(), |hours| format!("{hours} hours"))),
        (format!("{name}: Repair Priority"), format!("{repair:?}")),
    ];
    for Group { design, count, strength, organisation, crew, experience, names: _, damage, pride, medals, medal_bonuses, harm: _ } in ships {
        let ship = format!("{name}: {}", designs.get(*design).map_or(NONE, |design| design.name.as_str()));
        out.push((format!("{ship} Strength"), share(*strength)));
        out.push((format!("{ship} Organisation"), share(*organisation)));
        out.push((format!("{ship} Crew"), share(*crew)));
        out.push((format!("{ship} Crew Experience"), share(*experience)));
        out.push((format!("{ship} Pride Of The Fleet"), on(*pride)));
        if !medals.is_empty() {
            out.push((format!("{ship} Medals"), medals.iter().map(|medal| catalogue.named(medal)).collect::<Vec<_>>().join(", ")));
        }
        out.extend(medal_bonuses.iter().map(|(name, value)| (format!("{ship} Medals: {}", catalogue.label(name)), wording::signed(*value))));
        for (part, hits) in damage {
            let title = catalogue.parts.iter().find(|held| held.key == *part).map_or(part, |held| &held.name);
            out.push((format!("{ship}: {title}"), hits.to_string()));
        }
        out.push((ship, wording::count(*count)));
    }
    out
}

fn wing(held: &AirGroup, catalogue: &Catalogue) -> Vec<Fact> {
    let AirGroup { name, planes, fighter, carrier, patrol, surface_detection, submarine_detection, equipment: _, aboard, strike_attack, strike_targeting, air_attack, air_defence, agility, speed, night_penalty, getting_through, intercepted: _, away: _, let_in, joins, leaves, idle: _, ace, identity: _, unhelped: _, helped: _, flight: _, flown: _ } = held;
    let stats = [strike_attack, strike_targeting, air_attack, air_defence, agility, speed, surface_detection, submarine_detection];
    let role = wording::wing(*carrier, *patrol, *fighter);
    vec![
        (name.clone(), format!("{planes} planes")),
        (format!("{name} Role"), aboard.as_ref().map_or_else(|| role.to_owned(), |ship| format!("{role}, {ship}"))),
        (format!("{name} Stats"), stats.map(|value| wording::fixed(*value)).join(" / ")),
        (format!("{name} Ace"), ace.as_deref().map_or(NONE, |ace| catalogue.named(ace)).to_owned()),
        (format!("{name} Night Flying"), share(-*night_penalty)),
        (format!("{name} Getting Through"), let_in.map_or_else(|| share(*getting_through), |joining| format!("{}, {} when joining", share(*getting_through), share(joining)))),
        (
            format!("{name} Joins"),
            joins.map_or_else(
                || wording::FIRST_CHANCE.into(),
                |hours| format!("After {} hours{}", hours.max(0), leaves.map_or_else(String::new, |last| format!(", until {last}"))),
            ),
        ),
    ]
}

fn nation(held: &Nation, catalogue: &Catalogue) -> Vec<Fact> {
    let Nation { tag: _, technologies, doctrine, other_doctrines, ideas, bonuses, targets: _, designs, forces, planes, headquarters, convoys: _ } = held;
    let mut out: Vec<Fact> = forces.iter().flat_map(|held| force(held, designs, catalogue)).collect();
    out.extend(held.merchants().map(|held| {
        let count = wording::count(held.count);
        (wording::convoys(held), if held.cargo == Cargo::Trade { count } else { format!("{count}, carrying {}", held.cargo.name()) })
    }));
    out.extend(designs.iter().flat_map(|held| design(held, catalogue)));
    out.push(("Grand Doctrine".into(), doctrine.grand.as_deref().map_or(NONE, |key| catalogue.named(key)).to_owned()));
    for (track, held) in &doctrine.tracks {
        let name = catalogue.tracks.iter().find(|known| known.key == *track).map_or(track, |known| &known.name);
        out.push((name.clone(), format!("{}, {} rewards", catalogue.named(&held.subdoctrine), held.rewards)));
    }
    for held in other_doctrines {
        let grand = held.grand.as_deref().map_or(NONE, |key| catalogue.named(key));
        let tracks = held.tracks.values().map(|track| format!("{} with {} rewards", catalogue.named(&track.subdoctrine), track.rewards));
        out.push((grand.to_owned(), std::iter::once("Followed".to_owned()).chain(tracks).collect::<Vec<_>>().join(", ")));
    }
    for held in catalogue.technologies.iter().filter(|held| technologies.contains(&held.item.key)) {
        out.push((held.item.name.clone(), "Researched".into()));
    }
    for held in catalogue.spirits.iter().filter(|held| ideas.contains(&held.item.key)) {
        out.push((held.item.name.clone(), "Active".into()));
    }
    for (spirit, values) in bonuses {
        out.extend(values.iter().map(|(name, value)| (format!("{}: {}", catalogue.named(spirit), catalogue.label(name)), wording::fixed(*value))));
    }
    out.extend(planes.iter().flat_map(|held| wing(held, catalogue)));
    for (Headquarters { attack, defence, maneuvering, coordination }, at) in headquarters.iter().zip(1..) {
        out.push((format!("Headquarters {at} Admiral Skills"), format!("{attack} / {defence} / {maneuvering} / {coordination}")));
    }
    out
}

pub fn differences(setups: &[&Setup], catalogue: &Catalogue) -> Vec<(String, Vec<String>)> {
    let facts: Vec<Vec<Fact>> = setups.iter().map(|setup| facts(setup, catalogue)).collect();
    let mut names: Vec<&String> = Vec::new();
    for (name, _) in facts.iter().flatten() {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
        .into_iter()
        .filter_map(|name| {
            let values: Vec<String> = facts
                .iter()
                .map(|held| held.iter().find(|(known, _)| known == name).map_or_else(|| NONE.to_owned(), |(_, value)| value.clone()))
                .collect();
            values.iter().any(|value| *value != values[0]).then(|| (name.clone(), values))
        })
        .collect()
}
