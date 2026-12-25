use std::path::{Path, PathBuf};
use std::str::FromStr;

use app_state::compare::{Compare, Place};
use app_state::details::{Area, Fit};
use app_state::export::{self, Arrange, Board, Crop, Edges, ExportConfig, Laid, Placed, Shape, Sheet as BoardSheet, Tile};
use app_state::keys::{ACTIONS, Bound, Chord, GameDefaults, Key, Keymap, Overrides, Scope};
use app_state::layout::{self, Cell, GridMetrics, Placement, PlacementId, Rect, Room, TimeMode};
use app_state::library::{Enter, Entry, Shelf, find};
use app_state::look;
use app_state::session::{Branch, CampaignNotes, NoteEdit, RecordingId, Role};
use app_state::settings::{Folders, PathSyntax};
use app_state::share::Share;
use playback_clock::Extent;

use crate::Sheet;
use crate::random::Random;
use crate::tell::{extent, j};

const LETTERS: &[u8] = b"0123456789.:dhDH e-+";
const QUERIES: [&str; 10] = ["", "a", "CAMP", " berlin ", "x", "Übung", "\u{130}", "karte", "the campaign 1936 of", "Übung/é"];
const ROOTS: [&str; 7] = ["C:/a", "C:/", "c:\\A\\", "\\\\srv\\share", "D:/Übung", "C:/a/..", "D:/"];
const PATHS: [&str; 14] = ["C:/a/b.mp4", "C:\\a\\b.MP4", "c:/a//b.mp4", "C:b", "\\\\srv\\share\\x.y", "\\\\?\\C:\\a", "/a/b", "a/b.gif", "C:/", "", "C:/a/.hidden", "C:/a/..", "C:/a/b.", "D:/Übung/é.png"];

fn share(rng: &Random) -> Share {
    let d = *rng.pick(&[1, 2, 3, 5, 7, 12, 24, 97]);
    Share::new(rng.below(u64::from(d) + 1) as u32, d)
}

fn cell(rng: &Random) -> Cell {
    let w = share(rng);
    let left = Share::WHOLE.minus(w);
    let x = share(rng);
    Cell { x: if x > left { left } else { x }, y: rng.below(30) as u16, w, h: rng.within(1, 14) as u16 }
}

