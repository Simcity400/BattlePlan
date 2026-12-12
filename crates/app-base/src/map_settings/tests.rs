use std::collections::BTreeMap;

use app_state::map_settings::{MapChange, MapChoices, Sound, Switch, Texture, VisualMod};
use dashboard_core::map_settings::Game;
use dashboard_core::protocol::MapGraphics;

use super::{resolve, root, shown, volume};

fn with(change: MapChange) -> MapChoices {
    MapChoices::default().changed(&change)
}

#[test]
fn every_switch_reaches_the_map_as_its_own_field_and_moves_no_other() {
    let game = Game { graphics: MapGraphics { nato_counters: Some(false), ..MapGraphics::default() }, ..Game::default() };
    let none = MapChoices::default();
    let before = resolve(&game, &none).graphics;
    assert_eq!(Switch::ALL.len(), 68, "the 68 map layer switches of the old app");
    for switch in Switch::ALL {
        let was = shown(&before, *switch).expect("every switch has a value at the game's settings");
        let choices = with(MapChange::Switch(*switch, Some(!was)));
        let after = resolve(&game, &choices).graphics;
        assert_eq!(shown(&after, *switch), Some(!was), "{switch:?} reaches the map");
        for other in Switch::ALL.iter().filter(|other| *other != switch) {
            assert_eq!(shown(&after, *other), shown(&before, *other), "{switch:?} moved {other:?}");
        }
    }
}

#[test]
fn anti_aliasing_texture_volumes_and_visual_mods_reach_the_map() {
    let game = Game::default();
    let mods = vec![VisualMod { id: "mod/b.mod".into(), name: "B".into() }, VisualMod { id: "mod/a.mod".into(), name: "A".into() }];
    let mut choices = MapChoices::default();
    for change in [
        MapChange::Samples(Some(2)),
        MapChange::Texture(Some(Texture::Medium)),
        MapChange::VisualMods(Some(mods)),
    ] {
        choices = choices.changed(&change);
    }
    for (index, sound) in Sound::ALL.iter().enumerate() {
        choices = choices.changed(&MapChange::Volume(*sound, Some(index as u8 * 10 + 5)));
    }
    let map = resolve(&game, &choices);
    assert_eq!((map.graphics.samples, map.graphics.texture_quality), (2, 1));
    let ids: Vec<&str> = map.visual_mods.as_deref().unwrap().iter().map(|choice| choice.id.as_str()).collect();
    assert_eq!(ids, ["mod/a.mod", "mod/b.mod"], "the map takes the chosen mods as a set in id order");
    for (index, sound) in Sound::ALL.iter().enumerate() {
        assert_eq!(volume(&map.audio, *sound), f32::from(index as u8 * 10 + 5), "{sound:?} reaches the map");
    }
}

#[test]
fn each_choice_inherits_from_the_game_on_its_own_and_a_reset_hands_the_map_the_game_again() {
    let mut game = Game::default();
    game.graphics.rivers = false;
    game.graphics.samples = 1;
    game.audio.voice = 70.0;
    let global = MapChoices { switches: BTreeMap::from([(Switch::Shadows, false), (Switch::Sky, false)]), ..with(MapChange::Samples(Some(4))) }.changed(&MapChange::VisualMods(Some(vec![VisualMod { id: "mod/g.mod".into(), name: "G".into() }])));
    let map = resolve(&game, &global);
    assert!(!map.graphics.rivers, "an unset choice takes the game's own setting");
    assert!(!map.graphics.shadows && !map.graphics.sky);
    assert_eq!((map.graphics.samples, map.audio.voice), (4, 70.0));
    assert_eq!(map.visual_mods.unwrap()[0].id, "mod/g.mod");
    let one = global.changed(&MapChange::Switch(Switch::Sky, None));
    assert!(resolve(&game, &one).graphics.sky, "one reset follows the game again");
    let reset = resolve(&game, &global.changed(&MapChange::Inherit));
    assert_eq!((reset.graphics, reset.audio), (root(&game).graphics, root(&game).audio), "a whole reset follows the game, keeping the visual mods");
    assert_eq!(reset.visual_mods.unwrap()[0].id, "mod/g.mod");
}

#[test]
fn the_maps_own_day_night_and_allied_plans_buttons_flip_what_the_map_shows() {
    use app_state::map::{MapSetting, ViewerChange};
    let game = Game::default();
    let global = with(MapChange::Switch(Switch::DayNight, Some(false)));
    let shown = resolve(&game, &global);
    assert_eq!(super::flipped(&ViewerChange::Toggle(MapSetting::DayNight), &shown), Some(MapChange::Switch(Switch::DayNight, Some(true))));
    let allied = shown.graphics.show_allied_plans;
    assert_eq!(super::flipped(&ViewerChange::Toggle(MapSetting::AlliedPlans), &shown), Some(MapChange::Switch(Switch::ShowAlliedPlans, Some(!allied))));
    assert_eq!(super::flipped(&ViewerChange::Toggle(MapSetting::Fog), &shown), None, "fog is the map's own option, not a graphics choice");
}
