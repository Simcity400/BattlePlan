use std::collections::BTreeMap;

use crate::app::{AppEffect, AppEvent};
use crate::document::{SaveEffect, SaveEvent, WriteStatus};
use crate::machine::Outcome;
use crate::map_settings::{Choice, MapChange, MapChoices, Sound, Switch, Texture, VisualMod, BAD_SAMPLES, BAD_VOLUME};
use crate::session::{CampaignNotes, RecordingId};
use crate::settings::{Folders, PathSyntax, Settings};

use super::app::started;

fn settings_write(effects: &[AppEffect]) -> Option<(crate::machine::Token, Settings)> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::Settings(SaveEffect::Write { token, document }) => Some((*token, document.0.clone())),
        _ => None,
    })
}

fn global(change: MapChange) -> AppEvent {
    AppEvent::MapChoice(change)
}

#[test]
fn rapid_map_writes_keep_each_other_while_one_is_saving() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    let (first, written) = settings_write(&app.step(global(MapChange::Switch(Switch::Rivers, Some(false)))).effects()).expect("the first change is written");
    assert_eq!(written.map.choices.switches, BTreeMap::from([(Switch::Rivers, false)]));
    assert_eq!(app.step(global(MapChange::Fog(false))).effects(), Vec::new(), "a change while saving waits for the write");
    app.step(global(MapChange::Volume(Sound::Music, Some(30))));
    app.step(global(MapChange::Samples(Some(8))));
    let held = app.settings().value().map.clone();
    assert_eq!((held.fog, held.choices.switches.get(&Switch::Rivers), held.choices.volumes.get(&Sound::Music), held.choices.samples), (false, Some(&false), Some(&30), Some(8)));
    let (_, rewritten) = settings_write(&app.step(AppEvent::SettingsWrite(SaveEvent::Written(first))).effects()).expect("the newer changes are written next");
    assert_eq!(rewritten.map, held, "the fog write kept the river, sound and anti-aliasing choices made around it");
}

#[test]
fn there_is_one_map_setting_and_the_popover_and_settings_write_the_same_value_with_no_campaign_or_tile_layer() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    let effects = app.step(global(MapChange::Switch(Switch::DayNight, Some(false)))).effects();
    let (token, written) = settings_write(&effects).expect("every map choice is written to the settings file");
    assert_eq!(written.map.choices.switches, BTreeMap::from([(Switch::DayNight, false)]));
    assert!(effects.iter().all(|effect| !matches!(effect, AppEffect::Notes(_) | AppEffect::Layouts(_))), "no campaign notes or pages write: {effects:?}");
    app.step(global(MapChange::Fog(false)));
    app.step(AppEvent::SettingsWrite(SaveEvent::Written(token)));
    let map = &app.settings().value().map;
    assert_eq!((map.fog, map.choices.switches.get(&Switch::DayNight)), (false, Some(&false)));
    assert!(!app.map_options().fog, "the map reads the one fog setting");
}

#[test]
fn one_choice_resets_to_its_parent_and_a_whole_scope_resets_but_keeps_its_visual_mods() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    let mods = vec![VisualMod { id: "mod/ui.mod".into(), name: "Interface".into() }];
    for change in [
        MapChange::Switch(Switch::Trees, Some(false)),
        MapChange::Switch(Switch::Sky, Some(false)),
        MapChange::Texture(Some(Texture::Low)),
        MapChange::Volume(Sound::Voice, Some(10)),
        MapChange::VisualMods(Some(mods.clone())),
    ] {
        app.step(global(change));
    }
    app.step(global(MapChange::Switch(Switch::Trees, None)));
    let choices = &app.settings().value().map.choices;
    assert!(!choices.holds(Choice::Switch(Switch::Trees)) && choices.holds(Choice::Switch(Switch::Sky)), "one reset leaves the others");
    app.step(global(MapChange::Inherit));
    assert_eq!(app.settings().value().map.choices, MapChoices { visual_mods: Some(mods), ..MapChoices::default() });
    assert!(!app.settings().value().map.choices.overrides());
}

#[test]
fn a_failed_map_write_is_shown_with_what_was_not_saved_and_retried_unchanged() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    let (token, _) = settings_write(&app.step(global(MapChange::Switch(Switch::Weather, Some(false)))).effects()).unwrap();
    app.step(global(MapChange::Volume(Sound::Master, Some(50))));
    let (token, value) = settings_write(&app.step(AppEvent::SettingsWrite(SaveEvent::NotWritten(token, "Access is denied.".into()))).effects()).expect("the newer value is tried at once");
    app.step(AppEvent::SettingsWrite(SaveEvent::NotWritten(token, "Access is denied.".into())));
    let write = app.map_write();
    assert_eq!((write.status, write.why.as_deref()), (WriteStatus::Failed, Some("Access is denied.")));
    assert_eq!(write.unsaved, vec![Choice::Switch(Switch::Weather), Choice::Volume(Sound::Master)]);
    let (retry, again) = settings_write(&app.step(AppEvent::SettingsWrite(SaveEvent::Retry)).effects()).expect("try again writes the same value");
    assert_eq!(again, value);
    app.step(AppEvent::SettingsWrite(SaveEvent::Written(retry)));
    assert_eq!(app.map_write(), crate::app::MapWrite { status: WriteStatus::Saved, why: None, unsaved: Vec::new() });
}

