use crate::tell::{Lines, Tell, answer, answered, bit, list, made, maybe, text, yes};
use crate::world::{Links, links_of, slots_of, some};
use replay_data::rows::{AirBaseRow, AirWingRow, tables};
use replay_derive::air_mission_counts::{owners, regional_counts};
use replay_derive::air_mission_sources::{AirRegistrySources, MissionCountrySources, effective_raw};
use replay_derive::air_region_derive::{Filter, Item, Retained, equipment, filtered_grids, grids, last_pass, received, retained, retained_of, retained_through, EquipmentOrder};
use replay_derive::aircraft_count::{SortieDefines, SortieSources, empty_menu_efficiency};
use replay_derive::factories;
use replay_derive::fixed_layout::{FAMILIES, recorded_fixed, validate_recording};
use replay_derive::modifier_registry::Registry;
use replay_derive::naval_mission_derive::effective;
use replay_derive::power_balance_derive::{Source, tree, witness_matches};
use replay_frame::frame::DecodedFrame;
use std::collections::{BTreeMap, BTreeSet};

pub fn tell(tell: &mut Tell, at: &str, frame: &DecodedFrame) {
    let links = links_of(frame).unwrap_or_default();
    tell.topic(at, "spelling", |out| spelling(out, frame));
    tell.topic(at, "registry", |out| registry(out, frame));
    tell.topic(at, "factories", |out| count_factories(out, frame));
    tell.topic(at, "fuel", |out| fuel(out, frame));
    tell.topic(at, "land", |out| land(out, frame));
    tell.topic(at, "histories", |out| histories(out, frame));
    tell.topic(at, "missions", |out| missions(out, frame, &links));
    tell.topic(at, "sorties", |out| sorties(out, frame, &links));
    tell.topic(at, "regions", |out| regions(out, frame));
}

fn spelling(out: &mut Lines, frame: &DecodedFrame) {
    for family in FAMILIES {
        let tokens = list(family.tokens.iter().map(|token| format!("{}={}", token.id(), answer(&recorded_fixed(frame, *token)))));
        let tables = list(family.tables.iter().map(|table| format!("{table:?}")));
        out.say(format!("{}: {} | {tokens} | {tables} | {}", family.name, list(family.keys), answer(&validate_recording(frame, *family).map(|()| "whole"))));
    }
}

