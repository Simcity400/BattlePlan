use crate::{Out, facts::{maybe, told}};
use replay::campaign::recorded::{Recorded, Which};
use replay_data::rows::{TableId, tables};
use replay_frame::frame::DecodedFrame;
use std::{collections::{BTreeMap, BTreeSet}, io, path::Path, sync::Arc};
use viewer_foundation::{allegiance::{self, NativeRelations}, border_power, color_inheritance, country_index::CountryIndex, division_panel, fold_tables, movement_timing::{Etas, MovementContent}, naval_mine_feature, perspective::{Choice, Country, Sight, Vision}, resource_origins, visibility::{FogContent, Relations, template_reveal}};

pub struct Content { pub fog: FogContent, pub movement: MovementContent, pub resources: resource_origins::Content, pub templates: template_reveal::Defines, pub members: BTreeMap<u32, Vec<u32>>, pub neighbors: Result<BTreeMap<u32, Vec<u32>>, String>, pub border: Result<border_power::Defines, String> }

fn some<T: Copy>(all: impl IntoIterator<Item = T>, every: usize, hour: i32) -> Vec<T> { all.into_iter().skip(hour.rem_euclid(every as i32) as usize).step_by(every).collect() }
fn list(values: impl IntoIterator<Item = impl std::fmt::Display>) -> String { values.into_iter().map(|value| value.to_string()).collect::<Vec<_>>().join(" ") }

/// The rows of the app where ours lends columns.
fn columns(out: &mut Out, at: &str, frame: &DecodedFrame) {
    let mut lines = Vec::new();
    match frame.complete::<tables::Divisions>() { Ok(rows) => for row in rows { lines.push(format!("{} {} {} {}", row.id, row.province, row.hit_points, row.organisation)) }, Err(_) => lines.push("!".into()) }
    match frame.complete::<tables::DivisionStatus>() { Ok(rows) => for row in rows { lines.push(format!("{} {} {}", row.division, maybe(row.supply_ratio), match &row.supply_grace_remaining { replay_data::rows::Recorded::Value(own) => own.to_string(), _ => "not recorded".into() })) }, Err(_) => lines.push("!".into()) }
    match frame.complete::<tables::DivisionPanelStats>() { Ok(rows) => for row in rows { lines.push(format!("{} {} {}", row.division, maybe(row.status_maxima[0]), maybe(row.status_maxima[1]))) }, Err(_) => lines.push("!".into()) }
    match frame.complete::<tables::Ships>() { Ok(rows) => for row in rows { lines.push(format!("{} {}", row.id, row.experience)) }, Err(_) => lines.push("!".into()) }
    match frame.complete::<tables::StateResourceInputs>() { Ok(rows) => for row in rows { lines.push(format!("{} {}", row.state, maybe(row.infrastructure_level))) }, Err(_) => lines.push("!".into()) }
    out.lines(&format!("{at} columns"), &lines);
}

