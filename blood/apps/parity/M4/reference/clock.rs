use super::*;
use replay::campaign::recorded::Recorded as Campaign;
use std::{collections::BTreeMap, hint::black_box, path::Path, sync::Arc, time::Instant};
use viewer_layer_core::{
    engagements::{Engagements, Index},
    layers::{Draw, SightInputs, Stage, View},
    playhead_host::{MapSide, OrdersPolicy, PlaybackProducts, combat::Asking, feed::ReaderClock, MapClock},
    vision::{self, Vision as SightLayer},
};
use viewer_playback::{map_open::reading_of, on_reader::OnReader};

#[derive(Default)]
pub struct Clock(BTreeMap<&'static str, [u64; 4]>);

impl Clock {
    fn spent(&mut self, name: &'static str, first: u64, again: u64, sum: u64) {
        let held = self.0.entry(name).or_default();
        *held = [held[0] + 1, held[1] + first, held[2] + again, held[3].wrapping_add(sum)];
    }

    pub fn time(&mut self, name: &'static str, mut work: impl FnMut() -> u64) {
        let begun = Instant::now();
        let sum = black_box(work());
        let first = begun.elapsed().as_nanos() as u64;
        let mut again = u64::MAX;
        for _ in 0..3 {
            let begun = Instant::now();
            black_box(work());
            again = again.min(begun.elapsed().as_nanos() as u64);
        }
        self.spent(name, first, again, sum);
    }

    pub fn tell(&self, text: &mut String) {
        for (name, [hours, first, again, sum]) in &self.0 {
            text.push_str(&format!("{name} {hours} {first} {again} {sum}\n"));
        }
    }
}

fn plus(sum: &mut u64, value: u64) {
    *sum = sum.wrapping_add(value);
}

pub fn units(clock: &mut Clock, frame: &DecodedFrame, content: &sight::Content, rules: &Rules) -> io::Result<()> {
    let Ok(index) = CountryIndex::read(frame) else { return Ok(()) };
    let links = index.links();
    let vision = Vision::read(frame, links, index.tags(), &Choice { country: Country::Recorded, fog: true }, Ok(&content.fog))?;
    let divisions = rows::<tables::Divisions>(frame)?.rows();
    let forces = rows::<tables::TaskForces>(frame)?.rows();
    clock.time("orders: index and all divisions", || {
        let (orders, places) = (OrdersIndex::read(frame).unwrap(), RecordedOrder::read(frame).unwrap());
        let mut sum = 0;
        for row in divisions {
            let branch = parent_branch(row.id, row.orders_group, &orders);
            plus(&mut sum, branch.map_or(3, u64::from));
            plus(&mut sum, area_defence(row.id, row.orders_group, &orders).map_or(3, u64::from));
            plus(&mut sum, orders.root_order_type(row.id, row.orders_group).flatten().map_or(99, |own| own as u64));
            if let Ok(Some(own)) = orders.marker(row.orders_group, branch) {
                plus(&mut sum, u64::from(own[0].to_bits()) + u64::from(own[3].to_bits()));
            }
            plus(&mut sum, places.as_ref().and_then(|places| places.mixed(row.id, row.province)).map_or(9_999, u64::from));
        }
        for row in forces {
            plus(&mut sum, places.as_ref().and_then(|places| places.naval(row.id, row.province)).map_or(9_999, u64::from));
        }
        sum
    });
    let moving = rows::<tables::DivisionMovement>(frame)?.rows();
    clock.time("signs: a window with all divisions", || {
        let actions = Actions::read(frame, &DestinationHostility::read(frame, links).unwrap(), None).unwrap();
        moving.iter().map(|row| actions.get(row.division).map_or(77, u64::from)).fold(0, u64::wrapping_add)
    });
    let every = rows::<tables::LandCombats>(frame)?.rows();
    for (name, battles) in [("battles: the window of one battle", every.get(every.len() / 2..(every.len() / 2 + 1).min(every.len())).unwrap_or_default()), ("battles: all battles", every)] {
        clock.time(name, || {
        let mut sum = 0;
        let (progresses, conditions) = (Progresses::read(frame).unwrap(), conditions(frame).unwrap());
        let fighting = rows::<tables::LandCombatDivisions>(frame).unwrap().rows();
        for battle in battles {
            plus(&mut sum, progresses.attacker(battle.id).map_or(999, |own| own as u64));
            let members = combat_rows(fighting, battle.id);
            let values = member_values(frame, members).unwrap();
            if let Some(detail) = found::<tables::LandCombatDetails>(frame, |row: &LandCombatDetailsRow| row.combat.cmp(&battle.id))
                && let Ok(own) = side_scores(detail, land_combat_members(members, &values), &conditions, [&battle.attackers, &battle.defenders], rules.score)
            {
                plus(&mut sum, (own[0] as u64).wrapping_add(own[1] as u64));
            }
            if let Some(sides) = found::<tables::LandCombatSides>(frame, |row| row.combat.cmp(&battle.id)) {
                plus(&mut sum, defending(sides, &vision, &|raw| links.get(&raw).copied()).map_or(7, u64::from));
            }
        }
        sum
        });
    }
    ships_of(clock, frame);
    made_up_signs(clock, frame.hour, rules);
    ways_of(clock, frame, rules)?;
    planes(clock, frame, links, rules)
}

fn ships_of(clock: &mut Clock, frame: &DecodedFrame) {
    let mut forces: BTreeMap<u64, Vec<(&ShipRow, &ShipModelRow)>> = BTreeMap::new();
    for ship in rows::<tables::Ships>(frame).map(|held| held.rows()).unwrap_or_default() {
        if let Some(model) = found::<tables::ShipModels>(frame, |row| row.ship.cmp(&ship.id)) {
            forces.entry(ship.task_force).or_default().push((ship, model));
        }
    }
    let base = |air: u64| (mixed(air) % 11 != 0).then(|| CarrierBase { access: (mixed(air) >> 4) & 7 != 0, kind: ((mixed(air) >> 7) & 1) as i32, stationed: trit(air, 9) });
    clock.time("ships: bars, hulls and carriers of all forces", || {
        let mut sum = 0;
        for known in forces.values() {
            let counted = || known.iter().filter_map(|(ship, model)| Some((*ship, model.counter.as_ref()?)));
            plus(&mut sum, counter_inputs::strength_ratio(counted().map(|(ship, counter)| (ship.strength, counter.maximum_strength))) as u64);
            plus(&mut sum, counter_inputs::organisation_ratio(counted().map(|(ship, counter)| (ship.organisation, counter.maximum_organisation))) as u64);
            plus(&mut sum, match hull_icon(known.iter().map(|(ship, model)| Hull { strength: ship.strength, model }), Err("not read")) {
                HullIcon::Resolved(own) => own.map_or(1, |sprite| sprite.len() as u64),
                HullIcon::Ambiguous => 1_000,
                HullIcon::Unrecorded => 2_000,
            });
            let roster: Vec<&ShipModelRow> = known.iter().map(|(_, model)| *model).collect();
            let carrier = task_force_carrier(&roster, &base);
            plus(&mut sum, carrier.iter().map(|sign| 1u64 << sign).sum());
            plus(&mut sum, counter_carrier(&[carrier]).iter().map(|sign| 1u64 << sign).sum());
        }
        sum
    });
}

fn made_up_signs(clock: &mut Clock, hour: i32, rules: &Rules) {
    let seed = i64::from(hour) as u64;
    let members: Vec<Member> = (0..600u64)
        .map(|i| {
            let key = mixed(seed.wrapping_mul(1_000).wrapping_add(i));
            let ratio = (mixed(key.wrapping_add(1)) % 120_000) as i64;
            Member {
                supply_ratio: if key % 5 == 0 { SupplyRatio::Missing } else { SupplyRatio::Exact(ratio) },
                naval_transfer: trit(key, 5),
                entrenchment: if bit(key, 7) { 0 } else { ((key >> 9) & 7) as i64 },
                entrenchment_cap: ((key >> 12) & 7) as i64,
                attrition: (key >> 15) & 15 == 0,
                exercising: if (key >> 20) & 3 == 0 { trit(key, 21) } else { Some(false) },
                grouped: bit(key, 23),
                own: bit(key, 24),
                has_order: trit(key, 25),
                invalid_orders: ((key >> 27) & 1) as u8,
            }
        })
        .collect();
    clock.time("signs of 200 made-up stacks", || {
        let mut sum = 0;
        for stack in members.chunks(3) {
            let own = glyphs(stack, Some(rules.supply));
            plus(&mut sum, match own.supply {
                SupplyFrame::Hidden => 100,
                SupplyFrame::Frame(frame) => u64::from(frame),
                SupplyFrame::Uncertain => 200,
            });
            plus(&mut sum, u64::from(own.attrition));
        }
        sum
    });
}

fn ways_of(clock: &mut Clock, frame: &DecodedFrame, rules: &Rules) -> io::Result<()> {
    let map = &rules.movement.map;
    let world = RouteWorld { map, heights: HeightField { width: rules.land.width as u32, height: rules.land.height as u32, values: &rules.heights }, width: rules.land.width as f32 };
    let (standing, place) = (|id: u32| rules.place(id, 0), |id: u32, kind: u32| rules.place(id, kind));
    let moving: Vec<_> = rows::<tables::DivisionMovement>(frame)?.rows().iter().filter_map(|row| Some((row, found::<tables::Divisions>(frame, |own: &DivisionRow| own.id.cmp(&row.division))?.province))).collect();
    let (memo, etas) = (counter_move::RouteMemo::default(), viewer_foundation::movement_timing::Etas::default());
    clock.time("ways: the routes of an hour", || {
        let routes = counter_move::DivisionRoutes::read_kept(frame, &etas, Some(map), &standing, &memo).unwrap();
        routes.unresolved as u64
    });
    clock.time("ways: where all divisions stand", || {
        let mut sum = 0;
        for &(row, province) in &moving {
            let route = UnitRoute::division(row);
            let placed = route.place(province, Some(map), &standing);
            plus(&mut sum, u64::from(placed.stack_kind));
            if let Some(shown) = DivisionRoute::of_placement(&route, row.retreat != 0, None, placed).position(province, Some(&world), &place) {
                plus(&mut sum, u64::from(shown.standing[0].to_bits()));
                if let Some(motion) = &shown.motion {
                    let (at, heading) = motion.position_heading();
                    plus(&mut sum, u64::from(at[0].to_bits()) + u64::from(heading.to_bits()));
                }
            }
        }
        sum
    });
    clock.time("ways: the arrows of all divisions", || {
        let mut sum = 0;
        for &(row, province) in &moving {
            let route = UnitRoute::division(row);
            if route.display_path().is_empty() {
                continue;
            }
            let own = route_controls(province, route.display_path(), &standing, &world);
            plus(&mut sum, own.controls.len() as u64 + u64::from(own.total_arc.to_bits()));
        }
        sum
    });
    let sailing: Vec<_> = rows::<tables::TaskForceMapMotion>(frame).map(|held| held.rows()).unwrap_or_default().iter().filter_map(|row| Some((row, found::<tables::TaskForces>(frame, |own: &TaskForceRow| own.id.cmp(&row.task_force))?.province))).collect();
    clock.time("ways: where all task forces stand", || {
        let mut sum = 0;
        for &(row, province) in &sailing {
            let shown = visual_of(province, &UnitRoute::task_force(row), Some(&rules.movement), Some(&world), &place, &|id| rules.land.land.contains(&id), &|id, kind| 1.0 + (id % 5) as f32 + kind as f32);
            if let Ok(shown) = shown {
                plus(&mut sum, u64::from(shown.kind) + u64::from(shown.position.standing[0].to_bits()));
            }
        }
        sum
    });
    Ok(())
}

fn planes(clock: &mut Clock, frame: &DecodedFrame, links: &BTreeMap<u32, u32>, rules: &Rules) -> io::Result<()> {
    let wings = rows::<tables::AirWings>(frame)?.rows();
    clock.time("air: how far all wings reach", || {
        let sources = FrameSources::new(frame);
        wings.iter().map(|wing| air_range::wing_range(wing, rules.range, &sources).map_or(1, |own| own as u64)).fold(0, u64::wrapping_add)
    });
    clock.time("air: night and weather of all wings", || {
        let (Ok(all), sources) = (Countries::read(frame), FrameSources::new(frame)) else { return 0 };
        let mut sum = 0;
        for wing in wings {
            let Some(row) = mission(frame, wing.id) else { continue };
            let Recorded::Value(Some(entry)) = &row.normalization else { continue };
            plus(&mut sum, air_detection::wing_night_normalization(wing, entry, bit(wing.id, 2), rules.range, &all, &sources).map_or(1, |own| own as u64));
            plus(&mut sum, air_detection::wing_weather_normalization(wing, entry, rules.range, &all, &sources).map_or(1, |own| own as u64));
        }
        sum
    });
    let places: Vec<[i32; 2]> = rules.land.centroids.values().copied().collect();
    clock.time("air: 12 bases against every region", || {
        let mut sum = 0;
        for (at, members) in rules.areas.values().enumerate() {
            let geometry = RegionGeometry::new(&rules.land, members);
            for i in 0..12u64 {
                let from = places[(mixed(at as u64 * 13 + i) % places.len() as u64) as usize];
                plus(&mut sum, u64::from(geometry.reaches(&rules.land, members, if i % 2 == 0 { Origin::State(from) } else { Origin::Host(from) }, (mixed(at as u64 * 17 + i) % 100_000_000) as i64)));
            }
        }
        sum
    });
    let Some(registry) = AirRegistrySources::read(frame).ok().flatten() else { return Ok(()) };
    let countries = MissionCountrySources::read(frame, links, &registry)?;
    let asked: Vec<_> = wings.iter().filter_map(|wing| Some((wing, mission(frame, wing.id)?, countries.resolve(wing)?))).collect();
    clock.time("air: whether all wings find a target", || {
        let wars = Wars::read(frame, links).unwrap();
        let families = Families::read(frame, links).ok();
        let fog_families = families.clone().and_then(|families| families.with_attaches(frame, links).ok());
        let regions = RegionStates::read(frame, &rules.areas).unwrap();
        let scans = Scans {
            tactical: TacticalTargetSources::read(frame, &wars).ok(),
            port: PortTargetSources::read(frame, &wars).ok(),
            strategic: StrategicTargetSources::read(frame, &wars, &regions).ok(),
            scout: ScoutTargetSources::read(frame, links, &wars, fog_families.as_ref(), &regions).ok(),
            naval_combat: NavalCombatTargetSources::read(frame, links, &wars, families.as_ref()).ok(),
            occupants: NavalOccupantSources::read(frame, &wars, &rules.kinds).ok(),
            mine: MineTargetSources::read(frame, links).ok(),
            fractions: &rules.shares,
            dlc_mask: rows::<tables::SimulationFeatures>(frame).ok().filter(|held| held.is_complete() && held.rows().len() == 1).map(|held| held.rows()[0].dlc_mask),
            mine_maximum_raw: rules.most_mines,
        };
        let mut sum = 0;
        for (wing, row, country) in &asked {
            plus(&mut sum, match scans.admission(wing, *country, wing.mission_region.unwrap_or(0), row) {
                TargetAdmission::Allowed => 1,
                TargetAdmission::Blocked => 2,
                TargetAdmission::Unknown(_) => 3,
            });
        }
        sum
    });
    Ok(())
}

pub struct Bare;

impl Stage for Bare {
    type Scene = ();
    type Content = ();
}

#[derive(Clone)]
pub struct NoFight;

impl Asking for NoFight {
    type Key = ();
    type Made = ();
    fn key(&self) {}
    fn read(&self, _: replay_data::BranchId, _: i32, _: u64, _: Arc<DecodedFrame>, _: Option<Arc<viewer_engagements::engagement_history::History>>) {}
}

impl PlaybackProducts for Bare {
    type Combat = NoFight;
    type OverlayAsk = ();
    type OverlayMade = ();

    fn sight(_: &()) -> SightInputs<'_> {
        unreachable!("no content is handed over")
    }

    fn overlay_viewer(_: &()) -> u32 {
        0
    }
}

