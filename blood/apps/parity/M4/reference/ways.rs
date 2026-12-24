use crate::{Files, Out, maybe, units::{bit, mixed}};
use content_reader_map::{adjacency_rules::{AdjacencyRule, Verdict}, province_geometry::ProvinceGeometry};
use content_reader_unit_path::unit_path::{CommonMoveText, CounterClass, CounterRequest, MoveGraph, RuleReason, order_cursor::OrderCursor};
use dashboard_text::triggers::{Eval, World};
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io, sync::Arc};
use viewer_foundation::{country_index::CountryIndex, tables::rows};
use viewer_runtime::unit_handle::Unit;
use viewer_unit_reads::{movement_reads::{Cells, CommonCells, Moves, ReadOperands, order_cursor, rule_relation}, trigger_content::TriggerContent};

type Fact<T> = Result<T, String>;

pub struct Land {
    moves: Fact<MoveGraph>,
    content: TriggerContent,
    regions: BTreeMap<u32, u32>,
    geometry: Arc<ProvinceGeometry>,
    combat_minimum_time: i32,
    avoid_enemy: bool,
    day_night: Fact<replay_data::day_night::Defines>,
    naval_minimum: Fact<i32>,
}

impl Land {
    pub fn read(files: &Files) -> io::Result<Self> {
        let loader = map_content::loader::TriggerLoader::new(&files.layers, None);
        let (graph, geometry) = loader.graph()?;
        let regions = content_reader_regions::regions::read(&files.layers)?;
        let mut content = loader.load(&files.defines, &files.land)?;
        let own = map_content::loader::Loader::new(&files.layers);
        let (combat, buildings, (ideologies, _), (resources, _)) = (own.combat(&files.layers)?, own.buildings()?, own.ideologies()?, own.resources()?);
        content.triggers = Arc::new(combat.names(&buildings, &ideologies, &resources));
        content.character_traits = Some((combat.traits, combat.country_traits));
        content.ideologies = Some(ideologies);
        content.terrain = own.movement(&files.defines).ok().map(Arc::new);
        Ok(Self {
            moves: graph.as_ref().map(|graph| MoveGraph::new(graph, &geometry)).map_err(Clone::clone),
            content,
            regions: regions.regions.iter().flat_map(|(&id, area)| area.provinces.iter().map(move |&province| (province, id))).collect(),
            geometry,
            combat_minimum_time: files.defines.int32("NMilitary", "COMBAT_MINIMUM_TIME")?,
            avoid_enemy: files.defines.boolean("NRaids", "ARMY_TRANSFER_AVOID_ENEMY")?,
            day_night: Err("not asked".into()),
            naval_minimum: files.defines.int32("NNavy", "COMBAT_MIN_DURATION").map_err(|error| error.to_string()),
        })
    }

    fn reads(&self) -> ReadOperands<'_> {
        ReadOperands {
            moves: &self.moves,
            trigger_content: &self.content,
            regions: &self.regions,
            geometry: &self.geometry,
            combat_minimum_time: self.combat_minimum_time,
            avoid_enemy: self.avoid_enemy,
            day_night: &self.day_night,
            naval_combat_min_duration: &self.naval_minimum,
        }
    }
}

struct Keys;

impl CommonMoveText for Keys {
    fn plain(&self, key: &str) -> Fact<String> {
        Ok(format!("[{key}]"))
    }
    fn state(&self, key: &str, state: u32) -> Fact<String> {
        Ok(format!("[{key} {state}]"))
    }
    fn owner(&self, key: &str, raw_owner: u32) -> Fact<String> {
        Ok(format!("[{key} {raw_owner}]"))
    }
    fn rule(&self, key: &str, rule: &AdjacencyRule) -> Fact<String> {
        Ok(format!("[{key} {}]", rule.name))
    }
    fn warning(&self, key: &str, raw: i64) -> Fact<String> {
        Ok(format!("[{key} {raw}]"))
    }
    fn days(&self, key: &str, days: i32) -> Fact<String> {
        Ok(format!("[{key} {days}]"))
    }
    fn transport_stock(&self, available: i32, required: i32) -> Fact<String> {
        Ok(format!("[stock {available} {required}]"))
    }
    fn transport_risk(&self, risk: i64) -> Fact<String> {
        Ok(format!("[risk {risk}]"))
    }
    fn transport_description(&self, convoys: i32, icon: bool) -> Fact<String> {
        Ok(format!("[convoys {convoys} {icon}]"))
    }
}

fn yes(told: Fact<bool>) -> String {
    told.map_or_else(|why| format!("!{why}"), |own| own.to_string())
}

fn way(told: Fact<Vec<u32>>) -> String {
    told.map_or_else(|why| format!("!{why}"), |own| own.iter().map(u32::to_string).collect::<Vec<_>>().join(" "))
}

