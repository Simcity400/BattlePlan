use crate::{Files, Out, maybe, sight};
use content_reader_map::{map::ProvinceKind, province_geometry::ProvinceGeometry};
use replay_data::rows::{
    AirMissionInputRow, AirWingRow, DivisionRow, LandCombatDetailsRow, Recorded, ShipModelRow, ShipRow, TableId, TableSchema, TaskForceCounterInputRow, TaskForceRow, land_combat_members, tables,
};
use replay_derive::{air_mission_sources::AirRegistrySources, visibility::Families};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};
use viewer_engagements::{
    engagement_progress::{Progresses, defending, undefended},
    land_combat_math::{ScoreDefines, combat_rows, condition_gap, conditions, member_values, modifier, side_scores},
};
use viewer_foundation::{
    country_index::CountryIndex,
    movement_timing::MovementContent,
    perspective::{Choice, Country, Vision},
    tables::rows,
};
use viewer_gpu::province_map::HeightField;
use viewer_runtime::unit_handle::Unit;
use viewer_unit_reads::{
    air_detection::{self, Countries, CountryModifier, MissionModifiers},
    air_participants::{CountryRelations, CountryVectors, ordered_participants},
    air_range::{self, FrameSources},
    air_reachability::{
        MineTargetSources, MissionCountrySources, NavalCombatTargetSources, NavalOccupantSources, PortTargetSources, RegionFractions, RegionStates, Scans, ScoutTargetSources, StrategicTargetSources,
        TacticalTargetSources, TargetAdmission, Wars, category, region_fractions,
    },
    air_region_reach::{Origin, RegionGeometry},
    aircraft_model::primary,
    counter_action::{Action, Actions, DestinationHostility, aggregate_actions},
    counter_inputs::{self, NavalMember, NavalSupply, OrdersIndex, area_defence, bar_fill, bar_pixels, parent_branch},
    counter_move::{self, DivisionRoute, Position, RouteWorld, UnitRoute, route_controls},
    counter_order::{CarrierBase, Hull, HullIcon, Portrait, RecordedOrder, counter_carrier, first_carrier_has_air_base, hq_portrait, hull_icon, is_capital, port_carrier, task_force_carrier},
    counter_status::{self, Member, SupplyFrame, SupplyRatio, SupplyThresholds, effective_supply, glyphs, modified_strength},
    naval_count_approx::{self, count_range, format_count},
    railway_gun_counter::{GunOperands, RailStatus, action_code_of, join_action_of, location_warning_of, strength_ratio},
    task_force_visual::{skip_of, visual_of},
};

#[path = "clock.rs"]
pub mod clock;

pub struct Rules {
    score: ScoreDefines,
    supply: SupplyThresholds,
    counts: naval_count_approx::Defines,
    detection: air_detection::Defines,
    range: air_range::Defines,
    land: ProvinceGeometry,
    heights: Vec<u8>,
    movement: MovementContent,
    kinds: BTreeMap<u32, ProvinceKind>,
    areas: BTreeMap<u32, Vec<u32>>,
    shares: BTreeMap<u32, RegionFractions>,
    most_mines: i64,
}

impl Rules {
    pub fn read(files: &Files) -> io::Result<Self> {
        let defines = &files.defines;
        let land = ProvinceGeometry::read(&files.layers)?;
        let heights = (0..land.height).flat_map(|z| (0..land.width).map(move |x| ((x * 7 + z * 13) & 255) as u8)).collect();
        let kinds: BTreeMap<u32, ProvinceKind> = files.land.definitions.iter().map(|(&id, own)| (id, own.kind)).collect();
        let regions = content_reader_regions::regions::read(&files.layers)?;
        let areas: BTreeMap<u32, Vec<u32>> = regions.regions.iter().map(|(&id, area)| (id, area.provinces.iter().copied().filter(|province| kinds.contains_key(province)).collect())).collect();
        let shares = areas
            .iter()
            .map(|(&id, provinces)| {
                let count = |wanted| provinces.iter().filter(|province| kinds.get(province) == Some(&wanted)).count() as u64;
                (id, region_fractions(provinces.len() as u64, count(ProvinceKind::Land), count(ProvinceKind::Sea)))
            })
            .collect();
        Ok(Self {
            score: ScoreDefines::read(defines)?,
            supply: SupplyThresholds::read(defines)?,
            counts: naval_count_approx::Defines::read(defines)?,
            detection: air_detection::Defines::load(defines)?,
            range: air_range::Defines { map_scale: 700_000, ace_wing_size: defines.fixed5("NAir", "ACE_WING_SIZE")?, ace_wing_size_max_bonus: defines.fixed5("NAir", "ACE_WING_SIZE_MAX_BONUS")? },
            land,
            heights,
            movement: map_content::loader::Loader::new(&files.layers).movement(defines)?,
            kinds,
            areas,
            shares,
            most_mines: viewer_unit_reads::air_sortie_defines::load_defines(defines)?.mine_maximum_raw,
        })
    }

    fn place(&self, province: u32, kind: u32) -> Option<[f32; 3]> {
        let middle = self.land.centroids.get(&province)?;
        ((province * 7 + kind) % 13 != 0).then(|| [middle[0] as f32 + kind as f32 * 0.25, 1.0, middle[1] as f32 - kind as f32 * 0.5])
    }
}