fn registry(out: &mut Lines, frame: &DecodedFrame) {
    let held = match Registry::from_frame(frame) {
        Ok(held) => held,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    let (Ok(definitions), Ok(tokens)) = (frame.complete::<tables::ModifierDefinitions>(), frame.complete::<tables::LexicalTokens>()) else { return };
    let words: BTreeMap<u32, &[u8]> = tokens.iter().map(|row| (row.token, row.literal.as_slice())).collect();
    let mut names: Vec<(u32, String)> = Vec::new();
    let features = frame.complete::<tables::SimulationFeatures>().ok().and_then(|rows| rows.first()).map(|row| row.dlc_mask);
    for definition in definitions {
        let raws = [-250_000_i64, 0, 50_000, 100_000, 123_456];
        out.say(format!(
            "{} {} {}",
            definition.index,
            yes(&held.eligible(definition)),
            list(raws.iter().map(|&raw| format!("{}/{}", answer(&held.effective(definition, raw)), answer(&effective(definition, features, (raw != 0).then_some(raw))))))
        ));
        if let Some(word) = words.get(&definition.token) {
            let name = String::from_utf8_lossy(word).into_owned();
            out.say(format!("{name} is {}", answer(&held.named(&name).map(|row| row.index))));
            names.push((definition.index, name));
        }
    }
    out.say(answer(&held.named("no_such_modifier").map(|row| row.index)));
    out.say(answer(&held.indexed(1_000_000).map(|row| row.index)));
    if names.is_empty() {
        return;
    }
    let hour = frame.hour as u64;
    for round in 0..12_u64 {
        let pick = |a: u64, b: u64| (made(hour * 100 + round, a * 1000 + b) % names.len() as u64) as usize;
        let labels: Vec<String> = (0..5).map(|at| format!("source {at}")).collect();
        let sources: Vec<Source<'_>> = (0..5_u64)
            .map(|at| Source {
                name: labels[at as usize].as_bytes(),
                auxiliary: made(hour, round * 10 + at) % 3 == 0,
                values: (0..made(hour, round * 10 + at + 500) % 4).map(|one| (names[pick(at % 3, one % 3)].1.as_str(), (made(hour + round, at * 7 + one) % 400_000) as i64 - 200_000)).collect(),
            })
            .collect();
        let key = names[pick(0, round % 3)].0;
        match tree(key, &sources, &held) {
            Ok(nodes) => {
                out.say(format!("tree {key} {}", list(nodes.iter().map(|node| format!("{}:{}:{}", node.children, node.value, text(&node.name))))));
                let mut other = nodes.clone();
                other[0].value += 1;
                let mut third = nodes.clone();
                third.last_mut().expect("a root").value += 1;
                out.say(format!("{} {} {} {}", bit(witness_matches(&nodes, &nodes)), bit(witness_matches(&other, &nodes)), bit(witness_matches(&third, &nodes)), bit(witness_matches(&[], &nodes))));
            }
            Err(why) => out.say(format!("tree {key} !{why}")),
        }
    }
}

fn count_factories(out: &mut Lines, frame: &DecodedFrame) {
    let rows = match frame.complete::<tables::CountryFactories>() {
        Ok(rows) => rows,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    for row in rows {
        let cells: Vec<i64> = vec![
            i64::from(row.country),
            i64::from(row.military_levels),
            row.military_total_raw,
            row.military_controlled_raw,
            row.military_owned_raw,
            row.military_damaged_raw,
            i64::from(row.military_used),
            i64::from(row.military_unavailable),
            i64::from(row.military_from_subjects),
            i64::from(row.military_to_overlord),
            i64::from(row.military_from_others),
            i64::from(row.military_to_others),
            i64::from(row.naval_levels),
            row.naval_total_raw,
            row.naval_controlled_raw,
            row.naval_owned_raw,
            row.naval_damaged_raw,
            i64::from(row.naval_used),
            i64::from(row.naval_unavailable),
            i64::from(row.naval_from_subjects),
            i64::from(row.naval_to_overlord),
            i64::from(row.naval_from_others),
            i64::from(row.naval_to_others),
            i64::from(row.civilian_levels),
            row.civilian_total_raw,
            row.civilian_controlled_raw,
            row.civilian_owned_raw,
            row.civilian_damaged_raw,
            i64::from(row.civilian_used),
            i64::from(row.civilian_unavailable),
            i64::from(row.civilian_from_subjects),
            i64::from(row.civilian_to_overlord),
            i64::from(row.civilian_from_others),
            i64::from(row.civilian_to_others),
            i64::from(row.civilian_license_exports),
            i64::from(row.civilian_trade_exports),
            i64::from(row.consumer_goods),
            i64::from(row.special_projects),
            i64::from(row.license_imports),
            i64::from(row.trade_imports),
            i64::from(row.contract_payments),
        ];
        for skipped in [usize::MAX, (made(u64::from(row.country), 1) % 40) as usize] {
            for shift in 0..2 {
                let cell = |column: usize| (column != skipped).then(|| cells.get(column + shift).copied()).flatten();
                for mode in 0..factories::MODES.len() {
                    out.say(format!(
                        "{} {mode} {} {}",
                        row.country,
                        list((0..3).map(|group| maybe(factories::count(&cell, group, mode)))),
                        list((0..8).map(|mask| maybe(factories::channel(&cell, mode, mask))))
                    ));
                }
            }
        }
    }
}

fn fuel(out: &mut Lines, frame: &DecodedFrame) {
    use replay_data::rows::{Recorded, assemble_demand_parts};
    let mut rows = match frame.complete::<tables::CountryFuel>() {
        Ok(rows) => rows.to_vec(),
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    assemble_demand_parts(&mut rows, frame.complete::<tables::FuelDemandParts>().map_err(|_| "no parts"));
    for row in &rows {
        let Recorded::Value(pack) = &row.demand else {
            out.say(format!("{} has none", row.country));
            continue;
        };
        out.say(format!("{} {}", row.country, list(game_fuel::recorded::native_rates(pack).iter().map(answer))));
        for site in &pack.sites {
            for wing in &site.wings {
                out.say(answer(&game_fuel::recorded::wing_rate(pack, wing)));
            }
        }
    }
}

fn land(out: &mut Lines, frame: &DecodedFrame) {
    let (Ok(combats), Ok(divisions)) = (frame.complete::<tables::LandCombats>(), frame.complete::<tables::Divisions>()) else {
        out.say("no combats");
        return;
    };
    let organisation: BTreeMap<u64, i64> = divisions.iter().map(|row| (row.id, row.organisation)).collect();
    for combat in combats {
        for lost in [false, true] {
            let held = |id: u64| (!lost || made(id, 5) % 40 != 0).then(|| organisation.get(&id).copied()).flatten();
            out.say(format!("{} {}", combat.id, answer(&replay_combat::land::land_progress(&combat.attackers, &combat.defenders, &held))));
        }
    }
}

fn histories(out: &mut Lines, frame: &DecodedFrame) {
    let rows = match frame.complete::<tables::AirNavalPatrolHistories>() {
        Ok(rows) => rows,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    match replay_combat::air::patrol_totals(rows) {
        Ok(totals) => out.say(list(totals.iter().map(|((country, region), (sunk, lost))| format!("{country}/{region}:{sunk}:{lost}")))),
        Err(why) => out.say(format!("!{why}")),
    }
    let mut viewers: BTreeSet<u32> = rows.iter().map(|row| row.country).collect();
    viewers.insert(777_777);
    for viewer in viewers {
        match replay_combat::air::scenario_history(rows, viewer) {
            Err(why) => out.say(format!("{viewer} !!{why}")),
            Ok(Err(why)) => out.say(format!("{viewer} !{why}")),
            Ok(Ok(totals)) => {
                for (region, sums) in totals {
                    out.say(format!("{viewer} {region} {}", answer(&sums.map(list))));
                }
            }
        }
    }
    for row in some(&(0..rows.len()).collect::<Vec<_>>(), 11, frame.hour).into_iter().map(|at| &rows[at]) {
        out.say(format!("{} {} {} {} {}", row.country, row.region, row.level, row.index, answered(&replay_combat::air::summation_index(row, rows))));
    }
}

fn missions(out: &mut Lines, frame: &DecodedFrame, links: &Links) {
    let (Ok(registrations), Ok(wings)) = (frame.complete::<tables::AirRegionalMissions>(), frame.complete::<tables::AirWings>()) else {
        out.say("no wings");
        return;
    };
    let slot = |raw: u32| links.get(&raw).copied();
    match owners(registrations, wings, slot) {
        Err(why) => out.say(format!("!{why}")),
        Ok(all) => {
            for (owner, (counts, roster)) in all {
                for (region, counts) in counts {
                    out.say(format!("{owner} {region} {} | {}", list(counts), list(roster[&region].iter().map(|wing| wing.id))));
                }
            }
        }
    }
    for ours in some(&slots_of(links), 20, frame.hour) {
        match regional_counts(registrations, wings, ours, slot) {
            Err(why) => out.say(format!("{ours} !{why}")),
            Ok((counts, roster)) => {
                for (region, counts) in counts {
                    out.say(format!("{ours} {region} {} | {}", list(counts), list(roster[&region].iter().map(|wing| wing.id))));
                }
            }
        }
    }
    let few = &wings[..wings.len() / 2];
    out.say(answer(&owners(registrations, few, slot).map(|all| all.len())));
}

fn base_of(base: &AirBaseRow) -> String {
    format!("{} {} {} {} {} {}", base.id, maybe(base.state), maybe(base.province), base.host, base.capacity, base.kind)
}

fn sorties(out: &mut Lines, frame: &DecodedFrame, links: &Links) {
    let countries: Vec<u32> = links.keys().copied().collect();
    for country in some(&countries, 30, frame.hour) {
        for region in [1, 7, 21, 60, 150] {
            out.say(format!("menu {country} {region} {}", answer(&empty_menu_efficiency(frame, country, region))));
        }
    }
    let registry = match AirRegistrySources::read(frame) {
        Ok(Some(held)) => held,
        Ok(None) => {
            out.say("no registry");
            return;
        }
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    for (handle, base) in &registry.bases {
        out.say(format!("{handle} {} {} {}", base_of(base), bit(registry.transfer_resolves(*handle)), maybe(registry.host_owner(*handle))));
    }
    out.say(format!("{} {} {}", bit(registry.transfer_resolves(0)), bit(registry.transfer_resolves(3)), maybe(registry.host_owner(3))));
    let countries = match MissionCountrySources::read(frame, links, &registry) {
        Ok(held) => held,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    let sources = SortieSources::read(frame);
    let Ok(wings) = frame.complete::<tables::AirWings>() else {
        out.say("no wings");
        return;
    };
    let defines = SortieDefines { fuel_penalty_raw: 80_000, missile_launcher_slots: 6, carrier_stance_ratios: vec![0, 25_000, 50_000, 75_000, 100_000], mine_maximum_raw: 1_000_000 };
    for wing in some_wings(wings, frame.hour) {
        let resolved = countries.resolve(wing).map(|held| held.slot);
        out.say(format!("{} for {} at {}", wing.id, effective_raw(wing), maybe(resolved)));
        let sources = match &sources {
            Err(why) => {
                out.say(format!("!!{why}"));
                break;
            }
            Ok(Err(why)) => {
                out.say(format!("!{why}"));
                break;
            }
            Ok(Ok(held)) => held,
        };
        out.say(format!("whole {}", answer(&sources.wing_efficiency(wing, &registry, &countries, 80_000))));
        let input = sources.mission(wing.id);
        let bases = [registry.bases.get(&wing.air_base), registry.bases.get(&wing.base_override)];
        for base in bases.into_iter().flatten() {
            out.say(format!("host {}", yes(&sources.host_admits(wing, base))));
            let (Some(input), Some(effective)) = (input, countries.effective(wing)) else { continue };
            for slot in [resolved.unwrap_or(0), 1] {
                out.say(format!("planes {} share {}", answer(&sources.count(wing, input, base, slot, effective, &defines)), answer(&sources.efficiency(wing, input, base, slot, effective, 40_000))));
            }
        }
    }
}

fn some_wings(wings: &[AirWingRow], hour: i32) -> Vec<&AirWingRow> {
    let places: Vec<usize> = (0..wings.len()).collect();
    some(&places, 3, hour).into_iter().map(|at| &wings[at]).collect()
}

fn items(held: &[Item]) -> String {
    list(held.iter().map(|item| format!("{}:{}:{}:{}", item.cause, item.amount, item.flag, bit(item.ours()))))
}

fn regions(out: &mut Lines, frame: &DecodedFrame) {
    let rows = match frame.complete::<tables::AirRegionCombat>() {
        Ok(rows) => rows,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    let hour = frame.hour;
    let sizes = |held: Retained<'_>| format!("{}+{}", held.own.len(), held.foreign.len());
    for row in rows {
        let held = retained(row, hour, 720);
        out.say(format!(
            "{} {} {} {} {} {}",
            row.country,
            row.region,
            sizes(held),
            sizes(retained_through(row, None, 720)),
            sizes(retained_through(row, Some(hour - 90), 300)),
            sizes(retained_of(held, last_pass(hour), 100))
        ));
        let whole = retained_through(row, None, 720);
        for enemy in [false, true] {
            for (at, filter) in [Filter { missions: 0x1f7fa, window: 24, classification: 1 }, Filter { missions: 0xffff_ffff, window: 720, classification: 0 }, Filter { missions: 0x2, window: 100_000, classification: 2 }].into_iter().enumerate() {
                out.say(format!("{at} {}", answer(&received(whole, hour, enemy, filter).map(|held| list(held.amounts)))));
                let order = |variant: u64| {
                    if made(variant, 3) % 500 == 0 {
                        return Err(format!("no order of {variant}"));
                    }
                    Ok(EquipmentOrder { archetype: (made(variant, 4) % 9) as usize, version: (made(variant, 5) % 4) as u8, equipment: (made(variant, 6) % 5) as usize, creator: (made(variant, 7) % 3) as u32, origin: (made(variant, 8) % 3) as u32 })
                };
                out.say(match equipment(whole, hour, enemy, filter, order) {
                    Ok(pools) => list(pools.iter().map(|pool| format!("{}[{}]", pool.total_raw, list(pool.variants.iter().map(|(variant, amount)| format!("{variant}:{amount}")))))),
                    Err(why) => format!("!{why}"),
                });
            }
            out.say(match grids(whole, hour, enemy) {
                Ok(held) => format!("air {} ground {}", items(&held.air), items(&held.ground)),
                Err(why) => format!("!{why}"),
            });
            for (enemy_missions, missions) in [(true, 0x1f7fa), (false, 0x6), (true, 0xffff_ffff)] {
                out.say(match filtered_grids(held, hour, enemy, enemy_missions, missions) {
                    Ok(held) => format!("air {} ground {}", items(&held.air), items(&held.ground)),
                    Err(why) => format!("!{why}"),
                });
            }
        }
    }
}