fn cursor(told: Fact<OrderCursor>) -> String {
    told.map_or_else(
        |why| format!("!{why}"),
        |own| {
            match own {
                OrderCursor::NoMove => 0,
                OrderCursor::FriendlyMove => 1,
                OrderCursor::AttackMove => 2,
                OrderCursor::MoveToEnemyProvince => 3,
                OrderCursor::AddUnits => 4,
                OrderCursor::ChainMove => 5,
                OrderCursor::ChainMoveNaval => 6,
            }
            .to_string()
        },
    )
}

fn verdict(own: Verdict) -> &'static str {
    match own {
        Verdict::Contested => "contested",
        Verdict::Enemy => "enemy",
        Verdict::Friend => "friend",
        Verdict::Neutral => "neutral",
    }
}

fn reason(own: RuleReason) -> String {
    match own {
        RuleReason::Disabled => "disabled".into(),
        RuleReason::Contested(a, b) => format!("contested {a} {b}"),
        RuleReason::Held(own) => format!("held {}", verdict(own)),
        RuleReason::Excluded(own) => format!("excluded {}", verdict(own)),
        RuleReason::Enemy(slot) => format!("enemy {slot}"),
        RuleReason::NotEnemy => "not enemy".into(),
        RuleReason::Friend(slot) => format!("friend {slot}"),
        RuleReason::NotFriendly => "not friendly".into(),
        RuleReason::Neutral => "neutral".into(),
        RuleReason::NotNeutral => "not neutral".into(),
    }
}

pub fn clocked(clock: &mut crate::units::clock::Clock, frame: &DecodedFrame, land: &Land) -> io::Result<()> {
    let Ok(index) = CountryIndex::read(frame) else { return Ok(()) };
    let reads = land.reads();
    let divisions = rows::<tables::Divisions>(frame)?.rows();
    if divisions.is_empty() {
        return Ok(());
    }
    let turn = u64::from(frame.hour.unsigned_abs());
    let viewer = index.tags().keys().copied().next().unwrap_or(0);
    let places: Vec<u32> = land.geometry.centroids.keys().copied().collect();
    let asked: Vec<(u64, u32)> = (0..60u64)
        .map(|i| {
            let row = &divisions[(mixed(turn * 100 + i) % divisions.len() as u64) as usize];
            let key = mixed(turn + i);
            (row.id, if i % 2 == 0 { divisions[(key % divisions.len() as u64) as usize].province } else { places[(key % places.len() as u64) as usize] })
        })
        .collect();
    clock.time("moves: a new hour, one unit and one province", || {
        let world = World::read(frame, land.content.facts());
        let (cells, common) = (Cells::default(), CommonCells::new(frame));
        let moves = Moves::for_common(&world, reads, &cells, &common).unwrap();
        let (unit, target) = asked[0];
        let cursor = order_cursor(frame, reads, Unit::Division(unit), target, viewer, false).map_or(9, |own| if own == OrderCursor::NoMove { 0 } else { 1 });
        let mut said = String::new();
        let goes = moves.common_army_message(unit, target, &mut said, &Keys).map_or(3, u64::from);
        cursor + goes + said.len() as u64 + match moves.reaches(unit, target) {
            Eval::True => 1,
            Eval::False => 2,
            Eval::Unknown(_) => 3,
        }
    });
    clock.time("moves: the pointer over 60 provinces", || {
        asked.iter().map(|&(unit, target)| order_cursor(frame, reads, Unit::Division(unit), target, viewer, false).map_or(9, |own| if own == OrderCursor::NoMove { 0 } else { 1 })).sum()
    });
    let world = World::read(frame, land.content.facts());
    let (cells, common) = (Cells::default(), CommonCells::new(frame));
    let moves = Moves::for_common(&world, reads, &cells, &common).map_err(io::Error::other)?;
    clock.time("moves: whether 60 divisions get there", || {
        asked.iter().map(|&(unit, target)| match moves.reaches(unit, target) {
            Eval::True => 1,
            Eval::False => 2,
            Eval::Unknown(_) => 3,
        }).sum()
    });
    clock.time("moves: 60 sentences", || {
        asked.iter().map(|&(unit, target)| {
            let mut said = String::new();
            moves.common_army_message(unit, target, &mut said, &Keys).map_or(3, u64::from) + said.len() as u64
        }).sum()
    });
    clock.time("moves: 60 ways", || {
        asked.iter().map(|&(unit, target)| moves.counter_route(unit, target, CounterRequest { class: CounterClass::Army, strategic: false, local_option: false }).map_or(999, |own| own.len() as u64)).sum()
    });
    Ok(())
}