fn relations(out: &mut Out, at: &str, frame: &DecodedFrame, index: &CountryIndex, read: &crate::Read) {
    let links = index.links();
    let mut lines = Vec::new();
    for (raw, slot) in links { lines.push(format!("{raw} {slot}")) }
    for (slot, tag) in index.tags() { lines.push(format!("{slot} {tag} {}", maybe(index.ids().get(slot)))) }
    for (slot, tags) in index.flag_tags() { lines.push(format!("{slot} {} {}", told(tags.0.as_ref()), told(tags.1.as_ref()))) }
    lines.push(told(naval_mine_feature::enabled(frame)));
    let viewer = allegiance::perspective(frame, links).unwrap();
    lines.push(maybe(viewer));
    let slots: Vec<u32> = index.tags().keys().copied().collect();
    let ours = viewer.unwrap_or(1);
    let native = NativeRelations::read(frame, links).unwrap();
    for ours in [ours, slots[slots.len() / 2]] {
        match allegiance::war_table(frame, links, ours) { Ok(table) => for (slot, side) in table { lines.push(format!("war {slot} {}", side.index())) }, Err(why) => lines.push(format!("!{why}")) }
        match Relations::read(frame, links) { Ok(relations) => for (slot, side) in allegiance::counter_table(&relations, links, ours) { lines.push(format!("counter {slot} {}", side.index())) }, Err(why) => lines.push(format!("!{why}")) }
        for &slot in slots.iter().chain([&99_999]) { lines.push(format!("{} {}", told(native.co_belligerent(ours, slot)), told(native.co_belligerent(slot, ours)))) }
    }
    for &slot in slots.iter().chain([&99_999]) { lines.push(told(native.zero_at_war(slot))) }
    match color_inheritance::inheritance(&read.land, frame, links) {
        Err(why) => lines.push(format!("!{why}")),
        Ok(own) => {
            lines.push(format!("{}|{}|{}", list(&own.with_status), list(&own.subjects), maybe(own.absent.as_ref())));
            for (slot, why) in &own.undecided { lines.push(format!("{slot} {why}")) }
            for &slot in &slots { lines.push(told(own.source(slot))) }
        }
    }
    let countries: Vec<Country> = [Country::Recorded, Country::Tag("ger".into()), Country::Tag("none".into()), Country::Slot { slot: slots[1], tag: "X".into() }, Country::Slot { slot: 77_777, tag: String::new() }, Country::Slot { slot: 77_777, tag: "Y".into() }].into();
    for country in &countries { for recorded in [viewer, None] { lines.push(match fold_tables::resolve(recorded, index.tags(), country) { None => "nobody".into(), Some((slot, how)) => format!("{slot} {}", how_of(&how)) }) } }
    out.lines(&format!("{at} relations"), &lines);
}
fn how_of(how: &viewer_foundation::perspective::Resolution) -> String {
    use viewer_foundation::perspective::Resolution::*;
    match how { Recorded => "recorded".into(), Requested => "requested".into(), NoPlayer => "no player".into(), Absent(tag) => format!("absent {tag}") }
}

fn vision(out: &mut Out, at: &str, frame: &DecodedFrame, index: &CountryIndex, content: &Content, read: &crate::Read) {
    let slots: Vec<u32> = index.tags().keys().copied().collect();
    let turns = frame.hour.unsigned_abs() as usize;
    let mut lines = Vec::new();
    let chosen = [(Country::Recorded, true, true), (Country::Slot { slot: slots[turns % slots.len()], tag: String::new() }, true, true), (Country::Slot { slot: slots[turns / 7 % 8 % slots.len()], tag: String::new() }, true, true), (Country::Recorded, false, true), (Country::Recorded, true, false)];
    for (country, fog, known) in chosen {
        let seen = match Vision::read(frame, index.links(), index.tags(), &Choice { country, fog }, if known { Ok(&content.fog) } else { Err("fog content (topology or NIntel defines) failed to load") }) { Ok(seen) => seen, Err(why) => { lines.push(format!("!{why}")); continue } };
        lines.push(format!("{} {} {} {} {} {} {}", seen.ours(), how_of(seen.resolution()), seen.fog(), maybe(seen.undecided()), maybe(seen.visibility_gap()), seen.truncated().join(","), seen.revealed_provinces()));
        let most = read.land.definitions.keys().copied().max().unwrap();
        lines.push((0..=most).map(|province| seen.province_byte(province).map_or("-".into(), |byte| format!("{byte} "))).collect());
        lines.push((0..=most).map(|province| format!("{} ", maybe(seen.province_controller(province)))).collect());
        for &slot in slots.iter().chain([&99_999]) {
            let unknown = |value: Result<bool, viewer_foundation::perspective::SharingUnknown>| match value { Ok(value) => value.to_string(), Err(why) => format!("!{} {}", why.describe(), why.clause()) };
            let range = seen.air_count_range(slot, 37, 77, frame.hour).map_or("-".into(), |(range, known)| format!("{} {} {known}", range[0], range[1]));
            lines.push(format!("{slot} {} {} {} {range} {} {} {}", maybe(seen.air_port_level(slot)), maybe(seen.sees_air_port_detail(slot)), maybe(seen.naval_port_detail(slot)), unknown(seen.shares_vision_proven(slot)), unknown(seen.shares_vision_or_fog(slot)), unknown(seen.at_war_proven(slot))));
            lines.push(format!("{} {}", unknown(seen.sees_combat([Some(slot), Some(slots[turns / 3 % slots.len()])].into_iter(), None)), unknown(seen.turns_naval_progress([Some(slot), Some(slots[0]), None].into_iter()))));
        }
        for (countries, missing) in [(vec![None], None), (vec![Some(slots[0])], Some("a census")), (vec![], None), (vec![None, Some(seen.ours())], Some("x"))] {
            let own = seen.sees_combat(countries.iter().copied(), missing);
            lines.push(match own { Ok(value) => value.to_string(), Err(why) => format!("!{}", why.describe()) });
        }
        for province in some(1..=most, 61, frame.hour) {
            let controller = seen.province_controller(province).unwrap_or(0);
            lines.push(format!("{province} {} {} {}", maybe(seen.sees_air_base(province, controller)), maybe(seen.sees_province_object(province, false)), maybe(seen.sees_province_object(province, true))));
        }
        let sight = |sight: Sight| match sight { Sight::Full => 2, Sight::Partial => 1, Sight::None => 0 };
        if let Ok(rows) = frame.complete::<tables::Divisions>() { for row in some(rows, 5, frame.hour) {
            let owner = index.slot(row.logical_owner).unwrap_or(0);
            lines.push(format!("{} {} {}", row.id, sight(seen.sees_land(row.id, owner, row.province)), maybe(seen.land_byte_known(row.id, owner, row.province))));
        } }
        if let Ok(rows) = frame.complete::<tables::TaskForces>() { for row in some(rows, 3, frame.hour) {
            let owner = index.slot(row.logical_owner).unwrap_or(0);
            lines.push(format!("{} {} {} {}", row.id, sight(seen.sees_navy(row.id, owner)), seen.navy_byte(row.id, owner), maybe(seen.navy_byte_known(row.id, owner))));
        } }
    }
    out.lines(&format!("{at} vision"), &lines);
}

