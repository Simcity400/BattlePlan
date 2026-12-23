//! The game's settings.txt and pdx_settings.txt, its keys, and the map's saved settings.
use super::{Random, one_line, option, read_blocks, said, write_blocks};
use content_reader_settings::{keybinds, map_settings as game_settings, settings::{self, Desktop, Display, MapOptions, SettingsKeys}};
use dashboard_core::{map_display::{CampaignMapSettings, MapGraphics, MapAudio, AirMission, PlanKind, MapTextKind}, map_settings::Store, protocol::{self, MapSetting}};
use std::{fmt::Write as _, fs, path::Path};

/// A settings.txt with every key the app reads, in the game's own form.
const FULL: &str = r#"language="l_german"
graphics={
	size={ x=2560 y=1440 }
	min_gui={ x=1920 y=1080 }
	gui_scale=1.500000
	gamma=50.000000
	refreshrate=144
	fullScreen=no
	borderless=yes
	shadows=no
	shadowSize=2048
	multi_sampling=8
	anisotropic_filtering=16
	gamma=50.000000
	vsync=yes
	adapter=0
	multisampling=2
}
sound_fx_volume=70.000000
music_volume=43.000000
master_volume=81.500000
voice_volume=33.300000
ambient_volume=12.000000
dev_master_volume=0.250000
scroll_speed=61.000000
camera_rotation_speed=50.000000
zoom_speed=49.000000
mouse_speed=50.000000
camera_speed=77.000000
camera_tilt=20.000000
corner_scrolling=no
lastplayer="A Player"
lasthost=""
outliner=no
event_sounds=yes
hide_daynight_cycle=yes
show_allied_plans=yes
counter_color_mode=0
template_counter=1
force_pow2_textures=no
debug_saves=0
autosave="MONTHLY"
keybind_profile="none such"
mapRenderingOptions={
	draw_terrain=yes
	draw_water=yes
	draw_borders=yes
	draw_trees=no
	draw_rivers=no
	draw_postfx=yes
	draw_sky=no
	draw_bloom=yes
	draw_tooltips=yes
	draw_hires_terrain=yes
	draw_citysprawl=no
	draw_shadows=no
	draw_weather_effects=no
	draw_water_reflections=no
	draw_units=no
	draw_buildings=no
	draw_map_full_res=no
	high_gfx_shaders=no
	texture_quality=1
}
unknown_block={ a=1 b={ c=2 } }
"#;
const PDX: &str = r#""System"={
	"language"={ version=0 value="l_english" }
}
"Graphics"={
	"display_mode"={ version=0 value="borderless_fullscreen" }
	"display_index"={ version=0 value="1" }
	"fullscreen_resolution"={ version=0 value="1920x1080" }
	"windowed_resolution"={ version=0 value="1600x900" }
	"refreshRate"={ version=0 value=60 }
}
"#;
const VALUES: [&str; 40] = ["yes", "no", "\"yes\"", "Yes", "0", "1", "2", "-1", "3", "256", "-0.5", "0.5", "1.4999", "1e3", "nan", "inf", "\"1.5\"", "\"\"", "{ }", "{ x=1 }", "{ y=2 x=1 }", "{ 1 2 }", "{ x = 640 y = 480 }", "{ x=a y=5 }", "{ x=5 y=a }", "{ x=a y=b }", "{ x=0 y=0 }", "{ x=-5 y=9 }",
    "2147483648", "0x10", "010", "99999999999", "\"a\nb\"", "word", "100.1", "100", "300", "@x", "@y", "{ x=@x y=@y }"];