pub fn told(out: &mut Out, at: &str, frame: &DecodedFrame, land: &Land) -> io::Result<()> {
    let index = match CountryIndex::read(frame) {
        Ok(index) => index,
        Err(why) => {
            out.lines(&format!("{at} refused"), &[format!("!{why}")]);
            return Ok(());
        }
    };
    let reads = land.reads();
    let world = World::read(frame, land.content.facts());
    let (cells, common) = (Cells::default(), CommonCells::new(frame));
    let moves = Moves::for_common(&world, reads, &cells, &common).map_err(io::Error::other)?;
    let turn = u64::from(frame.hour.unsigned_abs());
    let slots: Vec<u32> = index.tags().keys().copied().collect();
    let places: Vec<u32> = land.geometry.centroids.keys().copied().collect();
    let divisions = rows::<tables::Divisions>(frame)?.rows();
    let viewer = if slots.is_empty() { 0 } else { slots[turn as usize % slots.len()] };
    let (mut lines, mut cursors, mut messages, mut routes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let pick = |key: u64, count: usize| (key % count as u64) as usize;
    for i in 0..60u64 {
        if divisions.is_empty() {
            break;
        }
        let row = &divisions[pick(mixed(turn * 100 + i), divisions.len())];
        for j in 0..6u64 {
            let key = mixed(turn + i * 10 + j);
            let target = if j < 3 { divisions[pick(key, divisions.len())].province } else if j < 5 { places[pick(key, places.len())] } else { row.province };
            let reached = match moves.reaches(row.id, target) {
                Eval::True => "true".into(),
                Eval::False => "false".into(),
                Eval::Unknown(reasons) => format!("!{}", reasons.into_iter().collect::<Vec<_>>().join("; ")),
            };
            lines.push(format!("{} {target} {reached}", row.id));
            cursors.push(format!("{} {target} {}", row.id, cursor(order_cursor(frame, reads, Unit::Division(row.id), target, viewer, bit(key, 3)))));
            let mut said = String::new();
            let goes = moves.common_army_message(row.id, target, &mut said, &Keys);
            messages.push(format!("{} {target} {} {said}", row.id, yes(goes)));
            if j < 2 {
                let request = CounterRequest { class: CounterClass::Army, strategic: bit(key, 4), local_option: bit(key, 5) };
                routes.push(way(moves.counter_route(row.id, target, request)));
                routes.push(way(moves.invasion_route(row.id, bit(key, 6).then_some(row.logical_owner), 0, row.province, target)));
                routes.push(moves.invasion_seas(row.province, target).map_or_else(|why| format!("!{why}"), |own| maybe(own.map(|(a, b)| format!("{a} {b}")))));
            }
        }
    }
    let guns = rows::<tables::RailwayGunCounterInputs>(frame)?.rows();
    for (at, row) in guns.iter().take(12).enumerate() {
        for j in 0..4u64 {
            let key = mixed(turn + at as u64 * 100 + j);
            let target = if j < 2 && !divisions.is_empty() { divisions[pick(key, divisions.len())].province } else { places[pick(key, places.len())] };
            cursors.push(format!("{} {target} {}", row.gun, cursor(order_cursor(frame, reads, Unit::RailwayGun(row.gun), target, viewer, bit(key, 3)))));
            let mut said = String::new();
            let goes = moves.common_railway_message(row.gun, target, &mut said, &Keys);
            messages.push(format!("{} {target} {} {said}", row.gun, yes(goes)));
            let mut units = vec![Unit::RailwayGun(row.gun)];
            if !divisions.is_empty() {
                units.push(Unit::Division(divisions[pick(key, divisions.len())].id));
            }
            messages.push(moves.selected_transport_message(&units, target, &Keys).map_or_else(|why| format!("!{why}"), |own| format!("{}|{}", String::from_utf8_lossy(&own.primary), String::from_utf8_lossy(&own.secondary))));
        }
    }
    for at in 0..places.len().min(200) as u64 {
        cursors.push(cursor(order_cursor(frame, reads, Unit::TaskForce(1), places[pick(mixed(turn + at), places.len())], viewer, false)));
    }
    out.lines(&format!("{at} reaches"), &lines);
    out.lines(&format!("{at} cursors"), &cursors);
    out.lines(&format!("{at} messages"), &messages);
    out.lines(&format!("{at} routes"), &routes);
    lines.clear();
    let ids: BTreeMap<u32, u32> = rows::<tables::Countries>(frame)?.rows().iter().map(|row| (row.canonical_slot, row.id)).collect();
    if let Ok(graph) = &land.moves {
        for rule in graph.rules() {
            for i in 0..6u64 {
                let slot = if slots.is_empty() { 0 } else { slots[pick(mixed(turn + i), slots.len())] };
                lines.push(format!("{} {slot} {}", rule.name, rule_relation(frame, reads, rule, slot).map_or_else(|why| format!("!{why}"), reason)));
                lines.push(yes(moves.naval_rule(rule, ids.get(&slot).copied().unwrap_or(0), i % 2 == 0)));
            }
        }
    }
    out.lines(&format!("{at} rules"), &lines);
    Ok(())
}
