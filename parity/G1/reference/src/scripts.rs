use std::path::Path;

use app_state::app::{App, AppEffect};
use app_state::document::SaveEffect;
use app_state::export::Exporting;
use app_state::keys::ACTIONS;
use app_state::layout::{OptionKind, Placement};
use app_state::machine::{Machine, Outcome};
use app_state::map::MapView;
use app_state::map_settings::{Sound, Switch};
use app_state::pages::{Edit, Pages, Panel};
use app_state::session::{Campaign, CampaignNotes};
use app_state::settings::Settings;
use app_state::widget_defaults::Key;
use serde_json::{Value, json};

use crate::answers::{FoldersFile, LaunchFile, StartFile, start, step};
use crate::random::Random;
use crate::tell::j;

const PATHS: [&str; 8] = ["C:/c/a.battleplan", "C:\\c\\a.battleplan", "C:/c/b.battleplan", "c:/c/b.battleplan", "D:/x/c.battleplan", "C:/c/Übungen/d.battleplan", "C:/c/e.battleplan", "relative/f.battleplan"];
const FOLDERS: [&str; 6] = ["C:/games/Hearts", "D:\\user", "E:/recordings", "not full", "\\\\server\\share\\r", "C:/games/hearts"];
const SHELVES: [&str; 5] = ["C:/c", "c:\\c\\", "C:/", "D:/x", "E:/recordings"];
const TAGS: [&str; 6] = ["GER", "SOV", "ENG", "GER#5", " ", "ITA"];
const TEXTS: [&str; 10] = ["", " ", "a", "Overview", "My Page", " über  ", "“quoted”", "Default", "line\nbreak", "\u{1f600}"];
const WORDS: [&str; 5] = ["full", "no such file", "“x” failed", "a\nb", "\u{0}\u{7f}"];

fn share(rng: &Random) -> Value {
    let d = *rng.pick(&[1_u64, 2, 3, 4, 5, 6, 7, 12, 24]);
    json!(j(&app_state::share::Share::new(rng.below(d + 1) as u32, d as u32)).trim_matches('"'))
}

fn extent(rng: &Random) -> Value {
    let first = rng.within(-100, 3000);
    json!({ "first": first, "last": first + rng.within(if rng.chance(3) { -5 } else { 0 }, 4000) })
}

fn recording(rng: &Random, path: &Value, held: Option<&Value>) -> Value {
    let count = rng.within(if rng.chance(5) { 0 } else { 1 }, 4) as u64;
    let branches: Vec<Value> = (0..count)
        .map(|id| {
            let extent = extent(rng);
            let first = extent["first"].as_i64().unwrap();
            let gaps: Vec<Value> = (0..rng.below(3)).map(|at| json!({ "first": first + at as i64 * 50 + 10, "last": first + at as i64 * 50 + rng.within(10, 40) })).collect();
            let joins: Vec<Value> = (0..rng.below(3))
                .map(|at| json!({ "segment": format!("s{at}"), "at": first + 5, "evidence": rng.pick(&["Confirmed", "Unconfirmed", "Unrecorded", "Chosen"]), "parent": "p0", "choices": [{ "segment": "p0", "extent": { "first": 0, "last": 5 } }, { "segment": "p1", "extent": { "first": 0, "last": 9 } }] }))
                .collect();
            json!({ "id": id * 3 % 7, "player_slot": if rng.chance(50) { json!(rng.below(4)) } else { Value::Null }, "extent": extent, "gaps": gaps, "fork": if rng.chance(30) { json!(first) } else { Value::Null }, "joins": joins, "main": rng.chance(40) })
        })
        .collect();
    let levels = match rng.below(4) {
        0 => json!("Unread"),
        1 => json!({ "Read": [2.0, 0.5, 0.2, 0.1, 0.0] }),
        2 => json!({ "Read": [9.0, 1.0, 0.000_1, 0.3, 0.05] }),
        _ => json!({ "Missing": "no defines" }),
    };
    if let Some(held) = held
        && rng.chance(75)
    {
        let mut next = held.clone();
        next["revision"] = json!(format!("v{}", rng.below(9)));
        next["map_levels"] = levels;
        if rng.chance(50) {
            for branch in next["branches"].as_array_mut().unwrap() {
                branch["extent"]["last"] = json!(branch["extent"]["last"].as_i64().unwrap() + rng.within(0, 500));
            }
        }
        return next;
    }
    let notices = if rng.chance(20) { json!([{ "Damaged": { "parts": 2, "detail": "x" } }, { "EventLoss": { "after": 1, "hour": 7 } }]) } else { json!([]) };
    json!({ "id": format!("r{}", rng.below(4)), "origin": format!("o{}", rng.below(2)), "revision": format!("v{}", rng.below(9)), "path": path, "name": rng.pick(&["Campaign", "Zweite", "C"]), "branches": branches, "notices": notices, "map_levels": levels })
}

fn place(rng: &Random) -> Value {
    json!({ "x": rng.between(-100.0, 5000.0), "z": rng.between(0.0, 2000.0), "height": rng.between(10.0, 900.0) })
}

fn option_value(rng: &Random, kind: Option<&OptionKind>) -> Value {
    let rows = |rng: &Random| -> Vec<String> { (0..rng.below(8)).map(|_| rng.pick(&["Military Factories", "Dockyards", "a", "b", "c", "d", "e"]).to_string()).collect() };
    if rng.chance(85) {
        match kind {
            Some(OptionKind::Choice { choices, .. }) => return json!({ "Choice": rng.pick(choices) }),
            Some(OptionKind::Toggle { .. }) => return json!({ "Toggle": rng.chance(50) }),
            Some(OptionKind::Count { min, max, .. }) => return json!({ "Count": if rng.chance(20) { Value::Null } else { json!(rng.within(i64::from(*min).max(0) - 1, i64::from(*max) + 1).max(0)) } }),
            Some(OptionKind::Number { min, max }) => return json!({ "Number": if rng.chance(20) { Value::Null } else { json!(rng.within((*min).max(-5000), (*max).min(5000))) } }),
            Some(OptionKind::Country) => return if rng.chance(20) { json!("NoCountry") } else { json!({ "Country": if rng.chance(30) { Value::Null } else { json!(rng.pick(&TAGS)) } }) },
            Some(OptionKind::Countries) => return json!({ "Countries": if rng.chance(30) { vec![] } else { vec!["GER", "SOV"] } }),
            Some(OptionKind::Row { .. }) => return json!({ "Row": if rng.chance(30) { Value::Null } else { json!("a") } }),
            Some(OptionKind::Rows { .. } | OptionKind::Keys) => return json!({ "Rows": rows(rng) }),
            Some(OptionKind::Text { .. }) => return json!({ "Text": rng.pick(&TEXTS) }),
            None => {}
        }
    }
    let rows = rows(rng);
    rng.pick(&[json!({ "Choice": "all" }), json!({ "Toggle": true }), json!({ "Count": 4 }), json!({ "Number": -7 }), json!({ "Country": "GER" }), json!("NoCountry"), json!({ "Rows": rows }), json!({ "Text": "t" })]).clone()
}

fn time(rng: &Random) -> Value {
    let from = rng.within(-10, 3000);
    rng.pick(&[json!("Follow"), json!("Campaign"), json!({ "Pin": from }), json!({ "Range": { "from": from, "to": from + rng.within(-3, 900) } })]).clone()
}

fn table(rng: &Random) -> Value {
    json!({ "height": rng.pick(&["Compact", "Normal", "Comfortable"]), "bars": rng.pick(&["Every", "Sorted", "Off"]), "rank": rng.chance(50), "sort": { "column": "c", "descending": rng.chance(50) }, "order": ["b", "a"], "columns": { "a": { "width": rng.within(30, 300) }, "b": { "shown": false } } })
}

fn view(rng: &Random, app: &App, kind: Option<&str>) -> Value {
    let views = &app.pages().catalogue().views;
    let same: Vec<_> = views.iter().filter(|entry| kind.is_none_or(|kind| entry.view.kind == kind)).collect();
    if same.is_empty() || rng.chance(4) { json!({ "kind": "gone", "view": "default" }) } else { json!(rng.pick(&same).view) }
}

