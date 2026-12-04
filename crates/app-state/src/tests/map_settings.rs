use std::collections::BTreeMap;

use crate::app::{AppEffect, AppEvent};
use crate::document::{SaveEffect, SaveEvent, WriteStatus};
use crate::machine::Outcome;
use crate::map::MapSurface;
use crate::map_settings::{Choice, Counters, MapChange, MapChoices, MapScope, Sound, Switch, Texture, VisualMod, BAD_SAMPLES, BAD_VOLUME, TWICE_CHOSEN};
use crate::session::RecordingId;
use crate::settings::{Folders, PathSyntax, Settings};

use super::app::started;

fn settings_write(effects: &[AppEffect]) -> Option<(crate::machine::Token, Settings)> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::Settings(SaveEffect::Write { token, document }) => Some((*token, document.0.clone())),
        _ => None,
    })
}

fn notes_write(effects: &[AppEffect]) -> Option<(crate::machine::Token, crate::session::CampaignNotes)> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::Notes(SaveEffect::Write { token, document }) => Some((*token, document.0.clone())),
        _ => None,
    })
}

fn global(change: MapChange) -> AppEvent {
    AppEvent::MapChoice(MapScope::Global, change)
}

#[test]
fn rapid_map_writes_keep_each_other_while_one_is_saving() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    let (first, written) = settings_write(&app.step(global(MapChange::Switch(Switch::Rivers, Some(false)))).effects()).expect("the first change is written");
    assert_eq!(written.map.choices.switches, BTreeMap::from([(Switch::Rivers, false)]));
    assert_eq!(app.step(global(MapChange::Fog(Some(false)))).effects(), Vec::new(), "a change while saving waits for the write");
    app.step(global(MapChange::Volume(Sound::Music, Some(30))));
    app.step(global(MapChange::Samples(Some(8))));
    let held = app.settings().value().map.clone();
    assert_eq!((held.fog, held.choices.switches.get(&Switch::Rivers), held.choices.volumes.get(&Sound::Music), held.choices.samples), (false, Some(&false), Some(&30), Some(8)));
    let (_, rewritten) = settings_write(&app.step(AppEvent::SettingsWrite(SaveEvent::Written(first))).effects()).expect("the newer changes are written next");
    assert_eq!(rewritten.map, held, "the fog write kept the river, sound and anti-aliasing choices made around it");
}

#[test]
fn a_campaign_scope_keeps_its_own_choices_beside_fog_and_writes_them_to_the_campaign_notes() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    let campaign = MapScope::Campaign(RecordingId("r1".into()));
    let effects = app.step(AppEvent::MapChoice(campaign.clone(), MapChange::Switch(Switch::DayNight, Some(false)))).effects();
    let (token, notes) = notes_write(&effects).expect("a campaign choice is written to the campaign notes");
    assert_eq!(notes.of(&RecordingId("r1".into())).unwrap().map.choices.switches, BTreeMap::from([(Switch::DayNight, false)]));
    app.step(AppEvent::MapChoice(campaign.clone(), MapChange::Fog(Some(false))));
    app.step(AppEvent::MapChoice(campaign, MapChange::Counters(Some(Counters::Players))));
    app.step(AppEvent::NotesWrite(SaveEvent::Written(token)));
    let map = &app.notes().value().of(&RecordingId("r1".into())).unwrap().map;
    assert_eq!((map.fog, map.choices.switches.get(&Switch::DayNight), map.choices.counters.clone()), (Some(false), Some(&false), Some(Counters::Players)));
    assert!(app.settings().value().map.choices == MapChoices::default(), "the global scope is untouched");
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
        MapChange::Counters(Some(Counters::Players)),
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
fn a_failed_map_write_is_shown_for_its_scope_with_what_was_not_saved_and_retried_unchanged() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    let (token, _) = settings_write(&app.step(global(MapChange::Switch(Switch::Weather, Some(false)))).effects()).unwrap();
    app.step(global(MapChange::Volume(Sound::Master, Some(50))));
    let (token, value) = settings_write(&app.step(AppEvent::SettingsWrite(SaveEvent::NotWritten(token, "Access is denied.".into()))).effects()).expect("the newer value is tried at once");
    app.step(AppEvent::SettingsWrite(SaveEvent::NotWritten(token, "Access is denied.".into())));
    let write = app.map_write(&MapScope::Global);
    assert_eq!((write.status, write.why.as_deref()), (WriteStatus::Failed, Some("Access is denied.")));
    assert_eq!(write.unsaved, vec![Choice::Switch(Switch::Weather), Choice::Volume(Sound::Master)]);
    assert_eq!(app.map_write(&MapScope::Campaign(RecordingId("r1".into()))).status, WriteStatus::Saved, "another scope's store is not failed");
    let (retry, again) = settings_write(&app.step(AppEvent::SettingsWrite(SaveEvent::Retry)).effects()).expect("try again writes the same value");
    assert_eq!(again, value);
    app.step(AppEvent::SettingsWrite(SaveEvent::Written(retry)));
    assert_eq!(app.map_write(&MapScope::Global), crate::app::MapWrite { status: WriteStatus::Saved, why: None, unsaved: Vec::new() });
}

#[test]
fn a_map_choice_the_map_cannot_take_is_refused_by_name() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    assert_eq!(app.step(global(MapChange::Samples(Some(3)))), Outcome::refuse(BAD_SAMPLES));
    assert_eq!(app.step(global(MapChange::Volume(Sound::Music, Some(101)))), Outcome::refuse(BAD_VOLUME));
    let twice = MapChange::Counters(Some(Counters::Countries(vec!["GER".into(), "GER".into()])));
    assert_eq!(app.step(AppEvent::MapChoice(MapScope::Campaign(RecordingId("r1".into())), twice)), Outcome::refuse(TWICE_CHOSEN));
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
        counters: Some(Counters::Countries(vec!["ENG".into()])),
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
fn a_tile_scope_is_kept_on_its_placement_and_read_for_that_surface_only() {
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    let id = app.arrangement().widgets.first().expect("the first page has a widget").id;
    app.step(AppEvent::MapChoice(MapScope::Tile(id), MapChange::Switch(Switch::Borders, Some(false))));
    assert_eq!(app.map_scopes(MapSurface::Widget(id)).tile.and_then(|choices| choices.switches.get(&Switch::Borders)), Some(&false));
    assert_eq!(app.map_scopes(MapSurface::Page).tile, None);
    assert_eq!(app.map_scope(MapSurface::Widget(id)), Some(MapScope::Tile(id)));
}
