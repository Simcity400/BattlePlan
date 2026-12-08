use std::path::PathBuf;

use crate::app::{AppEvent, Location};
use crate::input::{InputEffect, InputEvent, Key, Mods, Shortcut, Surface};
use crate::machine::{Ignored, Machine, Outcome};
use crate::playback::{PlaybackEvent, Speed};
use crate::session::CampaignEvent;
use crate::speeds::{Chosen, MapLevels, Scale, SpeedEvent, Surface as Shown, NOT_FIVE, NO_LEVELS};

fn hours(levels: Vec<f64>) -> Vec<f64> {
    Scale::of(Shown::Map, &MapLevels::from_define(Ok(levels))).levels().map(|level| level.speed.hours_per_second()).to_vec()
}

#[test]
fn the_map_levels_play_the_game_s_seconds_per_hour_and_only_an_unbound_zero_is_capped() {
    assert_eq!(hours(vec![2.0, 0.5, 0.2, 0.1, 0.0]), [0.5, 2.0, 5.0, 10.0, 1440.0]);
    assert_eq!(hours(vec![2.0, 0.5, 0.2, 0.1, 0.05]), [0.5, 2.0, 5.0, 10.0, 20.0], "a mod's finite fifth plays at its own rate");
    assert_eq!(hours(vec![8.0, 0.5, 0.2, 0.1, 0.0]), [0.25, 2.0, 5.0, 10.0, 1440.0], "too slow a level is raised to playback's slowest");
    let raised = Scale::of(Shown::Map, &MapLevels::from_define(Ok(vec![8.0, 0.5, 0.2, 0.1, 0.0])));
    assert_eq!(raised.hover(1), "Map Speed 1 · Raised To 0.25 h/s");
    assert_eq!(raised.hover(2), "Map Speed 2 · 2 h/s");
    assert_eq!(raised.hover(5), "Map Speed 5 · Capped At 60 days/s");
    assert_eq!(Scale::Pages.hover(4), "Page Speed 4 · 30 days/s");
    let missing = "NDefines.NGame.GAME_SPEED_SECONDS is missing".to_owned();
    for (define, why) in [(Ok(vec![2.0, 0.5, 0.2, 0.0]), NOT_FIVE.to_owned()), (Ok(vec![2.0, -0.5, 0.2, 0.1, 0.0]), NOT_FIVE.to_owned()), (Err(missing.clone()), missing)] {
        let scale = Scale::of(Shown::Map, &MapLevels::from_define(define));
        assert_eq!(scale.missing(), Some(why.as_str()), "the no-levels state keeps its reason");
        assert_eq!(scale.levels(), Scale::Pages.levels(), "and the map plays the page levels");
        assert_eq!(scale.hover(3), NO_LEVELS);
    }
}

fn opened(levels: MapLevels) -> crate::app::App {
    let mut app = super::app::start();
    let path = PathBuf::from("campaign-9.battleplan");
    let effects = app.step(AppEvent::Load(path.clone())).effects();
    let (role, token) = effects
        .iter()
        .find_map(|effect| match effect {
            crate::app::AppEffect::Campaign(role, crate::session::CampaignEffect::Open { token, .. }) => Some((*role, *token)),
            _ => None,
        })
        .expect("an open request");
    let recording = crate::session::Recording { map_levels: Box::new(levels), ..super::session::recording(&path, 1) };
    assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording })).applied());
    app
}