fn change(rng: &Random, app: &App, placement: Option<&Placement>) -> Value {
    let kind = placement.map(|placement| placement.view.kind.clone());
    let entry = placement.and_then(|placement| app.pages().catalogue().view(&placement.view));
    match rng.below(14) {
        0 => json!({ "View": view(rng, app, kind.as_deref()) }),
        1..=5 => {
            let options: Vec<_> = entry.map(|entry| entry.options.iter().collect()).unwrap_or_default();
            if options.is_empty() { return json!({ "Option": ["none", { "Toggle": true }] }) }
            let option = *rng.pick(&options);
            if rng.chance(15) { json!({ "UseDefault": option.name }) } else { json!({ "Option": [option.name, option_value(rng, Some(&option.kind))] }) }
        }
        6 => json!({ "Countries": rng.pick(&[json!("Follow"), json!("All"), json!({ "Group": "Humans" }), json!({ "Ever": { "Faction": "axis" } }), json!({ "Group": { "Top": 5 } })]) }),
        7 => json!({ "Time": time(rng) }),
        8 => json!({ "Title": rng.pick(&[Value::Null, json!("Mine"), json!("  "), json!(" Wars ")]) }),
        9 => json!({ "Zoom": rng.pick(&[100, 50, 200, 49, 201, 125]) }),
        10 => json!({ "Reads": rng.pick(&[json!("Shown"), json!({ "Role": 0 }), json!({ "Role": 1 }), json!({ "Role": 5 })]) }),
        11 => json!({ "Table": table(rng) }),
        12 => json!({ "Folded": ["x", "y"] }),
        _ => {
            let Some(placement) = placement else { return json!({ "Stack": [] }) };
            if rng.chance(40) {
                let mut next = json!(placement);
                next["zoom"] = json!(150);
                next["time"] = time(rng);
                return json!({ "Settings": next });
            }
            let views: Vec<String> = app.pages().catalogue().views.iter().filter(|entry| entry.view.kind == placement.view.kind).map(|entry| entry.view.view.clone()).collect();
            let stack: Vec<Value> = (0..rng.below(4)).map(|at| json!({ "view": views.get(at as usize).cloned().unwrap_or_else(|| "none".to_owned()), "weight": rng.within(0, 1500) })).collect();
            json!({ "Stack": stack })
        }
    }
}

fn theme(rng: &Random) -> Value {
    let built: Vec<_> = app_state::look::built_ins().collect();
    let mut theme = json!(app_state::look::built_in_theme(built[rng.below(built.len() as u64) as usize]));
    theme["id"] = json!(format!("theme-{}", rng.below(4)));
    theme["name"] = json!(rng.pick(&["Mine", "mine ", "Dusk", " ", "BattlePlan", "Neu"]));
    if rng.chance(20) {
        theme.as_object_mut().unwrap().remove(if rng.chance(50) { "dark" } else { "light" });
    }
    if rng.chance(20) {
        theme["style"]["backdrop"] = rng.pick(&[json!("Clear"), json!("Solid"), json!({ "Image": "0123456789abcdef0123456789abcdef.png" })]).clone();
    }
    if rng.chance(10) && theme.get("dark").is_some() {
        theme["dark"]["accent"] = json!(rng.pick(&["#12g", "#ff00aa", "oklch(0.7 0.1 40)", "red"]));
    }
    theme
}

fn chords(rng: &Random) -> Value {
    let count = rng.below(4);
    json!((0..count).map(|_| *rng.pick(&["Ctrl+K", "F2", "Shift+A", "Ctrl+Shift+F11", "Space", "Alt+Up", "7", "Num +"])).collect::<Vec<_>>())
}

fn switch(rng: &Random) -> Value {
    json!(rng.pick(&Switch::ALL[..]))
}

fn set(value: &mut Value, path: &str, next: Value) {
    let mut at = value;
    let parts: Vec<&str> = path.split('/').collect();
    for part in &parts[..parts.len() - 1] {
        if at.get(*part).is_none() {
            at[*part] = json!({});
        }
        at = &mut at[*part];
    }
    at[parts[parts.len() - 1]] = next;
}

fn change_settings(rng: &Random, value: &mut Value) {
    let flag = json!(rng.chance(50));
    let (path, next): (String, Value) = match rng.below(40) {
        0 => ("appearance/scheme".into(), json!(rng.pick(&["System", "Light", "Dark"]))),
        1 => ("appearance/theme".into(), json!(rng.pick(&["battleplan", "theme-1", "nosuch"]))),
        2 => ("appearance/motion".into(), json!(rng.pick(&["System", "Full", "Reduced"]))),
        3 => ("appearance/chart_motion".into(), json!(rng.pick(&["Snappy", "Smooth", "Cinematic"]))),
        4 => ("appearance/colour_saturation".into(), json!(rng.within(45, 205))),
        5 => ("appearance/country_colours".into(), json!(rng.pick(&["Fixed", "Raw"]))),
        6 => ("typography/size".into(), json!(rng.within(11, 21))),
        7 => ("sidebar_icons/map".into(), json!({ "colour": rng.pick(&[json!("#ff0000"), Value::Null, json!("no colour")]), "icon": rng.pick(&[Value::Null, json!({ "Named": "anchor" }), json!({ "Image": "nothing" })]) })),
        8 => ("widget_icons/scoreboard".into(), json!({ "colour": "#00ff00", "icon": null })),
        9 | 10 => {
            let themes: Vec<Value> = (0..rng.below(4)).map(|_| theme(rng)).collect();
            ("themes".into(), json!(themes))
        }
        11 => ("backdrops".into(), json!([{ "name": "0123456789abcdef0123456789abcdef.png", "label": "Pic" }])),
        12 => ("sidebar/shown".into(), flag),
        13 => ("sidebar/width".into(), json!(rng.within(195, 405))),
        14 => ("folders/game".into(), json!(rng.pick(&FOLDERS))),
        15 => ("review_folders".into(), flag),
        16 => ("map/interface_scale".into(), json!(rng.pick(&[90, 100, 49, 125, 300, 200]))),
        17 => ("map/map_scale".into(), rng.pick(&[Value::Null, json!(150), json!(301)]).clone()),
        18 => ("map/frame_limit".into(), rng.pick(&[Value::Null, json!(60), json!(0)]).clone()),
        19 => ("map/fog".into(), flag),
        20 => ("map/muted".into(), flag),
        21 => ("map/overlay".into(), json!({ "x": rng.within(0, 10_005), "y": 9 })),
        22 => ("map/choices/samples".into(), json!(rng.pick(&[1, 2, 3, 4, 8]))),
        23 => ("map/choices/texture".into(), json!(rng.pick(&["High", "Medium", "Low"]))),
        24 => (format!("map/choices/volumes/{}", j(rng.pick(&Sound::ALL[..])).trim_matches('"')), json!(rng.within(0, 102))),
        25 | 26 => (format!("map/choices/switches/{}", switch(rng).as_str().unwrap()), flag),
        27 => ("map/choices/visual_mods".into(), json!([{ "id": "m1", "name": "Mod" }])),
        28 => ("channel".into(), json!(rng.pick(&["Stable", "Nightly"]))),
        29 => ("export_backend".into(), rng.pick(&[json!("Auto"), json!("MediaFoundation"), json!({ "Ffmpeg": null }), json!({ "Ffmpeg": "C:/ffmpeg.exe" })]).clone()),
        30 => ("catalogue".into(), json!({ "look": "Gallery" })),
        31 => ("show_hidden".into(), flag),
        32 => ("windows/battle".into(), json!({ "land": "Map", "folds": { "land.Equipment": true, "naval.Fleet": false }, "choices": { "land.Course": rng.below(7), "naval.Ships": 1 } })),
        33 => ("windows/designs".into(), json!([{ "recording": "r", "branch": 1, "source": "s", "hour": 5, "edit": "{}", "name": rng.pick(&[Value::Null, json!("N")]) }])),
        34 | 35 => {
            let key = *rng.pick(&Key::EVERY[..]);
            let (token, _) = *rng.pick(key.values());
            let next = app_state::widget_defaults::WidgetDefaults::default().with(key, Some(token));
            let mut widgets = value.get("widgets").cloned().unwrap_or_else(|| json!({}));
            for (name, held) in json!(next).as_object().unwrap() {
                widgets[name] = held.clone();
            }
            ("widgets".into(), widgets)
        }
        36 | 37 => (format!("keys/{}", rng.pick(&ACTIONS[..]).id()), chords(rng)),
        38 => ("appearance/smooth_numbers".into(), flag),
        _ => ("map/diagnostics".into(), flag),
    };
    set(value, &path, next);
}

fn listed(rng: &Random, app: &App) -> (String, String) {
    let entries = app.library().entries();
    if entries.is_empty() || rng.chance(30) { return (format!("r{}", rng.below(4)), (*rng.pick(&PATHS)).to_owned()) }
    let entry = rng.pick(entries);
    (entry.id.0.clone(), entry.path.to_string_lossy().into_owned())
}

fn entries(rng: &Random) -> Vec<Value> {
    let name = |at: usize| if rng.chance(30) { rng.pick(&["Same", "same", "Übung"]).to_string() } else { format!("N{at}") };
    let one = |(at, path): (usize, &&str)| {
        let unread = if rng.chance(12) { json!("cut") } else { Value::Null };
        json!({ "id": if rng.chance(15) { String::new() } else { format!("r{}", at % 4) }, "path": path, "name": name(at), "unread": unread })
    };
    PATHS.iter().chain(&["C:/c/deep/er/a.battleplan", "C:/c/deep/a.battleplan"]).filter(|_| rng.chance(60)).enumerate().map(one).collect()
}

fn some_paths(rng: &Random, app: &App) -> Vec<Value> {
    (0..rng.below(4)).map(|_| json!(listed(rng, app).1)).collect()
}

