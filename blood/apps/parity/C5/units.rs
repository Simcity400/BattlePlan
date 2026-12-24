//! Where armies may go: over the real map and over a damaged one, in worlds whose facts come from a formula that
//! `moves.blood` has as well. A fact may be unknown.
use super::{Random, one_line, option};
use content_reader_key_names::key_name_products::key_names_source;
use content_reader_layers::ResolvedLayers;
use content_reader_map::{adjacency_rules::{self, AdjacencyRule}, province_geometry::ProvinceGeometry, province_graph::{Crossing, ProvinceGraph}};
use content_reader_naval_path::naval_path;
use content_reader_parser::parser::{Item, Kind, Operator, Value};
use content_reader_unit_path::unit_path::{
    self, AreaNode, Army, ArmyCombat, CommonClass, CommonCombat, CommonMoveText, CommonMoveWorld, CommonUnit, CounterClass, CounterRequest, Country, Fact, MoveGraph, MoveWorld, Mover,
    NativeArmyOccupant, Occupant, StraitFleet, order_cursor::{CursorFacts, CursorRequest, FirstSelected}, selected_transport::{self, Admission, AdmissionInputs, MessageInputs, Reason, Transfer, Unit},
};
use std::{collections::{BTreeMap, BTreeSet}, fmt::Write as _, fs, path::Path};

// --- the map as a list of lines ---------------------------------------------------------------------------------