#[test]
fn a_map_choice_the_map_cannot_take_is_refused_by_name() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    assert_eq!(app.step(global(MapChange::Samples(Some(3)))), Outcome::refuse(BAD_SAMPLES));
    assert_eq!(app.step(global(MapChange::Volume(Sound::Music, Some(101)))), Outcome::refuse(BAD_VOLUME));
    assert_eq!(app.settings().value().map.choices, MapChoices::default());
}

#[test]
fn map_choices_persist_through_the_settings_and_notes_files() {
    let mut value = Settings::default();
    value.map.choices = MapChoices {
        switches: BTreeMap::from([(Switch::NatoCounters, true), (Switch::AirKamikaze, false)]),
        samples: Some(2),
        texture: Some(Texture::Medium),
        volumes: BTreeMap::from([(Sound::Ambient, 0)]),
        visual_mods: Some(Vec::new()),
    };
    let text = serde_json::to_string(&crate::document::Stored(value.clone())).unwrap();
    let back: crate::document::Stored<Settings> = serde_json::from_str(&text).unwrap();
    assert_eq!(back.0, value);
    let older = text.replacen(&format!(",\"choices\":{}", serde_json::to_string(&value.map.choices).unwrap()), "", 1);
    assert_ne!(older, text);
    let restored: crate::document::Stored<Settings> = serde_json::from_str(&older).unwrap();
    assert_eq!(restored.0.map.choices, MapChoices::default(), "a settings file from before map choices reads with none");
}

#[test]
fn settings_version_3_with_a_counter_filter_reads_without_it_and_saves_at_the_current_version() {
    use crate::document::{Document, Stored};
    let mut value = Settings::default();
    value.map.choices.switches.insert(Switch::Rivers, false);
    let text = serde_json::to_string(&Stored(value.clone())).unwrap();
    let current = format!("\"version\":{}", Settings::VERSION);
    assert!(text.starts_with(&format!("{{{current},")), "{text}");
    let older = text.replacen(&current, "\"version\":3", 1).replacen("\"switches\":", "\"counters\":{\"Countries\":[\"GER\",\"ITA\"]},\"switches\":", 1);
    assert!(older.contains("counters"), "{older}");
    let read = serde_json::from_str::<Stored<Settings>>(&older).unwrap().0;
    assert_eq!(read, value, "the counter filter is dropped, the other choices kept");
    assert!(serde_json::to_string(&Stored(read.clone())).unwrap().starts_with(&format!("{{\"version\":{},", Settings::VERSION)));
    assert_eq!(read.map.overlay, None, "a version 3 file has no full-screen plate place: the plate starts at its default");
    let mut placed = value.clone();
    placed.map.overlay = Some(crate::settings::OverlayPlace { x: 2_500, y: crate::settings::PLACE_WHOLE });
    let back = serde_json::from_str::<Stored<Settings>>(&serde_json::to_string(&Stored(placed.clone())).unwrap()).unwrap().0;
    assert_eq!(back, placed, "the remembered place round-trips");
    let mut outside = placed;
    outside.map.overlay = Some(crate::settings::OverlayPlace { x: crate::settings::PLACE_WHOLE + 1, y: 0 });
    assert_eq!(Document::check(&outside), Err(crate::Refusal::new(crate::settings::BAD_OVERLAY_PLACE)), "a place outside the screen is refused by name");
    super::document::unknown_version_is_refused_by_name(value);
}

#[test]
fn campaign_notes_version_1_with_map_choices_and_chosen_counter_countries_read_as_version_2_without_them() {
    use crate::document::{Document, Stored};
    let id = RecordingId("r1".into());
    let value = CampaignNotes::default().edited(crate::session::NoteEdit::Rename(id, "Spain".into()));
    let text = serde_json::to_string(&Stored(value.clone())).unwrap();
    assert!(text.starts_with("{\"version\":2,"), "{text}");
    let held = "\"counter_countries\":{\"campaign\":[\"GER\"],\"widget:3\":[\"SOV\"]},\"map\":{\"fog\":false,\"choices\":{\"switches\":{\"dayNight\":false},\"counters\":\"Players\"}},\"joins\"";
    let older = text.replacen("\"version\":2", "\"version\":1", 1).replacen("\"joins\"", held, 1);
    assert!(older.contains("counter_countries"), "{older}");
    let read = serde_json::from_str::<Stored<CampaignNotes>>(&older).unwrap().0;
    assert_eq!(read, value, "each campaign's map overrides and chosen counter countries are dropped");
    assert!(serde_json::to_string(&Stored(read)).unwrap().starts_with(&format!("{{\"version\":{},", CampaignNotes::VERSION)));
}