fn late_reads(rng: &Random, app: &App) -> Value {
    let folder = if rng.chance(85) { json!(app.library().folder()) } else { json!("C:/other") };
    let stamp = |rng: &Random| if rng.chance(20) { Value::Null } else { json!([rng.below(3), rng.next()]) };
    let read: Vec<Value> = entries(rng).into_iter().take(2).map(|entry| json!([entry, stamp(rng)])).collect();
    json!([if folder.is_null() { json!("C:/c") } else { folder }, read])
}

fn library_answer(rng: &Random, app: &App, token: &Value) -> (String, Value) {
    if rng.chance(15) { return ("Read".to_owned(), late_reads(rng, app)); }
    let reading = json!(some_paths(rng, app));
    let looks = app.library().kind() == "listed";
    let kind = if rng.chance(6) { rng.pick(&["Named", "Listed", "Looked"]) } else if looks { "Looked" } else if rng.chance(20) { "Named" } else { "Listed" };
    let value = match kind {
        "Named" => json!([token, entries(rng)]),
        "Listed" => json!([token, [entries(rng), reading]]),
        _ => json!([token, [if rng.chance(35) { Value::Null } else { json!(entries(rng)) }, reading]]),
    };
    (kind.to_owned(), value)
}

fn note(rng: &Random, app: &App) -> Value {
    let id = format!("r{}", rng.below(4));
    let colour = rng.pick(&[Value::Null, json!([1, 2, 255]), json!([0, 0, 0])]).clone();
    match rng.below(11) {
        0 => json!({ "Rename": [id, rng.pick(&TEXTS)] }),
        1 => json!({ "Flag": [id, rng.pick(&[Value::Null, json!("GER"), json!(" ")])] }),
        2 => {
            let (id, path) = listed(rng, app);
            json!({ "Pin": [id, path, rng.chance(70)] })
        }
        3 => json!({ "Faction": [id, "axis", { "colour": colour, "name": rng.pick(&[Value::Null, json!("Axis")]) }] }),
        4 => json!({ "CountryColour": [id, "GER", colour] }),
        5 | 6 => json!({ "Join": [id, format!("s{}", rng.below(3)), rng.pick(&[Value::Null, json!("p0"), json!("p1"), json!("p9")])] }),
        7 => json!({ "Aircraft": [id, rng.pick(&[Value::Null, json!("fw190"), json!("bf109")])] }),
        8 => json!({ "Shared": [rng.pick(&["axis", "allies"]), colour] }),
        9 => json!({ "ColourSet": { "id": format!("set{}", rng.below(2)), "name": rng.pick(&["S", " "]), "entries": [{ "faction": "axis", "colour": [9, 8, 7], "name": null }] } }),
        _ => json!({ "DropColourSet": "set1" }),
    }
}

fn board(rng: &Random, app: &App) -> Option<Value> {
    let Exporting::Configuring { job, .. } = app.export().state() else { return None };
    let mut board = job.framed.board.clone();
    let (at, size) = (job.at(), job.size());
    let grid = GRID;
    let least = |placement: &Placement| app.pages().catalogue().least_rows(&placement.view);
    let sheet = app_state::export::Sheet { grid, band: 40.0, least: &least };
    let ids: Vec<_> = board.tiles.iter().map(app_state::export::Tile::id).chain([app_state::export::MAP_TILE]).collect();
    let (one, other) = (*rng.pick(&ids), *rng.pick(&ids));
    let placed = app_state::export::Placed { x: rng.between(-0.2, 1.0), y: rng.between(-0.2, 1.0), w: rng.between(0.0, 1.0), h: rng.between(0.0, 1.0) };
    board = Box::new(match rng.below(8) {
        0 => board.arranged(at.0, *rng.pick(&[app_state::export::Arrange::Grid, app_state::export::Arrange::Page, app_state::export::Arrange::Viewport, app_state::export::Arrange::Beside, app_state::export::Arrange::Corners])),
        1 => board.swapped(at, &sheet, one, other),
        2 => board.put(at, &sheet, one, placed),
        3 => board.without(size, one),
        4 => board.showing(size, one),
        5 => {
            let shown = app.pages().placements();
            if shown.is_empty() { return None }
            board.with(size, app_state::export::Tile::of(rng.pick(shown).clone(), Some(app.pages().shown().clone()))).0
        }
        6 => {
            let mut next = board.clone();
            next.map = !next.map;
            *next
        }
        _ => board.resized(at, &sheet, one, app_state::export::Edges { left: rng.chance(50), top: rng.chance(30), right: rng.chance(50), bottom: rng.chance(30) }, [rng.between(-0.3, 0.3), rng.between(-0.3, 0.3)]),
    });
    Some(json!(board))
}

const GRID: app_state::layout::GridMetrics = app_state::layout::GridMetrics { row: 24.0, gap: 12.0, least: 260.0 };

fn export_event(rng: &Random, app: &App) -> Value {
    let Exporting::Configuring { job, .. } = app.export().state() else {
        return rng.pick(&[json!("Cancel"), json!("Retry"), json!("SavePartial"), json!("Reveal"), json!("OpenFile"), json!("CopyFile"), json!("Another"), json!("Dismiss"), json!("Hide"), json!("Show"), json!("Start")]).clone();
    };
    let config = json!(job.config);
    let camera = json!(job.framed.camera);
    match rng.below(24) {
        0..=5 => {
            let mut next = config;
            let (from, to) = (rng.within(-50, 5000), rng.within(0, 6000));
            for (name, value) in [
                ("output", rng.pick(&[json!("Video"), json!({ "Loop": "Gif" }), json!({ "Loop": "Webp" }), json!("Picture")]).clone()),
                ("shape", json!(rng.pick(&["View", "Wide", "Tall", "Square"]))),
                ("from", json!(from)),
                ("to", json!(to)),
                ("hours_per_second", json!(rng.pick(&[1.0, 24.0, 0.0, 720.5]))),
                ("width", json!(rng.pick(&[1920, 1080, 480, 3840, 3841, 5000]))),
                ("height", json!(rng.pick(&[1080, 1920, 480, 2160]))),
                ("at", json!(rng.pick(&[0.5, 100.0, 2000.25]))),
                ("size_limit", rng.pick(&[Value::Null, json!(20.0), json!(-1.0)]).clone()),
                ("loop_fps", json!(rng.pick(&[10, 15, 17]))),
                ("fps", json!(rng.pick(&["TwentyFour", "OneTwenty"]))),
                ("crop", json!({ "x": rng.between(0.0, 0.5), "y": 0.1, "width": 0.5, "height": rng.between(0.0, 0.9) })),
                ("cut_card_seconds", json!(rng.pick(&[0.25, 5.0]))),
                ("interface", rng.pick(&[json!("Auto"), json!({ "Percent": 150 })]).clone()),
            ] {
                if rng.chance(14) {
                    next[name] = value;
                }
            }
            json!({ "Edit": next })
        }
        6 | 7 => {
            let mut next = camera;
            match rng.below(6) {
                0 => next["mode"] = json!("Scripted"),
                1 => next["mode"] = json!("Follow"),
                2 => next["mode"] = json!("Fixed"),
                3 => next["zoom"] = json!(rng.between(0.5, 3.0)),
                4 => next["follow"] = json!(rng.pick(&["Front", "Territory", "Unit"])),
                _ => next["framings"] = json!([{ "hour": job.preview_hour(), "place": place(rng) }]),
            }
            json!({ "Camera": next })
        }
        8..=11 => board(rng, app).map_or(json!("Undo"), |board| json!({ "Board": board })),
        12 => json!({ "Select": rng.pick(&[Value::Null, json!(0), json!(1), json!(2), json!(77)]) }),
        13 => json!("Undo"),
        14 => json!("Redo"),
        15 => json!({ "Placed": place(rng) }),
        16 => json!({ "Seek": rng.within(-10, 5000) }),
        17 => rng.pick(&[json!({ "Frame": { "x": 1.0, "z": 2.0, "height": 3.0 } }), json!({ "Refix": { "x": 1.5, "z": 2.5, "height": 300.0 } }), json!("ResetFraming")]).clone(),
        18 => json!({ "Reframe": { "from": place(rng), "drag": rng.pick(&[Value::Null, json!([[0.1, 0.2], [0.3, 0.4]])]), "notches": rng.within(-3, 3), "at": [0.5, 0.5], "frame": [1920, 1080] } }),
        19 => json!({ "Destination": rng.pick(&["C:/out/film.mp4", "C:/out/film", "C:/out/pic.PNG", "C:/out/loop.gif"]) }),
        20 => json!({ "Viewport": rng.pick(&[[1920, 1080], [0, 5], [800, 900]]) }),
        21 => json!("Preview"),
        22 => json!({ "Drilled": rng.pick(&[Value::Null, json!({ "path": ["r:a"], "title": "Down", "drawn": null })]) }),
        _ => rng.pick(&[json!("Start"), json!("Start"), json!("Dismiss"), json!("Cancel")]).clone(),
    }
}