fn case(settings: Option<Vec<u8>>, pdx: Option<Vec<u8>>, out: &mut Vec<Vec<u8>>) {
    let mark = u8::from(settings.is_some()) | u8::from(pdx.is_some()) << 1;
    out.extend([vec![mark], settings.unwrap_or_default(), pdx.unwrap_or_default()]);
}
/// One line changed, missing, doubled or moved, in the text or in a part of it.
fn changed(text: &str, turns: usize, random: &mut Random) -> Vec<u8> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    for _ in 0..turns {
        let at = random.below(lines.len());
        match random.below(6) {
            0 => { lines.remove(at); }
            1 => { let again = lines[at].clone(); lines.insert(random.below(lines.len()), again); }
            2 | 3 => {
                let value = VALUES[random.below(VALUES.len())];
                if let Some((key, _)) = lines[at].split_once('=') { let line = format!("{key}={value}"); if random.below(2) == 0 { lines[at] = line; } else { lines.insert(at, line); } }
            }
            4 => { let other = random.below(lines.len()); lines.swap(at, other); }
            _ => lines.insert(at, ["@x=5", "@y=yes", "}", "{", "=", "# a comment", "graphics={", "a", "\"", "x=y=z"][random.below(10)].to_owned()),
        }
        if lines.is_empty() { break; }
    }
    lines.join("\n").into_bytes()
}

pub fn inputs(work: &Path) {
    let mut random = Random(0x1234_5678_9abc_def1);
    let mut cases = Vec::new();
    case(None, None, &mut cases);
    case(None, Some(PDX.into()), &mut cases);
    case(Some(FULL.into()), None, &mut cases);
    case(Some(FULL.into()), Some(PDX.into()), &mut cases);
    case(Some(Vec::new()), Some(Vec::new()), &mut cases);
    case(Some([b"\xef\xbb\xbf", FULL.as_bytes()].concat()), Some([b"\xef\xbb\xbf", PDX.as_bytes()].concat()), &mut cases);
    case(Some(vec![b' '; 256 * 1024]), None, &mut cases);
    case(Some(vec![b' '; 256 * 1024 + 1]), None, &mut cases);
    case(Some(FULL.into()), Some(vec![b' '; 256 * 1024 + 1]), &mut cases);
    // Every value missing once, and every value as every other text.
    let lines: Vec<&str> = FULL.lines().collect();
    for at in 0..lines.len() {
        let mut fewer = lines.clone();
        fewer.remove(at);
        case(Some(fewer.join("\n").into_bytes()), Some(PDX.into()), &mut cases);
        let Some((key, _)) = lines[at].split_once('=') else { continue };
        for value in VALUES {
            let mut other = lines.clone();
            let line = format!("{key}={value}");
            other[at] = &line;
            case(Some(other.join("\n").into_bytes()), None, &mut cases);
        }
    }
    let pdx: Vec<&str> = PDX.lines().collect();
    for at in 0..pdx.len() {
        let mut fewer = pdx.clone();
        fewer.remove(at);
        case(Some(FULL.into()), Some(fewer.join("\n").into_bytes()), &mut cases);
    }
    for _ in 0..4_000 {
        let turns = 1 + random.below(6);
        let settings = changed(FULL, turns, &mut random);
        let turns = random.below(4);
        let pdx = (random.below(4) > 0).then(|| changed(PDX, turns, &mut random));
        case(Some(settings), pdx, &mut cases);
    }
    write_blocks(&cases, &work.join("settings.bin"));
    write_blocks(&saved(&mut random), &work.join("saved.bin"));
    write_blocks(&messages(&mut random), &work.join("messages.bin"));
}

fn desktops() -> Vec<Vec<Result<Desktop, String>>> {
    let desktop = |x, y, dpi: u32| Ok(Desktop { physical: [x, y], dpi: Ok(dpi) });
    vec![
        vec![],
        vec![desktop(3840, 2160, 144)],
        vec![desktop(1920, 1080, 96), desktop(2560, 1440, 120)],
        vec![Err("a monitor without a mode".into()), desktop(1280, 720, 96)],
        vec![Ok(Desktop { physical: [1366, 768], dpi: Err("no scale".into()) }), desktop(5120, 1440, 97)],
        vec![desktop(0, 1, 0), Err("second".into()), desktop(800, 600, 480)],
    ]
}
fn bits(value: f32) -> String { value.to_bits().to_string() }
fn pair(value: [u32; 2]) -> String { format!("{}x{}", value[0], value[1]) }