fn panel(out: &mut Out, at: &str, frame: &DecodedFrame, index: &CountryIndex, content: &Content) {
    let mut lines = Vec::new();
    let links = index.links();
    let raws: Vec<u32> = links.keys().copied().collect();
    for &raw in raws.iter().chain([&0, &999_999]) { lines.push(format!("{raw} {} {}", told(division_panel::country_identity(frame, raw)), told(division_panel::at_war(frame, links, raw)))) }
    if let Ok(rows) = frame.complete::<tables::DivisionPanelSources>() {
        let registry = replay_derive::modifier_registry::Registry::from_frame(frame);
        for row in some(rows, 97, frame.hour) {
            for key in [row.node.as_ref().and_then(|node| node.values.first()).map_or(7, |value| value.key), 5, 99_999] {
                lines.push(format!("{} {} {} {key} {}", row.kind, row.owner, row.ordinal, told(division_panel::operand(frame, row.kind, row.owner, row.ordinal, key))));
                lines.push(match &registry { Ok(registry) => told(division_panel::modifier(frame, registry, row.kind, row.owner, key)), Err(why) => format!("!{why}") });
                lines.push(match division_panel::tree(frame, row.kind, row.owner, key) { Err(why) => format!("!{why}"), Ok(nodes) => nodes.iter().map(|node| format!("{} {} {};", node.children, node.value, String::from_utf8_lossy(&node.name))).collect() });
            }
        }
        lines.push(told(division_panel::operand(frame, 9, 1, 2, 3)));
    }
    if let Ok(rows) = frame.complete::<tables::Divisions>() { for row in some(rows, 53, frame.hour) { for terrain in [1, 4] { lines.push(format!("{} {}", row.id, told(division_panel::held_bonus(frame, row.id, terrain)))) } } }
    let states = frame.complete::<tables::States>().unwrap();
    let inputs = border_power::Inputs { members: &content.members, neighbors: &content.neighbors, border: &content.border };
    for row in some(states, 19, frame.hour) {
        for (owner, controller) in [(row.owner, row.controller), (row.controller, row.owner), (raws[row.id as usize % raws.len()], row.controller), (0, row.controller)] {
            lines.push(format!("{} {}", row.id, told(division_panel::state_amount(frame, row.id, owner, controller))));
        }
        for viewer in [row.controller, raws[row.id as usize % raws.len()]] {
            let states: BTreeMap<_, _> = states.iter().map(|row| (row.id, row)).collect();
            let countries: BTreeMap<_, _> = frame.complete::<tables::Countries>().unwrap().iter().map(|row| (row.canonical_slot, row)).collect();
            lines.push(match border_power::power(&inputs, frame, viewer, links, row.id, &states, &countries) { Ok(power) => format!("{} {} {}", power[0], power[1], border_power::enemy_ratio(power)), Err(why) => format!("!{why}") });
        }
    }
    out.lines(&format!("{at} panel"), &lines);
}