fn reply(rng: &Random, app: &App, awaited: &Value) -> Value {
    let token = &awaited["token"];
    let why = *rng.pick(&WORDS);
    let failed = json!({ "token": token, "why": why });
    match awaited["for"].as_str().unwrap() {
        "Campaign" => {
            let role = awaited["role"].as_u64().unwrap();
            let slot = app.campaigns().slot(app_state::session::Role(role as u16)).unwrap();
            let held = if let Campaign::Open { recording, .. } = slot.state() { Some(json!(recording)) } else { None };
            let event = match slot.state() {
                Campaign::Open { moving: Some(moving), .. } => if rng.chance(70) { json!({ "Repointed": { "token": token, "to": rng.pick(&moving.to) } }) } else { json!({ "NotRepointed": failed }) },
                _ if rng.chance(85) => json!({ "Opened": { "token": token, "recording": recording(rng, &json!(slot.path()), held.as_ref()) } }),
                _ => json!({ "NotOpened": { "token": token, "why": why, "gone": rng.chance(50) } }),
            };
            json!({ "Campaign": [role, event] })
        }
        "HeaderCountry" => {
            let role = app_state::session::Role(awaited["role"].as_u64().unwrap() as u16);
            let asked = app.header(role).and_then(|header| header.asked().selection()).map_or(Value::Null, |(tag, _)| json!(tag));
            let holder = if rng.chance(50) { asked } else { rng.pick(&[Value::Null, json!("GER"), json!("SOV"), json!("ENG")]).clone() };
            json!({ "Header": [role, { "Resolved": { "token": token, "holder": holder } }] })
        }
        "Map" => {
            let surface = rng.pick(&[json!("Page"), json!({ "Widget": 3 }), json!("PopOut")]).clone();
            let event = if matches!(app.map().state(), MapView::Creating { .. }) {
                if rng.chance(85) { json!({ "Created": { "token": token } }) } else { json!({ "NotCreated": failed }) }
            } else if rng.chance(6) {
                json!({ "Stopped": failed })
            } else {
                let sequence = rng.below(4);
                let tag = *rng.pick(&["SOV", "GER", "ENG"]);
                let options = json!({ "country": "GER", "country_slot": 1, "country_pinned": rng.chance(50), "fog": true, "map_mode": "supply", "map_mode_slots": ["a"], "picker_hidden": false, "observed": null });
                let change = rng.pick(&[json!({ "Options": options }), json!({ "Place": { "x": 5.5, "z": 6.25, "height": 100.0 } }), json!({ "ProjectionScale": 1.5 }), json!({ "ProjectionScale": null }), json!({ "Toggle": "Fog" }), json!({ "Toggle": "DayNight" }),
                    json!({ "Modes": [{ "token": "t", "label": "L", "unavailable": null }] }), json!({ "Observe": { "slot": 1, "tag": tag, "sequence": sequence } }), json!({ "Aircraft": { "aircraft": "fw190", "state": "Ready" } }), json!({ "Camera": { "mode": "Fly", "overlays": true } }), json!({ "Camera": { "mode": "Map", "overlays": false } })]).clone();
                json!({ "Changed": { "token": token, "generation": app.map().generation() - u64::from(rng.chance(5)), "change": change } })
            };
            json!({ "Map": [surface, event] })
        }
        "PopOut" => {
            let event = if app.popout().opening() { if rng.chance(80) { json!({ "Made": { "token": token } }) } else { json!({ "NotMade": failed }) } } else { rng.pick(&[json!({ "Lost": failed }), json!({ "Moved": { "token": token } }), json!({ "NotMoved": failed })]).clone() };
            json!({ "PopOut": event })
        }
        "Library" => {
            json!({ "Library": { "NotListed": failed } })
        }
        "Edits" => {
            let result = rng.pick(&[json!({ "Err": why }), json!({ "Ok": { "warning": null, "flags": null, "renamed": "C:/c/new.battleplan" } }), json!({ "Ok": { "warning": "w", "flags": { "r1": "GER" } } })]).clone();
            json!({ "Edits": { "Done": { "token": token, "result": result } } })
        }
        "Folders" => {
            let asked = app.asked_folders().unwrap();
            let folder = if rng.chance(90) { json!(rng.pick(&[&asked.game, &asked.user, &asked.recordings])) } else { json!(rng.pick(&FOLDERS)) };
            json!({ "FolderChecked": { "token": token, "folder": folder, "found": rng.pick(&[json!("Taken"), json!("Taken"), json!("Waiting"), json!({ "Refused": why })]) } })
        }
        kind @ ("Layouts" | "Settings" | "Notes") => {
            let event = if rng.chance(65) { json!({ "Written": token }) } else { json!({ "NotWritten": [token, why] }) };
            json!({ format!("{kind}Write"): event })
        }
        "Export" => {
            let event = match app.export().state() {
                Exporting::Configuring { picking: Some(picking), .. } if json!(picking) == *token => json!({ "Picked": { "token": token, "path": rng.pick(&[Value::Null, json!("C:/o/x.mp4"), json!("C:/o/y"), json!("C:/o/z.gif")]) } }),
                Exporting::Configuring { .. } => if rng.chance(80) { json!({ "PreviewShown": { "token": token } }) } else { json!({ "PreviewFailed": failed }) },
                _ => rng.pick(&[json!({ "Progress": { "token": token, "progress": { "frame": 5, "frames": 10, "hour": 7, "phase": "Rendering" } } }), json!({ "Finished": { "token": token, "output": "C:/o/x.mp4", "warnings": ["w"], "bytes": 5, "size": [4, 2] } }), json!({ "NotFinished": { "token": token, "why": why, "partial": 9 } }), json!({ "NotFinished": { "token": token, "why": why, "partial": null } })]).clone(),
            };
            json!({ "Export": event })
        }
        "Update" => {
            let event = match app.update().kind() {
                "checking" => {
                    let notes = json!([{ "version": "2", "date": null, "changes": 3, "highlights": [{ "label": "l", "detail": "d" }], "pulls": [[7, "t"]] }]);
                    let found = rng.pick(&[json!("NoStableRelease"), json!({ "UpToDate": { "version": "1" } }), json!({ "Available": { "version": "2", "offer": "Update" } }), json!({ "AvailableWithNotes": { "version": "2", "offer": "Downgrade", "notes": notes } }), json!({ "Available": { "version": "3", "offer": "Update" } })]).clone();
                    if rng.chance(75) { json!({ "Checked": { "token": token, "found": found } }) } else { json!({ "NotChecked": failed }) }
                }
                "downloading" => rng.pick(&[json!({ "Progress": { "token": token, "percent": 120 } }), json!({ "Downloaded": { "token": token, "blocked": null } }), json!({ "Downloaded": { "token": token, "blocked": null } }), json!({ "Downloaded": { "token": token, "blocked": "no" } }), json!({ "NotDownloaded": failed })]).clone(),
                _ => json!({ "NotInstalled": failed }),
            };
            json!({ "Update": event })
        }
        _ => {
            let theme = theme(rng);
            let event = rng.pick(&[json!({ "Imported": { "token": token, "theme": theme } }), json!({ "Exported": { "token": token } }), json!({ "Stored": { "token": token, "image": rng.pick(&["0123456789abcdef0123456789abcdef.png", "bad"]) } }), json!({ "Stored": { "token": token, "image": "0123456789abcdef0123456789abcdef.png" } }), json!({ "NotDone": failed })]).clone();
            json!({ "Files": event })
        }
    }
}

fn pages_event(rng: &Random, app: &App) -> Value {
    let pages = app.pages();
    let id = json!(rng.pick(&pages.document().pages).id);
    let page = if rng.chance(5) { json!("gone") } else { id };
    let placement = pages.placements().get(rng.below(pages.placements().len() as u64 + 1) as usize).map_or(json!(99), |placement| json!(placement.id));
    let open = match pages.edit(pages.shown()) {
        Edit::Editing { panel: Panel::Closed, .. } => rng.chance(60),
        Edit::Editing { .. } => return rng.pick(&[json!("Back"), json!("Confirm"), json!({ "Query": "war" }), json!({ "Query": "" }), json!({ "Pick": view(rng, app, None) }), json!({ "Add": view(rng, app, None) }), json!({ "AddPreset": rng.pick(&pages.catalogue().presets).id })]).clone(),
        Edit::Viewing => false,
    };
    if *pages.task() != app_state::pages::PageTask::Idle && rng.chance(70) {
        return rng.pick(&[json!("Confirm"), json!("Back"), json!({ "Name": rng.pick(&TEXTS) }), json!({ "Name": "Mine" })]).clone();
    }
    if open {
        let (x, y, w, h) = (share(rng), rng.below(60), share(rng), rng.within(0, 20));
        return rng.pick(&[json!({ "Move": [placement, x, y] }), json!({ "Resize": [placement, w, h] }), json!({ "Move": [placement, x, y] }), json!({ "Resize": [placement, w, h] }), json!({ "Remove": placement }), json!("Undo"), json!("Redo"), json!("Done"), json!("Discard"), json!("Reset"), json!("Picker"), json!({ "Save": "Update" }), json!({ "Save": "New" })]).clone();
    }
    let kind = pages.placements().first().map_or("wars".to_owned(), |placement| placement.view.kind.clone());
    let shift = rng.pick(&[json!("Up"), json!("Down"), json!({ "To": 2 })]).clone();
    rng.pick(&[json!({ "Show": page }), json!({ "Show": page }), json!("AddPage"), json!({ "BeginRename": page }), json!({ "MovePage": [page, shift] }), json!({ "DeletePage": page }), json!("ResetPages"), json!({ "ResetOverrides": rng.pick(&["Top", "Highlight", "AlwaysShow", "RowHeight"]) }), json!("Edit"), json!("Edit"), json!("Edit"), json!("Picker"),
        json!({ "Add": view(rng, app, None) }), json!({ "AddRooted": { "source": placement, "root": ["r:x", "n:Under"] } }), json!({ "Collect": { "source": placement, "kind": "template-comparison", "option": "templates", "key": rng.pick(&["a", "b", "c"]) } }), json!({ "Collect": { "source": placement, "kind": kind, "option": "hidden", "key": "k" } })]).clone()
}

