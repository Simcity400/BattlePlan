use crate::Out;
use content_reader_layers::ResolvedLayers;
use content_reader_localisation::localisation::{self, Argument, Localisation};
use content_reader_map::map::{MapData, ProvinceKind};
use std::io;
use viewer_foundation::{building_facts::*, label_reads::*, modifier_names, movement_timing::TerrainSpeedContent, recorded_labels::RecordedLabels, templates::*, tooltip_text::{self, TextIcons, Tooltip}, visibility::{self, AirDefines, FogContent, NavalDefines}};
use viewer_runtime::{count_math, unit_class::CounterClass, unit_rules};

pub struct Dice(pub u64);
impl Dice {
    pub fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    pub fn below(&mut self, count: u64) -> u64 { self.next() % count }
}
pub struct Icons;
impl TextIcons for Icons {
    fn icon(&self, name: &str) -> Option<(u32, i64)> { match name.len() % 4 { 0 => None, at => Some((2, at as i64 - 1)) } }
}
pub fn told<T: std::fmt::Display, E: std::fmt::Display>(value: Result<T, E>) -> String { match value { Ok(value) => format!("{value}"), Err(why) => format!("!{why}") } }
pub fn bits(values: &[f32]) -> String { values.iter().map(|value| format!("{:08x}", value.to_bits())).collect::<Vec<_>>().join(" ") }
pub fn maybe<T: std::fmt::Display>(value: Option<T>) -> String { value.map_or("-".into(), |value| value.to_string()) }

fn texts(out: &mut Out, layers: &ResolvedLayers, land: &MapData, english: &Localisation) -> io::Result<()> {
    let mut lines = Vec::new();
    let recorded: [Option<&[u8]>; 7] = [None, Some(b""), Some(b"Berlin"), Some(b"\xff\xfe"), Some(b"\0x"), Some(b"VICTORY_POINTS_3838"), Some(b"OK")];
    for &province in land.definitions.keys().step_by(5) {
        for tag in [None, Some(""), Some("GER"), Some("SOV"), Some("POL")] {
            lines.push(format!("{province} {}", told(label_name(english, recorded[(province % 7) as usize], tag, province).map(maybe))));
            lines.push(victory_point_keys(tag, province).join(" "));
        }
    }
    for bytes in recorded.iter().flatten() { lines.push(format!("{} {}", overrides_ladder(bytes), unreadable(bytes))) }
    let (anchors, fallbacks) = label_anchors((0..400).rev(), |at| (at % 3 != 0).then_some([at as f32, 1.0, -2.0]), |at| at % 5 == 0);
    for (at, place) in anchors { lines.push(format!("{at} {}", bits(&place))) }
    lines.push(format!("{fallbacks:?}"));
    for id in 0..33 { lines.push(told(modifier_names::modifier_name_key(id))) }
    out.lines("labels", &lines);

    let mut lines = Vec::new();
    for (at, (key, _)) in english.iter().enumerate() {
        if at % 151 != 0 { continue }
        let args = [("NAME", Argument::Text("Name")), ("VALUE", Argument::Int32(-3)), ("COUNT", Argument::Int32(17))];
        lines.push(format!("{key} {}", told(tooltip_text::builtin(&Icons, english, key, &args))));
        lines.push(format!("{key} {}", told(tooltip_text::token(&Icons, english, key.as_bytes()))));
        if let Ok(text) = english.localise(key.as_bytes()) { lines.push(told(tooltip_text::displayable_flags(&Icons, text))) }
        lines.push(told(tooltip_text::country_localised(english, if at % 2 == 0 { Ok("GER") } else { Err("nobody knows it") }, key)));
        lines.push(told(tooltip_text::country_description(english, Ok("ENG"), key)));
        lines.push(told(tooltip_text::wing_short_name(english, "USA", key)));
    }
    for text in ["\u{13}abc x", "\u{13}ab x", "\u{13}a x", "\u{13}abcd x", "\u{13}abc|4 x", "@GER x", "\u{a7}Yyellow\u{a7}!", "\u{14}x", "\u{1a}icon x"] {
        lines.push(told(tooltip_text::displayable(&Icons, text.into())));
        lines.push(told(tooltip_text::displayable_flags(&Icons, text.into())));
    }
    for key in ["fascism", "democratic", "communism_ADJ", "fighter", "cas", "tac_bomber", "neutrality_DEF"] { for tag in ["GER", "SOV", "XXX"] {
        lines.push(told(tooltip_text::country_localised(english, Ok(tag), key))); lines.push(told(tooltip_text::country_description(english, Ok(tag), key))); lines.push(told(tooltip_text::wing_short_name(english, tag, key)));
    } }
    for low in [None, Some(3), Some(-2)] { for high in [None, Some(3), Some(9)] { lines.push(told(tooltip_text::value_limit(english, low, high))) } }
    for (custom, owner) in [(&b""[..], &b""[..]), (b"Own", b""), (b"", b"Theirs"), (b"\xff", b"x")] { for language in ["english", "german"] {
        lines.push(told(tooltip_text::state_name(english, language, 12, custom, owner, || if language == "german" { Err("no file".into()) } else { Ok("File".into()) })));
    } }
    let mut tip = Tooltip::default();
    for (body, gap, value) in [(false, 1, Ok("Title")), (false, 2, Ok("Second\n")), (false, 1, Ok("Third")), (true, 1, Ok("")), (true, 3, Ok("Body")), (true, 0, Ok("same")), (true, 2, Err("gone")), (true, 2, Err("gone"))] {
        tip.line(body, gap, "line", value.map(str::to_owned).map_err(str::to_owned));
    }
    lines.push(format!("{}|{}", tip.title, tip.body));
    for (why, count) in &tip.refused { lines.push(format!("{why} {count}")) }
    for count in [0, 1, 8, 9, 30] { lines.push(viewer_runtime::errors::examples(&(0..count).map(|at| format!("n{at}")).collect::<Vec<_>>())) }
    out.lines("hover texts", &lines);

    let mut lines = Vec::new();
    let german = localisation::read(layers, "german")?;
    let prepared = RecordedLabels::prepare("german".into(), "english", layers);
    let given = RecordedLabels::from_localisation(&german);
    lines.push(prepared.language().into());
    let mut some: Vec<Vec<u8>> = vec![b"".to_vec(), b"\xff".to_vec(), b"nowhere to be found".to_vec(), "\u{13}GFX_x ".into(), "\u{13}pol_power|H Berlin".into()];
    for (at, (key, _)) in german.iter().enumerate() {
        if at % 307 != 0 { continue }
        if let Ok(text) = german.localise(key.as_bytes()) { some.push(format!("\u{13}icon_{} {text}", at % 9).into()); some.push(text.into()) }
    }
    for text in &some {
        let own = told(prepared.text(english, text, "a name"));
        if own != told(given.text(english, text, "a name")) { lines.push("prepared and given differ".into()) }
        lines.push(own);
        lines.push(told(prepared.text(&german, text, "a name")));
    }
    lines.push(told(RecordedLabels::prepare("german".into(), "german", layers).text(english, b"Berlin", "a name")));
    out.lines("recorded labels", &lines);
    Ok(())
}