fn show_keys(keys: &SettingsKeys) -> String {
    let mut out = format!("{} ", keys.is_absent());
    for path in ["language", "autosave", "hide_daynight_cycle", "counter_color_mode", "master_volume", "camera_tilt", "corner_scrolling", "graphics", "unknown_block", "force_pow2_textures"] {
        let path = [path];
        write!(out, "{} {} {} {} {} {} / ", keys.has(&path), option(keys.bool_at(&path), |v| v.to_string()), option(keys.i32_at(&path), |v| v.to_string()), option(keys.f32_or_constructed(&path, 7.5), bits), option(keys.bool_or_constructed(&path, true), |v| v.to_string()), option(keys.string_at(&path), |v| one_line(&String::from_utf8_lossy(&v)))).unwrap();
    }
    for path in [["graphics", "size"], ["graphics", "min_gui"], ["graphics", "gui_scale"], ["maprenderingoptions", "texture_quality"]] {
        write!(out, "{} {} {} / ", option(keys.i32_at(&path), |v| v.to_string()), option(keys.f32_or_constructed(&path, 7.5), bits), said(keys.point_at(&path), |p| format!("{:?}", p))).unwrap();
    }
    write!(out, "{} {} {}", keys.force_pow2_textures(), keys.texture_decode().force_pow2_textures, option(keys.language(), |v| one_line(&v))).unwrap();
    out
}
fn show_display(display: &Display) -> String {
    let clamps: Vec<String> = display.clamps.iter().map(|clamp| format!("{} {} {}", option(clamp.gui_scale, bits), option(clamp.size, pair), clamp.borderless)).collect();
    let mut out = format!("[{}] {} {} {:?} {}", clamps.join(", "), option(display.size, |s| format!("{}x{}", s[0], s[1])), pair(display.min_gui), display.mode, display.display_index);
    for set in desktops() {
        write!(out, " | {} {} {} {}", option(display.window(&set), |(desktop, window)| format!("{} {window:?}", pair(desktop.physical))), option(display.frame(&set), pair), option(display.stretch(&set), bits), said(display.screen_scale_result(&set), bits)).unwrap();
        if let Some(Ok(first)) = set.first() { write!(out, " {}", bits(display.effective_gui_scale(first.clone()))).unwrap(); }
    }
    for (frame, scale) in [([0, 0], 1.0_f32), ([1920, 1080], 1.3), ([1024, 4096], 0.7), ([2560, 600], 0.0)] { write!(out, " {}", bits(display.interface_to_frame(frame, scale))).unwrap(); }
    out
}
fn show_audio(audio: &MapAudio) -> String { [audio.master, audio.ambient, audio.units, audio.combat, audio.interface, audio.voice, audio.music, audio.gain(audio.units)].map(bits).join(" ") }

pub fn answers(out: &mut String, work: &Path, game: &str) {
    let blocks = read_blocks(&work.join("settings.bin"));
    let users = work.join("users");
    for (at, case) in blocks.chunks(3).enumerate() {
        // A folder for each case, since the app keeps what it has read of a file. The Blood side reads them too.
        let user = users.join(at.to_string());
        fs::create_dir_all(&user).unwrap();
        if case[0][0] & 1 != 0 { fs::write(user.join("settings.txt"), &case[1]).unwrap(); }
        if case[0][0] & 2 != 0 { fs::write(user.join("pdx_settings.txt"), &case[2]).unwrap(); }
        let keys = SettingsKeys::read(&case[1]);
        let (options, unread) = MapOptions::read(&keys);
        writeln!(out, "{at} keys | {}", show_keys(&keys)).unwrap();
        writeln!(out, "{at} options | {} {} {} {} | {}", options.day_night, options.allied_plans, options.country_counter_colours, options.nato_counters, one_line(&unread.join("; "))).unwrap();
        writeln!(out, "{at} audio | {} | {}", show_audio(&game_settings::game_audio(&keys)), bits(game_settings::game_dev_master(&keys))).unwrap();
        writeln!(out, "{at} display | {}", said(settings::read_display(&user), |display| show_display(&display))).unwrap();
        writeln!(out, "{at} file | {}", said(settings::read_keys(&user), |keys| show_keys(&keys))).unwrap();
        writeln!(out, "{at} game | {}", said(game_settings::read_game(&user), |game| format!("{} {}", serde_json::to_string(&game.graphics).unwrap(), serde_json::to_string(&game.audio).unwrap()))).unwrap();
        if at % 25 == 0 { writeln!(out, "{at} binds | {}", said(keybinds::read_keybinds(Path::new(game), &user), |binds| format!("{} {}", binds.named.len(), one_line(&binds.notices.join("; "))))).unwrap(); }
    }
    let binds = keybinds::read_keybinds(Path::new(game), &users.join("0")).unwrap();
    for (name, bind) in &binds.named { writeln!(out, "bind {name} {} {:?}", bind.file, bind.keys).unwrap(); }
}