pub fn mixed(key: u64) -> u64 {
    let own = (key ^ (key >> 31)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let own = (own ^ (own >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    own ^ (own >> 32)
}

pub fn bit(key: u64, at: u32) -> bool {
    (mixed(key) >> at) & 1 == 1
}

fn trit(key: u64, at: u32) -> Option<bool> {
    match (mixed(key) >> at) & 3 {
        0 => None,
        1 => Some(true),
        _ => Some(false),
    }
}

fn bits(value: f32) -> String {
    format!("{:08x}", value.to_bits())
}

fn point(at: [f32; 3]) -> String {
    format!("{} {} {}", bits(at[0]), bits(at[1]), bits(at[2]))
}

fn sign(told: Action) -> String {
    told.map_or_else(|gap| format!("!{gap}"), |own| own.to_string())
}

fn number(told: Result<i64, String>) -> String {
    told.map_or_else(|why| format!("!{why}"), |own| own.to_string())
}

fn found<'a, T: TableSchema>(frame: &'a DecodedFrame, is: impl Fn(&T::Row) -> std::cmp::Ordering) -> Option<&'a T::Row> {
    let held = rows::<T>(frame).ok()?.rows();
    held.binary_search_by(is).ok().map(|at| &held[at])
}

pub fn told(out: &mut Out, at: &str, frame: &DecodedFrame, content: &sight::Content, rules: &Rules) -> io::Result<()> {
    let index = match CountryIndex::read(frame) {
        Ok(index) => index,
        Err(why) => {
            out.lines(&format!("{at} refused"), &[format!("!{why}")]);
            return Ok(());
        }
    };
    let vision = Vision::read(frame, index.links(), index.tags(), &Choice { country: Country::Recorded, fog: true }, Ok(&content.fog))?;
    battles(out, at, frame, index.links(), &vision, rules)?;
    signs(out, at, frame, index.links())?;
    orders(out, at, frame)?;
    made_up(out, at, frame.hour, rules);
    ships(out, at, frame)?;
    guns(out, at, frame)?;
    portraits(out, at, frame)?;
    ways(out, at, frame, rules)?;
    air(out, at, frame, index.links(), rules)?;
    searches(out, at, frame, index.links(), rules)
}

fn battles(out: &mut Out, at: &str, frame: &DecodedFrame, links: &BTreeMap<u32, u32>, vision: &Vision, rules: &Rules) -> io::Result<()> {
    let mut lines = Vec::new();
    let (progresses, conditions, gap) = (Progresses::read(frame)?, conditions(frame)?, condition_gap(frame)?);
    let divisions = rows::<tables::LandCombatDivisions>(frame)?.rows();
    for battle in rows::<tables::LandCombats>(frame)?.rows() {
        let progress = match (progresses.attacker(battle.id), progresses.unrecorded(battle.id)) {
            (Some(own), _) => own.to_string(),
            (None, Some(division)) => format!("!{division}"),
            _ => "-".into(),
        };
        let members = combat_rows(divisions, battle.id);
        let values = member_values(frame, members)?;
        let detail = found::<tables::LandCombatDetails>(frame, |row: &LandCombatDetailsRow| row.combat.cmp(&battle.id));
        let scores = detail.map_or("-".into(), |detail| {
            side_scores(detail, land_combat_members(members, &values), &conditions, [&battle.attackers, &battle.defenders], rules.score).map_or_else(|gap| format!("!{}", gap.reason()), |own| format!("{} {}", own[0], own[1]))
        });
        lines.push(format!("{} {progress} {scores}", battle.id));
        if let Some(sides) = found::<tables::LandCombatSides>(frame, |row| row.combat.cmp(&battle.id)) {
            lines.push(defending(sides, vision, &|raw| links.get(&raw).copied()).map_or_else(|cause| undefended(cause).to_owned(), |own| own.to_string()));
        }
        for (row, values) in members.iter().zip(&values) {
            let values = values.as_ref().map_or("-".into(), |own| format!("{} {} {} {} {} {}", own.stat_values[0], own.stat_values[4], own.armour, own.piercing, own.initiative, own.base_speed));
            let modifiers: Vec<String> = (0..3).flat_map(|key| [false, true].map(|leader| maybe(modifier(&row.context, key, leader)))).collect();
            let condition = conditions.get(&row.division).map_or("-".into(), |own| format!("{} {} {} {}", own.strength, maybe(own.max_strength), own.organisation, maybe(own.max_organisation)));
            lines.push(format!("{} {} {values} {} {condition}", row.side, row.division, modifiers.join(" ")));
        }
        lines.push(gap(battle.id));
    }
    out.lines(&format!("{at} battles"), &lines);
    Ok(())
}

fn signs(out: &mut Out, at: &str, frame: &DecodedFrame, links: &BTreeMap<u32, u32>) -> io::Result<()> {
    let actions = Actions::read(frame, &DestinationHostility::read(frame, links)?, None)?;
    let mut lines = Vec::new();
    let mut stack: (Action, Vec<(bool, Action)>) = (Ok(1), Vec::new());
    for (turn, row) in rows::<tables::DivisionMovement>(frame)?.rows().iter().enumerate() {
        let own = actions.get(row.division);
        lines.push(format!("{} {}", row.division, sign(own)));
        if turn as u64 % (1 + mixed(row.division) % 5) == 0 {
            lines.push(sign(aggregate_actions(stack.0, stack.1.drain(..))));
            stack.0 = own;
        } else {
            stack.1.push((bit(row.division, 3), own));
        }
    }
    out.lines(&format!("{at} signs"), &lines);
    Ok(())
}

fn orders(out: &mut Out, at: &str, frame: &DecodedFrame) -> io::Result<()> {
    let (orders, places) = (OrdersIndex::read(frame)?, RecordedOrder::read(frame)?);
    let mut lines = Vec::new();
    for row in rows::<tables::Divisions>(frame)?.rows() {
        let branch = parent_branch(row.id, row.orders_group, &orders);
        let area = area_defence(row.id, row.orders_group, &orders);
        let kind = orders.root_order_type(row.id, row.orders_group).map_or("?".into(), maybe);
        let colour = match orders.marker(row.orders_group, branch) {
            Ok(None) => "-".into(),
            Ok(Some(own)) => format!("{} {}", point([own[0], own[1], own[2]]), bits(own[3])),
            Err(group) => format!("!{group}"),
        };
        lines.push(format!("{} {} {} {kind} {colour} {}", row.id, maybe(branch), maybe(area), maybe(places.as_ref().and_then(|places| places.mixed(row.id, row.province)))));
    }
    for row in rows::<tables::TaskForces>(frame)?.rows() {
        let places = places.as_ref();
        lines.push(format!("{} {} {} {}", row.id, maybe(places.and_then(|places| places.mixed(row.id, row.province))), maybe(places.and_then(|places| places.naval(row.id, row.province))), places.map_or(0, |places| places.naval_roster(row.province).len())));
    }
    out.lines(&format!("{at} orders"), &lines);
    Ok(())
}

fn made_up(out: &mut Out, at: &str, hour: i32, rules: &Rules) {
    let mut lines = Vec::new();
    let seed = i64::from(hour) as u64;
    let mut members: Vec<Member> = Vec::new();
    let mut ships: Vec<(bool, bool, u32, bool, Option<TaskForceCounterInputRow>, Option<i32>, Option<bool>)> = Vec::new();
    let aggression = [0i64, 50_000, 100_000, 150_000];
    for i in 0..600u64 {
        let key = mixed(seed.wrapping_mul(1_000).wrapping_add(i));
        let ratio = (mixed(key.wrapping_add(1)) % 120_000) as i64;
        let supply_ratio = match key % 5 {
            0 => SupplyRatio::Missing,
            1 => SupplyRatio::from_bounds([ratio, ratio + (mixed(key.wrapping_add(2)) % 30_000) as i64]),
            _ => SupplyRatio::Exact(ratio),
        };
        members.push(Member {
            supply_ratio,
            naval_transfer: trit(key, 5),
            entrenchment: if bit(key, 7) { 0 } else { ((key >> 9) & 7) as i64 },
            entrenchment_cap: ((key >> 12) & 7) as i64,
            attrition: (key >> 15) & 15 == 0,
            exercising: if (key >> 20) & 3 == 0 { trit(key, 21) } else { Some(false) },
            grouped: bit(key, 23),
            own: bit(key, 24),
            has_order: trit(key, 25),
            invalid_orders: ((key >> 27) & 1) as u8,
        });
        let inputs = TaskForceCounterInputRow {
            is_in_regions: ((key >> 30) & 1) as u8,
            running_away: u8::from((key >> 31) & 7 == 0),
            engagement_rule: ((key >> 34) & 7) as i32 - 1,
            mission_region_count: ((key >> 37) & 1) as i32,
            bombardment_region: ((key >> 38) & 1) as u32,
            repair_parent: (key >> 39) & 1,
            detached_activity: ((key >> 40) & 1) as i32,
            repair_last_mission: ((key >> 41) & 3) as i32,
            received_supply_ratio: ratio,
            ..Default::default()
        };
        ships.push((
            bit(key, 43),
            (key >> 44) & 3 != 0,
            ((key >> 46) & 15) as u32 % 11,
            (key >> 50) & 3 != 0,
            ((key >> 52) & 7 != 0).then_some(inputs),
            ((key >> 55) & 3 != 0).then_some(((key >> 57) & 1) as i32),
            trit(key, 58),
        ));
        if members.len() as u64 > mixed(key.wrapping_add(3)) % 4 {
            let own = glyphs(&members, bit(key, 9).then_some(rules.supply));
            let supply = match own.supply {
                SupplyFrame::Hidden => "-".into(),
                SupplyFrame::Frame(frame) => frame.to_string(),
                SupplyFrame::Uncertain => "?".into(),
            };
            lines.push(format!("{supply} {} {} {} {} {}", maybe(own.digin), own.attrition, maybe(own.training), maybe(own.no_orders), maybe(own.invalid_orders)));
            members.clear();
        }
        if ships.len() as u64 > mixed(key.wrapping_add(4)) % 4 {
            let naval: Vec<NavalMember<'_>> =
                ships.iter().map(|(visible, own, mission, has_fleet, inputs, fleet_regions, pride)| NavalMember { visible: *visible, own: *own, mission: *mission, has_fleet: *has_fleet, inputs: inputs.as_ref(), fleet_regions: *fleet_regions, pride: *pride }).collect();
            for port in [false, true] {
                let state = if port { counter_inputs::port_status(&naval, &aggression) } else { counter_inputs::at_sea_status(&naval, &aggression) };
                let held = match if port { counter_inputs::port_supply(&naval) } else { counter_inputs::sea_supply(&naval) } {
                    NavalSupply::Retain => "=".into(),
                    NavalSupply::Write(own) => own.to_string(),
                    NavalSupply::Unavailable => "?".into(),
                };
                lines.push(format!("{} {} {} {} {held}", maybe(state.no_orders), maybe(state.invalid_orders), maybe(state.pride), maybe(state.active)));
            }
            ships.clear();
        }
        let (current, maximum) = ((mixed(key.wrapping_add(5)) % 4_000_000) as i64 - 1_000, (mixed(key.wrapping_add(6)) % 3_000_000) as i64);
        let share = counter_status::ratio(current, maximum);
        let fill = bar_fill(share);
        lines.push(format!(
            "{share} {} {} {} {} {}",
            modified_strength(current, maximum, ratio),
            effective_supply(ratio, maximum, current, (key & 7) as i32),
            bits(fill),
            bits(bar_pixels(fill, 40.0 + (key & 31) as f32)),
            strength_ratio(current, maximum)
        ));
        let total = (mixed(key.wrapping_add(7)) % 130) as i32;
        let all = (mixed(key.wrapping_add(8)) % 6) as i32 + total;
        lines.push(format_count(total, key, (mixed(key.wrapping_add(9)) % 260) as u16, bit(key, 11), all, &rules.counts));
        let (low, high) = count_range(total, (key & 63) as i32, ((key >> 6) & 15) as i32, (key >> 32) as u32);
        lines.push(format!("{low} {high} {}", maybe(rules.counts.port_detail_level(ratio))));
    }
    out.lines(&format!("{at} made up"), &lines);
}

fn ships(out: &mut Out, at: &str, frame: &DecodedFrame) -> io::Result<()> {
    let mut forces: BTreeMap<u64, Vec<&ShipRow>> = BTreeMap::new();
    for ship in rows::<tables::Ships>(frame)?.rows() {
        forces.entry(ship.task_force).or_default().push(ship);
    }
    let base = |air: u64| {
        (mixed(air) % 11 != 0).then(|| CarrierBase { access: (mixed(air) >> 4) & 7 != 0, kind: ((mixed(air) >> 7) & 1) as i32, stationed: trit(air, 9) })
    };
    let told = |signs: &std::collections::BTreeSet<u32>| if signs.is_empty() { "?".to_owned() } else { signs.iter().map(u32::to_string).collect() };
    let mut lines = Vec::new();
    let mut held = Vec::new();
    for (force, ships) in forces {
        let known: Vec<(&ShipRow, &ShipModelRow)> = ships.iter().filter_map(|&ship| Some((ship, found::<tables::ShipModels>(frame, |row| row.ship.cmp(&ship.id))?))).collect();
        let counted = || known.iter().filter_map(|(ship, model)| Some((*ship, model.counter.as_ref()?)));
        let strength = counter_inputs::strength_ratio(counted().map(|(ship, counter)| (ship.strength, counter.maximum_strength)));
        let organisation = counter_inputs::organisation_ratio(counted().map(|(ship, counter)| (ship.organisation, counter.maximum_organisation)));
        let icon = match hull_icon(known.iter().map(|(ship, model)| Hull { strength: ship.strength, model }), Err("not read")) {
            HullIcon::Resolved(None) => "none".into(),
            HullIcon::Resolved(Some(sprite)) => String::from_utf8_lossy(&sprite).into_owned(),
            HullIcon::Ambiguous => "ambiguous".into(),
            HullIcon::Unrecorded => "unrecorded".into(),
        };
        let roster: Vec<&ShipModelRow> = known.iter().map(|(_, model)| *model).collect();
        let carrier = task_force_carrier(&roster, &base);
        lines.push(format!("{force} {strength} {organisation} {icon} {} {} {}", told(&carrier), maybe(first_carrier_has_air_base(&roster)), roster.iter().filter(|model| is_capital(model) == Some(true)).count()));
        held.push(carrier);
        if held.len() as u64 > mixed(force) % 4 {
            let port = port_carrier(&held);
            let mut icons: Vec<String> = port.iter().flatten().map(|(sprite, frame)| format!("{sprite} {frame}")).collect();
            icons.sort();
            lines.push(format!("{} {} {}", told(&counter_carrier(&held)), port.contains(&None), icons.join(",")));
            held.clear();
        }
    }
    out.lines(&format!("{at} ships"), &lines);
    Ok(())
}

fn guns(out: &mut Out, at: &str, frame: &DecodedFrame) -> io::Result<()> {
    let mut lines = Vec::new();
    for row in rows::<tables::RailwayGunCounterInputs>(frame)?.rows() {
        let gun = GunOperands::of(row);
        let rail = (!bit(row.gun, 1)).then(|| RailStatus { neighbor_pairs: ((mixed(row.gun) >> 5) & 1) as i32, cooldown_ticks: ((mixed(row.gun) >> 6) & 1) as i32 });
        lines.push(format!(
            "{} {} {} {} {} {} {} {}",
            row.gun,
            join_action_of(&gun),
            sign(action_code_of(&gun, Ok(true))),
            sign(action_code_of(&gun, Ok(false))),
            sign(action_code_of(&gun, Err("action destination directed-war operands unavailable"))),
            maybe(location_warning_of(&gun, true, rail)),
            maybe(location_warning_of(&gun, false, None)),
            strength_ratio(row.current_strength, row.maximum_strength)
        ));
    }
    for row in rows::<tables::RailCooldowns>(frame)?.rows() {
        lines.push(RailStatus::read(row, frame.hour).map_or_else(|why| format!("{} !{why}", row.province), |own| format!("{} {} {}", row.province, own.neighbor_pairs, own.cooldown_ticks)));
    }
    out.lines(&format!("{at} guns"), &lines);
    Ok(())
}

fn portraits(out: &mut Out, at: &str, frame: &DecodedFrame) -> io::Result<()> {
    let mut lines = Vec::new();
    for row in rows::<tables::LeaderPortraits>(frame)?.rows() {
        let person = found::<tables::CharacterPortraits>(frame, |own| own.character.cmp(&(row.character as u32)));
        let tag = found::<tables::LeaderPortraitPaths>(frame, |own| own.leader.cmp(&row.leader)).map(|own| own.tag.as_slice());
        let category = (mixed(row.leader) % 9 != 0).then(|| ((mixed(row.leader) >> 8) & 3) as i32);
        let own = hq_portrait(Some(row), category, person, tag);
        let (own, may_fail) = match own {
            Portrait::FallbackIfUnresolved(own) => (*own, true),
            own => (own, false),
        };
        lines.push(format!(
            "{} {}",
            row.leader,
            match own {
                Portrait::Sprite(name) => format!("sprite {} {may_fail}", String::from_utf8_lossy(&name)),
                Portrait::File(path) => format!("file {} {may_fail}", String::from_utf8_lossy(&path)),
                Portrait::Unrecorded(gap) => format!("!{gap}"),
                Portrait::FallbackIfUnresolved(_) => unreachable!(),
            }
        ));
    }
    out.lines(&format!("{at} portraits"), &lines);
    Ok(())
}

fn position(own: Option<&Position>) -> String {
    own.map_or("-".into(), |own| match &own.motion {
        Some(motion) => {
            let (at, heading) = motion.position_heading();
            format!("{} at {} {}", point(own.standing), point(at), bits(heading))
        }
        None => point(own.standing),
    })
}

fn ways(out: &mut Out, at: &str, frame: &DecodedFrame, rules: &Rules) -> io::Result<()> {
    let map = &rules.movement.map;
    let world = RouteWorld { map, heights: HeightField { width: rules.land.width as u32, height: rules.land.height as u32, values: &rules.heights }, width: rules.land.width as f32 };
    let (standing, place) = (|id: u32| rules.place(id, 0), |id: u32, kind: u32| rules.place(id, kind));
    let mut lines = Vec::new();
    for row in rows::<tables::DivisionMovement>(frame)?.rows() {
        let Some(division) = found::<tables::Divisions>(frame, |own: &DivisionRow| own.id.cmp(&row.division)) else { continue };
        let route = UnitRoute::division(row);
        let placed = route.place(division.province, Some(map), &standing);
        let shown = DivisionRoute::of_placement(&route, row.retreat != 0, None, placed.clone()).position(division.province, Some(&world), &place);
        lines.push(format!("{} {} {} {} {} {}", row.division, placed.stack_kind, placed.kind_resolved, placed.unresolved, placed.skipped, position(shown.as_ref())));
        if route.display_path().is_empty() {
            continue;
        }
        let controls = route_controls(division.province, route.display_path(), &standing, &world);
        lines.push(format!("{} {} {} {}", controls.controls.len(), controls.skipped, bits(controls.next_arc), bits(controls.total_arc)));
        lines.extend(controls.controls.iter().map(|&at| point(at)));
    }
    for row in rows::<tables::RailwayGunCounterInputs>(frame)?.rows() {
        let route = UnitRoute::railway_gun(row);
        let placed = route.place(row.province, Some(map), &standing);
        lines.push(format!("{} {} {} {}", row.gun, placed.stack_kind, placed.kind_resolved, position(route.position(row.province, placed.stack_kind, &world, &place).as_ref())));
    }
    out.lines(&format!("{at} ways"), &lines);
    lines.clear();
    for row in rows::<tables::TaskForceMapMotion>(frame)?.rows() {
        let Some(force) = found::<tables::TaskForces>(frame, |own: &TaskForceRow| own.id.cmp(&row.task_force)) else { continue };
        for known in [true, false] {
            let placed = visual_of(force.province, &UnitRoute::task_force(row), known.then_some(&rules.movement), known.then_some(&world), &place, &|id| rules.land.land.contains(&id), &|id, kind| 1.0 + (id % 5) as f32 + kind as f32);
            let shown = match placed {
                Ok(shown) => shown,
                Err(why) => {
                    lines.push(format!("{} !{why}", row.task_force));
                    continue;
                }
            };
            let sample = shown.animator.map_or("-".into(), |held| {
                let motion = held.motion.map_or("-".into(), |motion| {
                    let (at, heading) = motion.position_heading();
                    format!("{} {}", point(at), bits(heading))
                });
                format!("{} {} {} {motion}", held.sample_count, bits(held.next_arc), bits(held.scale_fraction))
            });
            lines.push(format!("{} {} {} {sample} {}", row.task_force, shown.kind, position(Some(&shown.position)), shown.unplaced_route.unwrap_or("-")));
            let area = bit(row.task_force, 5).then_some(force.province % 40);
            let inputs = bit(row.task_force, 6).then(|| (((mixed(row.task_force) >> 7) & 1) as u8, ((mixed(row.task_force) >> 8) & 1) as u32));
            lines.push(maybe(skip_of(shown.kind, inputs, force.mission, bit(row.task_force, 9).then_some(force.province % 40), area)));
        }
    }
    out.lines(&format!("{at} forces"), &lines);
    Ok(())
}

#[derive(Default)]
pub struct Gliding {
    history: counter_move::MovementHistory,
    time: f32,
    before: Option<i32>,
}

impl Gliding {
    pub fn told(&mut self, out: &mut Out, at: &str, frame: &DecodedFrame, rules: &Rules) -> io::Result<()> {
        let map = &rules.movement.map;
        let world = RouteWorld { map, heights: HeightField { width: rules.land.width as u32, height: rules.land.height as u32, values: &rules.heights }, width: rules.land.width as f32 };
        let (standing, place) = (|id: u32| rules.place(id, 0), |id: u32, kind: u32| rules.place(id, kind));
        let hour = frame.hour;
        let mut units: Vec<(Unit, u64, Option<Position>)> = Vec::new();
        for row in rows::<tables::DivisionMovement>(frame)?.rows() {
            let Some(division) = found::<tables::Divisions>(frame, |own: &DivisionRow| own.id.cmp(&row.division)) else { continue };
            let route = UnitRoute::division(row);
            let kind = route.place(division.province, Some(map), &standing).stack_kind;
            units.push((Unit::Division(row.division), row.division, route.position(division.province, kind, &world, &place)));
        }
        for row in rows::<tables::TaskForceMapMotion>(frame).map(|held| held.rows()).unwrap_or_default() {
            let Some(force) = found::<tables::TaskForces>(frame, |own: &TaskForceRow| own.id.cmp(&row.task_force)) else { continue };
            units.push((Unit::TaskForce(row.task_force), row.task_force, UnitRoute::task_force(row).position(force.province, 0, &world, &place)));
        }
        if self.before.is_some_and(|before| !(0..=24).contains(&(hour - before))) {
            self.history.clear();
        }
        self.before = Some(hour);
        let layout = counter_move::DrawnLayout::new(hour + 2);
        layout.set_continuity(self.history.continuity());
        let mut lines = Vec::new();
        for part in 0..3u32 {
            self.time += (16 + mixed(hour as u64 * 3 + u64::from(part)) % 40) as f32 * 0.001;
            let picture = counter_move::MovementFrame {
                time: self.time,
                hour,
                head: viewer_gpu::icon_tracks::Head { hour, fraction: part as f32 / 3.0 },
                overlay_layout: None,
                clock_speed: (hour % 23 != 0).then_some(hour / 7 % 6),
                speeds: [2.0, 1.5],
                steady: hour % 19 == 0,
                film: false,
                starts: hour % 17 == 0 && part == 0,
            };
            self.history.begin_frame(picture, (0..20_000).filter(|province| province % 5 != 0));
            for (unit, id, position) in &units {
                let Some(position) = position else { continue };
                let drawn = self.history.sample(*unit, position).map(|own| (own.motion, own.scale)).or(position.motion.map(|motion| (motion, 1.0)));
                let shown = drawn.map_or("-".into(), |(motion, scale)| {
                    let (at, heading) = motion.position_heading();
                    format!("{} {} {}", point(at), bits(heading), bits(scale))
                });
                let of = |at: i32| viewer_gpu::icon_tracks::Place { hour: at, at: [position.standing[0] + (mixed(*id * 1_000 + (at % 1_000) as u64) % 100) as f32 * 0.125, position.standing[1], position.standing[2]] };
                let between = self.history.track(&layout, *unit, &[of(hour), of(hour + 2)], world.width).map_or("-".into(), |track| point(track.at(viewer_gpu::icon_tracks::Head { hour, fraction: part as f32 / 3.0 })));
                lines.push(format!("{id} {shown} {between}"));
            }
        }
        out.lines(&format!("{at} glides"), &lines);
        Ok(())
    }
}

struct MadeUp<'a>(&'a [u32]);