fn sheet(out: &mut Out, layers: &ResolvedLayers, decode: content_reader_image::native::Decode) -> io::Result<()> {
    let sprites = content_reader_gfx::gfx::read(layers)?;
    let mut images = Vec::new();
    let (atlas, warnings) = TypeAtlas::load(layers, &sprites, decode, &mut images)?;
    let mut lines = vec![format!("{} {} {}", atlas.size[0], atlas.size[1], atlas.len())];
    for ((name, frame), &cell) in atlas.entries() {
        let (texture, grid) = atlas.source_dimensions(name).unwrap();
        lines.push(format!("{name} {frame} {cell} {} {} {} {} {} {}", bits(&atlas.uv(cell)), bits(&atlas.frame_size(cell)), texture[0], texture[1], grid[0], grid[1]));
    }
    for name in ["infantry", "armor", "nothing", "cavalry"] { for custom in [-1, 0, 1, 7, 300, 70000, 32767, 32768] { for nato in [false, true] {
        let icon = type_icon(name, custom, nato, &|name| atlas.declares(name));
        lines.push(format!("{} {} {}", icon.sprite, icon.frame, maybe(atlas.cell(&icon))));
        lines.push(format!("{} {} {}", counter_custom_icon(custom, (custom % 2) as u8, nato), maybe(custom_icon_index(custom)), no_intel_icon(nato).frame));
    } } }
    for (name, _) in atlas.entries().map(|(key, _)| key) { for frame in [0, 1, 2, 9] { lines.push(format!("{name} {frame} {}", maybe(atlas.cell(&TypeIcon { sprite: name.clone(), frame })))) } }
    for name in ["GFX_div_templ_12_small", "GFX_div_templ_012_small", "GFX_div_templ__small", "GFX_div_templ_32768_small", "GFX_div_templ_32767_small", "GFX_unit_x_icon_medium_white", "x"] { lines.push(format!("{name} {} {}", TypeAtlas::wanted(name), atlas.declares(name))) }
    lines.extend(warnings);
    out.lines("counter pictures", &lines);
    out.put("counter picture sheet", &images[0].base().data);
    Ok(())
}