// --- the map's saved settings ---------------------------------------------------------------------------------

const KEYS: [&str; 6] = ["$global", "00ff", "00ff/widget/a", "00ff/widget/b/widget/c", "abcd", "abcd/widget/a"];
fn a_value(random: &mut Random) -> &'static str { ["true", "false", "null", "1", "2", "4", "8", "3", "0", "100", "100.5", "33.3", "-1", "0.1", "1e2", "256", "\"yes\"", "[]", "{}", "1.0", "-0.0", "4294967296"][random.below(22)] }
fn a_good_value(name: &str, random: &mut Random) -> &'static str {
    match name {
        "samples" => ["1", "2", "4", "8"][random.below(4)],
        "textureQuality" => ["0", "1", "2"][random.below(3)],
        "master" | "ambient" | "units:" | "combat" | "interface" | "voice" | "music" => ["0", "100", "33.3", "0.1", "12.5", "99.99999"][random.below(6)],
        _ => ["true", "false"][random.below(2)],
    }
}
fn a_part(names: &[String], random: &mut Random, wrong: bool) -> String {
    let mut fields = Vec::new();
    for _ in 0..random.below(5) {
        let name = &names[random.below(names.len())];
        if !wrong && fields.iter().any(|field: &String| field.starts_with(&format!("\"{name}\":"))) { continue; }
        let value = if wrong && random.below(3) == 0 { a_value(random) } else { a_good_value(name, random) };
        fields.push(format!("\"{name}\":{value}"));
    }
    if wrong && random.below(12) == 0 { fields.push("\"other\":1".into()); }
    format!("{{{}}}", fields.join(","))
}
/// Texts of the file `map-settings.json`, right ones and wrong ones.
fn saved(random: &mut Random) -> Vec<Vec<u8>> {
    let names = |text: String| -> Vec<String> { serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&text).unwrap().keys().cloned().collect() };
    let graphics = names(serde_json::to_string(&MapGraphics::default()).unwrap());
    let audio: Vec<String> = names(serde_json::to_string(&MapAudio::default()).unwrap()).into_iter().filter(|name| name != "units").collect();
    let mut texts: Vec<Vec<u8>> = ["", "{}", " { } ", "[]", "null", "{\"$global\":{}}", "{\"$global\":null}", "{\"a\":{},\"a\":{}}", "{\"a\":{\"graphics\":{}}} x", "{\"\\u0024global\":{\"graphics\":{\"water\":false}}}", "\u{feff}{}", "{\"a\":{\"visualMods\":[]}}", "{\"a\":{\"visualMods\":null}}", "{\"a\":{\"visualMods\":[{\"id\":\"\",\"name\":\"\"}]}}"].iter().map(|text| text.as_bytes().to_vec()).collect();
    for turn in 0..3_000 {
        let wrong = turn % 3 == 0;
        let mut entries = Vec::new();
        for key in KEYS {
            if random.below(2) == 0 { continue; }
            let mut parts = Vec::new();
            if random.below(3) > 0 { parts.push(format!("\"graphics\":{}", a_part(&graphics, random, wrong))); }
            if random.below(3) > 0 { parts.push(format!("\"audio\":{}", a_part(&audio, random, wrong))); }
            if random.below(3) == 0 {
                let mods: Vec<String> = (0..random.below(4)).map(|_| { let id = random.below(if wrong { 4 } else { 1000 }); format!("{{\"id\":\"{id}\",\"name\":\"The \\\"{id}\\\" ä\\n\"}}") }).collect();
                parts.push(format!("\"visualMods\":[{}]", mods.join(",")));
            }
            if wrong && random.below(20) == 0 { parts.push("\"extra\":[]".into()); }
            entries.push(format!("\"{key}\":{{{}}}", parts.join(",")));
        }
        let mut text = format!("{{{}}}", entries.join(","));
        if wrong && random.below(10) == 0 { let mut at = random.below(text.len()); while !text.is_char_boundary(at) { at -= 1; } text.truncate(at); }
        texts.push(text.into_bytes());
    }
    texts
}