pub fn side(clock: &mut Clock, recording: &str, hours: &[(u32, i32)], files: &Files) -> io::Result<()> {
    let campaign = Arc::new(Campaign::open_newest(Path::new(recording))?);
    let on = OnReader::from_campaign(campaign, None)?;
    let branch = on.main();
    let fog = viewer_foundation::visibility::FogContent::load(&files.layers, &files.land, &files.defines).map_err(|why| why.to_string());
    let history = Arc::new(viewer_engagements::engagement_history::History::recorded());
    let layers: Vec<Box<dyn Draw<Bare>>> =
        vec![Box::new(SightLayer::new(Arc::new(vision::Content::new(fog)))), Box::new(Engagements::new(Index { history: Arc::clone(&history), branch }, None).reading_vision())];
    let tables = reading_of(&on, branch)?.tables();
    let (first, last) = on.range(branch).ok_or_else(|| io::Error::other("no hour"))?;
    let hours: Vec<i32> = hours.iter().map(|&(_, hour)| hour).filter(|hour| (first..=last).contains(hour)).collect();
    let Some(&start) = hours.first() else { return Ok(()) };
    let time = Arc::new(ReaderClock::new(first, last, start));
    let mut side: MapSide<Bare> = MapSide::on_reader(Arc::clone(&time), tables, branch, history, layers, View { fog: true, ..View::default() }, OrdersPolicy::default())?;
    time.follow(f64::from(start), false, 0.0, Instant::now(), true);
    reach(&mut side, start)?;
    let mut before = start;
    let mut laps: [[Vec<(u64, u64)>; 2]; 2] = Default::default();
    for &hour in &hours {
        let far = (hour - before).abs() > 24;
        if far {
            time.follow(f64::from(hour), false, 0.0, Instant::now(), true);
        } else {
            time.follow(f64::from(hour), false, 0.0, Instant::now(), false);
        }
        let [sight, fights] = reach(&mut side, hour)?;
        before = hour;
        let seen = side.layer_parts().registered::<SightLayer>().and_then(SightLayer::vision);
        let sum = seen.map_or(0, |seen| seen.revealed_provinces() as u64);
        laps[0][usize::from(far)].push((sight, sum));
        laps[1][usize::from(far)].push((fights, 0));
    }
    for (names, laps) in [["vision a step on", "vision after a far jump"], ["engagements a step on", "engagements after a far jump"]].iter().zip(&mut laps) {
        for (name, steps) in names.iter().zip(laps) {
            steps.sort_unstable();
            let middle = steps.get(steps.len() / 2).map_or(0, |step| step.0);
            for &(took, sum) in steps.iter() {
                clock.spent(name, took, middle, sum);
            }
        }
    }
    Ok(())
}

fn reach(side: &mut MapSide<Bare>, hour: i32) -> io::Result<[u64; 2]> {
    let folded = |side: &MapSide<Bare>| side.layer_parts().registered::<SightLayer>().map_or(0, |vision| vision.worker().0 * 1_000);
    let (before, waited) = (folded(side), vision::waited());
    let mut spent = [0; 2];
    let until = Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let frame = side.frame_still(hour)?;
        for (at, spent) in spent.iter_mut().enumerate() {
            *spent += frame.layers[at].apply_ns + frame.layers[at].settle_ns + frame.swapped.as_ref().map_or(0, |swapped| swapped[at]);
        }
        if side.applied() == Some(hour) && !side.composing() && side.exact_for_request(hour) {
            break;
        }
        if Instant::now() > until {
            return Err(io::Error::other(format!("hour {hour} was not reached: {:?}", side.waits())));
        }
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
    spent[0] = (spent[0] + folded(side).saturating_sub(before)).saturating_sub(vision::waited() - waited);
    Ok(spent)
}