fn sites(out: &mut Out, layers: &ResolvedLayers, land: &MapData, states: &content_reader_states::states::States) -> io::Result<()> {
    let types = content_reader_key_names::buildings::read(layers, content_reader_defines::defines::read)?;
    let roster = content_reader_mesh::mesh::Roster::read(layers)?;
    let positions = content_reader_map::positions::read_buildings(layers)?;
    let at = |x: f32, z: f32| viewer_gpu::province_map::province_at(land, x, z);
    let mut lines = Vec::new();
    let mut counts = [0usize; 3];
    let slots = SiteSlots::build(&positions, &types, at, |spawn, position, province| admit_slot(spawn, position, province, land, states.definitions(), &roster) == SlotAdmission::Admitted);
    for position in &positions {
        if let Some(slot) = types.slot(&position.kind) {
            let own = admit_slot(slot.spawn(), position, at(position.x, position.z), land, states.definitions(), &roster);
            counts[match own { SlotAdmission::Admitted => 0, SlotAdmission::Unregistered => 1, SlotAdmission::Outside => 2 }] += 1;
        }
    }
    lines.push(format!("{} {} {}", counts[0], counts[1], counts[2]));
    for ((state, kind), site) in slots.bases() { lines.push(format!("base {state} {kind} {}", site.map_or("?".into(), |at| bits(&at)))) }
    for ((state, kind), site) in slots.first_provinces() { lines.push(format!("first {state} {kind} {}", site.map_or("?".into(), |at| at.to_string()))) }
    for kind in 0..ICON_KINDS { for (province, icon) in slots.site_icons(kind) {
        lines.push(format!("icon {kind} {province} {} {}", icon.state, match &icon.anchor { Ok(IconAnchor::Record(at)) => bits(at), Ok(IconAnchor::Province) => "province".into(), Err(why) => format!("!{why}") }));
    } }
    for (name, count) in slots.refused() { lines.push(format!("{name} {count}")) }
    for flags in [0, 1] { for country in [0u32, 5, u32::MAX] { for (word, target) in [("none", None), ("no", Some(None)), ("false", Some(Some(false))), ("true", Some(Some(true)))] { for ours in [5, 6, 9] {
        let own = detected((1, 7, flags, country), |yes, place| (yes || place == 8).then_some(6), |raw| (raw != 5).then_some(raw), ours, |_| target);
        lines.push(format!("{word} {}", maybe(own)));
    } } } }
    out.lines("building sites", &lines);
    Ok(())
}