/// Messages between the app and its map.
fn messages(random: &mut Random) -> Vec<Vec<u8>> {
    let mut texts = Vec::new();
    for _ in 0..4_000 {
        let mut text = String::from("{");
        let fields = ["slot", "tag", "sequence", "aircraft", "state", "country", "countrySlot", "countryPinned", "fog", "mapMode", "mapModeSlots", "pickerHidden", "observed", "token", "label", "unavailable", "setting", "kind", "reason", "graphics"];
        let sets: [&[usize]; 5] = [&[0, 1, 2], &[3, 4], &[5, 6, 7, 8, 9, 10, 11, 12], &[13, 14, 15], &[16]];
        let set = sets[random.below(5)];
        let mut first = true;
        for &field in set {
            if random.below(12) == 0 { continue; }
            if !first { text.push(','); }
            first = false;
            let value: String = match fields[field] {
                "state" => ["{\"kind\":\"loading\"}", "{\"kind\":\"ready\"}", "{\"kind\":\"refused\",\"reason\":\"why\"}", "{\"reason\":\"why\",\"kind\":\"refused\"}", "{\"kind\":\"refused\"}", "{\"kind\":\"ready\",\"reason\":\"x\"}", "\"ready\"", "{}"][random.below(8)].into(),
                "setting" => ["\"dayNight\"", "\"alliedPlans\"", "\"fog\"", "\"Fog\"", "1"][random.below(5)].into(),
                "mapModeSlots" => ["[]", "[\"a\",\"b\"]", "null", "[1]"][random.below(4)].into(),
                "countryPinned" | "fog" | "pickerHidden" => ["true", "false", "true", "null", "0"][random.below(5)].into(),
                "slot" | "countrySlot" | "sequence" | "observed" => ["0", "7", "4294967295", "4294967296", "18446744073709551615", "-1", "1.5", "null"][random.below(8)].into(),
                _ => ["\"GER\"", "\"ä \\u00e4\"", "null", "\"\"", "\"x\\ny\"", "5"][random.below(6)].into(),
            };
            write!(text, "\"{}\":{value}", fields[field]).unwrap();
        }
        if random.below(20) == 0 { if !first { text.push(','); } text.push_str("\"more\":1"); }
        text.push('}');
        texts.push(text.into_bytes());
    }
    for text in ["\"map\"", "\"fly\"", "\"walk\"", "\"Map\"", "null"] { texts.push(text.as_bytes().to_vec()); }
    texts
}