impl MadeUp<'_> {
    fn some(&self, slot: u32, kind: u64) -> Vec<u32> {
        let slot = u64::from(slot);
        (0..mixed(slot * 8 + kind) % 5).map(|i| self.0[(mixed(slot * 64 + kind * 8 + i) % self.0.len() as u64) as usize]).collect()
    }
}

impl CountryVectors for MadeUp<'_> {
    fn vectors(&self, slot: u32) -> io::Result<CountryRelations> {
        Ok(CountryRelations { reciprocal_donors: self.some(slot, 1), wartime_allies: self.some(slot, 2), enemies: self.some(slot, 3) })
    }

    fn donors(&self, slot: u32, donors: &mut Vec<u32>) -> io::Result<()> {
        *donors = self.some(slot, 1);
        Ok(())
    }
}

fn mission(frame: &DecodedFrame, wing: u64) -> Option<&AirMissionInputRow> {
    found::<tables::AirMissionInputs>(frame, |row| row.wing.cmp(&wing))
}

fn air(out: &mut Out, at: &str, frame: &DecodedFrame, links: &BTreeMap<u32, u32>, rules: &Rules) -> io::Result<()> {
    let turn = u64::from(frame.hour.unsigned_abs());
    let places: Vec<[i32; 2]> = rules.land.centroids.values().copied().collect();
    let mut lines = Vec::new();
    for (at, (&area, members)) in rules.areas.iter().enumerate() {
        let geometry = RegionGeometry::new(&rules.land, members);
        let reached: String = (0..12u64)
            .map(|i| {
                let from = places[(mixed(turn * 100 + at as u64 * 13 + i) % places.len() as u64) as usize];
                let range = (mixed(turn + at as u64 * 17 + i) % 100_000_000) as i64;
                if geometry.reaches(&rules.land, members, if i % 2 == 0 { Origin::State(from) } else { Origin::Host(from) }, range) { '1' } else { '0' }
            })
            .collect();
        lines.push(format!("{area} {reached} {}", rules.shares[&area].land_raw > 0));
    }
    out.lines(&format!("{at} areas"), &lines);
    lines.clear();
    let countries = Countries::read(frame);
    let sources = FrameSources::new(frame);
    match &countries {
        Ok(all) => {
            for &slot in links.values() {
                lines.push(all.detection(slot).map_or_else(|why| format!("{slot} !{why}"), |held| format!("{slot} {} {} {} {}", held.interception, held.superiority, held.home_defence, held.power_projection)));
                lines.push(format!("{} {}", number(all.value(slot, CountryModifier::Fuel)), number(all.value(slot, CountryModifier::VolunteerCapacity))));
            }
        }
        Err(why) => lines.push(format!("!{why}")),
    }
    for &raw in links.keys() {
        lines.push(air_detection::console_override(frame, raw).map_or_else(|why| format!("!{why}"), maybe));
    }
    out.lines(&format!("{at} air countries"), &lines);
    lines.clear();
    let mut missions = Vec::new();
    let equipment = rows::<tables::WingEquipment>(frame)?.rows();
    for (count, wing) in rows::<tables::AirWings>(frame)?.rows().iter().enumerate() {
        lines.push(format!("{} {}", wing.id, number(air_range::wing_range(wing, rules.range, &sources))));
        if count + 1 < 200 {
            lines.push(maybe(primary(equipment, wing.id)));
        }
        let Some(row) = mission(frame, wing.id) else { continue };
        lines.push(maybe(category(wing.mission_mask, row.last_target_province, row.definition_map_flags).map(|kind| kind as u32)));
        lines.push(match air_detection::Execution::read(row) {
            Ok(None) => "-".into(),
            Ok(Some(own)) => format!("{} {}", own.mask, own.aircraft),
            Err(why) => format!("!{why}"),
        });
        if let (Ok(all), Recorded::Value(Some(entry))) = (&countries, &row.normalization) {
            let night = air_detection::wing_night_normalization(wing, entry, bit(wing.id, 2), rules.range, all, &sources);
            let weather = air_detection::wing_weather_normalization(wing, entry, rules.range, all, &sources);
            lines.push(format!("{} {}", number(night.clone()), number(weather.clone())));
            if let (Ok(night), Ok(weather)) = (night, weather) {
                missions.push(air_detection::Mission { execution: air_detection::Execution { mask: wing.mission_mask, aircraft: wing.planes }, home: bit(wing.id, 4), night, weather });
            }
        }
        if missions.len() as u64 > mixed(wing.id) % 6 {
            let key = mixed(wing.id.wrapping_add(turn));
            let own = air_detection::derive(
                rules.detection,
                MissionModifiers { interception: 5_000, superiority: -3_000, home_defence: 20_000, power_projection: 1_000 },
                (key % 100_000) as i64,
                ((key >> 20) & 0xffff) as i64,
                ((key >> 40) & 0xffff) as i64,
                (!bit(key, 3)).then_some(-20_000),
                missions.drain(..),
            );
            lines.push(format!("{} {} {} {} {} {} {}", own.total, own.occupation, own.radar, own.aircraft, own.environmental_factor, own.night, own.weather));
        }
    }
    out.lines(&format!("{at} wings"), &lines);
    lines.clear();
    let numbers: Vec<u32> = links.keys().copied().collect();
    let pick = |key: u64| numbers[(mixed(key) % numbers.len() as u64) as usize];
    for i in 0..20u64 {
        let ours = links[&pick(turn + i)];
        let hosts = [pick(turn + i * 3 + 1), pick(turn + i * 3 + 2)];
        let list = |raws: &[u32]| raws.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
        lines.push(ordered_participants(ours, &MadeUp(&numbers), &hosts, links).map_or_else(|why| format!("!{why}"), |own| format!("{} | {}", list(&own.a), list(&own.b))));
    }
    out.lines(&format!("{at} participants"), &lines);
    Ok(())
}

