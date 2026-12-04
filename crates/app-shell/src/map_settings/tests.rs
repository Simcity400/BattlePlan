use std::collections::BTreeMap;

use app_state::map::MapScopes;
use app_state::map_settings::{Counters, MapChange, MapChoices, MapScope, Sound, Switch, Texture, VisualMod};
use dashboard_core::map_settings::Game;
use dashboard_core::protocol::{CounterFilter, MapGraphics};

use super::{parent, resolve, shown, volume};

fn scopes<'a>(global: &'a MapChoices, campaign: Option<&'a MapChoices>, tile: Option<&'a MapChoices>) -> MapScopes<'a> {
    MapScopes { global, campaign, tile }
}

fn with(change: MapChange) -> MapChoices {
    MapChoices::default().changed(&change)
}

#[test]
fn every_switch_reaches_the_map_as_its_own_field_and_moves_no_other() {
    let game = Game { graphics: MapGraphics { nato_counters: Some(false), ..MapGraphics::default() }, ..Game::default() };
    let none = MapChoices::default();
    let before = resolve(&game, scopes(&none, None, None)).graphics;
    assert_eq!(Switch::ALL.len(), 68, "the 68 map layer switches of the old app");
    for switch in Switch::ALL {
        let was = shown(&before, *switch).expect("every switch has a value at the game's settings");
        let choices = with(MapChange::Switch(*switch, Some(!was)));
        let after = resolve(&game, scopes(&choices, None, None)).graphics;
        assert_eq!(shown(&after, *switch), Some(!was), "{switch:?} reaches the map");
        for other in Switch::ALL.iter().filter(|other| *other != switch) {
            assert_eq!(shown(&after, *other), shown(&before, *other), "{switch:?} moved {other:?}");
        }
    }
}

#[test]
fn anti_aliasing_texture_volumes_counters_and_visual_mods_reach_the_map() {
    let game = Game::default();
    let mods = vec![VisualMod { id: "mod/b.mod".into(), name: "B".into() }, VisualMod { id: "mod/a.mod".into(), name: "A".into() }];
    let mut choices = MapChoices::default();
    for change in [
        MapChange::Samples(Some(2)),
        MapChange::Texture(Some(Texture::Medium)),
        MapChange::Counters(Some(Counters::Countries(vec!["GER".into(), "ITA".into()]))),
        MapChange::VisualMods(Some(mods)),
    ] {
        choices = choices.changed(&change);
    }
    for (index, sound) in Sound::ALL.iter().enumerate() {
        choices = choices.changed(&MapChange::Volume(*sound, Some(index as u8 * 10 + 5)));
    }
    let map = resolve(&game, scopes(&choices, None, None));
    assert_eq!((map.graphics.samples, map.graphics.texture_quality), (2, 1));
    assert_eq!(map.counters, CounterFilter::Countries { tags: vec!["GER".into(), "ITA".into()] });
    let ids: Vec<&str> = map.visual_mods.as_deref().unwrap().iter().map(|choice| choice.id.as_str()).collect();
    assert_eq!(ids, ["mod/a.mod", "mod/b.mod"], "the map takes the chosen mods as a set in id order");
    for (index, sound) in Sound::ALL.iter().enumerate() {
        assert_eq!(volume(&map.audio, *sound), f32::from(index as u8 * 10 + 5), "{sound:?} reaches the map");
    }
}

#[test]
fn each_choice_inherits_from_the_game_through_global_campaign_and_tile_on_its_own() {
    let mut game = Game::default();
    game.graphics.rivers = false;
    game.graphics.samples = 1;
    game.audio.voice = 70.0;
    let global = with(MapChange::Switch(Switch::Trees, Some(false))).changed(&MapChange::Samples(Some(4))).changed(&MapChange::VisualMods(Some(vec![VisualMod { id: "mod/g.mod".into(), name: "G".into() }])));
    let campaign = with(MapChange::Samples(Some(8))).changed(&MapChange::Switch(Switch::Trees, Some(true))).changed(&MapChange::VisualMods(Some(Vec::new())));
    let tile = with(MapChange::Volume(Sound::Voice, Some(20)));
    let map = resolve(&game, scopes(&global, Some(&campaign), Some(&tile)));
    assert!(!map.graphics.rivers, "an unset choice takes the game's own setting");
    assert!(map.graphics.trees, "the campaign's choice covers the global one");
    assert_eq!(map.graphics.samples, 8);
    assert_eq!(map.audio.voice, 20.0, "the tile's choice covers both");
    assert_eq!(map.visual_mods, Some(Vec::new()), "a campaign choosing no mods covers the global mods");
    let page = resolve(&game, scopes(&global, Some(&campaign), None));
    assert_eq!(page.audio.voice, 70.0, "another surface does not take a tile's choice");
    assert_eq!(resolve(&game, scopes(&global, None, None)).visual_mods.unwrap()[0].id, "mod/g.mod");
    let shown_parent = |scope: &MapScope| parent(&game, scopes(&global, Some(&campaign), Some(&tile)), scope);
    assert_eq!(shown_parent(&MapScope::Global).graphics.samples, 1, "global inherits the game");
    assert_eq!(shown_parent(&MapScope::Campaign(app_state::session::RecordingId("r".into()))).graphics.samples, 4, "a campaign inherits global");
    assert_eq!(shown_parent(&MapScope::Tile(app_state::layout::PlacementId(1))).graphics.samples, 8, "a tile inherits its campaign");
}