fn numbers(out: &mut Out, fog: &FogContent) {
    let mut dice = Dice(20261224);
    let mut lines = Vec::new();
    for _ in 0..20000 {
        let count = [dice.below(5) as i32 - 1, dice.below(400) as i32, dice.next() as i32][dice.below(3) as usize];
        let limits = [[20000, 80000, 30000], [0, 0, 5000], [dice.below(100001) as i64, dice.below(100001) as i64, dice.below(200001) as i64]][dice.below(3) as usize];
        let intel = dice.below(120000) as i64 - 5000;
        let seed = dice.next() as u32;
        let guess = count_math::count_range_seeded(count, intel, seed, 43_800_000 + dice.below(200000) as i32 - 1000, limits);
        lines.push(format!("{} {}", guess[0], guess[1]));
        let a = dice.next() as i64;
        let a = a >> dice.below(60);
        let b = dice.next() as i64;
        let b = b >> dice.below(60);
        lines.push(format!("{} {}", count_math::ratio(a, b), viewer_foundation::border_power::enemy_ratio([a, b])));
        let mission = dice.below(12) as u32;
        let small = dice.below(3) as u8;
        let paths = dice.below(3) as u32;
        let fights = dice.next() as u32;
        let region = dice.below(2) as u32;
        let detached = dice.next() as i32;
        let rule = dice.below(6) as i32 - 1;
        lines.push(format!("{} {} {} {} {}", unit_rules::idle(paths, fights), unit_rules::mission_active(small, mission, region), unit_rules::needs_regions(mission), unit_rules::effective_mission(mission, small as i32, detached), maybe(unit_rules::engagement_refused(small / 2, rule, mission, &[0, 1, 200000]))));
        let raws = [None, Some(dice.next() as i64), Some(dice.below(200) as i64 * 100_000)];
        let raw = raws[dice.below(3) as usize];
        for mask in [0, 0x20] { for shared in [false, true] { for seen in [false, true] {
            lines.push(format!("{} {}", maybe(AirDefines::of(&fog.defines, mask).level(raw, shared, seen)), maybe(NavalDefines::of(&fog.defines, mask).level(raw, shared, seen))));
        } } }
        let base = dice.below(300) as u16;
        let modifier = dice.below(400_001) as i64 - 200_000;
        lines.push(format!("{} {}", visibility::unit_byte(base, modifier), viewer_foundation::perspective::map_cutoff(&fog.defines.map_cutoffs, dice.below(120_000) as i64)));
        let cutoff = dice.below(600) as i32 - 300;
        lines.push(viewer_foundation::perspective::network_term(cutoff, dice.below(200_001) as i64).to_string());
        let mut pieces = Vec::new();
        for _ in 0..dice.below(4) { let quantity = dice.below(2) as i64; pieces.push((quantity, dice.below(100) as i64 - 60)) }
        lines.push(viewer_foundation::division_panel::equipment(dice.below(50) as i64, pieces).to_string());
    }
    for class in [CounterClass::Division, CounterClass::RailwayGun, CounterClass::TaskForce] { for land in [false, true] { lines.push(format!("{} {}", class.standstill(land), class.directional(land))) } }
    for (tag, picture) in [("GER", "a.dds"), ("", "a"), ("X", ""), ("A", "b/c")] { lines.push(maybe(unit_rules::leader_directory_path(tag.as_bytes(), picture.as_bytes()).map(|path| String::from_utf8(path).unwrap()))) }
    for x in [-1.0, 0.0, 5.0, 10.0] { for y in [2.0, 3.0, 7.5] { lines.push(viewer_runtime::geometry::contains([0.0, 3.0, 10.0, 4.5], [x, y]).to_string()) } }
    out.lines("numbers", &lines);
    let mut lines = Vec::new();
    for turn in 0..3000 {
        let count = dice.below([5, 34, 70, 140, 600, 3000][turn % 6]) as usize;
        let spread = [3, 40, 100_000][turn / 6 % 3];
        let mut values: Vec<(u32, u32)> = (0..count as u32).map(|at| (dice.below(spread) as u32, at)).collect();
        if turn % 7 == 0 { values.sort() }
        let mut asked = 0u64;
        viewer_runtime::msvc_stable_sort::sort(&mut values, |a, b| { asked += 1; match turn % 4 { 0 | 1 => a.0 < b.0, 2 => a.0 % 3 < b.0 % 3 || (a.0 ^ b.0) % 5 == 1, _ => a.0 <= b.0 } });
        lines.push(format!("{asked} {}", values.iter().map(|own| own.1.to_string()).collect::<Vec<_>>().join(" ")));
    }
    out.lines("sorted", &lines);
}