fn searches(out: &mut Out, at: &str, frame: &DecodedFrame, links: &BTreeMap<u32, u32>, rules: &Rules) -> io::Result<()> {
    let Some(registry) = AirRegistrySources::read(frame).ok().flatten() else { return Ok(()) };
    let countries = MissionCountrySources::read(frame, links, &registry)?;
    let wars = Wars::read(frame, links)?;
    let families = Families::read(frame, links).ok();
    let fog_families = families.clone().and_then(|families| families.with_attaches(frame, links).ok());
    let regions = RegionStates::read(frame, &rules.areas)?;
    let scans = Scans {
        tactical: Some(TacticalTargetSources::read(frame, &wars)?),
        port: Some(PortTargetSources::read(frame, &wars)?),
        strategic: StrategicTargetSources::read(frame, &wars, &regions).ok(),
        scout: Some(ScoutTargetSources::read(frame, links, &wars, fog_families.as_ref(), &regions)?),
        naval_combat: Some(NavalCombatTargetSources::read(frame, links, &wars, families.as_ref())?),
        occupants: Some(NavalOccupantSources::read(frame, &wars, &rules.kinds)?),
        mine: Some(MineTargetSources::read(frame, links)?),
        fractions: &rules.shares,
        dlc_mask: rows::<tables::SimulationFeatures>(frame).ok().filter(|held| held.is_complete() && held.rows().len() == 1).map(|held| held.rows()[0].dlc_mask),
        mine_maximum_raw: rules.most_mines,
    };
    let mut lines = Vec::new();
    for wing in rows::<tables::AirWings>(frame)?.rows() {
        let Some(row) = mission(frame, wing.id) else { continue };
        let Some(country) = countries.resolve(wing) else {
            lines.push(format!("{} -", wing.id));
            continue;
        };
        for mask in [wing.mission_mask, 1 << (mixed(wing.id) % 17), (mixed(wing.id + 1) & 0x1_ffff) as u32] {
            let asked = AirWingRow { mission_mask: mask, ..wing.clone() };
            lines.push(format!(
                "{} {}",
                wing.id,
                match scans.admission(&asked, country, wing.mission_region.unwrap_or(0), row) {
                    TargetAdmission::Allowed => "yes".into(),
                    TargetAdmission::Blocked => "no".into(),
                    TargetAdmission::Unknown(causes) => format!("{} {}", causes.iter().map(|cause| cause.reason()).collect::<Vec<_>>().join(";"), causes.railway_gun_only()),
                }
            ));
        }
    }
    out.lines(&format!("{at} targets"), &lines);
    Ok(())
}