fn input_event(rng: &Random, app: &App) -> Value {
    if matches!(app.map().state(), MapView::Ready { .. }) && rng.chance(20) {
        let surface = if matches!(app.map_place(), Some(app_state::map::MapSurface::PopOut)) { json!({ "Map": 1 }) } else { json!({ "Map": 0 }) };
        return if json!(app.input().focus()) == surface { json!({ "Grab": { "surface": surface, "on": rng.chance(80) } }) } else { json!({ "Focus": surface }) };
    }
    let surface = rng.pick(&[json!("Chrome"), json!("Dashboard"), json!({ "Map": 0 }), json!({ "Map": 1 }), json!({ "Widget": 2 }), json!({ "Text": "Search" }), json!({ "Text": { "Other": 4 } }), json!({ "Detail": 1 })]).clone();
    let pointer = rng.below(2);
    let button = rng.pick(&[json!("Primary"), json!("Secondary"), json!({ "Other": 9 })]).clone();
    let mods = json!({ "ctrl": rng.chance(30), "shift": rng.chance(20), "alt": rng.chance(10), "logo": rng.chance(3) });
    let key = rng.pick(&[json!({ "Char": "b" }), json!({ "Char": "k" }), json!({ "Char": "f" }), json!({ "Char": "+" }), json!({ "Char": "1" }), json!({ "Char": "5" }), json!({ "Char": " " }), json!({ "F": 11 }), json!("PageUp"), json!("PageDown"), json!("Tab"), json!({ "F": 3 }), json!({ "Char": "0" }), json!({ "Char": "-" }), json!({ "Char": "=" })]).clone();
    match rng.below(16) {
        0 | 1 => json!({ "PointerDown": { "pointer": pointer, "button": button, "over": surface } }),
        2 | 3 => json!({ "PointerUp": { "pointer": pointer, "button": button } }),
        4 => json!({ "PointerCancel": { "pointer": pointer } }),
        5 => json!({ "PointerMove": { "pointer": pointer, "over": rng.pick(&[Value::Null, surface]) } }),
        6 => json!({ "Wheel": { "pointer": pointer, "over": surface } }),
        7..=10 => json!({ "KeyDown": { "code": rng.below(4), "key": key, "mods": mods, "repeat": rng.chance(15) } }),
        11 => json!({ "KeyUp": { "code": rng.below(4) } }),
        12 => rng.pick(&[json!({ "Text": "a" }), json!({ "Paste": "" }), json!({ "Compose": "ü" })]).clone(),
        13 => json!({ "Focus": surface }),
        14 => rng.pick(&[json!("FocusLost"), json!({ "SpeedKeys": true }), json!({ "SpeedKeys": false })]).clone(),
        _ => json!({ "Grab": { "surface": surface, "on": rng.chance(70) } }),
    }
}

fn details_event(rng: &Random, app: &App) -> Value {
    let area = |rng: &Random| json!({ "x": rng.between(-50.0, 900.0), "y": rng.between(-50.0, 700.0), "w": rng.between(0.0, 600.0), "h": rng.between(0.0, 500.0) });
    let id = app.details().windows().get(rng.below(3) as usize).map_or(json!(77), |window| json!(window.id));
    let shown = if rng.chance(90) { json!(app.details().shown()) } else { Value::Null };
    if (rng.chance(45) || app.details().windows().is_empty()) && !shown.is_null() {
        let from = rng.pick(&[json!("Map"), json!("Chrome"), json!({ "Widget": { "placement": 77, "key": 3 } }), json!({ "Widget": { "placement": rng.pick(&[2, 2, 77]), "key": 9 } }), json!({ "Detail": { "id": id, "key": 1 } })]).clone();
        return json!({ "Open": { "endpoint": rng.pick(&["battle", "leader", ""]), "subject": format!("s{}", rng.below(3)), "title": "T", "from": from, "source": rng.pick(&[Value::Null, area(rng)]), "size": [rng.between(50.0, 700.0), rng.between(50.0, 500.0)], "fit": rng.pick(&["Anchored", "Centred", "Popup"]), "shown": shown, "hour": rng.below(3), "stamp": 5, "parent": if rng.chance(30) { id } else { Value::Null }, "pauses": rng.chance(50), "clock": rng.pick(&["Fixed", "Playhead"]) } });
    }
    rng.pick(&[json!({ "Raise": id }), json!({ "Drag": { "id": id, "dx": rng.between(-400.0, 400.0), "dy": rng.between(-400.0, 400.0) } }), json!({ "Resize": { "id": id, "rect": area(rng) } }), json!({ "Home": id }), json!({ "Close": id }), json!("Escape"), json!({ "Viewport": area(rng) }), json!({ "Viewport": { "x": 0.0, "y": 0.0, "w": 1280.0, "h": 800.0 } })]).clone()
}