fn known(out: &mut Out, at: &str, frame: &DecodedFrame, index: &CountryIndex, content: &Content) {
    let mut lines = Vec::new();
    let raws: Vec<u32> = index.links().keys().copied().collect();
    let names: BTreeMap<u64, String> = frame.complete::<tables::DivisionTemplates>().map(|rows| rows.iter().map(|row| (row.template, String::from_utf8_lossy(&row.name).into_owned())).collect()).unwrap_or_default();
    let turn = frame.hour.unsigned_abs() as usize;
    let guessed = template_reveal::Defines { army_maximum: content.templates.army_maximum, basic: -1, standard: 100_001, count: [-1, 150_000, 50_000] };
    for defines in [&content.templates, &guessed] { for (viewer, target) in (0..14).map(|at| (raws[(turn + at * 5) % raws.len()], raws[(turn / 5 + at) % raws.len()])).chain([(0, raws[1]), (raws[1], 0), (raws[0], raws[0])]) { for fog in [true, false] {
        let name = |id: u64| names.get(&id).cloned().ok_or_else(|| format!("template {id} has no name"));
        lines.push(format!("{viewer} {target} {fog}"));
        match template_reveal::entries(frame, index.links(), viewer, target, fog, defines, &name) {
            Ok(entries) => for own in entries { lines.push(format!("{} {} {} {} {}", own.source_template, own.template, own.count[0], own.count[1], own.count_known)) },
            Err(why) => lines.push(format!("!{why}")),
        }
    } } }
    out.lines(&format!("{at} templates"), &lines);
}

fn movement(out: &mut Out, at: &str, frame: &DecodedFrame, content: &Content) {
    let mut lines = Vec::new();
    let etas = Etas::read(frame, Some(&content.movement)).unwrap();
    let rows = frame.complete::<tables::DivisionMovement>().unwrap();
    for row in rows.iter().filter(|row| row.path_total != 0).chain(rows.iter().step_by(101)) {
        lines.push(format!("{} {} {}", row.division, etas.estimate(row.division).map_or_else(|why| format!("!{why}"), |(next, end)| format!("{next} {end}")), told(etas.progress(row.division))));
    }
    lines.push(format!("{} {}", told(etas.estimate(1).map(|both| both.0)), told(etas.progress(1))));
    out.lines(&format!("{at} movement"), &lines);
}

fn resources(out: &mut Out, at: &str, frame: &DecodedFrame, content: &Content) {
    let mut lines = Vec::new();
    match resource_origins::Hour::new(frame, &content.resources) {
        Err(why) => lines.push(format!("!{why}")),
        Ok(hour) => {
            for own in hour.definitions() { lines.push(format!("{} {} {} {} {}", own.index, own.token, own.name, maybe(own.icon_frame), own.name_key())) }
            for state in hour.states().chain([99_999]) {
                lines.push(match hour.icon(state) {
                    Err(why) => format!("{state} !{why}"), Ok(None) => format!("{state} none"),
                    Ok(Some(icon)) => format!("{state} {} {}", maybe(icon.flag), icon.rows.iter().map(|row| format!("{} {} {} {} {};", row.definition, row.nominal, row.delivered, maybe(row.flag), maybe(resource_origins::RowColour::of(row.delivered, row.nominal).code()))).collect::<String>()),
                });
            }
            for state in some(hour.states(), 7, frame.hour) { for definition in 0..hour.definitions().len() {
                lines.push(match hour.amounts(state, definition) {
                    Err(why) => format!("!{why}"),
                    Ok(own) => { let o = own.operands; format!("{} {} {} {} {} {} {} {} {} {} {} {} {} {} {}", own.nominal, own.delivered, o.full, o.grants, o.oil, o.infrastructure, o.route, o.local, o.cost, o.damage, o.temporary, o.efficiency, maybe(own.holder), own.damaged, told(hour.route_kind(own.origin))) }
                });
                lines.push(format!("{} {}", hour.listed(state, definition), maybe(hour.temporary(state, definition))));
            }
                lines.push(match resource_origins::state_amounts(frame, &content.resources, state) { Err(why) => format!("!{why}"), Ok(all) => all.iter().map(|(own, amount)| format!("{} {amount};", own.name)).collect() });
            }
        }
    }
    out.lines(&format!("{at} resources"), &lines);
}