fn write_graph(graph: &ProvinceGraph, geometry: &ProvinceGeometry, members: &BTreeMap<u32, Vec<u32>>, sea: &BTreeSet<u32>, out: &Path) {
    let mut text = String::new();
    writeln!(text, "size {} {}", geometry.width, geometry.height).unwrap();
    for (id, [x, y]) in &geometry.centroids { writeln!(text, "at {id} {x} {y} {}", geometry.kind_flags(*id).unwrap()).unwrap(); }
    for (from, edges) in &graph.edges { writeln!(text, "edges {from}{}", edges.iter().map(|(to, far)| format!(" {to}:{}", option(*far, |far| far.to_string()))).collect::<String>()).unwrap(); }
    for ((a, b), why) in &graph.unavailable { writeln!(text, "unavailable {a} {b} {why}").unwrap(); }
    for rule in &graph.rules {
        let provinces: Vec<String> = rule.required_provinces.iter().map(ToString::to_string).collect();
        writeln!(text, "rule {} {} {} {} {} {} {} {} {} {} {}", rule.name, rule.permissions[0], rule.permissions[1], rule.permissions[2], rule.permissions[3], rule.is_disabled.len(), rule.is_enemy.len(), rule.is_friend.len(), rule.is_neutral.len(), if provinces.is_empty() { "-".into() } else { provinces.join(",") }, option(rule.unsupported.clone(), |why| why)).unwrap();
    }
    for ((a, b), crossing) in &graph.crossings { writeln!(text, "crossing {a} {b} {} {} {}", crossing.kind, crossing.through, option(crossing.rule.clone(), |rule| rule)).unwrap(); }
    for (zone, provinces) in members { writeln!(text, "zone {zone} {} {}", u8::from(sea.contains(zone)), provinces.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")).unwrap(); }
    fs::write(out, text).unwrap();
}
struct Map { graph: ProvinceGraph, geometry: ProvinceGeometry, members: BTreeMap<u32, Vec<u32>>, sea: BTreeSet<u32> }
fn triggers(count: usize) -> Vec<Item> { (0..count).map(|_| Item { key: Some(b"a".to_vec()), key_quoted: false, operator: Operator::Equals, value: Value::Scalar(b"b".to_vec()), kind: Kind::Bare }).collect() }
fn read_graph(path: &Path) -> Map {
    let mut map = Map { graph: ProvinceGraph::default(), geometry: ProvinceGeometry::default(), members: BTreeMap::new(), sea: BTreeSet::new() };
    // A rule can't be made outside its crate, only changed.
    let a_rule = adjacency_rules::parse(b"adjacency_rule = { name = \"X\" required_provinces = { 1 } }").unwrap().remove(0);
    for line in fs::read_to_string(path).unwrap().lines() {
        let word: Vec<&str> = line.split(' ').collect();
        let number = |at: usize| word[at].parse::<i64>().unwrap();
        let rest = |from: usize| word[from..].join(" ");
        let maybe = |text: String| (text != "-").then_some(text);
        match word[0] {
            "size" => (map.geometry.width, map.geometry.height) = (number(1) as i32, number(2) as i32),
            "at" => {
                let id = number(1) as u32;
                map.geometry.centroids.insert(id, [number(2) as i32, number(3) as i32]);
                if number(4) & 1 != 0 { map.geometry.land.insert(id); }
                if number(4) & 2 != 0 { map.geometry.lake.insert(id); }
            }
            "edges" => { map.graph.edges.insert(number(1) as u32, word[2..].iter().map(|edge| { let (to, far) = edge.split_once(':').unwrap(); (to.parse().unwrap(), far.parse().ok()) }).collect()); }
            "unavailable" => { map.graph.unavailable.insert((number(1) as u32, number(2) as u32), rest(3)); }
            "rule" => {
                let mut rule = a_rule.clone();
                rule.name = word[1].into();
                rule.permissions = [number(2) as u8, number(3) as u8, number(4) as u8, number(5) as u8];
                (rule.is_disabled, rule.is_enemy, rule.is_friend, rule.is_neutral) = (triggers(number(6) as usize), triggers(number(7) as usize), triggers(number(8) as usize), triggers(number(9) as usize));
                rule.required_provinces = if word[10] == "-" { vec![] } else { word[10].split(',').map(|id| id.parse().unwrap()).collect() };
                rule.unsupported = maybe(rest(11));
                map.graph.rules.push(rule);
            }
            "crossing" => { map.graph.crossings.insert((number(1) as u32, number(2) as u32), Crossing { kind: number(3) as u8, through: number(4) as i32, rule: maybe(rest(5)) }); }
            _ => {
                if number(2) != 0 { map.sea.insert(number(1) as u32); }
                map.members.insert(number(1) as u32, word[3].split(',').filter(|id| !id.is_empty()).map(|id| id.parse().unwrap()).collect());
            }
        }
    }
    map
}

pub fn inputs(work: &Path, layers: &ResolvedLayers, name: &str) {
    let source = key_names_source(content_reader_defines::defines::read);
    let (mut graph, mut geometry) = ProvinceGraph::read(layers, &source).unwrap();
    let regions = content_reader_regions::regions::read(layers).unwrap();
    let members: BTreeMap<u32, Vec<u32>> = regions.regions.iter().map(|(id, region)| (*id, region.provinces.clone())).collect();
    let sea: BTreeSet<u32> = members.iter().filter(|(_, provinces)| provinces.iter().any(|id| geometry.kind_flags(*id) == Some(0))).map(|(id, _)| *id).collect();
    write_graph(&graph, &geometry, &members, &sea, &work.join(format!("map-{name}.txt")));
    // The same map with things missing, doubled and wrong.
    let mut random = Random(0x0bad_cafe_1234_5678);
    let ids: Vec<u32> = geometry.centroids.keys().copied().collect();
    let any = |random: &mut Random| ids[random.below(ids.len())];
    for _ in 0..60 { let id = any(&mut random); graph.edges.remove(&id); }
    for _ in 0..40 { let id = any(&mut random); geometry.centroids.remove(&id); }
    for id in ids.iter().copied() {
        let Some(edges) = graph.edges.get_mut(&id) else { continue };
        for edge in edges.iter_mut() {
            match random.below(120) {
                0 => { edge.1 = None; if random.below(2) == 0 { graph.unavailable.insert((id.min(edge.0), id.max(edge.0)), format!("terrain of {id}")); } }
                1 => edge.1 = Some(0),
                2 => edge.1 = Some(-7),
                3 => edge.1 = Some(i64::MAX / 2),
                _ => {}
            }
        }
        if random.below(200) == 0 { let (again, other) = (edges[random.below(edges.len())], any(&mut random)); edges.push(again); edges.push((other, Some(5_000_000))); }
    }
    let names: Vec<String> = graph.rules.iter().map(|rule| rule.name.clone()).collect();
    let pairs: Vec<(u32, u32)> = graph.edges.iter().flat_map(|(from, edges)| edges.iter().map(|edge| (*from, edge.0))).collect();
    for _ in 0..1_500 {
        let (a, b) = pairs[random.below(pairs.len())];
        let crossing = Crossing { kind: [0, 1, 1, 1, 2, 3, 4][random.below(7)], through: [0, -5, 99_999, any(&mut random) as i32, any(&mut random) as i32][random.below(5)], rule: match random.below(4) { 0 => Some("NO_SUCH_RULE".into()), 1 | 2 if !names.is_empty() => Some(names[random.below(names.len())].clone()), _ => None } };
        graph.crossings.insert((a, b), crossing.clone());
        if random.below(4) > 0 { graph.crossings.insert((b, a), crossing); }
    }
    for (at, rule) in graph.rules.iter_mut().enumerate() { if at % 5 == 4 { rule.unsupported = Some("a trigger of another kind".into()); } }
    write_graph(&graph, &geometry, &members, &sea, &work.join(format!("map-{name}-odd.txt")));
}

// --- a made-up hour -----------------------------------------------------------------------------------------------

/// A number for the fact `kind` of `a` and `b`; `moves.blood` has the same formula.
pub fn mixed(seed: u64, kind: u64, a: u64, b: u64) -> u64 {
    let mut x = seed ^ kind.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ a.wrapping_mul(0xbf58_476d_1ce4_e5b9) ^ b.wrapping_mul(0x94d0_49bb_1331_11eb);
    x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ x >> 31
}
struct World<'a> {
    seed: u64,
    countries: u32,
    /// One fact of so many is unknown; 0 for none.
    unknown: u64,
    port: &'a BTreeMap<u32, u32>,
    units: Vec<u64>,
    last_path: std::cell::Cell<u32>,
}
impl World<'_> {
    fn fact(&self, name: &str, kind: u64, a: u64, b: u64) -> Fact<u64> {
        if self.unknown != 0 && mixed(self.seed ^ 77, kind, a, b) % self.unknown == 0 { return Err(format!("{name} {a} {b} is unknown")); }
        Ok(mixed(self.seed, kind, a, b))
    }
    /// True for `of` in 64.
    fn chance(&self, name: &str, kind: u64, a: u64, b: u64, of: u64) -> Fact<bool> { Ok(self.fact(name, kind, a, b)? % 64 < of) }
    fn country(&self, from: u64) -> u32 { 1 + (from % u64::from(self.countries)) as u32 }
}
impl MoveWorld for World<'_> {
    fn path_friendly(&self, owner: Country, target: Country) -> Fact<bool> { self.chance("friendly", 1, owner.into(), target.into(), 32) }
    fn at_war(&self, a: Country, b: Country) -> Fact<bool> { Ok(a != b && self.chance("war", 2, a.min(b).into(), a.max(b).into(), 8)?) }
    fn military_access(&self, a: Country, b: Country) -> Fact<bool> { self.chance("access", 3, a.into(), b.into(), 40) }
    fn docking_rights(&self, a: Country, b: Country) -> Fact<bool> { self.chance("docking", 4, a.into(), b.into(), 32) }
    fn subject_tie(&self, a: Country, b: Country) -> Fact<bool> { self.chance("tie", 5, a.into(), b.into(), 16) }
    fn faction(&self, country: Country) -> Fact<Option<u64>> { let x = self.fact("faction", 6, country.into(), 0)?; Ok((x % 3 != 0).then_some(x % 3)) }
    fn overlord(&self, country: Country) -> Fact<Country> { let x = self.fact("overlord", 7, country.into(), 0)?; Ok(if x % 97 == 0 { country } else if x % 97 == 1 { 1 } else if country > 5 { country - 5 } else { 0 }) }
    fn can_occupy_non_war(&self, country: Country) -> Fact<bool> { self.chance("occupy", 8, country.into(), 0, 32) }
    fn enemies(&self, country: Country) -> Fact<Vec<Country>> { let x = self.fact("enemies", 9, country.into(), 0)?; Ok((0..x % 4).map(|at| self.country(x >> (8 * at + 3))).collect()) }
    fn controller(&self, province: u32) -> Fact<Country> { Ok(self.country(self.fact("controller", 10, u64::from(province / 60), 0)?)) }
    fn controller_raw_positive(&self, province: u32) -> Fact<bool> { self.chance("controlled", 11, province.into(), 0, 62) }
    fn state_owner(&self, province: u32) -> Fact<Country> { Ok(self.country(self.fact("owner", 12, u64::from(province / 60), 0)?)) }
    fn state_owner_raw_positive(&self, province: u32) -> Fact<bool> { self.chance("owned", 13, province.into(), 0, 62) }
    fn demilitarized(&self, province: u32) -> Fact<bool> { self.chance("demilitarized", 14, province.into(), 0, 1) }
    fn impassable(&self, province: u32) -> Fact<bool> { self.chance("impassable", 15, province.into(), 0, 1) }
    fn owner_area_missing(&self, province: u32) -> Fact<bool> { self.chance("area", 16, province.into(), 0, 1) }
    fn border_conflict(&self, province: u32) -> Fact<bool> { self.chance("conflict", 17, province.into(), 0, 2) }
    fn border_conflict_admits(&self, province: u32, group: u64) -> Fact<bool> { self.chance("admits", 18, province.into(), group, 32) }
    fn has_naval_base(&self, province: u32) -> Fact<bool> { self.chance("base", 19, province.into(), 0, 36) }
    fn naval_base_active(&self, province: u32) -> Fact<bool> { self.chance("active", 20, province.into(), 0, 52) }
    fn counter_rail_connected(&self, from: u32, to: u32) -> Fact<bool> { self.chance("rail", 21, from.into(), to.into(), 60) }
    fn counter_railway_orders_group(&self, handle: u64) -> Fact<u64> { Ok(self.fact("group", 22, handle, 0)? % 5) }
    fn counter_task_force_access(&self, handle: u64, to: u32) -> Fact<bool> { self.chance("harbour", 23, handle, to.into(), 60) }
    fn counter_task_force_submarine(&self, handle: u64) -> Fact<bool> { self.chance("submarine", 24, handle, 0, 32) }
    fn counter_task_force_hostile_allows(&self, handle: u64, to: u32) -> Fact<bool> { self.chance("hostile", 25, handle, to.into(), 62) }
    fn port_sea(&self, province: u32) -> Fact<u32> { self.fact("port", 26, province.into(), 0)?; Ok(self.port.get(&province).copied().unwrap_or(0)) }
    fn armies(&self, province: u32) -> Fact<Vec<Occupant>> {
        let x = self.fact("armies", 27, province.into(), 0)?;
        Ok((0..(x % 8).saturating_sub(5)).map(|at| { let y = mixed(self.seed, 28, province.into(), at); Occupant { owner: self.country(y), retreating: y >> 20 & 3 == 0, strength: (y >> 24 & 0xf_ffff) as i64 - 100_000 } }).collect())
    }
    fn land_combat(&self, province: u32) -> Fact<bool> { self.chance("combat", 29, province.into(), 0, 2) }
    fn strait_fleet(&self, through: u32, owner: Country) -> Fact<StraitFleet> { Ok(match self.fact("fleet", 30, through.into(), owner.into())? % 5 { 0 => StraitFleet::Visible, 1 => StraitFleet::Unseen, _ => StraitFleet::None }) }
    fn strategic_region(&self, province: u32) -> Option<u32> { (mixed(self.seed, 31, province.into(), 0) % 32 != 0).then_some(province / 200) }
    fn region_access(&self, country: Country, region: u32) -> Fact<u8> { Ok([0, 0, 0, 1, 2, 3, 0, 0][(self.fact("zone", 32, country.into(), region.into())? % 8) as usize]) }
    fn evaluate(&self, triggers: &[Item], country: Country) -> Fact<bool> { self.chance("trigger", 33, triggers.len() as u64, country.into(), 24) }
    fn has_children(&self, triggers: &[Item]) -> Fact<bool> { self.fact("children", 34, triggers.len() as u64, 0)?; Ok(!triggers.is_empty()) }
}
/// A country as the game stores it: some numbers above 1000 stand for the same one.
fn raw(country: u32, x: u64) -> u32 { if x % 4 == 0 { country + 1000 } else { country } }
impl CommonMoveWorld for World<'_> {
    fn canonical_country(&self, raw: u32) -> Fact<Country> { self.fact("canonical", 40, raw.into(), 0)?; Ok(raw % 1000) }
    fn actual_country_raw(&self, country: Country) -> Fact<u32> { Ok(raw(country, self.fact("actual", 41, country.into(), 0)?)) }
    fn current_subject_access(&self, receiver: Country, target: Country) -> Fact<bool> { self.chance("subject", 42, receiver.into(), target.into(), 16) }
    fn controller_raw(&self, province: u32) -> Fact<u32> { Ok(raw(self.controller(province)?, self.fact("controller raw", 43, province.into(), 0)?)) }
    fn state_owner_raw(&self, province: u32) -> Fact<u32> { let x = self.fact("owner raw", 44, province.into(), 0)?; Ok(if x % 31 == 0 { 0 } else if x % 31 == 1 { u32::MAX } else { raw(self.state_owner(province)?, x >> 8) }) }
    fn province_state(&self, province: u32) -> Fact<Option<u32>> { let x = self.fact("state", 45, province.into(), 0)?; Ok((x % 16 != 0).then_some(province / 10)) }
    fn controller_area_equal(&self, from: u32, to: u32) -> Fact<bool> { self.chance("areas", 46, from.into(), to.into(), 16) }
    fn directed_war(&self, receiver: Country, target: Country) -> Fact<bool> { Ok(receiver != target && self.chance("directed war", 47, receiver.into(), target.into(), 12)?) }
    fn owner_area_equal(&self, from: u32, to: u32) -> Fact<bool> { self.chance("owner areas", 48, from.into(), to.into(), 32) }
    fn controller_area(&self, province: u32) -> Fact<u32> { Ok((self.fact("controller area", 49, u64::from(province / 200), 0)? % 12) as u32) }
    fn area_node(&self, label: u32) -> Fact<AreaNode> {
        let x = self.fact("area node", 50, label.into(), 0)?;
        let part = |kind: u64, value: u64| if self.unknown != 0 && mixed(self.seed, kind, label.into(), 9) % (4 * self.unknown) == 0 { Err(format!("area part {kind} of {label}")) } else { Ok(value) };
        Ok(AreaNode { label, first_land_province: part(51, x % 13_000).map(|v| v as u32), nonsea_index: part(52, if x % 41 == 0 { u64::MAX } else if x % 41 == 1 { 50 } else { u64::from(label) }).map(|v| v as i32), land_count: part(53, x >> 8 & 7).map(|v| v as i32),
            neighbors: part(54, x >> 12).map(|x| (0..x % 5).map(|at| (x >> (4 * at + 3)) as u32 % 12).collect()) })
    }
    fn area_nonsea_count(&self, label: u32) -> Fact<u32> { self.fact("nonsea", 55, label.into(), 0)?; Ok(12) }
    fn unit_exiled_raw(&self, unit: &CommonUnit<'_>) -> Fact<u8> { Ok(u8::from(self.chance("exile", 56, unit.handle, 0, 16)?)) }
    fn railway_path_owner_admits(&self, owner: u32, controller: u32, exiled: u8) -> Fact<bool> { self.chance("rail owner", 57, owner.into(), u64::from(controller) * 2 + u64::from(exiled), 56) }
    fn full_unit_combats(&self, unit: &CommonUnit<'_>) -> Fact<Vec<CommonCombat>> { let x = self.fact("combats", 58, unit.handle, 0)?; Ok((0..u64::from(unit.combat_count) + u64::from(x % 23 == 0)).map(|at| CommonCombat { combat: at, kind: (x >> (2 * at) & 3) as u8 }).collect()) }
    fn combat_has_unit(&self, combat: CommonCombat, unit: u64, attacking: bool) -> Fact<bool> { self.chance("combat unit", 59, combat.combat * 2 + u64::from(attacking), unit, 32) }
    fn combat_minimum_duration(&self, combat: CommonCombat) -> Fact<bool> { self.chance("duration", 60, combat.combat, 0, 32) }
    fn unit_route_first(&self, unit: &CommonUnit<'_>) -> Fact<Option<u32>> { let x = self.fact("route", 61, unit.handle, 0)?; Ok((x % 3 != 0).then_some((x >> 8) as u32 % 13_000)) }
    fn primary_path_combat(&self, unit: &CommonUnit<'_>, province: u32) -> Fact<bool> { self.chance("path combat", 62, unit.handle, province.into(), 32) }
    fn province_units(&self, province: u32) -> Fact<&[u64]> { let x = self.fact("units", 63, province.into(), 0)?; let from = (x >> 8) as usize % 50; Ok(&self.units[from..from + (x % 4) as usize]) }
    fn army_occupant(&self, handle: u64, province: u32) -> Fact<Option<NativeArmyOccupant>> { let x = self.fact("occupant", 64, handle, province.into())?; Ok((x % 5 != 0).then_some(NativeArmyOccupant { handle, logical_owner_raw: raw(self.country(x >> 8), x >> 40) })) }
    fn occupant_retreating(&self, handle: u64) -> Fact<bool> { self.chance("retreating", 65, handle, 0, 16) }
    fn occupant_strength(&self, handle: u64) -> Fact<i64> { Ok((self.fact("strength", 66, handle, 0)? % 200_000) as i64 - 50_000) }
    fn unit_orders_group(&self, unit: &CommonUnit<'_>) -> Fact<u64> { Ok(self.fact("unit group", 67, unit.handle, 0)? % 5) }
    fn ordered_enemy_raws(&self, country: Country) -> Fact<Vec<u32>> { Ok(self.enemies(country)?.into_iter().map(|enemy| raw(enemy, enemy.into())).collect()) }
    fn move_strength_threshold(&self) -> Fact<i64> { self.fact("strength needed", 68, 0, 0)?; Ok(10_000) }
    fn move_organisation_threshold(&self) -> Fact<i64> { self.fact("organisation needed", 69, 0, 0)?; Ok(30_000) }
    fn maximum_organisation(&self, unit: &CommonUnit<'_>) -> Fact<i64> { Ok([0, 6_000_000, -1, 1, i64::MIN][(self.fact("organisation", 70, unit.handle, 0)? % 5) as usize]) }
    fn unit_exiled(&self, unit: &CommonUnit<'_>) -> Fact<bool> { Ok(self.unit_exiled_raw(unit)? != 0) }
    fn unit_exfiltrates(&self, unit: &CommonUnit<'_>) -> Fact<bool> { self.chance("exfiltrates", 71, unit.handle, 0, 16) }
    fn unit_retreat_ban(&self, unit: &CommonUnit<'_>, attacking: bool) -> Fact<bool> { self.chance("ban", 72, unit.handle, attacking.into(), 16) }
    fn railway_retreat_edge(&self, source: u32, target: u32) -> Fact<bool> { self.chance("rail edge", 73, source.into(), target.into(), 58) }
    fn combat_attacker_at(&self, combat: CommonCombat, target: u32) -> Fact<bool> { self.chance("attacker", 74, combat.combat, target.into(), 16) }
    fn selected_path(&self, unit: &CommonUnit<'_>, target: u32, text: &mut String, content: &impl CommonMoveText) -> Fact<bool> { self.last_path.set(target); text.push_str(&content.plain("PATH")?); self.chance("path", 75, unit.handle, target.into(), 32) }
    fn selected_transport(&self, unit: &CommonUnit<'_>, target: u32, text: &mut String, content: &impl CommonMoveText) -> Fact<bool> { text.push_str(&content.plain("SHIPS")?); self.chance("ships", 76, unit.handle, target.into(), 32) }
    fn railway_cooldown(&self, province: u32) -> Fact<Option<i32>> { let x = self.fact("cooldown", 77, province.into(), 0)?; Ok((x % 4 == 0).then_some((x >> 8 & 7) as i32 - 2)) }
    fn railway_accessible(&self, province: u32) -> Fact<bool> { self.chance("rails", 78, province.into(), 0, 40) }
}
impl CommonMoveText for World<'_> {
    fn plain(&self, key: &str) -> Fact<String> { Ok(format!("<{key}>")) }
    fn state(&self, key: &str, state: u32) -> Fact<String> { Ok(format!("<{key} {state}>")) }
    fn owner(&self, key: &str, raw_owner: u32) -> Fact<String> { Ok(format!("<{key} {raw_owner}>")) }
    fn rule(&self, key: &str, rule: &AdjacencyRule) -> Fact<String> { Ok(format!("<{key} {}>", rule.name)) }
    fn warning(&self, key: &str, raw: i64) -> Fact<String> { Ok(format!("<{key} {raw}>")) }
    fn days(&self, key: &str, days: i32) -> Fact<String> { Ok(format!("<{key} {days}>")) }
    fn transport_stock(&self, available: i32, required: i32) -> Fact<String> { Ok(format!("<{available} of {required}>")) }
    fn transport_risk(&self, risk: i64) -> Fact<String> { self.fact("risk text", 79, risk as u64, 0)?; Ok(format!("<risk {risk}\n\nmore>")) }
    fn transport_description(&self, convoys: i32, icon: bool) -> Fact<String> { Ok(format!("<{convoys} {icon}>")) }
}
impl CursorFacts for World<'_> {
    fn queued_actions(&self, unit: &CommonUnit<'_>) -> Fact<bool> { self.chance("queued", 80, unit.handle, 0, 32) }
    fn route_end(&self, unit: &CommonUnit<'_>, alternate: bool) -> Fact<Option<u32>> { let x = self.fact("route end", 81, unit.handle, alternate.into())?; Ok(match x % 5 { 0 => None, 1 => Some(0), 2 => Some(99_999), _ => Some((x >> 8) as u32 % 13_000) }) }
    fn theatre_holds_area(&self, owner_raw: u32, area: u32) -> Fact<bool> { self.chance("theatre", 82, owner_raw.into(), area.into(), 32) }
    fn truce(&self, receiver: Country, target: Country) -> Fact<bool> { self.chance("truce", 83, receiver.into(), target.into(), 32) }
    fn roster_owner(&self, handle: u64, province: u32) -> Fact<u32> { let x = self.fact("roster", 84, handle, province.into())?; Ok(raw(self.country(x), x >> 32)) }
    fn state_provinces(&self, province: u32) -> Fact<Vec<u32>> { self.fact("provinces", 85, province.into(), 0)?; Ok((province / 10 * 10..province / 10 * 10 + 4).collect()) }
    fn reveal_skip(&self, unit: &CommonUnit<'_>) -> Fact<bool> { self.chance("reveal", 86, unit.handle, 0, 32) }
}
struct Ship<'a, 'b> { world: &'a World<'b>, turn: u64 }
impl Ship<'_, '_> { fn known<T>(fact: Fact<T>) -> selected_transport::Fact<T> { fact.map_err(|_| "unknown") } }
impl AdmissionInputs for Ship<'_, '_> {
    fn target_base(&mut self) -> selected_transport::Fact<bool> { Self::known(self.world.chance("s", 90, self.turn, 0, 56)) }
    fn source_land(&mut self) -> selected_transport::Fact<bool> { Self::known(self.world.chance("s", 91, self.turn, 0, 48)) }
    fn source_base(&mut self) -> selected_transport::Fact<bool> { Self::known(self.world.chance("s", 92, self.turn, 0, 48)) }
    fn coastal_special_template(&mut self) -> selected_transport::Fact<bool> { Self::known(self.world.chance("s", 93, self.turn, 0, 32)) }
    fn transfer(&mut self) -> selected_transport::Fact<Option<Transfer>> { let x = Self::known(self.world.fact("s", 94, self.turn, 0))?; Ok((x % 3 == 0).then_some(Transfer { status: if x >> 8 & 15 == 0 { Err("status") } else { Ok((x >> 12 & 3 == 0).into()) }, source: if x >> 16 & 15 == 0 { Err("source") } else { Ok((x >> 20 & 3) as u32) } })) }
    fn weight(&mut self) -> selected_transport::Fact<i64> { Ok(Self::known(self.world.fact("s", 95, self.turn, 0))? as i64 >> 44) }
    fn available_convoys(&mut self) -> selected_transport::Fact<i32> { Ok((Self::known(self.world.fact("s", 96, self.turn, 0))? % 12) as i32) }
    fn military_access(&mut self) -> selected_transport::Fact<bool> { Self::known(self.world.chance("s", 97, self.turn, 0, 48)) }
    fn sea_route(&mut self) -> selected_transport::Fact<bool> { Self::known(self.world.chance("s", 98, self.turn, 0, 48)) }
}
fn number_of(unit: Unit) -> u64 { match unit { Unit::Army(handle) => handle, Unit::RailwayGun(handle) => 1000 + handle, Unit::Other => 5000 } }
impl MessageInputs for Ship<'_, '_> {
    fn target_base(&mut self, target: u32) -> Fact<bool> { self.world.chance("message base", 100, target.into(), self.turn, 60) }
    fn source(&mut self, unit: Unit) -> Fact<u32> { Ok((self.world.fact("message source", 101, number_of(unit), 0)? % 4) as u32) }
    fn same_area(&mut self, source: u32, target: u32) -> Fact<bool> { self.world.chance("same area", 102, source.into(), target.into(), 32) }
    fn source_base(&mut self, source: u32) -> Fact<bool> { self.world.chance("source base", 103, source.into(), 0, 32) }
    fn admission(&mut self, unit: Unit, source: u32, _: u32) -> Fact<Admission> {
        let x = self.world.fact("admission", 104, number_of(unit), source.into())?;
        let reasons = [Reason::NoTargetBase, Reason::NoSourceBase, Reason::DuringCombat, Reason::AlreadyActive, Reason::NotEnough { available: 3, required: 9 }, Reason::NoAccess, Reason::NoSeaRoute];
        Ok(if x % 4 == 0 { Admission { allowed: true, reason: None } } else { Admission { allowed: false, reason: Some(reasons[(x >> 8) as usize % 7]) } })
    }
    fn weight(&mut self, unit: Unit) -> Fact<i64> { let x = self.world.fact("message weight", 105, number_of(unit), 0)?; Ok(match x >> 40 & 15 { 0 => i64::MAX - (x % 150_000) as i64, 1 => i64::MIN + (x % 150_000) as i64, _ => (x % 900_000) as i64 - 100_000 }) }
    fn risk(&mut self, _: Unit, source: u32, target: u32, convoys: i32) -> Fact<i64> { Ok((self.world.fact("message risk", 106, source.into(), target.into())? % 5) as i64 * i64::from(convoys)) }
}

fn show(answer: &Fact<bool>) -> String { match answer { Ok(true) => "1".into(), Ok(false) => "0".into(), Err(why) => format!("!{}", one_line(why)) } }
fn shown<T>(answer: Fact<T>, show: impl FnOnce(T) -> String) -> String { match answer { Ok(value) => show(value), Err(why) => format!("!{}", one_line(&why)) } }
fn listed(route: Vec<u32>) -> String { route.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ") }

fn army(random: &mut Random, ids: &[u32], world: &World<'_>, friendly: bool) -> Army {
    let mut location = ids[random.below(ids.len())];
    if random.below(200) == 0 { location = [0, 99_999][random.below(2)]; }
    let combats = if random.below(4) == 0 {
        (0..1 + random.below(2)).map(|_| ArmyCombat { province: ids[random.below(ids.len())], land: random.below(4) > 0, attacking: random.below(2) == 0, defending: random.below(2) == 0, attacker_locations: (0..random.below(3)).map(|_| ids[random.below(ids.len())]).collect(), minimum_duration: random.below(2) == 0 }).collect()
    } else { Vec::new() };
    let owner = if friendly { world.controller(location).unwrap_or(1) } else { 1 + random.below(world.countries as usize) as u32 };
    Army {
        location, owner, navy_country: 1 + random.below(world.countries as usize) as u32, orders_group: random.below(5) as u64, retreating: random.below(12) == 0, naval_transfer: random.below(12) == 0, exiled: random.below(8) == 0, exfiltrates: random.below(8) == 0,
        strength: [0, 9_999, 10_000, 500_000][random.below(4)], organisation: [0, 99_999, 100_000, 3_000_000][random.below(4)], route_first: (random.below(3) == 0).then(|| combats.first().map_or(7, |combat: &ArmyCombat| combat.province)),
        combats, no_retreat_defending: random.below(6) == 0, no_retreat_attacking: random.below(6) == 0,
    }
}

pub fn answers(out: &mut String, work: &Path, name: &str) {
    let map = read_graph(&work.join(format!("map-{name}.txt")));
    let graph = MoveGraph::new(&map.graph, &map.geometry);
    let ids: Vec<u32> = map.geometry.centroids.keys().copied().collect();
    let land: Vec<u32> = ids.iter().copied().filter(|id| map.geometry.kind_flags(*id) == Some(1)).collect();
    let seas: Vec<u32> = ids.iter().copied().filter(|id| map.geometry.kind_flags(*id) == Some(0)).collect();
    // A harbour's sea is the first one beside it.
    let port: BTreeMap<u32, u32> = map.graph.edges.iter().filter(|(from, _)| map.geometry.kind_flags(**from) == Some(1)).filter_map(|(from, edges)| Some((*from, edges.iter().find(|edge| map.geometry.kind_flags(edge.0) == Some(0))?.0))).collect();
    let mut random = Random(0x5eed_0000_1111_2223);
    for id in ids.iter().copied().step_by(37).chain([0, 99_999]) {
        let to = map.graph.edges.get(&id).and_then(|edges| edges.last()).map_or(5, |edge| edge.0);
        writeln!(out, "place {id} | {} | {} | {}", shown(graph.selected_land(id), |v| v.to_string()), shown(graph.selected_neighbour_index(id, to), |v| option(v, |v| v.to_string())), shown(graph.selected_neighbour(id, to), |v| option(v, |v| shown(v.through, |v| option(v, |v| v.to_string()))))).unwrap();
    }
    for turn in 0..60_u64 {
        let world = World { seed: 1 + turn * 1_000_003, countries: [3, 8, 20][turn as usize % 3], unknown: [0, 0, 4000, 300, 25][turn as usize % 5], port: &port, units: (0..60).map(|at| at * 7 + 1).collect(), last_path: std::cell::Cell::new(0) };
        let mover = Mover { graph: &graph, world: &world };
        for (at, rule) in map.graph.rules.iter().enumerate() {
            for country in 1..=world.countries.min(6) {
                writeln!(out, "{turn} rule {at} {country} | {} | {}", shown(mover.relation(rule, country), |reason| format!("{reason:?} {:?}", reason.verdict())), shown(mover.common_rule_relation(rule, country), |reason| format!("{reason:?}"))).unwrap();
                writeln!(out, "{turn} discloses {country} | {}", show(&unit_path::discloses(&world, country, 1 + at as u32 % world.countries, at % 2 == 0))).unwrap();
            }
        }
        let reachable = [mover.reachable(false), mover.reachable(true)];
        for _ in 0..6 {
            let friendly = random.below(4) > 0;
            let anywhere = random.below(8) == 0;
            let army = army(&mut random, if anywhere { &ids } else { &land }, &world, friendly);
            let mut search = mover.search(&army);
            let mut answers = String::new();
            for step in 0..40 {
                let target = match random.below(4) { 0 => ids[random.below(ids.len())], 1 => army.location, 2 => map.graph.edges.get(&army.location).and_then(|edges| edges.get(random.below(edges.len()))).map_or(3, |edge| edge.0), _ => land[random.below(land.len())] };
                if step % 10 == 9 { write!(answers, " +{}", mover.advance_by(&army, &mut search, random.below(400))).unwrap(); }
                write!(answers, " {}", show(&mover.army_reaches_resumed(&army, target, random.below(3) == 0, &mut search, || &reachable[usize::from(army.exfiltrates)]))).unwrap();
            }
            writeln!(out, "{turn} reach {} |{answers}", army.location).unwrap();
        }
        for _ in 0..40 {
            let friendly = random.below(4) > 0;
            let sea_unit = random.below(3) == 0;
            let army = army(&mut random, if sea_unit { &seas } else { &land }, &world, friendly);
            let class = if sea_unit { CounterClass::TaskForce(random.below(9) as u64) } else if random.below(3) == 0 { CounterClass::Railway(random.below(9) as u64) } else { CounterClass::Army };
            let request = CounterRequest { class, strategic: random.below(2) == 0, local_option: random.below(2) == 0 };
            // A target some steps away, so that ways are found.
            let mut to = army.location;
            for _ in 0..random.below(14) { if let Some(edges) = map.graph.edges.get(&to) && !edges.is_empty() { to = edges[random.below(edges.len())].0; } }
            writeln!(out, "{turn} route {} {to} {class:?} | {}", army.location, shown(mover.counter_route(&army, army.location, to, request), listed)).unwrap();
            let stop = (random.below(3) == 0).then(|| world.country(random.next()));
            writeln!(out, "{turn} landing {} {to} | {} | {}", army.location, shown(mover.invasion_sea(army.location), |sea| option(sea, |sea| sea.to_string())), shown(mover.invasion_route(&army, stop, army.location, to), listed)).unwrap();
            let unit = CommonUnit { class: if random.below(3) == 0 { CommonClass::RailwayGun } else { CommonClass::Army }, handle: random.below(500) as u64, logical_owner_raw: raw(army.owner, random.next()), combat_count: [0, 0, 1, 2, u32::MAX][random.below(5)], army: &army };
            let mut text = String::from("before ");
            let moved = mover.selected_move_message(&unit, to, &mut text, &world);
            writeln!(out, "{turn} selected {} {to} | {} | {} | {} | {}", army.location, show(&moved), one_line(&text), show(&mover.selected_army_path(&unit, to)), show(&mover.selected_railway_path(&unit, to))).unwrap();
            for shift in [false, true] {
                let viewer_raw = if random.below(2) == 0 { unit.logical_owner_raw } else { 1 + random.below(world.countries as usize) as u32 };
                let first = if sea_unit && shift { FirstSelected::TaskForce } else { FirstSelected::Unit(CommonUnit { class: unit.class, handle: unit.handle, logical_owner_raw: unit.logical_owner_raw, combat_count: unit.combat_count, army: &army }) };
                writeln!(out, "{turn} pointer {} {to} | {}", army.location, shown(mover.order_cursor(&CursorRequest { viewer_raw, first, target: to, shift }, &world), |cursor| format!("{cursor:?}"))).unwrap();
            }
        }
        for at in 0..200_u64 {
            let mut ship = Ship { world: &world, turn: at };
            let unit = [Unit::Army(at), Unit::RailwayGun(at), Unit::Other][at as usize % 3];
            writeln!(out, "{turn} ships {at} | {}", match selected_transport::admit(unit, at as u32 % 4, &mut ship) { Ok(answer) => if answer.allowed { "yes".into() } else { format!("no {:?} {}", answer.reason.unwrap(), answer.reason.unwrap().key()) }, Err(why) => format!("!{why}") }).unwrap();
            let selection: Vec<Unit> = (0..random.below(4)).map(|_| { let handle = random.below(6) as u64; [Unit::Army(handle), Unit::RailwayGun(handle), Unit::Other][random.below(3)] }).collect();
            let answer = selected_transport::message(&selection, at as u32 % 4, at % 2 == 0, &mut ship, &world);
            let mut body = ["", "text", "text\n"][at as usize % 3].as_bytes().to_vec();
            if let Ok(outputs) = &answer { selected_transport::append_first(&mut body, outputs); selected_transport::append_railway_second(&mut body, outputs); }
            writeln!(out, "{turn} message {at} | {} | {}", shown(answer, |outputs| format!("{} / {}", one_line(&String::from_utf8_lossy(&outputs.primary)), one_line(&String::from_utf8_lossy(&outputs.secondary)))), one_line(&String::from_utf8_lossy(&body))).unwrap();
        }
    }
    sea_ways(out, &map, &port, &ids, &mut random);
}

fn sea_ways(out: &mut String, map: &Map, port: &BTreeMap<u32, u32>, ids: &[u32], random: &mut Random) {
    let region_of: BTreeMap<u32, u32> = map.members.iter().flat_map(|(zone, provinces)| provinces.iter().map(|id| (*id, *zone))).collect();
    let edges = naval_path::region_edges(&map.graph, &map.geometry, &map.members, &region_of);
    for (zone, edges) in &edges { writeln!(out, "zone {zone} | {}", edges.iter().map(|edge| format!("{} {} [{}]", edge.to, edge.unrestricted, edge.rules.iter().map(|rule| option(rule.clone(), |rule| rule)).collect::<Vec<_>>().join(","))).collect::<Vec<_>>().join("; ")).unwrap(); }
    let zones: Vec<u32> = map.sea.iter().copied().collect();
    for turn in 0..3_000 {
        let (from, to) = (zones[random.below(zones.len())], zones[random.below(zones.len())]);
        let answer = naval_path::region_reaches(&edges, &map.sea, from, to, |rule| match mixed(turn, 1, rule.len() as u64, 0) % 9 { 0 => Err(format!("{rule} is unknown")), x => Ok(x % 2 == 0) });
        writeln!(out, "zones {from} {to} | {}", show(&answer)).unwrap();
    }
    // Some harbours open to no sea, or to a place that is on no map.
    let harbours: Vec<u32> = port.keys().copied().collect();
    let ports: BTreeMap<u32, u32> = port.iter().enumerate().map(|(at, (from, sea))| (*from, match at % 40 { 0 => *from, 1 => 99_999, _ => *sea })).collect();
    let mut distances = naval_path::Distances::new(&map.geometry, &ports);
    for _ in 0..120 {
        let from = if random.below(4) == 0 { ids[random.below(ids.len())] } else { harbours[random.below(harbours.len())] };
        let answers: Vec<String> = (0..60).map(|_| { let to = if random.below(3) == 0 { ids[random.below(ids.len())] } else { harbours[random.below(harbours.len())] }; shown(distances.distance(&map.graph, &map.geometry, from, to), |far| far.to_string()) }).collect();
        writeln!(out, "far {from} | {}", answers.join(" ")).unwrap();
    }
}