fn user_event(rng: &Random, app: &App, focus: (i64, i64)) -> (String, Value) {
    let role = if rng.chance(90) { app.campaigns().shown_role().map_or(0, |role| role.0) } else { rng.below(3) as u16 };
    let path = *rng.pick(&PATHS);
    let placements = app.pages().placements();
    let placement = placements.get(rng.below(placements.len() as u64 + 1) as usize);
    let id = placement.map_or(json!(99), |placement| json!(placement.id));
    let position = f64::from(rng.between(-50.0, 4000.0));
    if app.frames().kind() == "undoable" && rng.chance(30) {
        return ("Event".to_owned(), json!({ "Frames": "Undo" }));
    }
    let event = match if rng.chance(60) { rng.within(focus.0, focus.1) } else { rng.within(0, 99) } {
        0..=2 => json!({ "Go": rng.pick(&[json!("Map"), json!("Analytics"), json!("Analytics"), json!({ "Settings": "Folders" }), json!({ "Settings": { "Map": "Sound" } })]) }),
        3..=5 => json!({ "Load": path }),
        6 | 7 => json!({ "Open": path }),
        8 => json!({ "Show": rng.below(3) }),
        9..=12 => {
            let branch = rng.below(7);
            json!({ "Campaign": [role, rng.pick(&[json!({ "ChooseBranch": branch }), json!({ "ChooseBranch": branch }), json!("Retry"), json!("Close"), json!({ "Moved": [PATHS[4], PATHS[6]] }), json!({ "Open": path })])] })
        }
        13 => json!({ "ChooseJoin": { "role": role, "segment": format!("s{}", rng.below(3)), "parent": rng.pick(&[Value::Null, json!("p0"), json!("p1"), json!("p7")]) } }),
        14 | 15 => json!({ "Header": [role, rng.pick(&[json!({ "Pick": { "tag": rng.pick(&TAGS), "slot": 5 } }), json!({ "Pick": { "tag": "SOV", "slot": 2 } }), json!("Follow")])] }),
        16 => json!({ "Map": ["Page", rng.pick(&[json!("Retry"), json!({ "Camera": { "mode": "Fly", "overlays": false, "aircraft": "fw190" } }), json!({ "Camera": { "mode": "Map", "overlays": true, "aircraft": null } }), json!({ "Mode": "supply" })])] }),
        17 => json!({ "PopOut": rng.pick(&["Open", "Close", "NextMonitor", "Retry"]) }),
        18 => {
            let tiles: Vec<Value> = placements.iter().filter(|placement| placement.view.kind == "map").map(|placement| json!(placement.id)).collect();
            if app.page() != app_state::app::Location::Analytics {
                json!({ "Go": "Analytics" })
            } else if tiles.len() < 2 && rng.chance(70) {
                json!({ "Pages": { "Add": { "kind": "map", "view": "default" } } })
            } else {
                json!({ "MapHere": if tiles.is_empty() { id } else { rng.pick(&tiles).clone() } })
            }
        }
        19 => json!({ "Notice": app.notices().shown().first().filter(|_| rng.chance(70)).map_or(json!({ "Post": { "about": { "Fact": "f" }, "text": "t", "dismissal": rng.pick(&["ByUser", "BySender", "ByUserOrNext"]) } }), |notice| if rng.chance(70) { json!({ "Dismiss": notice.about }) } else { json!({ "End": notice.about }) }) }),
        20 | 21 => json!({ "Files": rng.pick(&[json!({ "Start": { "ImportTheme": { "from": "C:/t.json" } } }), json!({ "Start": { "ExportTheme": { "theme": theme(rng), "to": "C:/u.json" } } }), json!({ "Start": { "StoreImage": { "from": "C:/p/My Pic.png", "use_for": rng.pick(&[json!("Backdrop"), json!("MainBackdrop"), json!({ "SidebarIcon": "map" }), json!({ "WidgetIcon": "wars" })]) } } }), json!("Cancel"), json!("Retry"), json!("Dismiss")]) }),
        22 => match rng.below(6) {
            0 | 1 => json!({ "Library": rng.pick(&["Refresh", "Retry"]) }),
            2 => return ("Read".to_owned(), late_reads(rng, app)),
            _ => return ("Moved".to_owned(), json!(some_paths(rng, app))),
        },
        23 => json!({ "Edits": rng.pick(&[{ let (id, path) = listed(rng, app); json!({ "Do": { "Rename": { "recording": id, "path": path, "name": "n" } } }) }, json!({ "Do": { "Flag": { "recording": "r1", "tag": null } } }), json!("Retry"), json!("Dismiss")]) }),
        24..=27 => json!({ "Note": note(rng, app) }),
        28 => json!({ rng.pick(&["NotesWrite", "LayoutsWrite", "SettingsWrite"]).to_string(): "Retry" }),
        29..=35 => json!({ "Playback": rng.pick(&[json!("Play"), json!("Pause"), json!("Toggle"), json!({ "Seek": rng.within(-10, 5000) }), json!({ "Step": rng.pick(&["HourBack", "HourOn", "DayBack", "DayOn"]) }), json!({ "Speed": rng.pick(&[json!(0), json!(3), json!(7), json!(9), json!({ "hours_per_second": 2.5 }), json!({ "hours_per_second": 9000 })]) }), json!({ "ScrubBegin": position }), json!({ "ScrubMove": position }), json!("ScrubEnd")]) }),
        36 => json!({ "Speeds": rng.pick(&[json!({ "Level": rng.below(7) }), json!("Up"), json!("Down")]) }),
        37..=54 => json!({ "Pages": pages_event(rng, app) }),
        55..=61 => json!({ "Frames": rng.pick(&[json!({ "Set": [id, change(rng, app, placement)] }), json!({ "Set": [id, change(rng, app, placement)] }), json!({ "Set": [id, change(rng, app, placement)] }), json!({ "Open": [id, rng.pick(&["Settings", "Countries", "Time", "View", "Measure"])] }), json!("Close"), json!("Undo"), json!({ "Tick": 2.5 })]) }),
        62 => json!({ "Expand": rng.pick(&[json!({ "Toggle": id }), json!("Restore")]) }),
        63 => json!({ "Assign": [id, path] }),
        64 | 65 => json!({ "ResetWidget": id }),
        66 | 67 => json!({ "ExportOf": rng.pick(&[json!("Map"), json!({ "Widget": [app.pages().shown(), id] }), json!({ "Page": app.pages().shown() }), json!({ "Page": "gone" })]) }),
        68..=75 => json!({ "Export": export_event(rng, app) }),
        76 => {
            let tiles: Vec<Value> = if let Exporting::Configuring { job, .. } = app.export().state() { job.framed.board.tiles.iter().map(|tile| json!(tile.id())).collect() } else { Vec::new() };
            json!({ "ExportToPage": if tiles.is_empty() { id } else { rng.pick(&tiles).clone() } })
        }
        77 => json!({ "ExportPreset": rng.pick(&[json!({ "Use": "P" }), json!({ "Save": " P " }), json!({ "Save": "" }), json!({ "Delete": "P" })]) }),
        78 | 79 => if app.update().install_refusal().is_none() && rng.chance(60) { json!({ "Leave": "Restart" }) } else if app.update().kind() == "available" { json!({ "Update": "Download" }) } else { json!({ "Update": rng.pick(&[json!("Check"), json!("Download"), json!({ "Tick": 20.0 })]) }) },
        80 => json!({ "Leave": rng.pick(&["Close", "Restart"]) }),
        81..=84 => {
            if rng.chance(35) {
                return ("Folders".to_owned(), json!({ "game": rng.pick(&FOLDERS), "user": rng.pick(&[json!(FOLDERS[1]), json!(FOLDERS[4]), Value::Null]), "recordings": rng.pick(&[json!(SHELVES[0]), json!(SHELVES[1]), json!(SHELVES[3]), json!(FOLDERS[0]), Value::Null]) }));
            }
            let mut next = json!(app.settings().value());
            for _ in 0..=rng.below(2) {
                change_settings(rng, &mut next);
            }
            json!({ "Settings": next })
        }
        85 | 86 => json!({ "MapChoice": rng.pick(&[json!({ "Switch": [switch(rng), rng.pick(&[Value::Null, json!(true), json!(false)])] }), json!({ "Samples": 4 }), json!({ "Samples": 5 }), json!({ "Texture": "Low" }), json!({ "Volume": ["music", 30] }), json!({ "VisualMods": [{ "id": "a", "name": "A" }] }), json!({ "Fog": false }), json!("Inherit")]) }),
        87 => match rng.below(4) {
            0 => json!({ "FoldersShared": { "game": rng.pick(&FOLDERS) } }),
            1 => return ("Shared".to_owned(), json!({ "game": null, "user": rng.pick(&FOLDERS), "recordings": rng.pick(&SHELVES) })),
            _ => {
                let saved = &app.settings().value().folders;
                let known: Vec<_> = [&saved.game, &saved.user, &saved.recordings].into_iter().flatten().collect();
                json!({ "FolderAside": if known.is_empty() || rng.chance(10) { json!(rng.pick(&FOLDERS)) } else { json!(rng.pick(&known)) } })
            }
        },
        88 | 89 => {
            let half = *rng.pick(&["Dark", "Light"]);
            json!({ "Theme": rng.pick(&[json!({ "Begin": { "base": rng.pick(&[Value::Null, json!(app.settings().value().themes.first())]), "draft": theme(rng), "half": half } }), json!({ "Edit": theme(rng) }), json!({ "Half": half }), json!("Save"), json!("Cancel")]) })
        }
        90..=93 => json!({ "Input": input_event(rng, app) }),
        94 => json!({ "RecordingKey": rng.chance(20) }),
        95 | 96 if rng.chance(15) && !app.sample().is_some_and(|sample| sample.playing) => json!({ "Playback": "Play" }),
        95 | 96 if rng.chance(40) && !app.details().windows().is_empty() => {
            let id = json!(rng.pick(app.details().windows()).id);
            return if rng.chance(70) { ("Seen".to_owned(), json!([id, rng.chance(50)])) } else { ("Late".to_owned(), id) };
        }
        95 | 96 => if app.location() != app_state::app::Location::Analytics && rng.chance(20) { json!({ "Go": "Analytics" }) } else { json!({ "Details": details_event(rng, app) }) },
        97 => rng.pick(&[json!({ "Visible": rng.chance(20) }), json!({ "Width": rng.within(100, 2600) }), json!({ "Room": [rng.within(600, 3000), rng.within(400, 2000)] }), json!("RetryArt")]).clone(),
        98 => return special(rng, app, role),
        _ => json!({ "Tick": rng.pick(&[0.016, 0.2, 1.0, 11.0, 300.0, 0.0]) }),
    };
    ("Event".to_owned(), event)
}

fn special(rng: &Random, app: &App, role: u16) -> (String, Value) {
    let held = app.campaigns().shown().map(|(recording, _)| json!(recording));
    let revision = held.as_ref().map_or(json!("v0"), |held| held["revision"].clone());
    let (kind, value) = match rng.below(14) {
        0 => ("MapBorrowed", json!(rng.pick(&["None", "Read", "Show"]))),
        1 => ("TimelineSpan", if rng.chance(30) { Value::Null } else { extent(rng) }),
        2 => ("GameKeys", json!({ "defaults": { "map.pan-up": ["W", "Up"], "map.zoom-in": null }, "modes": { "1": "default", "2": "supply" } })),
        3 | 4 => ("Superseded", json!([role, revision])),
        5 | 6 => ("AnalyticsUpdated", json!([role, [revision, recording(rng, &json!(PATHS[0]), held.as_ref())]])),
        7 => ("LevelsRead", json!([role, [revision, { "Read": [1.0, 0.5, 0.25, 0.125, 0.0625] }]])),
        8 => ("Retarget", json!([rng.below(4), rng.pick(&["", "other"])])),
        9 => ("Playhead", json!(rng.below(5))),
        10 => match app.pages().placements().first() {
            Some(placement) => ("AddDrawn", json!(placement)),
            None => ("Playhead", json!(1)),
        },
        11 => ("Flags", json!({ "r1": "GER", "r2": "SOV" })),
        12 => {
            let view = view(rng, app, None);
            ("Presets", json!([{ "id": "rec-1", "view": view, "title": "Recorded", "category": "c", "options": {}, "recorded": true }]))
        }
        _ => {
            let (Some(tile), true) = (app.pages().placements().first(), rng.chance(70)) else { return ("Grid".to_owned(), json!({ "row": 20.0, "gap": rng.pick(&[8.0, 12.0]), "least": 240.0 })) };
            ("ExportWidget", json!([tile.id, change(rng, app, Some(tile))]))
        }
    };
    (kind.to_owned(), value)
}