struct Made(usize);
impl viewer_foundation::tables::Statuses for Made {
    fn seen(&self, table: replay_data::rows::TableId) -> viewer_foundation::tables::Seen {
        use viewer_foundation::tables::Seen;
        if self.0 == 99 { return Seen::Complete }
        match (table.index() + self.0) % 5 {
            0 => Seen::Complete, 1 => Seen::NotRead, 2 => Seen::Truncated(table.index() as u32), 3 => Seen::Unavailable("gone".into()), _ => Seen::NotRecorded(Some(replay_data::scope::CaptureMode::Map)),
        }
    }
}
fn limitations(out: &mut Out) {
    use viewer_foundation::{perspective::Resolution, tables::{self, Limitations, Perspective, RowFacts}};
    let mut lines = Vec::new();
    for shift in [0, 1, 2, 3, 4, 99] { for turn in 0..4 {
        let facts = RowFacts { unreadable_naval_bases: turn, divisions: turn > 0, task_forces: turn > 1, unreadable_templates: turn, ship_counters: [None, Some(true), Some(false), None][turn], weather: turn == 2, weather_display: [None, Some(None), Some(Some("unavailable")), Some(Some("not recorded"))][turn] };
        lines.extend(tables::table_limitations(&Made(shift), &facts).into_lines());
    }
        let mut own = Limitations::default();
        own.note_aircraft(&Made(shift)); own.note_trains(&Made(shift)); own.note_fog_on_sight(&Made(shift)); own.note_point_lights();
        for count in 0..3 { own.note_battle_plan(count); own.note_raid_arrows(count, count / 2) }
        for resolution in [Resolution::Recorded, Resolution::Requested, Resolution::NoPlayer, Resolution::Absent("country slot 7".into())] { for fog in [false, true] { own.note_perspective(&Perspective { tag: "GER".into(), resolution: resolution.clone(), fog }) } }
        own.note_undecided_sight("UnitIntel"); own.note_fog_of_war(17, 0.0); own.note_fog_of_war(17, 0.12345); own.note_visibility_gap("RadarCoverage");
        for table in ["UnitIntel", "CountryIntel"] { tables::note_truncated_perspective(&mut own, table) }
        for count in [0, 1, 2, 8, 9] { tables::note_unreadable_names(&mut own, &(0..count).collect::<Vec<u32>>()) }
        lines.extend(own.into_lines());
    }
    out.lines("limitations", &lines);
}

pub fn facts(out: &mut Out, game: &str, user: &str, cache: &str) -> io::Result<()> {
    let mut none = Out::default();
    let read = crate::read(&mut none, game, user, cache, None)?;
    let (layers, land) = (&read.layers, &read.land);
    let loader = map_content::loader::Loader::new(layers);
    let defines = loader.defines()?;
    let english = localisation::read(layers, "english")?;
    texts(out, layers, land, &english)?;
    sheet(out, layers, read.decode)?;
    let states = crate::states(layers, &defines, land)?;
    sites(out, layers, land, &states)?;
    let fog = FogContent::load(layers, land, &defines)?;
    let mut lines = Vec::new();
    for (&province, own) in &land.definitions {
        lines.push(format!("{province} {} {} {}", fog.topology.land.contains(&province), fog.topology.sea.contains(&province), fog.topology.neighbors.get(&province).map_or("-".into(), |list| list.iter().map(u32::to_string).collect::<Vec<_>>().join(" "))));
        assert_eq!(own.kind == ProvinceKind::Land, fog.topology.land.contains(&province));
    }
    let own = &fog.defines;
    let mut all = own.intel_maximums.to_vec();
    all.push(own.radar_effect.into());
    all.extend(&own.map_cutoffs);
    all.push(own.air_icon_threshold);
    all.extend(own.air_detail_thresholds);
    all.push(own.air_plane_fuzzy_range);
    all.extend(own.naval_detail_thresholds);
    let known = viewer_foundation::visibility::template_reveal::Defines::load(&defines)?;
    all.extend([known.army_maximum, known.basic, known.standard]);
    all.extend(known.count);
    let border = viewer_foundation::border_power::Defines::load(&defines)?;
    all.extend([border.org, border.strength, border.victory]);
    lines.extend(all.iter().map(i64::to_string));
    let tints = viewer_foundation::allegiance::Tints::read(&defines)?;
    for own in [tints.ours, tints.allied, tints.enemy, tints.other] { lines.push(bits(&own)) }
    out.lines("fog content", &lines);
    numbers(out, &fog);
    limitations(out);
    let regions = content_reader_regions::regions::read(layers)?;
    let (terrain, _) = loader.terrain()?;
    let units = content_reader_key_names::unit_leader::sub_units(layers)?;
    let keys = crate::unit_keys(&units);
    let sea = TerrainSpeedContent::new(std::sync::Arc::new(terrain), &regions.regions, Ok(keys));
    let mut lines = Vec::new();
    for &area in regions.regions.keys().chain([&0, &99999]) { for class in [Ok(None), Ok(Some("destroyer")), Ok(Some("Submarine")), Ok(Some("carrier")), Ok(Some("nothing")), Err("no class")] {
        lines.push(format!("{area} {}", told(sea.movement(area, || class.map_err(str::to_owned)))));
    } }
    out.lines("sea terrain", &lines);
    Ok(())
}