#[test]
fn the_map_and_the_pages_keep_their_own_speeds_on_one_playhead() {
    let mut app = opened(MapLevels::from_define(Ok(vec![2.0, 0.5, 0.2, 0.1, 0.0])));
    app.step(AppEvent::Go(Location::Analytics));
    assert_eq!(app.playback().speed().hours_per_second(), 24.0, "pages start at level 1, 1 day/s");
    assert!(app.step(AppEvent::Speeds(SpeedEvent::Level(4))).applied());
    assert_eq!(app.playback().speed().hours_per_second(), 720.0);
    let hour = app.sample().map(|sample| sample.hour());
    app.step(AppEvent::Go(Location::Map));
    assert_eq!(app.playback().speed().hours_per_second(), 5.0, "the map starts at its level 3, vanilla 5 h/s");
    assert_eq!(app.sample().map(|sample| sample.hour()), hour, "switching surface never moves the playhead");
    let custom = Speed::custom(7.0).expect("in range");
    app.step(AppEvent::Playback(PlaybackEvent::Speed(custom)));
    assert_eq!(app.chosen_speed(), Chosen::Speed(custom), "a menu speed that is no level is kept as itself");
    app.step(AppEvent::Go(Location::Analytics));
    assert_eq!(app.chosen_speed(), Chosen::Level(4), "the pages keep their level");
    assert_eq!(app.playback().speed().hours_per_second(), 720.0, "a page with a map widget plays at the page's speed");
    app.step(AppEvent::Go(Location::Map));
    assert!(app.step(AppEvent::Speeds(SpeedEvent::Up)).applied());
    assert_eq!(app.chosen_speed(), Chosen::Level(4), "from a menu speed, up goes to the nearest level above");
    assert!(app.step(AppEvent::Speeds(SpeedEvent::Level(5))).applied());
    assert_eq!(app.step(AppEvent::Speeds(SpeedEvent::Up)), Outcome::Ignored(Ignored::NotNow), "nothing past level 5");
    app.step(AppEvent::Playback(PlaybackEvent::Speed(Speed::custom(2.0).expect("in range"))));
    assert_eq!(app.chosen_speed(), Chosen::Level(2), "a menu speed that matches a level is that level");
    let mut without = opened(MapLevels::from_define(Err("no define".into())));
    without.step(AppEvent::Go(Location::Map));
    assert_eq!(without.playback().speed().hours_per_second(), 168.0, "without levels the map's level 3 is the page level 3");
}

#[test]
fn a_popped_out_map_plays_at_the_map_s_speed_whatever_page_the_main_window_shows() {
    use crate::app::AppEffect;
    use crate::map::{MapEffect, MapEvent, MapSurface, PopOutEffect, PopOutEvent};
    let mut app = super::app::start();
    let path = PathBuf::from("campaign-9.battleplan");
    let effects = app.step(AppEvent::Load(path.clone())).effects();
    let (role, token) = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Campaign(role, crate::session::CampaignEffect::Open { token, .. }) => Some((*role, *token)),
            _ => None,
        })
        .expect("an open request");
    let recording = crate::session::Recording { map_levels: Box::new(MapLevels::from_define(Ok(vec![2.0, 0.5, 0.2, 0.1, 0.0]))), ..super::session::recording(&path, 1) };
    let opened = app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording })).effects();
    let map = opened.iter().find_map(|effect| match effect {
        AppEffect::Map(MapSurface::Page, MapEffect::Create { token, .. }) => Some(*token),
        _ => None,
    }).expect("the map is made");
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map }));
    app.step(AppEvent::Go(Location::Analytics));
    assert!(app.step(AppEvent::Speeds(SpeedEvent::Level(4))).applied());
    assert_eq!(app.playback().speed().hours_per_second(), 720.0, "the pages play at their level 4");
    let asked = app.step(AppEvent::PopOut(PopOutEvent::Open)).effects();
    let window = asked.iter().find_map(|effect| match effect {
        AppEffect::PopOut(PopOutEffect::Make { token }) => Some(*token),
        _ => None,
    }).unwrap_or_else(|| panic!("the pop-out window is asked for: {asked:?}"));
    app.step(AppEvent::PopOut(PopOutEvent::Made { token: window }));
    assert_eq!(app.map_place(), Some(MapSurface::PopOut));
    assert_eq!(app.speed_surface(), Shown::Map, "a popped-out map is the map surface, whatever page the main window shows");
    assert_eq!(app.playback().speed().hours_per_second(), 5.0, "so the playhead plays at the map's level 3, as the pop-out's plate shows");
    app.step(AppEvent::PopOut(PopOutEvent::Close));
    assert_eq!(app.speed_surface(), Shown::Pages);
    assert_eq!(app.playback().speed().hours_per_second(), 720.0, "bringing the map back to a page hands the playhead back to the pages' level");
}

fn key(input: &mut crate::input::Input, code: u32, key: Key, mods: Mods) -> Vec<InputEffect> {
    let effects = input.step(InputEvent::KeyDown { code, key, mods, repeat: false }).effects();
    input.step(InputEvent::KeyUp { code });
    effects
}