fn placement(rng: &Random, id: u32) -> Placement {
    let cell = cell(rng);
    serde_json::from_str(&format!(r#"{{"id":{id},"view":{{"kind":"k{}","view":"v"}},"options":{{}},"cell":{},"zoom":100,"countries":"Follow","time":"Follow","reads":"Shown"}}"#, rng.below(3), j(&cell))).unwrap()
}

fn placements(rng: &Random, most: u64) -> Vec<Placement> {
    let count = rng.below(most) as u32;
    (0..count).map(|at| placement(rng, at + 1)).collect()
}

fn cells(placements: &[Placement]) -> String {
    placements.iter().map(|placement| format!("{}:{}", placement.id.0, j(&placement.cell))).collect::<Vec<_>>().join(" ")
}

fn rooms(rng: &Random) -> String {
    let metrics = GridMetrics { row: *rng.pick(&[20.0, 24.0, 31.5]), gap: *rng.pick(&[4.0, 12.0]), least: *rng.pick(&[180.0, 260.0, 320.0]) };
    let width = rng.between(-10.0, 3000.0);
    let room = Room::new(width, metrics);
    let placed = placements(rng, 13);
    let others: Vec<Cell> = placed.iter().map(|placement| placement.cell).collect();
    let (one, at, y) = (cell(rng), rng.between(-0.2, 1.2), rng.between(-50.0, 2000.0));
    let extra = rng.below(12) as u16;
    let least = |placement: &Placement| if placement.id.0 % 3 == 0 { extra } else { 1 };
    let mut out = vec![format!("{} {} {} {} {} {}", room.across(), j(&room.least()), j(&room.points(one.w)), room.holds(one.w), j(&room.rect(one)), j(&room.share_at(y)))];
    out.push(format!("{} {} {}", room.row_at(y), room.rows_in(y), j(&room.stops(&others))));
    out.push(format!("{} {}", j(&room.landing(&others, one.w, at)), j(&room.reach(&others, one.x, at))));
    out.push(j(&layout::arranged(&placed, width.max(0.0) as u32, metrics, least)));
    out.push(cells(&layout::fitted(&placed, room, least)));
    out.push(cells(&layout::compact(placed.clone())));
    out.push(cells(&layout::settle(placed.clone(), PlacementId(2))));
    out.push(format!("{} {} {}", j(&layout::first_free(&placed, one.w, one.h)), j(&layout::beside(&placed, one, one.w, one.h)), layout::fresh_placement(&placed).0));
    out.join("\n")
}

fn shares(rng: &Random) -> String {
    let wide = |rng: &Random| Share::new(rng.next() as u32, rng.next() as u32);
    let (a, b) = if rng.chance(50) { (share(rng), share(rng)) } else { (wide(rng), wide(rng)) };
    format!("{} {} {} {} {} {} {} {} {:?}", a.numerator(), j(&a), j(&b), j(&a.plus(b)), j(&a.minus(b)), j(&a.times(rng.below(40) as u32)), j(&a.of(1234.5)), a.is_zero(), a.cmp(&b))
}

fn text(rng: &Random) -> String {
    (0..rng.below(7)).map(|_| char::from(*rng.pick(LETTERS))).collect()
}

fn refusal<T: serde::Serialize>(result: Result<T, app_state::Refusal>) -> String {
    result.map_or_else(|refusal| refusal.0, |value| j(&value))
}

fn texts(rng: &Random) -> String {
    let typed = text(rng);
    let (x, whole) = (f64::from(rng.between(0.0, 5000.0)) / *rng.pick(&[1.0, 10.0, 60.0]), rng.within(0, 200_000));
    let (w, h) = (rng.below(5000) as u32, rng.below(5000) as u32);
    let path = PathBuf::from(*rng.pick(&PATHS));
    let output = *rng.pick(&[export::Output::Video, export::Output::Picture, export::Output::Loop(export::LoopFormat::Gif), export::Output::Loop(export::LoopFormat::Webp)]);
    [
        format!("{typed:?}"),
        refusal(export::parse_size_limit(&typed)),
        j(&export::read_speed(&typed, whole % 2 == 0)),
        j(&export::read_clock(&typed)),
        export::megabytes_label(x),
        export::megabytes_estimate(x),
        export::span_text(whole),
        export::clock(x),
        export::time_left(x),
        export::scale_percent(x as f32),
        j(&export::done_percent(w, h.max(1))),
        j(&export::default_speed(w as i32, whole as i32)),
        j(&export::default_loop_speed(w as i32, whole as i32)),
        j(&export::size_refusal(w, h)),
        j(&export::even(x)),
        j(&export::within([w, h], [h.max(1), 700])),
        refusal(export::destination_for(&path, output)),
        j(&app_state::settings::fitted_scale(whole as u16 % 320, [w, h])),
        j(&app_state::settings::map_percent(x as f32 / 1000.0)),
        j(&app_state::settings::interface_needs(whole as u16 % 320)),
        j(&app_state::settings::interface_zoom(whole as u16 % 320)),
    ]
    .join("\n")
}

fn config(rng: &Random) -> ExportConfig {
    let first = rng.within(-100, 5000) as i32;
    let mut config = ExportConfig::opening(Extent { first, last: first + rng.within(0, 9000) as i32 }, rng.within(0, 9000) as i32, rng.chance(50).then(|| Extent { first: first + 5, last: first + rng.within(0, 90) as i32 }));
    config.output = *rng.pick(&[export::Output::Video, export::Output::Picture, export::Output::Loop(export::LoopFormat::Gif)]);
    config.shape = *rng.pick(&[Shape::View, Shape::Wide, Shape::Tall, Shape::Square]);
    config.width = rng.below(4200) as u32;
    config.height = rng.below(4200) as u32;
    config.interface = *rng.pick(&[export::InterfaceScale::Auto, export::InterfaceScale::Percent(75), export::InterfaceScale::Percent(200)]);
    config.size_limit = *rng.pick(&[None, Some(20.0), Some(12.34)]);
    config.speed_kept = rng.chance(30);
    config
}

fn configs(rng: &Random) -> String {
    let (one, other) = (config(rng), config(rng));
    let size = [one.width, one.height];
    let crop = Crop { x: rng.between(-1.0, 2.0), y: rng.between(-1.0, 2.0), width: rng.between(-1.0, 2.0), height: rng.between(-1.0, 2.0) };
    let shape = one.shape;
    [
        j(&one),
        j(&one.edited(other)),
        refusal(one.check(Extent { first: 0, last: 9000 })),
        j(&export::advanced_summary(&one)),
        j(&one.seconds()),
        one.first_hour().to_string(),
        j(&crop.normalized()),
        j(&Crop::fit(size, [other.width, other.height])),
        format!("{} {} {} {}", shape.label(), j(shape.sizes()), j(shape.loop_sizes()), j(&shape.usual_size(rng.chance(50), size))),
        j(&shape.aspect(rng.chance(70).then_some(size))),
        format!("{} {} {} {}", one.interface.label(), j(&export::auto_scale(size)), j(&export::stamp_scale(size, one.interface)), j(&export::map_interface_scale(size, one.interface))),
        j(&export::interface_held(size, one.interface, true)),
        format!("{} {}", j(&export::reading(size)), one.output.extension()),
        framings(rng),
    ]
    .join("\n")
}

fn framings(rng: &Random) -> String {
    let mut camera = export::CameraSpec::default();
    let added: Vec<bool> = (0..5).map(|_| camera.add_framing(export::KeyFraming { hour: rng.below(6) as i32, place: app_state::map::Place { x: rng.between(0.0, 9.0), z: 0.5, height: 7.0 } })).collect();
    camera.mode = *rng.pick(&[export::CameraMode::Fixed, export::CameraMode::Follow]);
    camera.follow = *rng.pick(&[export::FollowTarget::Front, export::FollowTarget::Unit]);
    camera.choose_country(rng.chance(50).then(|| "GER".to_owned()), None);
    format!("{} {} {}", j(&added), j(&camera), j(&camera.refusal()))
}

fn laid(laid: &Laid) -> String {
    let rect = |rect: &Rect| j(rect);
    let widgets: Vec<String> = laid.widgets.iter().map(|(id, held)| format!("{} {}", id.0, rect(held))).collect();
    format!("{} | {} | {} {}", laid.map.as_ref().map_or_else(|| "-".to_owned(), rect), widgets.join(", "), j(&laid.scale), laid.stamp_left)
}

fn boards(rng: &Random) -> String {
    let least = |placement: &Placement| (placement.id.0 % 4) as u16 * 3;
    let sheet = BoardSheet { grid: GridMetrics { row: 24.0, gap: *rng.pick(&[0.0, 12.0]), least: 260.0 }, band: *rng.pick(&[0.0, 60.0]), least: &least };
    let size = *rng.pick(&[[1920, 1080], [1080, 1920], [1080, 1080], [480, 270], [3840, 2160], [300, 900]]);
    let shape = *rng.pick(&[Shape::View, Shape::Wide, Shape::Tall, Shape::Square]);
    let at = (shape, size, export::InterfaceScale::Auto);
    let page = app_state::layout::PageId("p".to_owned());
    let tiles: Vec<Tile> = placements(rng, 9).into_iter().map(|placement| Tile::of(placement, rng.chance(80).then(|| page.clone()))).collect();
    let opened = if rng.chance(40) { Board { tiles: tiles.clone(), ..Board::map() } } else { Board::widgets(tiles.clone()) };
    let mut board = opened.clone();
    let mut out = Vec::new();
    for _ in 0..7 {
        let id = |rng: &Random| PlacementId(rng.below(9) as u32);
        let placed = Placed { x: rng.between(-0.3, 1.1), y: rng.between(-0.3, 1.1), w: rng.between(0.0, 1.1), h: rng.between(0.0, 1.1) };
        let by = [rng.between(-0.4, 0.4), rng.between(-0.4, 0.4)];
        let edges = Edges { left: rng.chance(40), top: rng.chance(40), right: rng.chance(40), bottom: rng.chance(40) };
        let (one, other) = (id(rng), id(rng));
        let extra = placement(rng, rng.below(9) as u32);
        board = match rng.below(12) {
            0 => board.arranged(shape, *rng.pick(&[Arrange::Grid, Arrange::Page, Arrange::Viewport, Arrange::Beside, Arrange::Corners])),
            1 | 2 => board.swapped(at, &sheet, one, other),
            3 | 4 => board.put(at, &sheet, one, placed),
            5 | 6 => board.resized(at, &sheet, one, edges, by),
            7 => board.without(size, one),
            8 => board.showing(size, one),
            9 => board.with(size, Tile::of(extra, None)).0,
            10 => board.changed(one, extra),
            _ => if rng.chance(50) { board.kept(size) } else { board.over(&opened) },
        };
        let drawn = board.laid(at, &sheet);
        out.push(j(&board));
        out.push(laid(&drawn));
        let under = drawn.over([placed.x * 1000.0, placed.y * 700.0]).map(|id| id.0);
        let hidden: Vec<u32> = board.left_out(&drawn, size).iter().map(|id| id.0).collect();
        out.push(format!("{} {} {} {} {}", j(&under), j(&hidden), j(&board.snapped(shape, size, one, placed)), j(&board.stage(size, &sheet).rect(one, placed)), j(&placed.moved(by))));
    }
    out.join("\n")
}

fn colours(rng: &Random) -> String {
    let hex: String = (0..*rng.pick(&[3, 4, 6, 6, 6, 8, 8, 5])).map(|_| char::from(*rng.pick(b"0123456789abcdefAF"))).collect();
    let typed = match rng.below(6) {
        0 => format!("#{hex}"),
        1 => hex,
        2 => format!(" #{hex} "),
        3 => format!("rgba({},{}, {},{})", rng.within(-3, 260), rng.within(0, 255), rng.within(0, 255), j(&rng.between(0.0, 1.1))),
        4 => format!("{}%", rng.within(-5, 120)),
        _ => text(rng),
    };
    let base = look::parse_colour("rgba(51,102,153,0.8)").unwrap();
    let told = |colour: Option<scene_style::Colour>| colour.map_or_else(|| "-".to_owned(), |colour| format!("{} {} {}", look::hex_of(colour), look::opacity_of(colour), look::colour_text(colour)));
    let read = look::parse_colour(&typed);
    format!("{typed}\n{}\n{}\n{}\n{} {}", read.clone().err().unwrap_or_default(), told(read.ok()), told(look::typed_hex(&typed, 0.5)), told(look::typed_opacity(&typed, base)), look::stored_name(&typed))
}

fn keys(rng: &Random) -> String {
    let names = ["Ctrl+K", "ctrl+k", "F2", "F25", "Shift+A", "Shift++", "Ctrl+Shift+F11", "Space", "Alt+Up", "7", "Num +", "Num -", "Esc", "é", "Ctrl+", "", "Shift+!", "K+Ctrl", "PgDn", "W", "Tab", "Ctrl+Alt+Del"];
    let typed = *rng.pick(&names);
    let read = Chord::from_str(typed);
    let mut out = vec![format!("{typed} {}", read.as_ref().map_or_else(|refusal| refusal.0.clone(), |chord| format!("{chord} {:?} {}", chord.parts(), app_state::keys::game_text(*chord))))];
    let letters = ["W", "UP", "SPACE", "PAGE_UP", "f1", "+", "KP_PLUS", "CTRL", "a", "ESCAPE", "1", "TAB", "no key"];
    let given = *rng.pick(&letters);
    out.push(format!("{given} {}", app_state::keys::from_game(given).map_or_else(|| "-".to_owned(), |chord| chord.to_string())));
    let chords = |rng: &Random| -> Vec<Chord> { (0..rng.below(3)).filter_map(|_| Chord::from_str(rng.pick(&names)).ok()).collect() };
    let mut overrides = Overrides::new();
    for _ in 0..rng.below(4) {
        let action = *rng.pick(&ACTIONS);
        overrides = app_state::keys::set(&overrides, &GameDefaults::new(), action, chords(rng));
    }
    let mut game = GameDefaults::new();
    for _ in 0..rng.below(4) {
        game.insert(*rng.pick(&ACTIONS), if rng.chance(20) { Bound::NotRead("why".to_owned()) } else { Bound::Keys(chords(rng)) });
    }
    out.push(j(&overrides));
    let mut asked = overrides.clone();
    let crowded: Vec<Chord> = (0..rng.below(5)).filter_map(|_| Chord::from_str(rng.pick(&names)).ok()).collect();
    asked.insert(if rng.chance(95) { rng.pick(&ACTIONS).id().to_owned() } else { "no.action".to_owned() }, crowded);
    out.push(refusal(app_state::document::Document::check(&app_state::settings::Settings { keys: asked, ..Default::default() })));
    let keymap = Keymap::resolve(&overrides, &game);
    let (one, other) = (*rng.pick(&ACTIONS), *rng.pick(&ACTIONS));
    let conflicts: Vec<String> = keymap.conflicts().iter().map(|(one, other, chord)| format!("{} {} {chord}", one.id(), other.id())).collect();
    out.push(conflicts.join(", "));
    out.push(format!("{} {} {} {}", keymap.changed_count(), keymap.changed(one), app_state::keys::chord_text(keymap.chords(one)), keymap.outside(one).map_or_else(|| "-".to_owned(), |(action, chord)| format!("{} {chord}", action.id()))));
    if let Ok(chord) = read {
        let scopes = [Scope::App, Scope::Playback, Scope::Map];
        out.push(format!("{} {}", keymap.action(&scopes, chord).map_or("-", |action| action.id()), keymap.holder(one, chord).map_or("-", |action| action.id())));
        out.push(j(&app_state::keys::moved(&overrides, &game, &keymap, one, vec![chord], other, chord)));
        out.push(format!("{:?}", app_state::keys::matched_part(chord, rng.pick(&["ctrl", "k", "f1", ""]))));
    }
    out.push(format!("{} {}", app_state::keys::Keymap::winner(one, other).id(), app_state::keys::expand_key(&keymap, rng.chance(50)).map_or_else(|| "-".to_owned(), |chord| chord.to_string())));
    out.push(j(&app_state::keys::reset(&overrides, one)));
    let query = *rng.pick(&["speed", "Pan", "ctrl+k", "", "fog", "PgUp"]);
    out.push(ACTIONS.iter().filter(|action| app_state::keys::matches(**action, query, &keymap)).map(|action| action.id()).collect::<Vec<_>>().join(","));
    out.push(format!("{} {} {} {:?} {}", one.label(), one.id(), one.section().label(), one.scope(), one.from_game()));
    let _ = Key::Escape;
    out.join("\n")
}

fn windows(rng: &Random) -> String {
    let area = |rng: &Random| Area::new(rng.between(-200.0, 1500.0), rng.between(-200.0, 900.0), rng.between(1.0, 700.0), rng.between(1.0, 700.0));
    let (one, other) = (area(rng), area(rng));
    let (source, parent) = (rng.chance(60).then_some(one), rng.chance(40).then_some(other));
    let viewport = Area::new(rng.between(0.0, 50.0), rng.between(0.0, 50.0), rng.between(200.0, 1920.0), rng.between(200.0, 1080.0));
    let fit = *rng.pick(&[Fit::Anchored, Fit::Centred, Fit::Popup]);
    let placed = app_state::details::place((rng.between(10.0, 900.0), rng.between(10.0, 900.0)), fit, source, parent, viewport);
    format!("{} {} {}", j(&placed), j(&one.meet(&other)), one.contains(other.x, other.y))
}

fn found(rng: &Random) -> String {
    let names = ["Campaign 1936", "Berlin", "übung", "x", "Karte", "\u{212a}ARTE 2", "Then The Campaign 1936 Of The Year"];
    let paths: Vec<PathBuf> = (0..6).map(|_| PathBuf::from(*rng.pick(&PATHS))).collect();
    let open: Vec<(Role, &str, Option<&Path>)> = (0..rng.below(3)).map(|at| (Role(at as u16), *rng.pick(&names), rng.chance(80).then(|| rng.pick(&paths).as_path()))).collect();
    let library: Vec<(&str, &Path)> = (0..rng.below(5)).map(|_| (*rng.pick(&names), rng.pick(&paths).as_path())).filter(|(_, path)| !path.as_os_str().is_empty()).collect();
    let (query, settled) = (*rng.pick(&QUERIES), rng.chance(80));
    let id = |rng: &Random| RecordingId((*rng.pick(&["", "r1", "r2"])).to_owned());
    let entries: Vec<Entry> = library.iter().map(|(name, path)| Entry { id: id(rng), path: path.to_path_buf(), name: (*name).to_owned(), unread: rng.chance(15).then(|| "cut".to_owned()) }).collect();
    let shelf = Shelf::new(entries, Path::new(rng.pick(&ROOTS)));
    let notes = (0..rng.below(6)).fold(CampaignNotes::default(), |notes, _| {
        let id = id(rng);
        notes.edited(NoteEdit::Pin(id, rng.pick(&paths).clone(), true))
    });
    let pinned = shelf.pinned(&notes);
    let answer = find(query, &open, &shelf, rng.chance(30).then(|| pinned.clone()), settled);
    let labels: Vec<&str> = (0..shelf.len()).map(|at| shelf.label(at)).collect();
    let held: Vec<String> = paths.iter().map(|path| format!("{} {}", j(&shelf.place(path)), shelf.knows(path))).collect();
    let made = format!("{} {} {} {} {}", j(&*shelf), j(shelf.unread()), j(&labels), held.join(","), j(&pinned));
    let sole = answer.sole.as_ref().map_or_else(|| "-".to_owned(), |sole| match &sole.enter {
        Enter::Show(role) => format!("show {} {}", role.0, sole.spoken()),
        Enter::Open(path) => format!("open {} {}", j(path), sole.spoken()),
    });
    format!("{made}\n{} {} {} {sole}", answer.searching, j(&answer.open), j(&answer.library))
}

fn compared(rng: &Random) -> String {
    let branch = |rng: &Random| -> Branch {
        let first = rng.within(-500, 3000);
        let last = first + rng.within(0, 3000);
        serde_json::from_str(&format!(r#"{{"id":{},"extent":{{"first":{first},"last":{last}}},"gaps":[{{"first":{},"last":{}}}],"fork":null,"joins":[],"main":true}}"#, rng.below(5), first + 20, first + 60)).unwrap()
    };
    let branches: Vec<Branch> = (0..4).map(|_| branch(rng)).collect();
    let anchored: Vec<u64> = (0..4).filter(|_| rng.chance(70)).collect();
    let anchors: Vec<String> = anchored.iter().map(|at| format!("\"{at}\":{}", rng.below(2500))).collect();
    let alignment = if rng.chance(40) { "\"Calendar\"".to_owned() } else { format!("{{\"Anchors\":{{{}}}}}", anchors.join(",")) };
    let alignment = serde_json::from_str(&alignment).unwrap();
    let shown = Role(rng.below(4) as u16);
    let compare = Compare::new(&alignment, (shown, &branches[usize::from(shown.0)]), (0..rng.below(5)).map(|at| (Role(at as u16 % 4), &branches[at as usize % 4])).collect::<Vec<_>>());
    let position = f64::from(rng.between(-600.0, 6500.0));
    let hour = rng.within(-600, 6500) as i32;
    let time = *rng.pick(&[TimeMode::Follow, TimeMode::Pin(hour), TimeMode::Range { from: hour, to: hour + 700 }]);
    let roles: Vec<u16> = compare.roles().map(|role| role.0).collect();
    let mut out = vec![format!("{} {} {roles:?}", compare.reference().0, extent(Some(compare.axis())))];
    for role in (0..4).map(Role) {
        let place = match compare.place(role, position) {
            Place::Hour(hour) => format!("hour {hour}"),
            Place::Gap(gap) => format!("gap {}", extent(Some(gap))),
            Place::Outside => "outside".to_owned(),
        };
        out.push(format!("{} {} {} {place} {}", role.0, j(&compare.offset(role)), j(&compare.hour(role, position)), j(&compare.carry(shown, role, time))));
    }
    out.join("\n")
}

fn folders(rng: &Random) -> String {
    let folders = |rng: &Random| {
        let one = |rng: &Random| rng.chance(70).then(|| PathBuf::from(*rng.pick(&PATHS)));
        Folders { game: one(rng), user: one(rng), recordings: one(rng) }
    };
    let told = |folders: &Folders| format!("{} {} {}", j(&folders.game), j(&folders.user), j(&folders.recordings));
    let (one, other, third) = (folders(rng), folders(rng), folders(rng));
    let (kept, dropped) = one.kept(PathSyntax::Windows);
    let (a, b) = (PathBuf::from(*rng.pick(&PATHS)), PathBuf::from(*rng.pick(&PATHS)));
    [
        told(&one),
        told(&kept),
        dropped.join("|"),
        told(&one.over(&other)),
        told(&one.without(&other)),
        told(&one.changed_from(&other, &third)),
        refusal(one.check(PathSyntax::Unix)),
        format!("{:?} {} {} {} {}", a.cmp(&b), a == b, app_state::files::label(&a), PathSyntax::Windows.full(&a), PathSyntax::Unix.full(&a)),
    ]
    .join("\n")
}

const STARTS: [&str; 26] = [
    "", "", "/", "\\", "C:", "c:", "C:/", "c:\\", "\\\\srv\\share", "//srv/share/", "\\\\srv", "\\\\?\\C:", "\\\\?\\c:\\", "\\\\?\\C:/", "\\\\?\\C:x", "\\\\?\\UNC\\srv\\share", "\\\\?\\UNC/srv\\share\\", "\\\\?\\UNC\\srv\\", "\\\\?\\UNC\\",
    "\\\\?\\share", "\\\\.\\srv", "//./srv/", "//?/C:/", ".", "./", "..",
];
const PIECES: [&str; 13] = ["a", "A", "b.mp4", ".", "..", "", "film.tar.gz", ".hidden", "x.", "Übung", "C:", "a b", "srv"];

fn made_up(rng: &Random) -> String {
    let mut text = (*rng.pick(&STARTS)).to_owned();
    for _ in 0..rng.below(5) {
        text.push_str(rng.pick(&PIECES));
        text.push_str(rng.pick(&["/", "\\", "/", "\\", "//", ""]));
    }
    text
}

fn paths(rng: &Random) -> String {
    let one = made_up(rng);
    let other = match rng.below(4) {
        0 => one.replace('\\', "/"),
        1 => format!("{one}{}", rng.pick(&["/", "\\", ".", "/.", "a"])),
        2 => format!("{}{one}", rng.pick(&["./", "x", ".", "/"])),
        _ => made_up(rng),
    };
    let (a, b) = (Path::new(&one), Path::new(&other));
    let named = |name: Option<&std::ffi::OsStr>| name.map_or_else(|| "-".to_owned(), |name| format!("{name:?}"));
    let mut out = vec![format!("{one:?} {other:?} {:?} {}", a.cmp(b), a == b)];
    for path in [a, b] {
        out.push(format!("{} {} {} {} {}", named(path.file_name()), named(path.parent().and_then(Path::file_name)), named(path.file_stem()), named(path.extension()), j(&path.with_extension("new"))));
        out.push(format!("{} {}", PathSyntax::Windows.full(path), PathSyntax::Unix.full(path)));
    }
    if PathSyntax::Windows.full(b) {
        let way = a.parent().and_then(|folder| folder.strip_prefix(b).ok()).filter(|way| !way.as_os_str().is_empty());
        out.push(named(way.map(Path::as_os_str)));
    }
    let ends: Vec<usize> = one.char_indices().filter(|(_, letter)| matches!(letter, '/' | '\\')).map(|(at, _)| at + 1).collect();
    let above = if ends.is_empty() { "C:/".to_owned() } else { one[..*rng.pick(&ends)].to_owned() };
    let root = if rng.chance(40) { format!("{above}{}", rng.pick(&["a", "A", "b.mp4", "..", "."])) } else { above };
    if PathSyntax::Windows.full(Path::new(&root)) {
        let way = a.parent().and_then(|folder| folder.strip_prefix(&root).ok()).filter(|way| !way.as_os_str().is_empty());
        out.push(format!("{root:?} {}", named(way.map(Path::as_os_str))));
    }
    out.join("\n")
}

fn themes(rng: &Random) -> String {
    let built: Vec<_> = look::built_ins().collect();
    let mut theme = look::built_in_theme(built[rng.below(built.len() as u64) as usize]);
    if rng.chance(50) {
        theme = theme.with_half(if rng.chance(50) { app_state::settings::Half::Dark } else { app_state::settings::Half::Light }, None);
    }
    let halves = app_state::settings::Half::ALL.map(|half| format!("{} {} {}", theme.has(half), theme.shown(half).word(), half.other().word()));
    let mut settings = app_state::settings::Settings::default();
    for at in 0..rng.below(4) {
        let mut next = theme.clone();
        next.id = format!("theme-{}", at + 1);
        next.name = (*rng.pick(&["Mine", "mine 2", "Mine 3", "BattlePlan"])).to_owned();
        settings = settings.with_theme(next, None);
    }
    settings.appearance.theme = (*rng.pick(&["theme-1", "battleplan", "none"])).to_owned();
    [
        j(&theme),
        halves.join(" "),
        settings.free_theme_id(),
        settings.free_theme_name(rng.pick(&["Mine", "mine", "New", "BattlePlan"])),
        j(&look::chosen(&settings)),
        j(&look::fonts(&theme)),
        j(&look::ground(&theme)),
        j(&look::main_ground(&theme)),
        look::check_style(&theme.style).err().unwrap_or_default(),
        j(&settings.without_theme("theme-1").themes.len()),
    ]
    .join("\n")
}

fn limits(rng: &Random) -> String {
    let mut settings = app_state::settings::Settings::default();
    let near = |rng: &Random, least: i64, most: i64| (*rng.pick(&[least - 1, least, least + 1, most - 1, most, most + 1])).max(0);
    let mut out = Vec::new();
    for _ in 0..3 {
        match rng.below(9) {
            0 => settings.typography.size = near(rng, 12, 20) as u8,
            1 => settings.sidebar.width = near(rng, 200, 400) as u16,
            2 => settings.map.interface_scale = near(rng, 50, 300) as u16,
            3 => settings.appearance.colour_saturation = near(rng, 50, 200) as u16,
            4 => settings.map.map_scale = Some(near(rng, 50, 300) as u16),
            5 => settings.map.frame_limit = Some(near(rng, 1, 1000) as u16),
            6 => settings.map.choices.samples = Some(near(rng, 1, 8) as u8),
            7 => drop(settings.map.choices.volumes.insert(app_state::map_settings::Sound::Music, near(rng, 0, 100) as u8)),
            _ => settings.map.overlay = Some(app_state::settings::OverlayPlace { x: near(rng, 0, 10_000) as u16, y: near(rng, 0, 10_000) as u16 }),
        }
        out.push(refusal(app_state::document::Document::check(&settings)));
    }
    out.join("\n")
}

pub fn answer(seed: u64, count: u64, sheet: &mut Sheet) {
    let topics: [(&str, fn(&Random) -> String); 14] = [
        ("rooms", rooms), ("shares", shares), ("texts", texts), ("configs", configs), ("boards", boards), ("colours", colours), ("keys", keys), ("windows", windows), ("found", found), ("compared", compared), ("folders", folders), ("themes", themes), ("limits", limits), ("paths", paths),
    ];
    for at in 0..count {
        for (place, (topic, tell)) in topics.iter().enumerate() {
            let rng = Random::new((seed + at) * 64 + place as u64);
            sheet.tell(&format!("pure {} {topic}", seed + at), &tell(&rng));
        }
    }
}