pub fn hours(out: &mut Out, game: &str, user: &str, cache: &str, recording: &str, hours: &str, cost: bool) -> io::Result<()> {
    let mut costs = Vec::new();
    let clock = crate::cost::Clock::new();
    let read = crate::read(&mut Out::default(), game, user, cache, None)?;
    let (layers, land) = (&read.layers, &read.land);
    let loader = map_content::loader::Loader::new(layers);
    let defines = loader.defines()?;
    let states = crate::states(layers, &defines, land)?;
    let fog = FogContent::load(layers, land, &defines)?;
    let regions = content_reader_regions::regions::read(layers)?;
    let (terrain, _) = loader.terrain()?;
    let units = content_reader_key_names::unit_leader::sub_units(layers)?;
    let mut movement = loader.movement(&defines)?;
    movement.set_task_force_terrain(Ok(Arc::new(terrain)), &regions.regions, Ok(crate::unit_keys(&units)), Ok(Arc::new(units)));
    let members: BTreeMap<u32, Vec<u32>> = states.definitions().iter().map(|(&id, own)| (id, own.provinces.iter().copied().collect())).collect();
    let mut of = BTreeMap::new();
    for (&state, provinces) in &members { for &province in provinces { of.insert(province, state); } }
    let neighbors = members.iter().map(|(&state, provinces)| (state, provinces.iter().filter_map(|province| fog.topology.neighbors.get(province)).flatten().filter_map(|next| of.get(next).copied()).collect::<BTreeSet<u32>>().into_iter().collect())).collect();
    let content = Content { resources: resource_origins::Content::load(layers, &defines)?, templates: template_reveal::Defines::load(&defines)?, border: border_power::Defines::load(&defines).map_err(|why| why.to_string()), neighbors: Ok(neighbors), members, fog, movement };
    let recorded = Recorded::open_as(Path::new(recording), Which::Newest)?;
    for line in std::fs::read_to_string(hours)?.lines().filter(|line| !line.trim().is_empty()) {
        let (run, hour) = line.split_once(' ').unwrap();
        let (run, hour): (u32, i32) = (run.parse().unwrap(), hour.trim().parse().unwrap());
        let span = *recorded.index.iter().find(|span| span.run.0 == run && span.first_hour <= hour && hour <= span.last_hour).unwrap();
        let frame = recorded.frame(&span, hour, TABLES)?;
        let at = format!("{run} {hour}");
        let index = match CountryIndex::read(&frame) { Ok(index) => index, Err(why) => { out.lines(&format!("{at} refused"), &[why.to_string()]); continue } };
        if cost { crate::cost::hour(&mut costs, &at, &frame, &index, &content, land); continue }
        columns(out, &at, &frame);
        relations(out, &at, &frame, &index, &read);
        vision(out, &at, &frame, &index, &content, &read);
        panel(out, &at, &frame, &index, &content);
        known(out, &at, &frame, &index, &content);
        movement_told(out, &at, &frame, &content);
        resources(out, &at, &frame, &content);
        let mut frame = frame;
        made_up(&mut frame);
        panel(out, &format!("{at} made-up"), &frame, &index, &content);
    }
    if cost { costs.push(clock.line()); out.lines("cost", &costs) }
    Ok(())
}
fn change<T: replay_data::rows::TableSchema>(frame: &mut DecodedFrame, table: impl FnOnce(Vec<T::Row>) -> replay_data::rows::TableRows, edit: impl Fn(&mut T::Row)) where T::Row: Clone {
    let Ok(rows) = frame.complete::<T>() else { return };
    let mut rows = rows.to_vec();
    rows.iter_mut().for_each(edit);
    frame.tables[T::ID.index()] = replay_frame::frame::TableView::Complete(table(rows)).into();
}
fn made_up(frame: &mut DecodedFrame) {
    use engine_executable::modifier_keys as keys;
    use replay_data::rows::{Recorded::Value, TableRows};
    change::<tables::Countries>(frame, TableRows::Countries, |row| row.border_land_doctrine_level = Value(Some((row.canonical_slot % 5) as i32 - 1)));
    change::<tables::StateFlags>(frame, TableRows::StateFlags, |row| row.border_conflict_active = Value(u8::from(row.state % 3 == 0)));
    change::<tables::DivisionStatus>(frame, TableRows::DivisionStatus, |row| row.border_combat_stats = Value(Some([(row.division % 7) as i64 * 100_000, (row.division % 11) as i64 * 30_000, 70_000])));
    change::<tables::DivisionPanelSources>(frame, TableRows::DivisionPanelSources, |row| if row.kind == 4 && let row = Arc::make_mut(row) && let Some(node) = &mut row.node {
        let mut all = [keys::ATTRITION, keys::ATTRITION_FOR_CONTROLLER, keys::ENEMY_ATTRITION];
        all.sort();
        let mut value = node.values.first().cloned();
        if let Some(value) = &mut value { node.values = all.iter().map(|&key| { value.key = key; value.raw = i64::from(key) * 1000 + (row.owner % 977) as i64; value.clone() }).collect::<Vec<_>>().into() }
    });
}
fn movement_told(out: &mut Out, at: &str, frame: &DecodedFrame, content: &Content) { movement(out, at, frame, content) }