#[test]
fn the_speed_keys_act_only_while_live_and_never_while_typing() {
    let mut input = crate::input::Input::default();
    let plain = Mods::default();
    let shifted = Mods { shift: true, ..plain };
    assert!(matches!(key(&mut input, 2, Key::Char('3'), plain)[..], [InputEffect::Deliver { .. }]), "not live: the digit goes to the focus");
    input.step(InputEvent::SpeedKeys(true));
    input.step(InputEvent::Focus(Surface::Dashboard));
    assert_eq!(key(&mut input, 2, Key::Char('3'), plain), [InputEffect::Shortcut(Shortcut::Speed(3))]);
    assert_eq!(key(&mut input, 3, Key::Char('+'), plain), [InputEffect::Shortcut(Shortcut::SpeedUp)], "the main-row + steps up");
    assert_eq!(key(&mut input, 7, Key::NumPlus, plain), [InputEffect::Shortcut(Shortcut::SpeedUp)], "and so does the keypad's, a key of its own");
    assert_eq!(key(&mut input, 4, Key::Char('+'), shifted), [InputEffect::Shortcut(Shortcut::SpeedUp)], "+ with or without Shift");
    assert_eq!(key(&mut input, 5, Key::Char('-'), plain), [InputEffect::Shortcut(Shortcut::SpeedDown)]);
    assert_eq!(key(&mut input, 6, Key::Char(' '), plain), [InputEffect::Shortcut(Shortcut::Play)], "Space plays and pauses");
    input.step(InputEvent::Focus(Surface::Map(0)));
    assert_eq!(key(&mut input, 2, Key::Char('5'), plain), [InputEffect::Shortcut(Shortcut::Speed(5))], "on the map too");
    input.step(InputEvent::Focus(Surface::Text(crate::input::Field::Other(1))));
    assert!(matches!(key(&mut input, 2, Key::Char('2'), plain)[..], [InputEffect::Deliver { .. }]), "a text field keeps its digits");
    assert!(matches!(key(&mut input, 6, Key::Char(' '), plain)[..], [InputEffect::Deliver { .. }]), "and its spaces");
    input.step(InputEvent::Focus(Surface::Chrome));
    input.step(InputEvent::SpeedKeys(false));
    assert!(matches!(key(&mut input, 2, Key::Char('2'), plain)[..], [InputEffect::Deliver { .. }]), "a menu open or a sidebar list focused turns the keys off");
    let ctrl = Mods { ctrl: true, ..plain };
    input.step(InputEvent::SpeedKeys(true));
    assert_eq!(key(&mut input, 48, Key::Char('b'), ctrl), [InputEffect::Shortcut(Shortcut::Sidebar)], "Ctrl+B unchanged");
    assert_eq!(key(&mut input, 61, Key::F(3), ctrl), [InputEffect::Shortcut(Shortcut::Diagnostics)], "Ctrl+F3 unchanged");
    assert_eq!(key(&mut input, 53, Key::Char('/'), plain), [InputEffect::Shortcut(Shortcut::Search)], "/ unchanged");
}

#[test]
fn a_speed_key_changes_the_playing_speed_through_the_app() {
    let mut app = opened(MapLevels::from_define(Ok(vec![2.0, 0.5, 0.2, 0.1, 0.0])));
    app.step(AppEvent::Go(Location::Analytics));
    app.step(AppEvent::Input(InputEvent::SpeedKeys(true)));
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Dashboard)));
    app.step(AppEvent::Input(InputEvent::KeyDown { code: 3, key: Key::Char('3'), mods: Mods::default(), repeat: false }));
    assert_eq!(app.playback().speed().hours_per_second(), 168.0, "3 sets page level 3, 1 week/s");
    let before = app.sample().is_some_and(|sample| sample.playing);
    app.step(AppEvent::Input(InputEvent::KeyDown { code: 4, key: Key::Char(' '), mods: Mods::default(), repeat: false }));
    assert_ne!(app.sample().is_some_and(|sample| sample.playing), before, "Space toggles play");
}

#[test]
fn the_map_speed_levels_come_from_the_recording_never_from_the_installed_game() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut read = Vec::new();
    for owner in ["app-state", "app-base", "app-details", "app-runtime", "app-ui"] {
        let mut folders = vec![crates.join(owner).join("src")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if !path.ends_with("tests") {
                        folders.push(path);
                    }
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    if ["GameSpeeds", "Loader::defines", "loader.defines()"].iter().any(|site| text.contains(site)) {
                        read.push(path);
                    }
                }
            }
        }
    }
    assert!(read.is_empty(), "the playback rate reads the installed game's defines: {read:?}");
}