fn nodes(value: &Value, at: &str, out: &mut Vec<String>) {
    out.push(at.to_owned());
    let escaped = |key: &str| key.replace('~', "~0").replace('/', "~1");
    match value {
        Value::Object(map) => map.iter().for_each(|(key, value)| nodes(value, &format!("{at}/{}", escaped(key)), out)),
        Value::Array(list) => list.iter().enumerate().for_each(|(key, value)| nodes(value, &format!("{at}/{key}"), out)),
        _ => {}
    }
}

fn damage(rng: &Random, value: &mut Value) {
    let mut all = Vec::new();
    nodes(value, "", &mut all);
    let at = rng.pick(&all[all.len().min(2) - 1..]).clone();
    damage_at(rng, value, &at);
}

const WIDE: [&str; 6] = ["18446744073709551615", "18446744073709551616", "-9223372036854775809", "340282366920938463463374607431768211456", "1e300", "1e400"];

fn damage_at(rng: &Random, value: &mut Value, at: &str) {
    let wide = serde_json::from_str::<Value>(rng.pick(&WIDE)).unwrap();
    let junk = [wide, Value::Null, json!(true), json!(-1), json!(1), json!(3.5), json!("text"), json!([]), json!({}), json!([1, "a"]), json!({ "a": 1, "b": 2 }), json!({ "Unknown": 1 }), json!(70000), json!(300), json!(5_000_000_000_u64), json!(1e300), json!("\u{1f600}\n")];
    match rng.below(5) {
        0 | 1 => *value.pointer_mut(at).unwrap() = rng.pick(&junk).clone(),
        2 => {
            if let Some((parent, key)) = at.rsplit_once('/') {
                match value.pointer_mut(parent).unwrap() {
                    Value::Object(map) => drop(map.remove(&key.replace("~1", "/").replace("~0", "~"))),
                    Value::Array(list) => drop(list.remove(key.parse().unwrap())),
                    _ => {}
                }
            }
        }
        3 => match value.pointer_mut(at).unwrap() {
            Value::Object(map) => drop(map.insert("unknown field".to_owned(), rng.pick(&junk).clone())),
            Value::Array(list) => list.push(rng.pick(&junk).clone()),
            other => *other = rng.pick(&junk).clone(),
        },
        _ => {
            let held = value.pointer(at).unwrap().clone();
            *value.pointer_mut(at).unwrap() = if rng.chance(50) { json!([held]) } else { json!({ "Some": held }) };
        }
    }
}

fn spoiled(rng: &Random, text: &str) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    if bytes.is_empty() {
        return bytes;
    }
    match rng.below(6) {
        0 => bytes.truncate(rng.below(bytes.len() as u64) as usize),
        1 => drop(bytes.remove(rng.below(bytes.len() as u64) as usize)),
        2 => bytes.insert(rng.below(bytes.len() as u64) as usize, *rng.pick(b"{}[],:\"0 x\n\\\xff")),
        3 => {
            let at = rng.below(bytes.len() as u64) as usize;
            bytes[at] = *rng.pick(b"{}[],:\"0 x\n\\\xc3");
        }
        4 => bytes.extend_from_slice(rng.pick(&[&b" "[..], b"x", b"{}", b"\n"])),
        _ => {
            let mut lines: Vec<&str> = text.lines().collect();
            let at = rng.below(lines.len() as u64) as usize;
            lines.insert(at, lines[at]);
            return lines.join("\n").into_bytes();
        }
    }
    bytes
}

fn twelfths(value: &mut Value) {
    let pages = value["document"]["pages"].as_array_mut();
    for page in pages.into_iter().flatten() {
        for layout in page["layouts"].as_array_mut().into_iter().flatten() {
            for placement in layout["placements"].as_array_mut().into_iter().flatten() {
                for key in ["x", "w"] {
                    let share = placement["cell"][key].as_str().unwrap_or("1").to_owned();
                    let (n, d) = share.split_once('/').unwrap_or((&share, "1"));
                    let (n, d) = (n.parse::<u64>().unwrap_or(1), d.parse::<u64>().unwrap_or(1));
                    placement["cell"][key] = json!(n * 12 / d);
                }
            }
        }
    }
}

fn kind_of(value: &Value) -> String {
    let (mut at, mut out) = (value, String::new());
    for _ in 0..4 {
        match at {
            Value::Object(map) if map.len() == 1 => {
                let (key, held) = map.iter().next().unwrap();
                out = format!("{out}/{key}");
                at = held;
            }
            Value::Array(list) if list.len() == 2 => at = &list[1],
            Value::String(text) => return format!("{out}={text}"),
            other => return format!("{out}:{}", if other.is_object() { "fields" } else { "value" }),
        }
    }
    out
}

fn sweep(folder: &Path, rng: &Random, kinds: &std::collections::BTreeMap<String, Value>) -> usize {
    let mut lines = Vec::new();
    for value in kinds.values() {
        let mut all = Vec::new();
        nodes(value, "", &mut all);
        while all.len() > 60 {
            all.remove(rng.below(all.len() as u64) as usize);
        }
        lines.push(value.to_string());
        for at in &all {
            for _ in 0..5 {
                let mut next = value.clone();
                damage_at(rng, &mut next, at);
                lines.push(next.to_string());
            }
        }
    }
    for number in WIDE {
        for form in [number.to_owned(), format!("{{\"hours_per_second\":{number}}}"), format!("{{\"hours_per_second\":2.5,\"x\":[{number}]}}")] {
            lines.push(format!("{{\"Playback\":{{\"Speed\":{form}}}}}"));
        }
    }
    std::fs::write(folder.join("events.txt"), lines.join("\n")).unwrap();
    lines.len()
}

fn stored(value: &Value, pretty: bool) -> String {
    let say = |value: &Value| if pretty { serde_json::to_string_pretty(value).unwrap() } else { value.to_string() };
    let Some(map) = value.as_object() else { return say(value) };
    let mut names: Vec<&String> = map.keys().collect();
    names.sort_by_key(|name| *name != "version");
    let members: Vec<String> = names.iter().map(|name| format!("{}{}{}", json!(name), if pretty { ": " } else { ":" }, say(&map[*name]))).collect();
    if pretty { format!("{{\n{}\n}}", members.join(",\n")) } else { format!("{{{}}}", members.join(",")) }
}

fn keep(folder: &Path, rng: &Random, prefix: &str, count: &mut usize, text: &str) {
    let mut save = |bytes: &[u8]| {
        std::fs::write(folder.join(format!("{prefix}-{count:05}.json")), bytes).unwrap();
        *count += 1;
    };
    save(text.as_bytes());
    let value: Value = serde_json::from_str(text).unwrap();
    for _ in 0..3 {
        let mut next = value.clone();
        for _ in 0..=rng.below(2) {
            damage(rng, &mut next);
        }
        save(if rng.chance(4) { next.to_string() } else { stored(&next, rng.chance(50)) }.as_bytes());
    }
    save(&spoiled(rng, text));
    save(&spoiled(rng, &stored(&value, false)));
    if prefix != "notes" {
        let mut older = value.clone();
        older["version"] = json!(rng.pick(&[1, 1, 2, 0, 4]));
        if prefix == "pages" {
            if older["version"] == json!(1) {
                twelfths(&mut older);
            }
            older["document"]["defaults_version"] = json!(rng.below(26));
        } else if rng.chance(50) {
            older["document"]["map"]["interface_scale"] = json!(90);
        }
        save(stored(&older, true).as_bytes());
    }
}

fn beside(rng: &Random, catalogue: &app_state::layout::Catalogue) -> String {
    let mut value = json!(catalogue.document());
    for page in value["pages"].as_array_mut().unwrap() {
        if rng.chance(50) {
            let mut second = page["layouts"][0].clone();
            second["id"] = json!(9);
            second["name"] = json!("Second");
            second["placements"].as_array_mut().unwrap().truncate(rng.below(9) as usize);
            page["layouts"].as_array_mut().unwrap().insert(rng.below(2) as usize, second);
            page["current"] = json!(rng.pick(&[1, 9, 9]));
        }
        for layout in page["layouts"].as_array_mut().unwrap() {
            let anchors: serde_json::Map<String, Value> = (0..4).filter(|_| rng.chance(80)).map(|role| (role.to_string(), json!(rng.below(1500)))).collect();
            layout["alignment"] = json!({ "Anchors": anchors });
            for placement in layout["placements"].as_array_mut().unwrap() {
                if rng.chance(40) { placement["reads"] = json!({ "Role": rng.below(3) }) }
                if rng.chance(20) { placement["time"] = json!({ "Pin": rng.below(3000) }) }
            }
        }
    }
    crate::documents::written(&serde_json::from_value::<app_state::layout::PagesDocument>(value).unwrap())
}