const TABLES: &[TableId] = &[
    TableId::ArmyIconInputs, TableId::Autonomy, TableId::Clock, TableId::CoreSupplyAccess, TableId::Countries, TableId::CountryAppearance, TableId::CountryBuildingResources, TableId::CountryCounterInputs,
    TableId::CountryIntel, TableId::CountryLinks, TableId::CountryOilFactors, TableId::CountryUnitSpeedEntries, TableId::CountryVisibility, TableId::CountryWars, TableId::DivisionMovement, TableId::DivisionPanelSources,
    TableId::DivisionPanelStats, TableId::DivisionStatus, TableId::DivisionTemplateIcons, TableId::DivisionTemplates, TableId::DivisionTransportSpeeds, TableId::Divisions, TableId::FactionMembers, TableId::Fleets,
    TableId::LandTheatres, TableId::LexicalTokens, TableId::LocalPlayer, TableId::ModifierDefinitions, TableId::MovementStateTerms, TableId::OrdersGroupCounterInputs, TableId::OrdersGroups, TableId::ProvinceUnitOrder,
    TableId::Provinces, TableId::RadarCoverage, TableId::RaidAirScores, TableId::RailCooldowns, TableId::RailEdges, TableId::RelationLinks, TableId::ReservedCountryNaming, TableId::ResourceDefinitions,
    TableId::ResourceOrigins, TableId::ResourceRights, TableId::RiverRelations, TableId::Ships, TableId::SimulationFeatures, TableId::SliceReads, TableId::StateBaseResources, TableId::StateBuildings, TableId::StateFlags,
    TableId::StateResourceInputs, TableId::StateResources, TableId::StateTemporaryResources, TableId::StateVisibility, TableId::States, TableId::StationedUnits, TableId::Subjects, TableId::TaskForces,
    TableId::TheatreAreas, TableId::TradeRoutes, TableId::UnitIntel, TableId::UnitLeaders, TableId::VolunteerHosts, TableId::WarOwnedRelations, TableId::WarRelations, TableId::WeatherProvinces,
    TableId::WeatherRegions,
];