fn show_parts(map: &MapGraphics) -> String {
    let mut out = String::new();
    for part in [map.land_borders(), map.sea_borders(), map.demilitarized_zones(), map.strait_crossings(), map.rails(), map.railway_bridges(), map.supply_trains(), map.unit_figures(), map.aircraft(), map.plan_labels(), map.counter(map.land_counters)] { out.push(if part { '1' } else { '0' }); }
    for mission in [AirMission::Patrol, AirMission::Reconnaissance, AirMission::Support, AirMission::Bombing, AirMission::Combat, AirMission::Kamikaze, AirMission::Supply, AirMission::Missile] { out.push(if map.air_mission(mission) { '1' } else { '0' }); }
    for kind in [PlanKind::Front, PlanKind::Offensive, PlanKind::Movement, PlanKind::Invasion, PlanKind::Paradrop, PlanKind::Raid, PlanKind::TradeRoute] { out.push(if map.plan(kind) { '1' } else { '0' }); }
    for kind in [MapTextKind::FakeDivisions, MapTextKind::RailwayGuns, MapTextKind::Bombardments, MapTextKind::Generals, MapTextKind::Paradrops, MapTextKind::Resistance, MapTextKind::Buildings] { out.push(if map.map_text(kind) { '1' } else { '0' }); }
    out
}

/// `LOCALAPPDATA` and `APPDATA` point below the work folder: `compare.py` sets them.
pub fn documents(out: &mut String, work: &Path) {
    let file = platform::data_dir().unwrap().join("map-settings.json");
    assert!(file.starts_with(work), "the comparison writes only below its own folder");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    // The words of serde's own refusals are not compared, only that there is one: `?`.
    let shown_file = file.display().to_string();
    let refused = |why: String| if why.contains(" at line ") || why.contains("EOF") { "!?".to_owned() } else { format!("!{}", why.replace(&shown_file, "FILE")) };
    for (at, text) in read_blocks(&work.join("saved.bin")).iter().enumerate() {
        fs::write(&file, text).unwrap();
        let mut store = Store::open();
        writeln!(out, "{at} open | {}", store.check().map_or_else(refused, |()| "ok".into())).unwrap();
        for key in KEYS {
            let shown = store.get(key);
            writeln!(out, "{at} get {key} | {} | {}", serde_json::to_string(&shown).unwrap(), show_parts(&shown.graphics)).unwrap();
        }
        let key = KEYS[at % KEYS.len()];
        for setting in [MapSetting::DayNight, MapSetting::AlliedPlans, MapSetting::Fog] { writeln!(out, "{at} flipped | {}", said(store.flipped(key, setting), |settings| serde_json::to_string(&settings).unwrap())).unwrap(); }
        let answer = store.flip(key.into(), if at % 2 == 0 { MapSetting::DayNight } else { MapSetting::AlliedPlans }).map(|_| ()).map_err(|why| why.to_string());
        writeln!(out, "{at} flip | {} | {} {}", answer.map_or_else(refused, |()| "ok".into()), store.generation(), one_line(&String::from_utf8_lossy(&fs::read(&file).unwrap()))).unwrap();
        let mut settings = CampaignMapSettings::default();
        settings.graphics.samples = Some([1, 2, 3, 8][at % 4]);
        let answer = store.save("abcd".into(), settings).map(|_| ()).map_err(|why| why.to_string());
        writeln!(out, "{at} save | {} | {} {}", answer.map_or_else(refused, |()| "ok".into()), store.generation(), one_line(&String::from_utf8_lossy(&fs::read(&file).unwrap()))).unwrap();
    }
    for (at, text) in read_blocks(&work.join("messages.bin")).iter().enumerate() {
        fn again<T: serde::de::DeserializeOwned + serde::Serialize>(text: &[u8]) -> String { serde_json::from_slice::<T>(text).map_or("!".into(), |value| serde_json::to_string(&value).unwrap()) }
        writeln!(out, "{at} message | {} | {} | {} | {} | {} | {}", again::<protocol::ObservedCountry>(text), again::<protocol::FlyAircraftStatus>(text), again::<protocol::MapOptions>(text), again::<protocol::MapModeChoice>(text), again::<protocol::MapToggle>(text), again::<protocol::CameraMode>(text)).unwrap();
    }
    writeln!(out, "default | {}", serde_json::to_string(&protocol::MapOptions::default()).unwrap()).unwrap();
}