pub fn make(folder: &Path, seed: u64, count: u64) {
    std::fs::create_dir_all(folder).unwrap();
    let catalogue = app_base::catalogue::build();
    std::fs::write(folder.join("catalogue.json"), crate::catalogue::text(&catalogue)).unwrap();
    let rng = Random::new(seed);
    let (mut settings, mut pages, mut notes, mut ended) = (0, 0, 0, 0);
    keep(folder, &rng, "settings", &mut settings, &crate::documents::written(&Settings::default()));
    keep(folder, &rng, "notes", &mut notes, &crate::documents::written(&CampaignNotes::default()));
    for version in 0..26 {
        let mut document = json!(app_state::document::Stored(Pages::new(catalogue.clone(), None).document().clone()));
        document["document"]["defaults_version"] = json!(version);
        keep(folder, &rng, "pages", &mut pages, &stored(&document, false));
    }
    keep(folder, &rng, "pages", &mut pages, &stored(&crate::old::many_layouts(), true));
    let old = crate::old::documents(&catalogue);
    let known: Vec<String> = crate::old::known(&catalogue, &old).iter().map(Value::to_string).collect();
    std::fs::write(folder.join("known.txt"), known.join("\n") + "\n").unwrap();
    std::fs::write(folder.join("rich.txt"), serde_json::to_string(&serde_json::from_value::<Vec<Placement>>(crate::old::rich()).unwrap()).unwrap()).unwrap();
    for (name, document) in &old {
        let name = name.replace(' ', "-");
        for (at, document) in std::iter::once(document.clone()).chain(crate::old::near_misses(&rng, document)).enumerate() {
            std::fs::write(folder.join(format!("pages-old-{name}-{at}.json")), crate::documents::written(&document)).unwrap();
        }
    }
    for size in crate::cost::SIZES {
        std::fs::write(folder.join(format!("cost-{size}.txt")), crate::cost::script(&catalogue, size)).unwrap();
    }
    std::fs::write(folder.join("cost-old.txt"), crate::cost::first_version(&catalogue)).unwrap();
    for _ in 0..count * 2 {
        let mut value = json!(app_state::document::Stored(Settings::default()));
        for _ in 0..rng.below(14) {
            change_settings(&rng, &mut value["document"]);
        }
        keep(folder, &rng, "settings", &mut settings, &stored(&value, true));
    }
    let mut kinds = std::collections::BTreeMap::new();
    for script in 0..count {
        let folders = |rng: &Random| FoldersFile { game: rng.chance(15).then(|| (*rng.pick(&FOLDERS)).into()), user: rng.chance(15).then(|| (*rng.pick(&FOLDERS)).into()), recordings: rng.chance(30).then(|| (*rng.pick(&FOLDERS)).into()) };
        let document = |rng: &Random, prefix: &str, count: usize| rng.chance(70).then(|| String::from_utf8_lossy(&std::fs::read(folder.join(format!("{prefix}-{:05}.json", rng.below(count as u64)))).unwrap()).into_owned());
        let begin = StartFile {
            settings: document(&rng, "settings", settings),
            pages: if script % 3 == 0 { Some(beside(&rng, &catalogue)) } else if script % 3 == 1 { Some(crate::documents::written(&rng.pick(&old).1)) } else { document(&rng, "pages", pages) },
            notes: document(&rng, "notes", notes),
            updates_off: rng.chance(10).then(|| "Not here".to_owned()),
            content_ready: rng.chance(50),
            launch: rng.chance(20).then(|| LaunchFile { recording: (*rng.pick(&PATHS)).into(), joins: if rng.chance(30) { [("s0".to_owned(), "p1".to_owned())].into() } else { Default::default() }, branch: rng.chance(50).then(|| rng.below(7)), hour: rng.chance(50).then(|| rng.within(0, 3000) as i32), camera: rng.chance(50).then(|| serde_json::from_value(place(&rng)).unwrap()) }),
            session: FoldersFile { recordings: rng.chance(60).then(|| (*rng.pick(&SHELVES)).into()), ..folders(&rng) },
            set_aside: folders(&rng),
            grid: GRID,
            channel: None,
        };
        let mut text = j(&begin) + "\n";
        let (mut app, _) = start(&begin, &catalogue);
        let focus = *rng.pick(&[(3, 15), (16, 18), (16, 18), (20, 23), (24, 27), (29, 36), (37, 54), (55, 65), (66, 77), (66, 77), (66, 77), (78, 80), (81, 89), (90, 94), (95, 96), (97, 99)]);
        for at in 0..160 {
            if app.leaving().kind() == "going" && app.update().kind() != "installing" {
                break;
            }
            let awaited: Vec<Value> = json!(app.snapshot())["awaiting"].as_array().unwrap().clone();
            let leaving = app.leaving().kind() != "staying";
            let (kind, mut value) = if at == 1 {
                ("Event".to_owned(), json!({ "Load": rng.pick(&PATHS) }))
            } else if script % 3 == 0 && at < 4 {
                ("Event".to_owned(), json!({ "Load": PATHS[at] }))
            } else if app.playback().kind() == "scrubbing" && rng.chance(60) {
                let hour = f64::from(rng.between(-50.0, 4000.0));
                ("Event".to_owned(), rng.pick(&[json!({ "Tick": 0.05 }), json!({ "Tick": 0.1 }), json!({ "Tick": 0.2 }), json!({ "Tick": 0.2 }), json!({ "Playback": { "ScrubMove": hour } }), json!({ "Playback": "ScrubEnd" }), json!({ "Input": "FocusLost" })]).clone())
            } else if app.header_resolving() && rng.chance(35) {
                let hour = app.playback().extent().map_or(5, |extent| rng.within(i64::from(extent.first), i64::from(extent.last)));
                ("Event".to_owned(), rng.pick(&[json!({ "Playback": { "Seek": hour } }), json!({ "Playback": { "Step": "HourBack" } }), json!({ "Playback": "Toggle" }), json!({ "Tick": 1.0 })]).clone())
            } else if leaving && rng.chance(60) {
                ("Event".to_owned(), json!({ "Leaving": rng.pick(&["Stay", "Discard", "Discard", "Save"]) }))
            } else if !awaited.is_empty() && rng.chance(if at < 8 { 80 } else { 45 }) {
                let asked = rng.pick(&awaited).clone();
                if asked["for"] == "Library" && rng.chance(88) {
                    let token = if rng.chance(3) { json!(asked["token"].as_u64().unwrap() + 90) } else { asked["token"].clone() };
                    let (kind, value) = library_answer(&rng, &app, &token);
                    let outcome = step(&mut app, &kind, &value.to_string());
                    assert!(outcome.is_ok());
                    text.push_str(&format!("{kind} {value}\n"));
                    continue;
                }
                let event = reply(&rng, &app, &asked);
                ("Event".to_owned(), if rng.chance(3) { serde_json::from_str(&event.to_string().replace("\"token\":", "\"token\":9")).unwrap_or(event) } else { event })
            } else {
                user_event(&rng, &app, focus)
            };
            if kind == "Event" {
                kinds.entry(kind_of(&value)).or_insert_with(|| value.clone());
            }
            if kind == "Event" && rng.chance(4) {
                damage(&rng, &mut value);
            }
            let mut next = app.clone();
            let Ok(outcome) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| step(&mut next, &kind, &value.to_string()))) else {
                ended += 1;
                continue;
            };
            app = next;
            text.push_str(&format!("{kind} {value}\n"));
            let Ok(Outcome::Applied(effects)) = outcome else { continue };
            for effect in &effects {
                if !rng.chance(4) {
                    continue;
                }
                match effect {
                    AppEffect::Settings(SaveEffect::Write { document, .. }) => keep(folder, &rng, "settings", &mut settings, &crate::documents::written(&document.0)),
                    AppEffect::Layouts(SaveEffect::Write { document, .. }) => keep(folder, &rng, "pages", &mut pages, &crate::documents::written(&document.0)),
                    AppEffect::Notes(SaveEffect::Write { document, .. }) => keep(folder, &rng, "notes", &mut notes, &crate::documents::written(&document.0)),
                    _ => {}
                }
            }
        }
        std::fs::write(folder.join(format!("script-{script:04}.txt")), text).unwrap();
    }
    let swept = sweep(folder, &rng, &kinds);
    println!("{} kinds of events, {swept} times whole or damaged", kinds.len());
    println!("{settings} settings, {pages} pages, {notes} notes, {count} scripts, {ended} events left out that end the Rust app");
}