#[test]
fn a_scope_reset_hands_the_map_its_parent_again() {
    let game = Game::default();
    let global = with(MapChange::Switch(Switch::Shadows, Some(false)));
    let campaign = BTreeMap::from([(Switch::Shadows, true), (Switch::Sky, false)]);
    let campaign = MapChoices { switches: campaign, counters: Some(Counters::Players), ..MapChoices::default() };
    let map = resolve(&game, scopes(&global, Some(&campaign), None));
    assert!(map.graphics.shadows && !map.graphics.sky && map.counters == CounterFilter::Players);
    let reset = campaign.changed(&MapChange::Inherit);
    let map = resolve(&game, scopes(&global, Some(&reset), None));
    assert!(!map.graphics.shadows && map.graphics.sky && map.counters == CounterFilter::All);
    let one = campaign.changed(&MapChange::Switch(Switch::Sky, None));
    assert!(resolve(&game, scopes(&global, Some(&one), None)).graphics.sky);
}

#[test]
fn vertical_sync_the_frame_limit_and_the_map_scale_reach_the_window_and_the_map() {
    use crate::shell::{frame_wait, map_zoom, present_mode};
    assert_eq!((present_mode(true), present_mode(false)), (wgpu::PresentMode::AutoVsync, wgpu::PresentMode::AutoNoVsync), "vertical sync chooses the swapchain's present mode");
    assert_eq!(frame_wait(None, 0.0), None, "no limit never holds a map frame");
    assert_eq!(frame_wait(Some(20), 0.06), None, "a frame is drawn once its interval has passed");
    let wait = frame_wait(Some(20), 0.01).expect("a frame inside its interval waits");
    assert!((wait - 0.04).abs() < 1e-9);
    let mut settings = app_state::settings::Settings::default();
    settings.map.map_scale = Some(150);
    assert_eq!(map_zoom(&settings, 1.25), 1.5, "a chosen scale is the map's");
    settings.map.map_scale = None;
    assert_eq!(map_zoom(&settings, 1.25), 1.25, "Match game takes the game's own scale on this desktop");
    assert_eq!(crate::settings_page::frame_limit(" "), Some(None));
    assert_eq!(crate::settings_page::frame_limit("144"), Some(Some(144)));
    assert_eq!((crate::settings_page::frame_limit("0"), crate::settings_page::frame_limit("1001"), crate::settings_page::frame_limit("fast")), (None, None, None));
}

#[test]
fn the_maps_own_day_night_and_allied_plans_buttons_flip_what_the_map_shows() {
    use app_state::map::{MapSetting, ViewerChange};
    let game = Game::default();
    let campaign = with(MapChange::Switch(Switch::DayNight, Some(false)));
    let shown = resolve(&game, scopes(&MapChoices::default(), Some(&campaign), None));
    assert_eq!(super::flipped(&ViewerChange::Toggle(MapSetting::DayNight), &shown), Some(MapChange::Switch(Switch::DayNight, Some(true))));
    let allied = shown.graphics.show_allied_plans;
    assert_eq!(super::flipped(&ViewerChange::Toggle(MapSetting::AlliedPlans), &shown), Some(MapChange::Switch(Switch::ShowAlliedPlans, Some(!allied))));
    assert_eq!(super::flipped(&ViewerChange::Toggle(MapSetting::Fog), &shown), None, "fog is the map's own option, not a graphics choice");
}