pub const TABLES: &[TableId] = &[
    TableId::CountryLinks, TableId::Countries, TableId::CountryAppearance, TableId::LocalPlayer, TableId::FactionMembers, TableId::WarRelations, TableId::RelationLinks, TableId::Subjects, TableId::UnitIntel,
    TableId::CountryVisibility, TableId::CountryIntel, TableId::CountryCounterInputs, TableId::ReservedCountryNaming, TableId::Provinces, TableId::Divisions, TableId::DivisionMovement, TableId::RadarCoverage,
    TableId::SimulationFeatures, TableId::StateVisibility, TableId::States, TableId::Fleets, TableId::TaskForces, TableId::StationedUnits, TableId::LandTheatres, TableId::TheatreAreas, TableId::VolunteerHosts,
    TableId::LandCombats, TableId::LandCombatDetails, TableId::LandCombatSides, TableId::LandCombatDivisions, TableId::DivisionPanelStats, TableId::DivisionStatus, TableId::NavalCombatDetails, TableId::NavalCombatTransfers,
    TableId::NavalTransferUnits, TableId::Ships, TableId::ShipModels, TableId::RailwayGunCounterInputs, TableId::LeaderPortraits, TableId::CharacterPortraits, TableId::LeaderPortraitPaths, TableId::TaskForceMapMotion,
    TableId::OrdersGroups, TableId::OrdersGroupPlans, TableId::ArmyOrderPlans, TableId::ArmyOrders, TableId::ProvinceUnitOrder, TableId::AirWings, TableId::AirMissionInputs, TableId::WingEquipment, TableId::AirBases,
    TableId::AirReferenceWitnesses, TableId::NavalBases, TableId::NavalCombats, TableId::NavalCombatShips, TableId::StateBuildings, TableId::ProvinceBuildings, TableId::NavalRegionalMines, TableId::RailCooldowns,
    TableId::RaidCountryInputs, TableId::CountryCommandPower, TableId::AceRangeInputs, TableId::AirSortieModifiers, TableId::ModifierDefinitions, TableId::LexicalTokens,
];
