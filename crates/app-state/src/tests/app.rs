use crate::settings::ThemeEvent;
use std::path::PathBuf;

use proptest::collection::vec;
use proptest::prelude::any;

use crate::notice::Restored;
use crate::app::{App, AppEffect, AppEvent, Location, Start, NOTHING_TO_EXPORT};
use crate::document::{SaveEffect, SaveEvent};
use crate::export::{ExportEffect, Exporting, Target};
use crate::frame::FramesEvent;
use crate::input::{Field, InputEvent, Key, Mods, Surface};
use crate::layout::{Change, Reads};
use crate::leaving::{Leave, Leaving, LeavingEvent};
use crate::library::{Entry, LibraryEffect, LibraryEvent};
use crate::machine::{Ignored, Machine, Outcome, Token};
use crate::pages::{PagesEvent, SaveAs};
use crate::playback::PlaybackEvent;
use crate::session::{Campaign, CampaignEffect, CampaignEvent, Role, STILL_OPENING};
use crate::settings::{PathSyntax, Settings};
use crate::update::{Found, Offer, UpdateEffect, UpdateEvent};

use super::pages::{catalogue, view};
use super::session::recording;

pub const GRID: crate::layout::GridMetrics = crate::layout::GridMetrics { row: 26.0, gap: 6.0, least: 300.0 };

pub fn start() -> App {
    let mut settings = Settings::default();
    settings.folders.recordings = Some(PathBuf::from("/recordings"));
    let (app, effects) = App::new(Start { catalogue: catalogue(), pages: Restored::Missing, settings: Restored::Read(settings), notes: Restored::Missing, updates_off: None, content_ready: true, launch: None, session: Default::default(), set_aside: Default::default(), paths: PathSyntax::Unix, grid: GRID });
    assert!(matches!(effects[..], [AppEffect::Library(LibraryEffect::List { .. })]), "{effects:?}");
    app
}

fn path(n: u32) -> PathBuf {
    PathBuf::from(format!("campaign-{n}.battleplan"))
}

fn opening(effects: &[AppEffect]) -> (Role, Token) {
    effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => Some((*role, *token)),
            _ => None,
        })
        .expect("an open request")
}

fn open(app: &mut App, n: u32) -> Role {
    let (role, token) = opening(&app.step(AppEvent::Load(path(n))).effects());
    assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(n), 2) })).applied());
    role
}

fn layout_write(effects: &[AppEffect]) -> Token {
    effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Layouts(SaveEffect::Write { token, .. }) => Some(*token),
            _ => None,
        })
        .expect("a layout write")
}

#[test]
fn f8_the_map_the_dashboard_and_a_pop_out_follow_one_clock() {
    let mut app = start();
    open(&mut app, 0);
    app.step(AppEvent::Playback(PlaybackEvent::Play));
    app.step(AppEvent::Tick(0.01));
    let playing = app.sample().unwrap();
    let held = |sample: playback_clock::Sample| (sample.branch, sample.position, sample.playing, sample.generation);
    for location in [Location::Analytics, Location::Settings(crate::app::Section::About), Location::Map] {
        app.step(AppEvent::Go(location));
        assert_eq!(app.sample().map(held), Some(held(playing)), "changing what is on screen never moves, stops or forks the clock; only the surface's own speed changes");
    }
    app.step(AppEvent::Tick(0.01));
    assert!(app.sample().unwrap().position > playing.position && app.sample().unwrap().playing);
    app.step(AppEvent::Visible(false));
    assert!(!app.sample().unwrap().playing, "with no window visible the one clock pauses, for every surface alike");
}

#[test]
fn a_settings_location_keeps_its_map_page() {
    use crate::app::{MapPage, Section};
    let layers = Location::Settings(Section::Map(MapPage::Layers));
    let written = serde_json::to_value(layers).unwrap();
    assert_eq!(written, serde_json::json!({ "Settings": { "Map": "Layers" } }));
    assert_eq!(serde_json::from_value::<Location>(written).unwrap(), layers);
    assert!(serde_json::from_value::<Location>(serde_json::json!({ "Settings": "Map" })).is_err(), "the Map section always names its page");
    assert_eq!(serde_json::from_value::<Location>(serde_json::json!({ "Settings": "Folders" })).unwrap(), Location::Settings(Section::Folders));
    assert!(serde_json::from_value::<Location>(serde_json::json!({ "Settings": { "Map": "Charts" } })).is_err(), "an unknown page is refused, never guessed");
}

#[test]
fn the_change_count_moves_with_every_applied_or_refused_event_and_not_with_a_tick_that_only_moved_the_playhead() {
    let mut app = start();
    open(&mut app, 0);
    let opened = app.changes();
    app.step(AppEvent::Tick(1.0));
    assert_eq!(app.changes(), opened, "a paused tick changes nothing");
    app.step(AppEvent::Playback(PlaybackEvent::Play));
    let playing = app.changes();
    assert!(playing > opened, "pressing play is a change");
    let before = app.sample().unwrap().position;
    app.step(AppEvent::Tick(1.0));
    assert!(app.sample().unwrap().position > before, "the playhead moved");
    assert_eq!(app.changes(), playing, "a tick that only moved the playhead is not a change: what shows the playhead is drawn from the sample");
    app.step(AppEvent::Go(Location::Analytics));
    let shown = app.changes();
    assert!(shown > playing, "going to another page is a change");
    assert_eq!(app.step(AppEvent::Go(Location::Analytics)), Outcome::Ignored(Ignored::Unchanged));
    assert_eq!(app.changes(), shown, "an ignored event changes nothing");
    assert!(app.step(AppEvent::Pages(PagesEvent::Edit)).applied());
    let before = app.changes();
    assert_eq!(app.step(AppEvent::Pages(PagesEvent::Move(crate::layout::PlacementId(999), crate::layout::Share::ZERO, 0))), Outcome::refuse(crate::pages::NO_WIDGET));
    assert!(app.changes() > before, "a refusal raises its notice, a change");
}

#[test]
fn closing_the_shown_recording_stops_playback_and_ends_its_export_configuration() {
    let mut app = start();
    let role = open(&mut app, 0);
    assert_eq!(app.playback().kind(), "paused");
    assert_eq!(app.playback().extent(), app.campaigns().shown().map(|(_, branch)| branch.extent));
    app.step(AppEvent::ExportOf(Target::Map));
    assert_eq!(app.export().kind(), "configuring");
    let closed = app.step(AppEvent::Campaign(role, CampaignEvent::Close)).effects();
    assert!(matches!(&closed[..], [AppEffect::Campaign(_, CampaignEffect::Release { .. }), AppEffect::Map(crate::map::MapSurface::Page, crate::map::MapEffect::Destroy { .. })]), "{closed:?}");
    assert_eq!((app.playback().kind(), app.export().kind()), ("closed", "idle"));
    assert_eq!(app.step(AppEvent::ExportOf(Target::Map)), Outcome::refuse(NOTHING_TO_EXPORT));
}

fn followed(app: &mut App, role: Role) -> (crate::session::Recording, Token) {
    let recording = app.campaigns().shown().map(|(recording, _)| recording.clone()).expect("a shown campaign");
    let effects = app.step(AppEvent::Campaign(role, CampaignEvent::Superseded { revision: recording.revision.clone(), hour: None })).effects();
    let [AppEffect::Campaign(asked, CampaignEffect::Follow { token, path, joins })] = &effects[..] else { panic!("a rewritten revision asks for one reopening: {effects:?}") };
    assert_eq!((*asked, path, joins), (role, &recording.path, &crate::session::Joins::new()), "the same recording, with the same chosen parents");
    (recording, *token)
}

#[test]
fn a_rewritten_recording_reopens_at_its_newest_revision_with_the_same_history_hour_and_playing_clock() {
    let mut app = start();
    let role = open(&mut app, 0);
    app.step(AppEvent::Playback(PlaybackEvent::Seek(130)));
    app.step(AppEvent::Playback(PlaybackEvent::Speed(crate::playback::Speed::DEFAULT)));
    app.step(AppEvent::Playback(PlaybackEvent::Play));
    app.step(AppEvent::Tick(0.5));
    assert_eq!(app.step(AppEvent::Campaign(role, CampaignEvent::Superseded { revision: "a revision this reader never held".into(), hour: None })), Outcome::Ignored(Ignored::Stale), "only a read of the revision the slot holds starts a reopening");
    let (held, token) = followed(&mut app, role);
    let Some(Campaign::Open { following: Some(following), branch, .. }) = app.campaigns().slot(role).map(|slot| slot.state().clone()) else { panic!("the slot keeps its campaign while the newest revision opens") };
    assert_eq!((following.token, following.hour, branch), (token, Some(130), 1), "the event carries the shown hour, which the app fills in from its one clock");
    assert_eq!(app.campaigns().slot(role).map(|slot| slot.kind()), Some("following"));
    assert!(app.campaigns().shown().is_some_and(|(recording, _)| recording.revision == held.revision), "the previous picture stays shown while the newest revision opens");
    assert_eq!(app.step(AppEvent::Campaign(role, CampaignEvent::Superseded { revision: held.revision.clone(), hour: None })), Outcome::Ignored(Ignored::Unchanged), "a second rewritten read while the reopening is under way starts no other");
    app.step(AppEvent::Tick(0.5));
    let before = app.sample().unwrap();
    assert!(before.playing && before.position > 130.5, "the clock plays on while the newest revision opens: {before:?}");
    let mut newest = held;
    newest.revision = "the newest revision".into();
    newest.branches[1].extent.last = 400;
    let effects = app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: newest })).effects();
    assert!(!effects.iter().any(|effect| matches!(effect, AppEffect::Campaign(_, CampaignEffect::Release { .. }))), "the reader is swapped by the shell, never released into an empty slot: {effects:?}");
    let after = app.sample().unwrap();
    assert_eq!((after.branch, after.position, after.playing), (before.branch, before.position, true), "the same history at the same hour, still playing");
    assert!(after.generation > before.generation, "the dashboard and the map ask again, of the newest revision");
    assert_eq!(app.playback().extent(), Some(playback_clock::Extent { first: 100, last: 400 }));
    assert_eq!(app.campaigns().shown().map(|(recording, branch)| (recording.revision.as_str(), branch.id)), Some(("the newest revision", 1)));
    assert_eq!(app.campaigns().slot(role).map(|slot| slot.kind()), Some("open"));
}

#[test]
fn analytics_updated_keeps_playhead_and_clears_transient_move_without_reopen() {
    let mut app = start();
    let role = open(&mut app, 0);
    app.step(AppEvent::Playback(PlaybackEvent::Seek(130)));
    app.step(AppEvent::Playback(PlaybackEvent::Speed(crate::playback::Speed::DEFAULT)));
    app.step(AppEvent::Playback(PlaybackEvent::Play));
    app.step(AppEvent::Tick(0.5));
    let before = app.sample().unwrap();
    let held = app.campaigns().shown().map(|(recording, _)| recording.clone()).unwrap();

    let moved_effects = app.step(AppEvent::Campaign(role, CampaignEvent::Moved(vec![held.path.clone()]))).effects();
    assert!(matches!(&moved_effects[..], [AppEffect::Campaign(_, CampaignEffect::Check { .. })]));
    assert_eq!(app.campaigns().slot(role).map(|slot| slot.kind()), Some("moving"));

    let mut refreshed = held.clone();
    refreshed.revision = "refreshed-revision".into();
    assert_eq!(
        app.step(AppEvent::Campaign(role, CampaignEvent::AnalyticsUpdated { from_revision: "wrong".into(), recording: refreshed.clone() })),
        Outcome::Ignored(Ignored::Stale)
    );
    let effects = app.step(AppEvent::Campaign(role, CampaignEvent::AnalyticsUpdated { from_revision: held.revision, recording: refreshed })).effects();
    assert!(!effects.iter().any(|effect| matches!(effect, AppEffect::Campaign(_, CampaignEffect::Release { .. } | CampaignEffect::Open { .. }))));
    let after = app.sample().unwrap();
    assert_eq!((after.branch, after.position, after.playing), (before.branch, before.position, true));
    assert_eq!(app.campaigns().shown().map(|(recording, branch)| (recording.revision.as_str(), branch.id)), Some(("refreshed-revision", 1)));
    assert_eq!(app.campaigns().slot(role).map(|slot| slot.kind()), Some("open"));
}

#[test]
fn a_reopening_that_cannot_show_the_same_history_ends_in_the_named_failure_and_releases_the_reader() {
    for newest in [None, Some(0), Some(1)] {
        let mut app = start();
        let role = open(&mut app, 0);
        app.step(AppEvent::Playback(PlaybackEvent::Seek(130)));
        let (held, token) = followed(&mut app, role);
        let reply = match newest {
            None => CampaignEvent::NotOpened { token, why: "The recording isn’t there any more.".into(), gone: true },
            Some(kept) => {
                let mut newest = held.clone();
                newest.revision = "the newest revision".into();
                newest.branches.retain(|branch| branch.id == kept);
                newest.branches[0].main = true;
                newest.branches[0].extent.last = newest.branches[0].extent.last.min(120);
                CampaignEvent::Opened { token, recording: newest }
            }
        };
        let effects = app.step(AppEvent::Campaign(role, reply)).effects();
        assert!(effects.iter().any(|effect| matches!(effect, AppEffect::Campaign(r, CampaignEffect::Release { recording }) if *r == role && *recording == held.id)), "{newest:?}: {effects:?}");
        let Some(Campaign::Failed { why, path, .. }) = app.campaigns().slot(role).map(|slot| slot.state().clone()) else { panic!("{newest:?}: not failed") };
        let expected = if newest.is_none() { "The recording isn’t there any more." } else { crate::session::NOT_IN_NEWEST };
        assert_eq!((why.as_str(), path), (expected, held.path), "{newest:?}: refused by name, never a guessed history or hour");
    }
}

#[test]
fn choosing_another_history_reopens_the_clock_and_keeps_the_hour_when_it_can() {
    let mut app = start();
    let role = open(&mut app, 0);
    app.step(AppEvent::Playback(PlaybackEvent::Seek(130)));
    let (recording, current) = app.campaigns().shown().unwrap();
    assert_eq!(app.history_destination(current), None);
    let destination = app.history_destination(recording.branch(0).unwrap());
    app.step(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(0)));
    let sample = app.sample().unwrap();
    assert_eq!(destination, Some(sample.hour()));
    assert_eq!((sample.branch, sample.hour()), (0, 0), "hour 130 is outside branch 0, so the clock starts it at its first hour");
    app.step(AppEvent::Playback(PlaybackEvent::Seek(40)));
    assert_eq!(app.step(AppEvent::Playback(PlaybackEvent::Seek(130))), Outcome::refuse(crate::playback::OUTSIDE_BRANCH));
    assert_eq!(app.sample().unwrap().hour(), 40);
}

#[test]
fn a_recording_moved_on_disk_is_repointed_from_the_library_listing() {
    let mut app = start();
    let role = open(&mut app, 0);
    let token = app.library().awaiting()[0];
    let Some(Campaign::Open { recording, .. }) = app.campaigns().slot(role).map(|slot| slot.state().clone()) else { panic!() };
    let entries = vec![Entry { id: recording.id.clone(), path: PathBuf::from("moved/campaign-0.battleplan"), name: recording.name, unread: None }];
    let effects = app.step(AppEvent::Library(LibraryEvent::Listed { token, entries })).effects();
    let [AppEffect::Campaign(r, CampaignEffect::Check { token, revision, paths })] = &effects[..] else { panic!("{effects:?}") };
    assert_eq!((*r, revision.as_str()), (role, recording.revision.as_str()), "the files are checked for the revision the reader was opened at");
    assert_eq!(paths, &[path(0), PathBuf::from("moved/campaign-0.battleplan")], "its own path first, then every other file of the campaign");
    assert_eq!(app.campaigns().slot(role).and_then(|slot| slot.path()), Some(&path(0)), "the slot keeps its file until the check says the moved one is the same revision");
    let effects = app.step(AppEvent::Campaign(role, CampaignEvent::Repointed { token: *token, to: PathBuf::from("moved/campaign-0.battleplan") })).effects();
    assert!(matches!(&effects[..], [AppEffect::Campaign(r, CampaignEffect::Repoint { path, .. })] if *r == role && path.as_path() == std::path::Path::new("moved/campaign-0.battleplan")), "{effects:?}");
}

#[test]
fn a_finished_rename_lists_the_library_again_so_an_open_campaign_follows_its_file() {
    use crate::library::{EditsEffect, EditsEvent, Finished, Job};
    let mut app = start();
    let role = open(&mut app, 0);
    let token = app.library().awaiting()[0];
    let Some(Campaign::Open { recording, .. }) = app.campaigns().slot(role).map(|slot| slot.state().clone()) else { panic!() };
    app.step(AppEvent::Library(LibraryEvent::Listed { token, entries: vec![Entry { id: recording.id.clone(), path: path(0), name: recording.name.clone(), unread: None }] }));
    let rename = Job::Rename { recording: recording.id.clone(), path: path(0), name: "Plan Z".into() };
    app.step(AppEvent::Note(crate::session::NoteEdit::Pin(recording.id.clone(), path(0), true)));
    assert!(app.notes().value().pinned(&recording.id, &path(0)));
    assert!(!app.notes().value().pinned(&recording.id, &path(1)), "another recording of the same campaign is a separate shortcut");
    let effects = app.step(AppEvent::Edits(EditsEvent::Do(rename.clone()))).effects();
    let [AppEffect::Edits(EditsEffect::Run { token, job })] = &effects[..] else { panic!("{effects:?}") };
    assert_eq!(*job, rename);
    let renamed = PathBuf::from("/recordings/Plan Z (2).battleplan");
    let effects = app.step(AppEvent::Edits(EditsEvent::Done { token: *token, result: Ok(Finished { warning: None, flags: None, renamed: Some(renamed.clone()) }) })).effects();
    assert!(app.notes().value().pinned(&recording.id, &renamed), "the pin follows the actual destination chosen on disk");
    assert!(!app.notes().value().pinned(&recording.id, &path(0)));
    assert!(matches!(&effects[..], [AppEffect::Library(LibraryEffect::List { .. })]), "the renamed file is found by listing the folder again: {effects:?}");
    let effects = app.step(AppEvent::Edits(EditsEvent::Do(Job::Flag { recording: recording.id, tag: Some("GER".into()) }))).effects();
    let [AppEffect::Edits(EditsEffect::Run { token, .. })] = &effects[..] else { panic!("{effects:?}") };
    let effects = app.step(AppEvent::Edits(EditsEvent::Done { token: *token, result: Ok(Finished { warning: None, flags: Some(Default::default()), renamed: None }) })).effects();
    assert!(effects.is_empty(), "a flag change lists nothing: {effects:?}");
}

fn revision_at(app: &mut App, at: &str, revision: &str, last: i32) -> Role {
    let (role, token) = opening(&app.step(AppEvent::Load(PathBuf::from(at))).effects());
    let mut held = recording(&PathBuf::from(at), 2);
    (held.id, held.revision) = (crate::session::RecordingId("one campaign".into()), revision.into());
    for branch in &mut held.branches {
        branch.extent = playback_clock::Extent { first: 0, last };
    }
    assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: held })).applied());
    role
}

fn listed(app: &mut App, paths: &[&str]) -> Vec<AppEffect> {
    let token = match app.library().awaiting()[..] {
        [token] => token,
        _ => {
            let effects = app.step(AppEvent::Library(LibraryEvent::Refresh)).effects();
            effects.iter().find_map(|effect| match effect {
                AppEffect::Library(LibraryEffect::List { token, .. }) => Some(*token),
                _ => None,
            }).expect("a listing")
        }
    };
    let entries = paths.iter().map(|at| Entry { id: crate::session::RecordingId("one campaign".into()), path: PathBuf::from(at), name: (*at).into(), unread: None }).collect();
    app.step(AppEvent::Library(LibraryEvent::Listed { token, entries })).effects()
}

fn checks(effects: &[AppEffect]) -> Vec<(Role, Token, Vec<PathBuf>)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Campaign(role, CampaignEffect::Check { token, paths, .. }) => Some((*role, *token, paths.clone())),
            _ => None,
        })
        .collect()
}


#[test]
fn refreshing_two_revisions_keeps_each_reader_on_its_own_file() {
    let mut app = start();
    let older = revision_at(&mut app, "/recordings/backup/one.battleplan", "old", 50);
    let newer = revision_at(&mut app, "/recordings/one.battleplan", "new", 150);
    for order in [["/recordings/backup/one.battleplan", "/recordings/one.battleplan"], ["/recordings/one.battleplan", "/recordings/backup/one.battleplan"]] {
        let effects = listed(&mut app, &order);
        let mut checks = checks(&effects);
        checks.sort();
        assert_eq!(checks.iter().map(|(role, _, paths)| (*role, paths.clone())).collect::<Vec<_>>(), vec![(older, vec![PathBuf::from("/recordings/backup/one.battleplan")]), (newer, vec![PathBuf::from("/recordings/one.battleplan")])], "each reader checks its own file and never the other's: {effects:?}");
        for (role, token, paths) in checks {
            assert_eq!(app.step(AppEvent::Campaign(role, CampaignEvent::Repointed { token, to: paths[0].clone() })), Outcome::none(), "a file still holding its revision moves nothing");
        }
    }
    assert_eq!(app.campaigns().slot(older).and_then(|slot| slot.path()), Some(&PathBuf::from("/recordings/backup/one.battleplan")));
    assert_eq!(app.campaigns().slot(newer).and_then(|slot| slot.path()), Some(&PathBuf::from("/recordings/one.battleplan")));
    let effects = listed(&mut app, &["/recordings/one.battleplan"]);
    assert!(checks(&effects).iter().all(|(role, _, paths)| *role != older || *paths == [PathBuf::from("/recordings/backup/one.battleplan")]), "the backup is gone and the only listed file is held by the other revision's reader, so it is not offered: {effects:?}");
}

#[test]
fn a_late_move_cannot_repoint_a_reused_role() {
    let mut app = start();
    let role = revision_at(&mut app, "/recordings/a.battleplan", "a", 50);
    let effects = listed(&mut app, &["/recordings/moved/a.battleplan"]);
    let [AppEffect::Campaign(_, CampaignEffect::Check { token: late, .. })] = effects[..] else { panic!("{effects:?}") };
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    let reused = revision_at(&mut app, "/recordings/b.battleplan", "b", 50);
    assert_eq!(reused, role, "the freed role is taken by the next campaign");
    let effects = listed(&mut app, &["/recordings/moved/b.battleplan"]);
    assert!(matches!(effects[..], [AppEffect::Campaign(_, CampaignEffect::Check { token, .. })] if token != late), "{effects:?}");
    assert_eq!(app.step(AppEvent::Campaign(role, CampaignEvent::Repointed { token: late, to: PathBuf::from("/recordings/moved/a.battleplan") })), Outcome::Ignored(Ignored::Stale), "the closed campaign's check is not this reader's");
    assert_eq!(app.campaigns().slot(role).map(|slot| slot.kind()), Some("moving"), "the reader's own check still waits");
    assert_eq!(app.campaigns().slot(role).and_then(|slot| slot.path()), Some(&PathBuf::from("/recordings/b.battleplan")));
}

#[test]
fn switching_revisions_rebinds_the_clock_to_the_shown_extent() {
    let mut app = start();
    let long = revision_at(&mut app, "/recordings/long.battleplan", "long", 500);
    let short = revision_at(&mut app, "/recordings/short.battleplan", "short", 100);
    app.step(AppEvent::Show(long));
    app.step(AppEvent::Playback(PlaybackEvent::Seek(400)));
    assert_eq!(app.sample().map(|sample| sample.hour()), Some(400));
    app.step(AppEvent::Show(short));
    assert_eq!(app.playback().extent(), Some(playback_clock::Extent { first: 0, last: 100 }), "the clock is bound to the shown revision's history");
    assert!(app.sample().is_some_and(|sample| sample.hour() <= 100), "{:?}", app.sample());
}

#[test]
fn a_restart_goes_through_the_close_guard_and_a_failed_install_leaves_the_app_usable() {
    let mut app = start();
    assert_eq!(app.step(AppEvent::Leave(Leave::Restart)), Outcome::refuse(crate::update::NOTHING_TO_INSTALL));
    let [AppEffect::Update(UpdateEffect::Check { token })] = app.step(AppEvent::Update(UpdateEvent::Check)).effects()[..] else { panic!() };
    app.step(AppEvent::Update(UpdateEvent::Checked { token, found: Found::Available { version: "2.0.0".into(), offer: Offer::Update } }));
    let [AppEffect::Update(UpdateEffect::Download { token })] = app.step(AppEvent::Update(UpdateEvent::Download)).effects()[..] else { panic!() };
    app.step(AppEvent::Update(UpdateEvent::Downloaded { token, blocked: None }));
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Picker));
    app.step(AppEvent::Pages(PagesEvent::Add(view("table"))));
    assert_eq!(app.step(AppEvent::Leave(Leave::Restart)), Outcome::none());
    assert_eq!(app.prompt().unwrap().title, "Restart to update without saving?");
    let [AppEffect::Update(UpdateEffect::Install { token })] = app.step(AppEvent::Leaving(LeavingEvent::Discard)).effects()[..] else { panic!() };
    app.step(AppEvent::Update(UpdateEvent::NotInstalled { token, why: "The installer did not start.".into() }));
    assert_eq!(*app.leaving(), Leaving::Staying);
    assert_eq!(app.update().kind(), "install-failed");
}

#[test]
fn save_in_the_leave_prompt_saves_the_draft_into_its_layout_and_closes_once_written() {
    let mut app = start();
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Picker));
    app.step(AppEvent::Pages(PagesEvent::Add(view("chart"))));
    app.step(AppEvent::Pages(PagesEvent::Back));
    let token = layout_write(&app.step(AppEvent::Pages(PagesEvent::Show(crate::layout::PageId("land".into())))).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    app.step(AppEvent::Leave(Leave::Close));
    assert_eq!(app.prompt().unwrap().detail, "Layout changes on Overview aren’t saved.");
    let saved = layout_write(&app.step(AppEvent::Leaving(LeavingEvent::Save)).effects());
    assert!(app.pages().unsaved().is_empty(), "the draft is saved into its current layout, with no naming panel to answer");
    assert_eq!((app.leaving().kind(), app.prompt().unwrap().title), ("finishing", "Finishing before BattlePlan closes…"));
    assert_eq!(app.step(AppEvent::LayoutsWrite(SaveEvent::Written(saved))).effects(), [AppEffect::Exit]);
}

#[test]
fn a_save_that_fails_while_leaving_is_asked_about_again_and_stay_keeps_the_app_open() {
    let mut app = start();
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
    app.step(AppEvent::Leave(Leave::Close));
    let token = layout_write(&app.step(AppEvent::Leaving(LeavingEvent::Save)).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::NotWritten(token, "The disk is full.".into())));
    assert_eq!((app.leaving().kind(), app.prompt().unwrap().detail.as_str()), ("asking", "Your pages and layouts couldn’t be saved."), "the failed write is asked about again");
    app.step(AppEvent::Leaving(LeavingEvent::Stay));
    assert_eq!(*app.leaving(), Leaving::Staying, "a close never lurks behind a failed save");
}

#[test]
fn a_narrow_window_draws_a_derived_arrangement_and_edit_layout_edits_the_saved_one_as_saved() {
    use crate::layout::Share;
    let mut app = start();
    app.step(AppEvent::Width(500));
    assert!(app.arrangement().derived, "a window too narrow for the layout shows one derived for its width");
    assert!(app.arrangement().widgets.iter().all(|w| w.cell.w == Share::WHOLE), "two halves of a 500-point page are under the least width, so they stack");
    let derived = app.arrangement();
    assert!(app.step(AppEvent::Pages(PagesEvent::Edit)).applied(), "Edit Layout opens there as on a wide window");
    let edited = app.arrangement();
    assert!(!edited.derived, "while editing, the window draws the saved layout");
    assert!(edited.widgets.iter().all(|w| app.pages().placement(w.id).is_some_and(|p| p.cell == w.cell)), "at the cells it is saved with");
    let id = app.pages().placements()[0].id;
    assert!(app.step(AppEvent::Pages(PagesEvent::Move(id, Share::new(1, 2), 0))).applied(), "a widget moves on a narrow window");
    let before = app.pages().placements().len();
    assert!(app.step(AppEvent::Pages(PagesEvent::Picker)).applied());
    let view = app.pages().catalogue().views[0].view.clone();
    assert!(app.step(AppEvent::Pages(PagesEvent::Add(view))).applied());
    app.step(AppEvent::Pages(PagesEvent::Back));
    assert!(app.step(AppEvent::Pages(PagesEvent::Done)).applied());
    assert_eq!(app.pages().placements().len(), before + 1, "and what it adds is kept");
    assert_eq!(app.pages().placement(id).map(|p| p.cell.x), Some(Share::new(1, 2)));
    assert!(app.arrangement().derived, "done, the narrow window derives its arrangement again");
    assert_eq!(app.arrangement().widgets.len(), derived.widgets.len() + 1);
    app.step(AppEvent::Width(1400));
    assert!(!app.arrangement().derived);
    assert_eq!(app.arrangement().widgets.iter().map(|w| w.cell).collect::<Vec<_>>(), app.pages().placements().iter().map(|p| p.cell).collect::<Vec<_>>(), "widened, it draws the saved layout");
}

#[test]
fn a_single_country_widget_closes_its_countries_popover_on_choose() {
    let mut app = start();
    app.step(AppEvent::Pages(PagesEvent::Show(crate::layout::PageId("land".into()))));
    let id = app.pages().placements()[0].id;
    let germany = Change::Option("country".into(), crate::layout::OptionValue::Country(Some("GER".into())));
    app.step(AppEvent::Frames(FramesEvent::Open(id, crate::frame::Popover::Countries)));
    assert_eq!(app.step(AppEvent::Frames(FramesEvent::Chosen(id, germany.clone()))), Outcome::Ignored(Ignored::NotNow), "only the app decides a choice is final");
    app.step(AppEvent::Frames(FramesEvent::Set(id, germany)));
    assert_eq!(app.frames().kind(), "resting");
    let overview = crate::layout::PageId("overview".into());
    app.step(AppEvent::Pages(PagesEvent::Show(overview)));
    let many = app.pages().placements()[0].id;
    app.step(AppEvent::Frames(FramesEvent::Open(many, crate::frame::Popover::Countries)));
    app.step(AppEvent::Frames(FramesEvent::Set(many, Change::Option("country".into(), crate::layout::OptionValue::Country(Some("ENG".into()))))));
    assert_eq!(app.frames().kind(), "open", "a widget of many countries keeps its popover open");
}

#[test]
fn a_join_choice_is_kept_in_the_campaign_notes_and_restored_on_the_next_open() {
    let mut app = start();
    let role = open(&mut app, 0);
    let effects = app.step(AppEvent::ChooseJoin { role, segment: "s1".into(), parent: Some("p1".into()) }).effects();
    assert!(effects.iter().any(|e| matches!(e, AppEffect::Notes(SaveEffect::Write { .. }))), "{effects:?}");
    let (_, token) = opening(&effects);
    app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) }));
    let joins = crate::session::Joins::from([("s1".into(), "p0".into())]);
    let launch = crate::app::Launch { recording: path(0), joins: joins.clone(), ..Default::default() };
    let (_, token) = opening(&app.step(AppEvent::Launch(Box::new(launch))).effects());
    app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) }));
    assert_eq!(app.campaigns().slot(role).unwrap().joins(), Some(&joins), "an explicit launch overrides the saved choice for this open");
    assert!(app.campaigns().shown().is_some());
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    for count in [1, 2] {
        let (second, token) = opening(&app.step(AppEvent::Load(path(1))).effects());
        let mut separate = recording(&path(1), count);
        separate.id = recording(&path(0), 2).id;
        let loaded = app.step(AppEvent::Campaign(second, CampaignEvent::Opened { token, recording: separate })).effects();
        assert!(app.campaigns().slot(second).unwrap().shown().is_some(), "a new file for the same campaign opens with its own history, even when its run IDs match: {loaded:?}");
        app.step(AppEvent::Campaign(second, CampaignEvent::Close));
    }
    let (backup, token) = opening(&app.step(AppEvent::Load(path(0))).effects());
    app.step(AppEvent::Campaign(backup, CampaignEvent::Opened { token, recording: recording(&path(0), 1) }));
    assert!(app.campaigns().slot(backup).unwrap().shown().is_some(), "an earlier copy still opens when it lacks the chosen run");
    assert!(app.notices().shown().iter().any(|notice| notice.text.contains("history choice")), "the skipped choice is explained");
    app.step(AppEvent::Campaign(backup, CampaignEvent::Close));
    let (again, token) = opening(&app.step(AppEvent::Load(path(2))).effects());
    let mut renamed = recording(&path(0), 2);
    renamed.path = path(2);
    renamed.revision = "refreshed".into();
    let reopened = app.step(AppEvent::Campaign(again, CampaignEvent::Opened { token, recording: renamed.clone() })).effects();
    assert!(reopened.iter().any(|e| matches!(e, AppEffect::Campaign(_, CampaignEffect::Open { joins, .. }) if joins.get("s1").map(String::as_str) == Some("p1"))), "{reopened:?}");
    let (_, token) = opening(&reopened);
    app.step(AppEvent::Campaign(again, CampaignEvent::Opened { token, recording: renamed.clone() }));
    let mut replacement = recording(&path(1), 2);
    replacement.path = renamed.path;
    replacement.id = renamed.id;
    let swapped = CampaignEvent::AnalyticsUpdated { from_revision: renamed.revision.clone(), recording: replacement.clone() };
    assert_eq!(app.step(AppEvent::Campaign(again, swapped)), Outcome::Ignored(Ignored::Stale), "an analytics refresh cannot move the choice to a different file");
    let following = app.step(AppEvent::Campaign(again, CampaignEvent::Superseded { revision: renamed.revision, hour: None })).effects();
    let [AppEffect::Campaign(_, CampaignEffect::Follow { token, .. })] = following[..] else { panic!("{following:?}") };
    app.step(AppEvent::Campaign(again, CampaignEvent::Opened { token, recording: replacement }));
    assert!(matches!(app.campaigns().slot(again).unwrap().state(), Campaign::Failed { .. }), "following the next save stops when the file is replaced");
    let retry = app.step(AppEvent::Campaign(again, CampaignEvent::Retry)).effects();
    assert!(retry.iter().any(|effect| matches!(effect, AppEffect::Campaign(_, CampaignEffect::Open { joins, .. }) if joins.is_empty())), "retry reads the file before restoring its choices");
}

#[test]
fn the_header_country_is_asked_again_as_the_hour_moves_and_reset_for_a_new_recording() {
    use crate::country::{Followed, HeaderEffect, HeaderEvent};
    let mut app = start();
    let role = open(&mut app, 0);
    let picked = app.step(AppEvent::Header(role, HeaderEvent::Pick { tag: "GER".into(), slot: 3 })).effects();
    let [AppEffect::Header(_, HeaderEffect::Resolve { token: asked, .. })] = picked[..] else { panic!("{picked:?}") };
    let moved = app.step(AppEvent::Playback(PlaybackEvent::Seek(120))).effects();
    assert!(!moved.iter().any(|e| matches!(e, AppEffect::Header(..))), "a pick is answered for the hour it was made at, even after the hour moves: {moved:?}");
    let confirmed = app.step(AppEvent::Header(role, HeaderEvent::Resolved { token: asked, holder: Some("GER".into()) })).effects();
    let Some(token) = confirmed.iter().find_map(|e| match e {
        AppEffect::Header(r, HeaderEffect::Resolve { token, slot: 3, hour: 120, .. }) if *r == role => Some(*token),
        _ => None,
    }) else { panic!("{confirmed:?}") };
    app.step(AppEvent::Header(role, HeaderEvent::Resolved { token, holder: Some("DDR".into()) }));
    app.step(AppEvent::Playback(PlaybackEvent::Seek(121)));
    let token = app.header(role).unwrap().awaiting()[0];
    app.step(AppEvent::Header(role, HeaderEvent::Resolved { token, holder: None }));
    assert_eq!(app.followed(role), Followed::Gone { tag: "DDR", slot: 3 });
    let live = app.map_options();
    assert_eq!((live.country.as_deref(), live.country_slot), (Some("DDR"), Some(3)), "a pinned map can still find GER in the original slot when the playhead reaches a vacancy");
    app.step(AppEvent::ExportOf(Target::Map));
    let Exporting::Configuring { job, .. } = app.export().state() else { panic!() };
    assert_eq!(*job.framed.map, live, "earlier frames of an export also follow the slot across tag changes");
    let other = open(&mut app, 1);
    app.step(AppEvent::Show(other));
    app.step(AppEvent::Playback(PlaybackEvent::Seek(100)));
    let returned = app.step(AppEvent::Show(role)).effects();
    let Some(token) = returned.iter().find_map(|effect| match effect {
        AppEffect::Header(r, HeaderEffect::Resolve { token, slot: 3, hour: 100, .. }) if *r == role => Some(*token),
        _ => None,
    }) else { panic!("returning to this role must check the hour reached in the other campaign: {returned:?}") };
    app.step(AppEvent::Header(role, HeaderEvent::Resolved { token, holder: Some("GER".into()) }));
    let Exporting::Configuring { job, .. } = app.export().state() else { panic!() };
    assert_eq!((job.framed.map.country.as_deref(), job.framed.map.country_slot), (Some("GER"), Some(3)));
    assert_eq!(app.step(AppEvent::Header(role, HeaderEvent::Reset)), Outcome::Ignored(Ignored::NotNow));
    let (_, token) = opening(&app.step(AppEvent::Campaign(role, CampaignEvent::Open(path(5)))).effects());
    app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(5), 1) }));
    assert_eq!(app.followed(role), Followed::Player, "another recording starts from its player's country");
}

#[test]
fn a_map_surface_belongs_to_the_shown_recording_and_is_made_again_through_the_machine_when_it_changes() {
    use crate::map::{MapEffect, MapEvent, MapSurface, MapView, PopOutEffect, PopOutEvent};
    let mut app = start();
    let creates = |effects: &[AppEffect], want: MapSurface| effects.iter().filter_map(|e| match e {
        AppEffect::Map(surface, MapEffect::Create { token, showing, .. }) if *surface == want => Some((*token, showing.recording.clone(), showing.branch)),
        _ => None,
    }).collect::<Vec<_>>();
    let (role, token) = opening(&app.step(AppEvent::Load(path(0))).effects());
    let opened = app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) })).effects();
    let [(first, ref shown, 1)] = creates(&opened, MapSurface::Page)[..] else { panic!("{opened:?}") };
    assert_eq!(app.map().showing().map(|s| &s.recording), Some(shown));
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: first }));
    assert!(app.step(AppEvent::PopOut(PopOutEvent::Open)).applied());
    let branch = app.step(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(0))).effects();
    assert!(!branch.iter().any(|e| matches!(e, AppEffect::Map(..))), "another branch of the same recording is followed by the sample, with no new map: {branch:?}");
    assert!(matches!(app.map().state(), MapView::Ready { showing, .. } if showing.branch == 0));
    let second = open(&mut app, 1);
    let shown = app.step(AppEvent::Show(second)).effects();
    let destroyed: Vec<_> = shown.iter().filter_map(|e| match e { AppEffect::Map(surface, MapEffect::Destroy { token }) => Some((*surface, *token)), _ => None }).collect();
    assert!(destroyed.contains(&(MapSurface::Page, first)), "the old recording's surface is destroyed: {shown:?}");
    let [(_, ref recording_now, _)] = creates(&shown, MapSurface::Page)[..] else { panic!("{shown:?}") };
    assert_eq!(Some(recording_now), app.campaigns().shown().map(|(recording, _)| &recording.id));
    let made = shown.iter().filter(|e| matches!(e, AppEffect::Map(_, MapEffect::Create { .. }))).count();
    assert_eq!(made, 1, "the pop-out holds no map of its own: one map is made for the shown recording: {shown:?}");
    assert_eq!(app.popout().kind(), "opening", "the pop-out window stays open across the change of recording");
    assert_eq!(app.step(AppEvent::Map(MapSurface::Page, MapEvent::Stopped { token: first, why: "late".into() })), Outcome::Ignored(Ignored::Stale), "the old surface's late reply is stale by its token");
    assert_eq!(app.step(AppEvent::Map(MapSurface::Page, MapEvent::Shows(None))), Outcome::Ignored(Ignored::NotNow), "only the app says what a surface shows");
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    let closed = app.step(AppEvent::Campaign(second, CampaignEvent::Close)).effects();
    assert_eq!(app.popout().kind(), "closed", "closing the shown campaign, with none left, closes the pop-out");
    assert!(closed.iter().any(|e| matches!(e, AppEffect::PopOut(PopOutEffect::Drop { .. }))), "{closed:?}");
    app.step(AppEvent::PopOut(PopOutEvent::Close));
    assert_eq!(app.step(AppEvent::PopOut(PopOutEvent::Open)), Outcome::refuse(crate::app::NOTHING_TO_POP_OUT));
}

#[test]
fn the_map_holds_the_cursor_only_while_its_page_shows_a_ready_map_and_the_window_is_up() {
    use crate::input::InputEffect;
    use crate::map::{MapEffect, MapEvent, MapSurface};
    let made = |effects: &[AppEffect]| effects.iter().find_map(|e| match e { AppEffect::Map(MapSurface::Page, MapEffect::Create { token, .. }) => Some(*token), _ => None });
    let mut app = start();
    let (role, token) = opening(&app.step(AppEvent::Load(path(0))).effects());
    let opened = app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) })).effects();
    let Some(mut map) = made(&opened) else { panic!("{opened:?}") };
    let grab = |app: &mut App| app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(0), on: true }));
    let released = |effects: Vec<AppEffect>| effects.iter().any(|e| matches!(e, AppEffect::Input(InputEffect::Grab(false))));
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Map(0))));
    assert_eq!(grab(&mut app), Outcome::Ignored(Ignored::NotNow), "a map still being made doesn't take the cursor");
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map }));
    for at in 0..3 {
        if at == 1 {
            let back = app.step(AppEvent::Go(Location::Map)).effects();
            map = made(&back).unwrap_or_else(|| panic!("{back:?}"));
            assert_eq!(grab(&mut app), Outcome::Ignored(Ignored::NotNow), "the map made again on return doesn't take the cursor before it is ready");
            app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map }));
        }
        let event = [AppEvent::Go(Location::Analytics), AppEvent::Map(MapSurface::Page, MapEvent::Stopped { token: map, why: "Lost.".into() }), AppEvent::Visible(false)][at].clone();
        assert_eq!(grab(&mut app).effects(), [AppEffect::Input(InputEffect::Grab(true))]);
        assert_eq!(app.input().grab(), Some(Surface::Map(0)));
        assert!(released(app.step(event.clone()).effects()), "{event:?} releases the cursor");
        assert!(app.input().grab().is_none());
        if at == 1 {
            let retried = app.step(AppEvent::Map(MapSurface::Page, MapEvent::Retry)).effects();
            map = made(&retried).unwrap_or_else(|| panic!("{retried:?}"));
            app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map }));
        }
    }
}

#[test]
fn the_page_map_exists_only_while_a_map_is_on_screen_and_a_map_widget_takes_the_one_map() {
    use crate::map::{MapEffect, MapEvent, MapSurface, PopOutEffect, PopOutEvent, Shows};
    let mut app = start();
    let created = |effects: &[AppEffect], want: MapSurface| effects.iter().find_map(|e| match e {
        AppEffect::Map(surface, MapEffect::Create { token, .. }) if *surface == want => Some(*token),
        _ => None,
    });
    let any_created = |effects: &[AppEffect]| effects.iter().any(|e| matches!(e, AppEffect::Map(_, MapEffect::Create { .. })));
    let destroyed = |effects: &[AppEffect], want: MapSurface| effects.iter().any(|e| matches!(e, AppEffect::Map(surface, MapEffect::Destroy { .. }) if *surface == want));
    let any_destroyed = |effects: &[AppEffect]| effects.iter().any(|e| matches!(e, AppEffect::Map(_, MapEffect::Destroy { .. })));
    app.step(AppEvent::Go(Location::Analytics));
    let role = open(&mut app, 0);
    assert_eq!((app.map().kind(), app.map_place()), ("closed", None), "a campaign shown on an analytics page makes no page map");
    let to_map = app.step(AppEvent::Go(Location::Map)).effects();
    let page = created(&to_map, MapSurface::Page).unwrap_or_else(|| panic!("going to the Map page makes its map: {to_map:?}"));
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: page }));
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Picker));
    app.step(AppEvent::Pages(PagesEvent::Add(view("map"))));
    let tile = app.pages().placements().last().unwrap().id;
    let widget = MapSurface::Widget(tile);
    let shown = app.step(AppEvent::Go(Location::Analytics)).effects();
    assert!(!any_destroyed(&shown) && !any_created(&shown), "leaving the Map page for a page with a map tile moves the one map there: {shown:?}");
    assert_eq!((app.map().kind(), app.map_place()), ("ready", Some(widget)));
    assert_eq!(app.map_shows(MapSurface::Page), Shows::Plate { at: widget });
    let stopped = app.step(AppEvent::Map(widget, MapEvent::Stopped { token: page, why: "No adapter.".into() }));
    assert!(stopped.applied());
    assert_eq!(app.map().kind(), "failed");
    let retried = app.step(AppEvent::Map(widget, MapEvent::Retry)).effects();
    let token = created(&retried, widget).expect("the tile's Try again makes the one map again");
    app.step(AppEvent::Map(widget, MapEvent::Created { token }));
    let lent = app.step(AppEvent::MapBorrowed(true)).effects();
    assert!(!any_created(&lent), "a battle window on an analytics page borrows the one map, making none: {lent:?}");
    assert_eq!(app.map_place(), Some(MapSurface::Battle));
    assert_eq!(app.map_shows(widget), Shows::Plate { at: MapSurface::Battle }, "the tile names where the map is");
    assert_eq!(app.step(AppEvent::MapBorrowed(true)), Outcome::Ignored(Ignored::Unchanged));
    let over = app.step(AppEvent::Go(Location::Settings(crate::app::Section::About))).effects();
    assert!(!any_destroyed(&over) && app.map_place() == Some(MapSurface::Battle), "Settings opens over the page, so the battle window keeps the map under it: {over:?}");
    assert!(!any_created(&app.step(AppEvent::Go(Location::Analytics)).effects()));
    let returned = app.step(AppEvent::MapBorrowed(false)).effects();
    assert!(!any_destroyed(&returned), "the map goes back to the tile when the battle window lets it go: {returned:?}");
    assert_eq!(app.map_place(), Some(widget));
    app.step(AppEvent::Pages(PagesEvent::Back));
    let removed = app.step(AppEvent::Pages(PagesEvent::Remove(tile))).effects();
    assert!(destroyed(&removed, widget), "the map is released when no window draws from it: {removed:?}");
    let popped = app.step(AppEvent::PopOut(PopOutEvent::Open)).effects();
    assert!(created(&popped, MapSurface::PopOut).is_some());
    assert!(popped.iter().any(|e| matches!(e, AppEffect::PopOut(PopOutEffect::Make { .. }))), "{popped:?}");
    assert_eq!(app.step(AppEvent::Map(MapSurface::Page, MapEvent::Close)), Outcome::Ignored(Ignored::NotNow), "the page and widget views follow what is shown");
    app.step(AppEvent::Go(Location::Map));
    let closed = app.step(AppEvent::Campaign(role, CampaignEvent::Close)).effects();
    assert!(destroyed(&closed, MapSurface::Page), "{closed:?}");
    assert_eq!(app.popout().kind(), "closed", "closing the shown campaign closes the pop-out");
}

#[test]
fn leaving_the_map_page_and_returning_finds_its_place_map_mode_and_country_as_they_were() {
    use crate::map::{Kept, MapEffect, MapEvent, MapSurface, ObservedCountry, Place, ViewerChange, ViewerOptions};
    let made = |effects: &[AppEffect]| effects.iter().find_map(|e| match e { AppEffect::Map(MapSurface::Page, MapEffect::Create { token, kept, .. }) => Some((*token, (**kept).clone())), _ => None });
    let mut app = start();
    let (role, token) = opening(&app.step(AppEvent::Load(path(0))).effects());
    let opened = app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) })).effects();
    let (map, first) = made(&opened).unwrap_or_else(|| panic!("{opened:?}"));
    assert_eq!(first, Kept::default(), "a first map starts where the viewer puts it");
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map }));
    let generation = app.map().generation();
    let place = Place { x: 1234.5, z: 678.25, height: 310.0 };
    let options = ViewerOptions { map_mode: Some("terrain".into()), map_mode_slots: vec!["terrain".into()], ..ViewerOptions::default() };
    for change in [ViewerChange::Place(place), ViewerChange::Options(options.clone()), ViewerChange::Observe(ObservedCountry { slot: 7, tag: "AAA".into(), sequence: 1 })] {
        assert!(app.step(AppEvent::Map(MapSurface::Page, MapEvent::Changed { token: map, generation, change: change.clone() })).applied(), "{change:?}");
    }
    let mut dashboard = app.clone();
    let tile = map_tiles(&mut dashboard, 1)[0];
    dashboard.step(AppEvent::Go(Location::Analytics));
    assert_eq!(dashboard.map_place(), Some(MapSurface::Widget(tile)));
    let page = dashboard.pages().shown().clone();
    let live = dashboard.map_options();
    let other = open(&mut dashboard, 1);
    for target in [Target::Map, Target::Page(page.clone()), Target::Widget(page, tile)] {
        assert!(dashboard.step(AppEvent::ExportOf(target.clone())).applied());
        let Exporting::Configuring { job, .. } = dashboard.export().state() else { panic!() };
        assert_eq!(*job.framed.map, live, "{target:?} keeps the live map mode, observing country and fog");
        assert_eq!(job.framed.place, Some(place), "{target:?} keeps the live camera");
        let mut switched = dashboard.clone();
        switched.step(AppEvent::Show(other));
        let Exporting::Configuring { job, .. } = switched.export().state() else { panic!() };
        assert_eq!(*job.framed.map, switched.map_options(), "{target:?} follows the new campaign's player under fog");
    }
    app.step(AppEvent::Go(Location::Analytics));
    let back = app.step(AppEvent::Go(Location::Map)).effects();
    let (_, kept) = made(&back).unwrap_or_else(|| panic!("{back:?}"));
    assert_eq!(kept, Kept { place: Some(place), projection_scale: None, options: Some(options.clone()) }, "the map made again is given the place and map mode it was left with");
    let given = app.map_options();
    assert_eq!(given, ViewerOptions { country: Some("AAA".into()), country_slot: Some(7), fog: true, ..options }, "and the country it was left with, which the header holds");
    let second = open(&mut app, 1);
    let shown = app.step(AppEvent::Show(second)).effects();
    assert_eq!(made(&shown).map(|(_, kept)| kept), Some(Kept::default()), "another recording's map starts afresh");
}

#[test]
fn rapid_map_option_writes_keep_each_other_and_the_header_and_map_hand_the_country_over() {
    use crate::country::{Followed, HeaderEffect, HeaderEvent};
    use crate::map::{MapEffect, MapEvent, MapSetting, MapSurface, ObservedCountry, ViewerChange, ViewerOptions};
    let mut app = start();
    let (role, token) = opening(&app.step(AppEvent::Load(path(0))).effects());
    let opened = app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) })).effects();
    let map = opened.iter().find_map(|e| match e { AppEffect::Map(MapSurface::Page, MapEffect::Create { token, .. }) => Some(*token), _ => None }).unwrap_or_else(|| panic!("{opened:?}"));
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map }));
    let generation = app.map().generation();
    let changed = |change| AppEvent::Map(MapSurface::Page, MapEvent::Changed { token: map, generation, change });
    let fog = |app: &App| app.settings().value().map.fog;
    assert_eq!(app.map_options(), ViewerOptions { fog: true, ..ViewerOptions::default() }, "a first map follows the player, with the fog of the settings");
    let picked = ViewerOptions { map_mode: Some("terrain".into()), map_mode_slots: vec!["terrain".into(), "supply".into()], ..ViewerOptions::default() };
    assert!(app.step(changed(ViewerChange::Options(picked.clone()))).applied());
    assert!(app.step(changed(ViewerChange::Toggle(MapSetting::Fog))).applied());
    assert!(!fog(&app), "the game's own fog button writes the one global fog setting");
    let header = app.step(AppEvent::Header(role, HeaderEvent::Pick { tag: "GER".into(), slot: 3 })).effects();
    let [AppEffect::Header(_, HeaderEffect::Resolve { token: asked, .. })] = header[..] else { panic!("{header:?}") };
    assert_eq!(app.map_options(), ViewerOptions { country: Some("GER".into()), country_slot: Some(3), fog: false, ..picked.clone() }, "a header pick reaches the map at once, keeping the picked mode and the flipped fog");
    app.step(AppEvent::Header(role, HeaderEvent::Resolved { token: asked, holder: Some("GER".into()) }));
    let observed = app.step(changed(ViewerChange::Observe(ObservedCountry { slot: 7, tag: "AAA".into(), sequence: 41 }))).effects();
    let Some(asked) = observed.iter().find_map(|e| match e {
        AppEffect::Header(r, HeaderEffect::Resolve { token, slot: 7, .. }) if *r == role => Some(*token),
        _ => None,
    }) else {
        panic!("a country observed on the map is asked of the header: {observed:?}")
    };
    let handed = ViewerOptions { country: Some("AAA".into()), country_slot: Some(7), fog: false, observed: Some(41), ..picked.clone() };
    assert_eq!(app.map_options(), handed, "the observe is echoed with its sequence while the header checks the country");
    app.step(AppEvent::Header(role, HeaderEvent::Resolved { token: asked, holder: Some("AAA".into()) }));
    assert_eq!(app.followed(role), Followed::Country { tag: "AAA", slot: 7 }, "the header follows the country observed on the map");
    assert!(app.step(changed(ViewerChange::Toggle(MapSetting::Fog))).applied());
    assert_eq!(app.map_options(), ViewerOptions { fog: true, ..handed }, "a second flip keeps the country, the mode and the echo");
    let camera = app.map().camera().with_overlays(true);
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera)));
    assert_eq!(app.step(changed(ViewerChange::Toggle(MapSetting::Fog))), Outcome::Ignored(Ignored::Stale), "a toggle the viewer sent before a camera change flips nothing");
    assert!(fog(&app));
    app.step(AppEvent::Header(role, HeaderEvent::Follow));
    assert_eq!(app.map_options(), ViewerOptions { fog: true, observed: Some(41), ..picked }, "a later header choice wins over the earlier observe");
}

#[test]
fn an_unreadable_document_is_named_at_start_and_its_file_is_kept_until_the_user_changes_something() {
    use crate::notice::{restored, NoticeEvent, Unreadable, Version};
    let next = <crate::layout::PagesDocument as crate::document::Document>::VERSION + 1;
    let newer = format!(r#"{{"version":{next},"document":{{"whatever":true}}}}"#);
    let pages = restored::<crate::layout::PagesDocument>(serde_json::from_str::<Version>(&newer).map_err(|e| e.to_string()), || serde_json::from_str(&newer).map_err(|e| e.to_string()));
    assert_eq!(pages, Restored::Unreadable(Unreadable::UnknownVersion(next)), "the shell tells a newer file from a damaged one by its version alone");
    let read_settings = |text: &str| restored::<Settings>(serde_json::from_str::<Version>(text).map_err(|e| e.to_string()), || serde_json::from_str(text).map_err(|e| e.to_string()));
    let broken = read_settings(r#"{"version":1,"document":{"appearance":3}}"#);
    assert!(matches!(broken, Restored::Unreadable(Unreadable::Damaged(_))), "{broken:?}");
    let mut invalid = Settings::default();
    invalid.sidebar.width = 0;
    let settings = read_settings(&serde_json::to_string(&crate::document::Stored(invalid)).unwrap());
    assert!(matches!(&settings, Restored::Unreadable(Unreadable::Damaged(why)) if why.contains("sidebar")), "the shell needs the refusal before it can save detected folders");
    let mut inconsistent = crate::session::CampaignNotes::default();
    inconsistent.sets.push(crate::session::ColourSet { id: "a".into(), name: " ".into(), entries: Vec::new() });
    let (mut app, _) = App::new(Start { catalogue: catalogue(), pages, settings, notes: Restored::Read(inconsistent), updates_off: None, content_ready: true, launch: None, session: Default::default(), set_aside: Default::default(), paths: PathSyntax::Unix, grid: GRID });
    let named: Vec<_> = app.notices().shown().iter().map(|n| n.about.clone()).collect();
    assert_eq!(named, ["settings", "pages and layouts", "campaign notes"].map(|name| crate::notice::About::Document(name.into())), "settings are read first: the pages follow its widget defaults");
    assert_eq!(app.notices().shown()[1].text, format!("Couldn’t restore your saved pages and layouts: the file is version {next}, which this BattlePlan cannot read. Defaults are in use, and the file is kept until you change something."));
    let mut writes = Vec::new();
    for event in [AppEvent::Tick(1.0), AppEvent::Tick(20.0), AppEvent::Go(Location::Analytics), AppEvent::Width(700), AppEvent::Visible(false)] {
        writes.extend(app.step(event).effects().into_iter().filter(|e| matches!(e, AppEffect::Layouts(_) | AppEffect::Settings(_) | AppEffect::Notes(_))));
    }
    assert!(writes.is_empty(), "nothing is written before the user changes something: {writes:?}");
    app.step(AppEvent::Notice(NoticeEvent::Dismiss(crate::notice::About::Document("settings".into()))));
    assert_eq!(app.notices().shown().len(), 2);
    app.step(AppEvent::Notice(NoticeEvent::Dismiss(crate::notice::About::Document("campaign notes".into()))));
    let role = open(&mut app, 0);
    let left = app.clone().step(AppEvent::Leave(Leave::Close)).effects();
    assert_eq!(left, [AppEffect::Exit], "remembering the playhead must preserve the unreadable files");
    let chosen = app.step(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(0))).effects();
    assert!(notes_written(&chosen).is_some(), "choosing a history explicitly saves the new notes");
    let token = app.notes().awaiting()[0];
    app.step(AppEvent::NotesWrite(SaveEvent::Written(token)));
    let left = app.clone().step(AppEvent::Leave(Leave::Close)).effects();
    assert!(notes_written(&left).unwrap().last.is_some(), "after a deliberate change the app remembers where it closed");
    let mut next = app.settings().value().clone();
    next.sidebar.shown = false;
    assert!(matches!(app.step(AppEvent::Settings(next)).effects()[..], [AppEffect::Settings(SaveEffect::Write { .. })]));
}

#[test]
fn a_refusal_is_shown_by_the_app_until_dismissed_or_the_next_step_in_its_area_and_a_newer_one_replaces_it() {
    use crate::notice::{About, Dismissal, NoticeEvent};
    let mut app = start();
    open(&mut app, 0);
    let playback = About::Refusal("playback".into());
    assert_eq!(app.step(AppEvent::Playback(PlaybackEvent::Seek(9000))), Outcome::refuse(crate::playback::OUTSIDE_BRANCH));
    assert!(app.step(AppEvent::ExportOf(Target::Map)).applied());
    let shown = app.notices().about(&playback).expect("the refusal waits in the notices");
    assert_eq!((shown.text.as_str(), shown.dismissal), (crate::playback::OUTSIDE_BRANCH, Dismissal::ByUserOrNext));
    assert!(app.step(AppEvent::Pages(PagesEvent::Edit)).applied());
    assert_eq!(app.step(AppEvent::Pages(PagesEvent::Move(crate::layout::PlacementId(999), crate::layout::Share::ZERO, 0))), Outcome::refuse(crate::pages::NO_WIDGET));
    app.step(AppEvent::Playback(PlaybackEvent::Seek(-5)));
    let areas: Vec<_> = app.notices().shown().iter().map(|notice| notice.about.clone()).collect();
    assert_eq!(areas, [About::Refusal("pages".into()), playback.clone()], "one notice per area, the newest last");
    app.step(AppEvent::Playback(PlaybackEvent::Seek(120)));
    assert!(app.notices().about(&playback).is_none(), "the next playback step carried out ends the playback refusal");
    assert!(app.step(AppEvent::Notice(NoticeEvent::Dismiss(About::Refusal("pages".into())))).applied());
    assert_eq!(app.notices().kind(), "clear");
    let raised = crate::notice::Notice::refusal("pages", "x");
    assert_eq!(app.step(AppEvent::Notice(NoticeEvent::Raise(raised))), Outcome::Ignored(Ignored::NotNow), "only the app raises a refusal");
}

#[test]
fn an_imported_theme_opens_as_a_draft_and_cannot_take_a_built_in_name() {
    use crate::files::{FilesEffect, FilesEvent, Job};
    use crate::settings::{Theme, ThemeEvent};
    let mut app = start();
    let [AppEffect::Files(FilesEffect::Import { token, .. })] = app.step(AppEvent::Files(FilesEvent::Start(Job::ImportTheme { from: "dusk.json".into() }))).effects()[..] else { panic!() };
    let theme = Theme { id: "dusk".into(), name: "battleplan".into(), ..crate::look::built_in_theme(crate::look::reference()) };
    app.step(AppEvent::Go(Location::Settings(crate::app::Section::Appearance)));
    app.step(AppEvent::Files(FilesEvent::Imported { token, theme }));
    assert_eq!((app.theme().kind(), app.location()), ("editing", app.back()), "an imported theme opens in the editor over the app, and Settings closes");
    assert_eq!(app.step(AppEvent::Theme(ThemeEvent::Save)), Outcome::refuse(crate::settings::built_in("battleplan")));
    assert_eq!(app.step(AppEvent::Files(FilesEvent::Start(Job::ImportTheme { from: "b.json".into() }))), Outcome::refuse(crate::app::FINISH_THEME));
}

#[test]
fn a_stored_backdrop_image_joins_the_library_becomes_the_chosen_ground_and_a_failed_store_is_named() {
    use crate::files::{failure, FilesEffect, FilesEvent, ImageUse, Job};
    use crate::settings::{Backdrop, StoredImage};
    let mut app = start();
    let job = |use_for| Job::StoreImage { from: "/pictures/sky.png".into(), use_for };
    let [AppEffect::Files(FilesEffect::Store { token, .. })] = app.step(AppEvent::Files(FilesEvent::Start(job(ImageUse::Backdrop)))).effects()[..] else { panic!() };
    app.step(AppEvent::Files(FilesEvent::NotDone { token, why: "Not an image.".into() }));
    assert_eq!(failure(&job(ImageUse::Backdrop)), "Couldn’t keep that image.");
    let [AppEffect::Files(FilesEffect::Store { token, .. })] = app.step(AppEvent::Files(FilesEvent::Retry)).effects()[..] else { panic!() };
    app.step(AppEvent::Files(FilesEvent::Stored { token, image: "img-1".into() }));
    assert_eq!(app.settings().value().backdrops, [StoredImage { name: "img-1".into(), label: "sky".into() }], "with no theme open the image is kept in the library, named by its file");
    assert!(app.notices().about(&crate::notice::About::Fact("kept image img-1".into())).is_some(), "and the user is told it wasn't used");
    let draft = crate::look::built_in_theme(crate::look::built_in("lagoon").unwrap());
    let window = draft.style.backdrop.clone();
    app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: crate::settings::Half::Light }));
    let [AppEffect::Files(FilesEffect::Store { token, .. })] = app.step(AppEvent::Files(FilesEvent::Start(job(ImageUse::MainBackdrop)))).effects()[..] else { panic!() };
    app.step(AppEvent::Files(FilesEvent::Stored { token, image: "img-2".into() }));
    let style = app.theme().draft().map(|theme| (theme.style.backdrop.clone(), theme.style.main.as_ref().map(|main| main.backdrop.clone()))).unwrap();
    assert_eq!(style, (window, Some(Backdrop::Image("img-2".into()))), "an image asked for the main view becomes its own ground and leaves the window's alone");
    assert_eq!(app.settings().value().backdrops.len(), 2);
    let [AppEffect::Files(FilesEffect::Store { token, .. })] = app.step(AppEvent::Files(FilesEvent::Start(job(ImageUse::Backdrop)))).effects()[..] else { panic!() };
    app.step(AppEvent::Files(FilesEvent::Stored { token, image: "img-2".into() }));
    assert_eq!(app.theme().draft().map(|theme| theme.style.backdrop.clone()), Some(Backdrop::Image("img-2".into())), "the image becomes the window's backdrop too");
    assert_eq!(app.settings().value().backdrops.len(), 2, "an image already in the library isn't listed twice");
}

#[test]
fn shortcuts_change_settings_and_never_fire_while_typing() {
    let mut app = start();
    let ctrl_b = InputEvent::KeyDown { code: 48, key: Key::Char('b'), mods: Mods { ctrl: true, ..Mods::default() }, repeat: false };
    let effects = app.step(AppEvent::Input(ctrl_b.clone())).effects();
    assert!(effects.iter().any(|effect| matches!(effect, AppEffect::Settings(SaveEffect::Write { document, .. }) if !document.0.sidebar.shown)), "{effects:?}");
    app.step(AppEvent::Input(InputEvent::KeyUp { code: 48 }));
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Text(Field::Other(1)))));
    let typed = app.step(AppEvent::Input(ctrl_b)).effects();
    assert!(typed.iter().all(|effect| matches!(effect, AppEffect::Input(_))), "{typed:?}");
    assert!(!app.settings().value().sidebar.shown);
}

#[test]
fn interface_scale_keys_step_through_what_the_window_fits_and_the_window_holds_a_larger_choice() {
    let mut app = start();
    let ctrl = Mods { ctrl: true, ..Mods::default() };
    let press = |app: &mut App, code: u32, key: Key| {
        app.step(AppEvent::Input(InputEvent::KeyDown { code, key, mods: ctrl, repeat: false }));
        app.step(AppEvent::Input(InputEvent::KeyUp { code }));
        (app.settings().value().map.interface_scale, app.interface_scale())
    };
    let choose = |app: &mut App, scale: u16| {
        let mut chosen = app.settings().value().clone();
        chosen.map.interface_scale = scale;
        app.step(AppEvent::Settings(chosen));
    };
    app.step(AppEvent::Room([1280, 800]));
    assert_eq!(press(&mut app, 13, Key::Char('+')), (110, 110));
    assert_eq!(press(&mut app, 13, Key::Char('+')), (125, 125));
    assert_eq!(press(&mut app, 13, Key::NumPlus), (125, 125), "150% would leave 853 × 533 points, below the smallest layout, so it is not offered");
    assert_eq!(press(&mut app, 12, Key::Char('-')), (110, 110));
    assert_eq!(press(&mut app, 11, Key::Char('0')), (100, 100));
    assert_eq!(press(&mut app, 12, Key::Char('-')), (90, 90));
    for _ in 0..4 {
        press(&mut app, 12, Key::Char('-'));
    }
    assert_eq!(press(&mut app, 12, Key::NumMinus), (50, 50), "every step below 100% fits, down to the range's floor");
    assert_eq!(press(&mut app, 11, Key::Char('0')), (100, 100));
    choose(&mut app, 115);
    assert_eq!(app.interface_scale(), 115, "a saved percent between steps applies as it is");
    assert_eq!(press(&mut app, 13, Key::Char('+')), (125, 125), "and the keys go on from it to the next step");
    choose(&mut app, 115);
    assert_eq!(press(&mut app, 12, Key::Char('-')), (110, 110));
    choose(&mut app, 300);
    assert_eq!(app.interface_scale(), 125, "a choice larger than the window fits is held at the largest step that fits");
    app.step(AppEvent::Room([1920, 1080]));
    assert_eq!(app.interface_scale(), 175, "a larger window holds it less");
    app.step(AppEvent::Room([3840, 2160]));
    assert_eq!(app.interface_scale(), 300, "and it returns when the window can hold it");
    assert_eq!(press(&mut app, 12, Key::NumMinus), (250, 250));
}

#[test]
fn choosing_a_recordings_folder_reads_it_and_a_channel_change_checks_again() {
    let mut app = start();
    let mut next = app.settings().value().clone();
    next.folders.recordings = Some(PathBuf::from("/elsewhere"));
    next.channel = crate::settings::Channel::Nightly;
    let stepped = app.step(AppEvent::Settings(next)).effects();
    let effects = checked(&mut app, stepped);
    assert!(effects.iter().any(|e| matches!(e, AppEffect::Library(LibraryEffect::List { folder, .. }) if folder.as_path() == std::path::Path::new("/elsewhere"))), "{effects:?}");
    assert!(effects.iter().any(|e| matches!(e, AppEffect::Update(UpdateEffect::Check { .. }))), "{effects:?}");
}

#[test]
fn flow_18_a_widget_cannot_read_a_campaign_that_is_still_opening() {
    let mut app = start();
    open(&mut app, 0);
    let (second, _) = opening(&app.step(AppEvent::Load(path(1))).effects());
    let id = app.pages().placements()[0].id;
    assert_eq!(app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Reads(Reads::Role(second))))), Outcome::refuse(STILL_OPENING));
    assert_eq!(app.step(AppEvent::Playback(PlaybackEvent::Close)), Outcome::Ignored(Ignored::NotNow), "the shell cannot drive playback past the session");
}

#[test]
fn closing_with_only_an_export_running_cancels_it_and_exits() {
    let mut app = start();
    open(&mut app, 0);
    app.step(AppEvent::ExportOf(Target::Map));
    app.step(AppEvent::Export(crate::export::ExportEvent::Destination("/videos/out.mp4".into())));
    let [AppEffect::Export(ExportEffect::Start { token, .. })] = app.step(AppEvent::Export(crate::export::ExportEvent::Start)).effects()[..] else { panic!() };
    let leave = app.step(AppEvent::Leave(Leave::Close)).effects();
    for effect in leave {
        if let AppEffect::Notes(SaveEffect::Write { token, .. }) = effect {
            app.step(AppEvent::NotesWrite(SaveEvent::Written(token)));
        }
    }
    assert_eq!(app.prompt().unwrap().title, "Cancel video export and close?");
    assert_eq!(app.step(AppEvent::Leaving(LeavingEvent::Discard)).effects(), [AppEffect::Export(ExportEffect::Cancel { token }), AppEffect::Exit]);
    assert!(matches!(app.export().state(), Exporting::Cancelled { .. }));
}

pub fn event(app: &App, choice: u8, pick: u32) -> AppEvent {
    let role = Role((pick % 3) as u16);
    let awaited = |tokens: Vec<Token>| crate::check::token(&tokens, pick);
    let slot_token = app.campaigns().slot(role).map_or(Vec::new(), Machine::awaiting);
    let placement = app.pages().placements().get(pick as usize % 3).map_or(crate::layout::PlacementId(9), |p| p.id);
    match choice % 20 {
        0 | 1 => AppEvent::Load(path(pick % 3)),
        2 => match pick % 6 {
            0 => AppEvent::Show(role),
            1 => AppEvent::Go([Location::Map, Location::Analytics, Location::Settings(crate::app::Section::Folders)][pick as usize / 6 % 3]),
            2 => AppEvent::MapBorrowed(pick / 6 % 2 == 0),
            3 => AppEvent::PopOut([crate::map::PopOutEvent::Open, crate::map::PopOutEvent::Close, crate::map::PopOutEvent::NextMonitor, crate::map::PopOutEvent::Retry][pick as usize / 6 % 4].clone()),
            4 => {
                let token = awaited(app.popout().awaiting());
                AppEvent::PopOut([crate::map::PopOutEvent::Made { token }, crate::map::PopOutEvent::Lost { token, why: "Gone.".into() }, crate::map::PopOutEvent::NotMade { token, why: "No window.".into() }][pick as usize / 6 % 3].clone())
            }
            _ => AppEvent::MapHere(placement),
        },
        3 => AppEvent::Campaign(role, CampaignEvent::Opened { token: awaited(slot_token), recording: recording(&path(pick % 3), pick % 3) }),
        4 => AppEvent::Campaign(role, [CampaignEvent::Close, CampaignEvent::Retry, CampaignEvent::ChooseBranch(u64::from(pick % 2))][pick as usize / 3 % 3].clone()),
        5 => AppEvent::Playback([PlaybackEvent::Play, PlaybackEvent::Seek((pick % 200) as i32), PlaybackEvent::ScrubBegin(40.0)][pick as usize % 3]),
        6 | 7 => AppEvent::Tick([0.016, 0.5, 30.0][pick as usize % 3]),
        8 => AppEvent::Pages([PagesEvent::Add(view("map")), PagesEvent::Edit, PagesEvent::Done, PagesEvent::Picker, PagesEvent::Add(view("bars")), PagesEvent::Back, PagesEvent::Save(SaveAs::Update), PagesEvent::Remove(placement)][pick as usize % 8].clone()),
        9 => AppEvent::LayoutsWrite(if pick % 2 == 0 { SaveEvent::Written(awaited(app.layouts().awaiting())) } else { SaveEvent::NotWritten(awaited(app.layouts().awaiting()), "full".into()) }),
        10 => AppEvent::Frames(FramesEvent::Set(placement, [Change::Zoom(150), Change::Reads(Reads::Role(role)), Change::Title(Some("T".into()))][pick as usize / 3 % 3].clone())),
        11 => AppEvent::ResetWidget(placement),
        12 => AppEvent::ExportOf(Target::Map),
        13 => AppEvent::Export([crate::export::ExportEvent::Start, crate::export::ExportEvent::Cancel, crate::export::ExportEvent::Dismiss, crate::export::ExportEvent::Destination("/videos/out.mp4".into())][pick as usize % 4].clone()),
        14 => AppEvent::Leave(if pick % 2 == 0 { Leave::Close } else { Leave::Restart }),
        15 => AppEvent::Leaving([LeavingEvent::Stay, LeavingEvent::Discard, LeavingEvent::Save][pick as usize % 3].clone()),
        16 => AppEvent::SettingsWrite(SaveEvent::Written(awaited(app.settings().awaiting()))),
        17 => AppEvent::Input(InputEvent::KeyDown { code: 48, key: Key::Char('b'), mods: Mods { ctrl: true, ..Mods::default() }, repeat: false }),
        18 => AppEvent::Input(InputEvent::KeyUp { code: 48 }),
        _ => AppEvent::Library(LibraryEvent::Listed { token: awaited(app.library().awaiting()), entries: Vec::new() }),
    }
}

#[test]
fn the_app_keeps_playback_on_the_shown_branch_and_its_machines_apart_over_any_sequence() {
    crate::check::run(256, 0xa995_7a7e, vec((any::<u8>(), any::<u32>()), 0..64), |ops| {
            let mut app = start();
            for (choice, pick) in ops {
                let next = event(&app, choice, pick);
                let before = app.clone();
                let outcome = app.step(next.clone());
                match &outcome {
                    Outcome::Applied(_) => {}
                    Outcome::Refused(refusal) => {
                        let about = crate::notice::About::Refusal(next.area().into());
                        assert_eq!(app.notices().shown().last().map(|notice| (&notice.about, &notice.text)), Some((&about, &refusal.0)), "the refused {next:?} is not the newest notice");
                        assert_eq!(app.without_notices(), before.without_notices(), "the refused {next:?} changed more than the notices");
                    }
                    Outcome::Ignored(_) => assert_eq!(app, before, "the ignored {next:?} changed the app"),
                }
                if app.leaving().kind() == "going" {
                    break;
                }
                assert_eq!(app.playback().extent(), app.compare().map(|compare| compare.axis()), "the clock spans the shown campaign and the campaigns its page reads, after {next:?}");
                if let (Some(axis), Some((_, branch))) = (app.playback().extent(), app.campaigns().shown()) {
                    assert!(axis.first <= branch.extent.first && branch.extent.last <= axis.last, "the clock holds every hour of the shown campaign, after {next:?}");
                }
                if let Exporting::Configuring { job, .. } = app.export().state() {
                    assert!(app.campaigns().roles().any(|(_, slot)| slot.shown().is_some_and(|(r, _)| r.id == job.recording)), "after {next:?}");
                }
                let place = app.map_place();
                if let Some(crate::map::MapSurface::Widget(id)) = place {
                    assert!(app.location() == Location::Analytics && app.pages().placement(id).is_some(), "a map widget view outlived its widget after {next:?}");
                }
                let in_app = matches!(app.location(), Location::Map | Location::Analytics);
                let page = app.location() == Location::Map && !app.popout().open() && !(in_app && app.map_borrowed());
                assert_eq!(place == Some(crate::map::MapSurface::Page), app.campaigns().shown().is_some() && page, "the page has the map only while it is on screen and nothing else holds it, after {next:?}");
                assert_eq!(!app.map().closed(), app.campaigns().shown().is_some() && (place.is_some() || app.popout().opening()), "the one map exists only while a place for it is on screen, after {next:?}");
                assert!(!app.popout().open() || place == Some(crate::map::MapSurface::PopOut), "an open pop-out has the map, after {next:?}");
                let places = app.pages().placements().iter().map(|p| crate::map::MapSurface::Widget(p.id)).chain([crate::map::MapSurface::Page, crate::map::MapSurface::Battle, crate::map::MapSurface::PopOut]);
                assert!(places.filter(|surface| app.map_shows(*surface) == crate::map::Shows::Live).count() <= 1, "one place plays the map at a time, after {next:?}");
                if let Some((recording, branch)) = app.campaigns().shown() {
                    let shows = Some(app.map()).filter(|map| !map.closed()).and_then(|map| map.showing()).map(|showing| (&showing.recording, showing.branch));
                    assert!(shows.is_none_or(|shows| shows == (&recording.id, branch.id)), "the map shows {shows:?}, not the shown campaign, after {next:?}");
                }
                if let Some(id) = app.frames().about() {
                    assert!(app.pages().placement(id).is_some(), "a frame state names a placement that is gone after {next:?}");
                }
            }
            Ok(())
        });
}

const FOLDERS: [&str; 10] = [r"C:\Games\Hearts", "C:/Games", r"\\server\share\games", "/home/player/games", "games", r"C:games", r"\Games", r"\\server", "", "//server/share"];

pub fn started(paths: PathSyntax, folders: crate::settings::Folders) -> (App, Vec<AppEffect>) {
    let mut settings = Settings::default();
    settings.folders = folders;
    App::new(Start { catalogue: catalogue(), pages: Restored::Missing, settings: Restored::Read(settings), notes: Restored::Missing, updates_off: None, content_ready: true, launch: None, session: Default::default(), set_aside: Default::default(), paths, grid: GRID })
}

pub fn checked(app: &mut App, effects: Vec<AppEffect>) -> Vec<AppEffect> {
    let mut out = Vec::new();
    for effect in effects {
        match effect {
            AppEffect::CheckFolders { token, .. } => out.extend(app.step(AppEvent::FoldersChecked { token, refused: None }).effects()),
            effect => out.push(effect),
        }
    }
    out
}

fn folder_check(effects: &[AppEffect]) -> Option<(Token, crate::settings::Folders)> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::CheckFolders { token, folders } => Some((*token, folders.clone())),
        _ => None,
    })
}

#[test]
fn opening_a_replay_waits_for_the_detected_game_folders_before_creating_the_map() {
    let mut app = start();
    let mut detected = app.settings().value().clone();
    detected.folders.game = Some(PathBuf::from("/games/hearts"));
    detected.folders.user = Some(PathBuf::from("/games/profile"));
    let pending = app.step(AppEvent::Settings(detected)).effects();
    open(&mut app, 0);
    assert!(app.map().closed(), "the recording opened before its folders were checked");
    let effects = checked(&mut app, pending);
    assert!(effects.iter().any(|effect| matches!(effect, AppEffect::Map(_, crate::map::MapEffect::Create { .. }))));
}

#[test]
fn a_folder_setting_is_taken_only_after_its_check_and_a_refused_one_is_named_and_not_saved() {
    use crate::map::{MapEffect, MapEvent, MapSurface};
    use crate::settings::Folders;
    let (mut app, _) = started(PathSyntax::Unix, Folders::default());
    let (role, token) = opening(&app.step(AppEvent::Load(path(0))).effects());
    let opened = app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) })).effects();
    let create = |effects: &[AppEffect]| effects.iter().find_map(|effect| match effect {
        AppEffect::Map(MapSurface::Page, MapEffect::Create { token, .. }) => Some(*token),
        _ => None,
    });
    let token = create(&opened).expect("opening the map");
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::NotCreated { token, why: "Game folder unavailable".into() }));
    let mut next = app.settings().value().clone();
    next.folders.user = Some(PathBuf::from("/data/parent"));
    let effects = app.step(AppEvent::Settings(next.clone())).effects();
    let Some((refused, asked)) = folder_check(&effects) else { panic!("a changed folder is checked: {effects:?}") };
    assert_eq!(asked.user, Some(PathBuf::from("/data/parent")));
    assert!(app.settings().value().folders.user.is_none() && app.settings().awaiting().is_empty(), "nothing is taken or written before the check answers");
    next.folders.user = None;
    next.folders.game = Some(PathBuf::from("/games/hearts"));
    let effects = app.step(AppEvent::Settings(next)).effects();
    let Some((token, asked)) = folder_check(&effects) else { panic!("{effects:?}") };
    assert_eq!(asked, Folders { game: Some(PathBuf::from("/games/hearts")), user: Some(PathBuf::from("/data/parent")), recordings: None }, "a second change, made from what is saved, is asked on top of the first");
    assert_eq!(app.step(AppEvent::FoldersChecked { token: refused, refused: None }), Outcome::Ignored(Ignored::Stale), "the answer to a superseded request is not taken");
    let why = "BattlePlan keeps its data folder outside the game install: /games/hearts is inside one of them.";
    assert_eq!(app.step(AppEvent::FoldersChecked { token, refused: Some(why.into()) }), Outcome::none());
    assert_eq!(app.settings().value().folders, Folders::default(), "a refused folder is not saved");
    assert!(app.notices().shown().iter().any(|notice| notice.text == why), "it is refused by name");
    let mut next = app.settings().value().clone();
    next.folders.recordings = Some(PathBuf::from("/recordings"));
    let stepped = app.step(AppEvent::Settings(next)).effects();
    let effects = checked(&mut app, stepped);
    assert_eq!(app.settings().value().folders.recordings, Some(PathBuf::from("/recordings")));
    assert!(!app.notices().shown().iter().any(|notice| notice.text == why), "a successful folder check clears the last refusal");
    assert!(effects.iter().any(|effect| matches!(effect, AppEffect::Settings(SaveEffect::Write { .. }))) && effects.iter().any(|effect| matches!(effect, AppEffect::Library(LibraryEffect::List { .. }))), "an accepted folder is saved and used: {effects:?}");
    assert_eq!(app.map().kind(), "failed");
    let mut next = app.settings().value().clone();
    next.folders.game = Some("/games/hearts".into());
    next.folders.user = Some("/docs/hearts".into());
    let stepped = app.step(AppEvent::Settings(next)).effects();
    assert!(create(&checked(&mut app, stepped)).is_some(), "the corrected paths reopen the failed map");
}

#[test]
fn a_saved_folder_set_aside_at_start_is_named_unused_and_kept() {
    use crate::settings::Folders;
    let saved = Folders { game: Some(PathBuf::from("/games/hearts")), user: None, recordings: Some(PathBuf::from("/home")) };
    let mut settings = Settings::default();
    settings.folders = saved.clone();
    let set_aside = Folders { recordings: saved.recordings.clone(), ..Folders::default() };
    let (mut app, effects) = App::new(Start { catalogue: catalogue(), pages: Restored::Missing, settings: Restored::Read(settings), notes: Restored::Missing, updates_off: None, content_ready: true, launch: None, session: Folders::default(), set_aside, paths: PathSyntax::Unix, grid: GRID });
    assert!(effects.is_empty(), "nothing is read from the set-aside folder: {effects:?}");
    assert_eq!(app.in_use(), Folders { recordings: None, ..saved.clone() });
    assert_eq!(app.folders().recordings, None);
    assert!(app.notices().shown().iter().any(|notice| notice.text.contains(crate::app::SET_ASIDE) && notice.text.contains("recordings folder /home")), "{:?}", app.notices().shown());
    let game_keys = crate::keys::GameKeys { modes: [(1, "Spectator".to_owned())].into(), ..Default::default() };
    assert!(app.step(AppEvent::GameKeys(game_keys)).applied());
    assert!(app.notices().shown().iter().any(|notice| notice.text.contains(crate::app::SET_ASIDE)), "the game's keys arriving is not a settings change, so the notice stays: {:?}", app.notices().shown());
    let mut next = app.settings().value().clone();
    next.typography.size = 18;
    let written = app.step(AppEvent::Settings(next)).effects();
    assert!(written.iter().any(|effect| matches!(effect, AppEffect::Settings(SaveEffect::Write { document, .. }) if document.0.folders == saved)), "another change writes the saved folder as it was: {written:?}");
    let mut next = app.settings().value().clone();
    next.folders.recordings = Some(PathBuf::from("/recordings"));
    let stepped = app.step(AppEvent::Settings(next)).effects();
    checked(&mut app, stepped);
    assert_eq!(app.folders().recordings, Some(PathBuf::from("/recordings")), "a folder chosen again is used once its check passes");
}

#[test]
fn a_folder_given_for_the_session_is_used_and_never_saved() {
    use crate::settings::Folders;
    let saved = Folders { game: Some(PathBuf::from("/saved/game")), user: None, recordings: Some(PathBuf::from("/saved/recordings")) };
    let session = Folders { game: None, user: Some(PathBuf::from("/session/user")), recordings: Some(PathBuf::from("/session/recordings")) };
    let mut settings = Settings::default();
    settings.folders = saved.clone();
    let (mut app, effects) = App::new(Start { catalogue: catalogue(), pages: Restored::Missing, settings: Restored::Read(settings), notes: Restored::Missing, updates_off: None, content_ready: true, launch: None, session: session.clone(), set_aside: Default::default(), paths: PathSyntax::Unix, grid: GRID });
    assert!(matches!(&effects[..], [AppEffect::Library(LibraryEffect::List { folder, .. })] if folder.as_path() == std::path::Path::new("/session/recordings")), "the session's folder is the one read: {effects:?}");
    assert_eq!(app.folders(), Folders { game: saved.game.clone(), user: session.user.clone(), recordings: session.recordings.clone() });
    assert_eq!(app.settings().value().folders, saved, "the saved folders are the document's own");
    let mut next = app.settings().value().clone();
    next.typography.size = 18;
    next.folders.recordings = Some(PathBuf::from("/chosen/recordings"));
    let stepped = app.step(AppEvent::Settings(next)).effects();
    if let Some(token) = app.settings().awaiting().first() {
        app.step(AppEvent::SettingsWrite(SaveEvent::Written(*token)));
    }
    let effects = checked(&mut app, stepped);
    let written: Vec<_> = effects.iter().filter_map(|effect| match effect { AppEffect::Settings(SaveEffect::Write { document, .. }) => Some(document.0.folders.clone()), _ => None }).collect();
    assert_eq!(written.last(), Some(&Folders { game: saved.game.clone(), user: None, recordings: Some(PathBuf::from("/chosen/recordings")) }), "what is written is what the user chose, never the session's folders");
    assert!(written.iter().all(|folders| folders.user.is_none() && folders.game == saved.game), "{written:?}");
    assert!(!effects.iter().any(|effect| matches!(effect, AppEffect::Library(_))), "the session's folder still stands, so the library is not read again: {effects:?}");
    assert_eq!(app.folders().recordings, session.recordings);
    assert_eq!(app.snapshot().settings.session, (&session).into());
    let (app, effects) = App::new(Start { catalogue: catalogue(), pages: Restored::Missing, settings: Restored::Missing, notes: Restored::Missing, updates_off: None, content_ready: true, launch: None, session: Folders { game: None, user: None, recordings: Some(PathBuf::from("recordings")) }, set_aside: Default::default(), paths: PathSyntax::Unix, grid: GRID });
    assert!(effects.is_empty(), "a session folder that is not a full path here is never read: {effects:?}");
    assert_eq!(app.folders(), Folders::default());
    assert!(app.notices().about(&crate::notice::About::Refusal("settings".into())).is_some());
}

#[test]
fn a_shared_folder_changed_by_the_recorder_lists_the_library_again_and_session_folders_stay_unsaved() {
    use crate::settings::Folders;
    let mut app = start();
    let shared = Folders { game: Some(PathBuf::from("/ignored/game")), user: Some(PathBuf::from("/shared/user")), recordings: Some(PathBuf::from("/shared/recordings")) };
    let effects = app.step(AppEvent::FoldersShared(shared)).effects();
    assert!(effects.iter().any(|e| matches!(e, AppEffect::Library(LibraryEffect::List { folder, .. }) if folder.as_path() == std::path::Path::new("/shared/recordings"))), "{effects:?}");
    let folders = &app.settings().value().folders;
    assert_eq!((folders.user.as_deref(), folders.recordings.as_deref()), (Some(std::path::Path::new("/shared/user")), Some(std::path::Path::new("/shared/recordings"))));
    assert_eq!(folders.game, None, "only the two shared folders follow the store");
    let session = Folders { game: None, user: None, recordings: Some(PathBuf::from("/session/recordings")) };
    let (mut app, _) = App::new(Start { catalogue: catalogue(), pages: Restored::Missing, settings: Restored::Missing, notes: Restored::Missing, updates_off: None, content_ready: true, launch: None, session: session.clone(), set_aside: Default::default(), paths: PathSyntax::Unix, grid: GRID });
    let effects = app.step(AppEvent::FoldersShared(Folders { recordings: Some(PathBuf::from("/shared/recordings")), ..Folders::default() })).effects();
    assert!(!effects.iter().any(|effect| matches!(effect, AppEffect::Library(_))), "the session's folder still stands: {effects:?}");
    assert_eq!(app.folders().recordings, session.recordings);
}

#[test]
fn a_full_path_is_judged_by_the_hosts_own_syntax() {
    let full = |syntax: PathSyntax| FOLDERS.iter().filter(|text| syntax.full(std::path::Path::new(text))).copied().collect::<Vec<_>>();
    assert_eq!(full(PathSyntax::Windows), [r"C:\Games\Hearts", "C:/Games", r"\\server\share\games", "//server/share"]);
    assert_eq!(full(PathSyntax::Unix), ["/home/player/games", "//server/share"]);
}

#[test]
fn a_folder_that_is_not_a_full_path_here_is_refused_by_name_before_it_is_stored_or_read() {
    use crate::settings::{not_full, Folders};
    let windows = PathBuf::from(r"C:\Recordings");
    let (mut app, effects) = started(PathSyntax::Unix, Folders { game: Some(PathBuf::from(r"D:\Steam\Hearts")), user: Some(PathBuf::from("/home/player/paradox")), recordings: Some(windows.clone()) });
    assert!(effects.is_empty(), "a folder that is not a full path here is never handed to an effect: {effects:?}");
    assert_eq!(app.settings().value().folders, Folders { game: None, user: Some(PathBuf::from("/home/player/paradox")), recordings: None });
    let named = app.notices().about(&crate::notice::About::Refusal("settings".into())).map(|notice| notice.text.clone());
    assert_eq!(named, Some(format!("{} {}", not_full("game folder", std::path::Path::new(r"D:\Steam\Hearts")), not_full("recordings folder", &windows))));
    let mut next = app.settings().value().clone();
    next.folders.recordings = Some(windows.clone());
    let before = app.settings().clone();
    assert_eq!(app.step(AppEvent::Settings(next)), Outcome::refuse(not_full("recordings folder", &windows)));
    assert_eq!(*app.settings(), before);
    let (mut app, _) = started(PathSyntax::Windows, Folders::default());
    let mut next = app.settings().value().clone();
    next.folders.recordings = Some(windows.clone());
    let stepped = app.step(AppEvent::Settings(next)).effects();
    let effects = checked(&mut app, stepped);
    assert!(effects.iter().any(|e| matches!(e, AppEffect::Library(LibraryEffect::List { folder, .. }) if *folder == windows)), "{effects:?}");
}

#[test]
fn no_folder_that_is_not_a_full_path_here_is_ever_stored_or_listed_under_either_syntax() {
    use crate::settings::Folders;
    let folder = |pick: u32| Some(PathBuf::from(FOLDERS[pick as usize % FOLDERS.len()])).filter(|_| pick % 11 != 0);
    for (paths, seed) in [(PathSyntax::Windows, 0xf01d_0001), (PathSyntax::Unix, 0xf01d_0002)] {
        crate::check::run(256, seed, vec(any::<u32>(), 1..24), |picks| {
            let (mut app, mut effects) = started(paths, Folders { game: folder(picks[0]), user: folder(picks[0] / 7), recordings: folder(picks[0] / 49) });
            for pick in &picks[1..] {
                let mut next = app.settings().value().clone();
                match pick % 3 {
                    0 => next.folders.game = folder(pick / 3),
                    1 => next.folders.user = folder(pick / 3),
                    _ => next.folders.recordings = folder(pick / 3),
                }
                let stepped = app.step(AppEvent::Settings(next)).effects();
                effects.extend(checked(&mut app, stepped));
                if let Some(token) = app.settings().awaiting().first() {
                    app.step(AppEvent::SettingsWrite(SaveEvent::Written(*token)));
                }
            }
            for (what, path) in app.settings().value().folders.named() {
                assert!(path.is_none_or(|path| paths.full(path)), "the {what} {path:?} was stored under {paths:?}");
            }
            for effect in &effects {
                if let AppEffect::Library(LibraryEffect::List { folder, .. }) = effect {
                    assert!(paths.full(folder), "{folder:?} was listed under {paths:?}");
                }
                if let AppEffect::Settings(SaveEffect::Write { document, .. }) = effect {
                    assert!(document.0.folders.check(paths).is_ok(), "{:?} was written under {paths:?}", document.0.folders);
                }
            }
            Ok(())
        });
    }
}

fn writes(effects: &[AppEffect]) -> Vec<Token> {
    effects.iter().filter_map(|e| match e {
        AppEffect::Layouts(SaveEffect::Write { token, .. }) => Some(*token),
        _ => None,
    }).collect()
}

#[test]
fn failed_layout_retry_writes_the_current_draft() {
    let mut app = start();
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
    let first = layout_write(&app.step(AppEvent::Pages(PagesEvent::Done)).effects());
    assert_eq!(app.pages().kind(), "viewing", "the save is in the document at once");
    app.step(AppEvent::LayoutsWrite(SaveEvent::NotWritten(first, "The disk is full.".into())));
    let snapshot = app.snapshot();
    assert_eq!((snapshot.writes.layouts.state, snapshot.writes.layouts.why.as_deref()), ("failed", Some("The disk is full.")), "not saved is the layouts write's failure");
    let again = app.step(AppEvent::LayoutsWrite(SaveEvent::Retry)).effects();
    let [AppEffect::Layouts(SaveEffect::Write { ref document, .. })] = again[..] else { panic!("{again:?}") };
    assert_eq!(&document.0, app.pages().document(), "a retry writes the current document");
}

#[test]
fn undo_cannot_overwrite_another_page() {
    let mut app = start();
    let id = app.pages().placements()[0].id;
    let token = layout_write(&app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Zoom(150)))).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    let token = layout_write(&app.step(AppEvent::ResetWidget(id)).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    assert_eq!(app.frames().kind(), "undoable");
    let land = crate::layout::PageId("land".into());
    if let Some(token) = writes(&app.step(AppEvent::Pages(PagesEvent::Show(land))).effects()).first() {
        app.step(AppEvent::LayoutsWrite(SaveEvent::Written(*token)));
    }
    assert_eq!(app.pages().placements()[0].id, id, "Land has a widget with the same id");
    let before = app.pages().placements()[0].clone();
    assert_eq!(app.frames().kind(), "resting", "leaving the page ends its undo");
    assert_eq!(app.step(AppEvent::Frames(FramesEvent::Undo)), Outcome::Ignored(Ignored::NotNow));
    assert_eq!(app.pages().placements()[0], before, "Land's widget keeps its own settings");
    assert_eq!(app.layouts().kind(), "saved", "and nothing is queued for disk");
}

#[test]
fn closing_a_campaign_invalidates_its_header_request() {
    use crate::country::{Followed, HeaderEffect, HeaderEvent};
    let mut app = start();
    let role = open(&mut app, 0);
    let picked = app.step(AppEvent::Header(role, HeaderEvent::Pick { tag: "GER".into(), slot: 3 })).effects();
    let [AppEffect::Header(_, HeaderEffect::Resolve { token, .. })] = picked[..] else { panic!("{picked:?}") };
    app.step(AppEvent::Playback(PlaybackEvent::Seek(120)));
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    assert_eq!(app.step(AppEvent::Header(role, HeaderEvent::Resolved { token, holder: None })), Outcome::Ignored(Ignored::Stale), "the closed recording's answer is stale");
    assert_eq!(app.followed(role), Followed::Player);
    let again = open(&mut app, 1);
    assert_eq!(again, role, "the role is reused for the next recording");
    assert_eq!(app.followed(role), Followed::Player, "and starts from its player's country");
}

#[test]
fn restart_cannot_discard_edits_made_after_confirmation() {
    use crate::settings::{Theme, ThemeEvent};
    let mut app = start();
    let [AppEffect::Update(UpdateEffect::Check { token })] = app.step(AppEvent::Update(UpdateEvent::Check)).effects()[..] else { panic!() };
    app.step(AppEvent::Update(UpdateEvent::Checked { token, found: Found::Available { version: "2.0.0".into(), offer: Offer::Update } }));
    let [AppEffect::Update(UpdateEffect::Download { token })] = app.step(AppEvent::Update(UpdateEvent::Download)).effects()[..] else { panic!() };
    app.step(AppEvent::Update(UpdateEvent::Downloaded { token, blocked: None }));
    assert_eq!(app.step(AppEvent::Leave(Leave::Restart)), Outcome::none());
    assert!(matches!(app.step(AppEvent::Leaving(LeavingEvent::Discard)).effects()[..], [AppEffect::Update(UpdateEffect::Install { .. })]));
    let draft = Theme { id: "dusk".into(), name: "Dusk".into(), ..crate::look::built_in_theme(crate::look::reference()) };
    assert_eq!(app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft, half: crate::settings::Half::Dark })), Outcome::refuse(crate::leaving::LEAVING_NOW), "new work while the restart is pending is refused by name, not lost");
    assert_eq!(app.theme().kind(), "closed");
    let mut next = app.settings().value().clone();
    next.sidebar.shown = false;
    assert_eq!(app.step(AppEvent::Settings(next)), Outcome::refuse(crate::leaving::LEAVING_NOW));
    assert_eq!(app.step(AppEvent::Leave(Leave::Close)), Outcome::Ignored(Ignored::Unchanged), "the restart asked for is final until its install fails");
    assert_eq!(app.leaving().kind(), "going");
}

#[test]
fn clearing_the_folder_invalidates_its_listing() {
    let mut app = start();
    let role = open(&mut app, 0);
    let token = app.library().awaiting()[0];
    let mut next = app.settings().value().clone();
    next.folders.recordings = None;
    let stepped = app.step(AppEvent::Settings(next)).effects();
    checked(&mut app, stepped);
    assert_eq!(app.library().kind(), "no-folder");
    let Some(Campaign::Open { recording, .. }) = app.campaigns().slot(role).map(|slot| slot.state().clone()) else { panic!() };
    let entries = vec![Entry { id: recording.id.clone(), path: PathBuf::from("/moved/campaign-0.battleplan"), name: recording.name, unread: None }];
    assert_eq!(app.step(AppEvent::Library(LibraryEvent::Listed { token, entries })), Outcome::Ignored(Ignored::Stale), "the cleared folder's listing is stale");
    assert!(app.library().entries().is_empty());
}

#[test]
fn an_export_identifies_its_branch() {
    let mut app = start();
    let (role, token) = opening(&app.step(AppEvent::Load(path(0))).effects());
    let mut campaign = recording(&path(0), 2);
    campaign.branches[0].player_slot = Some(7);
    campaign.branches[1].player_slot = Some(8);
    app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: campaign }));
    app.step(AppEvent::TimelineSpan(Some(playback_clock::Extent { first: 110, last: 130 })));
    app.step(AppEvent::ExportOf(Target::Map));
    let [AppEffect::Export(ExportEffect::RenderPreview { token, ref job })] = app.step(AppEvent::Export(crate::export::ExportEvent::Preview)).effects()[..] else { panic!() };
    assert_eq!((job.branch, job.extent.first, job.extent.last), (1, 100, 150));
    assert_eq!((job.config.from, job.config.to), (110, 130), "the export opens on the timeline's visible span");
    let live = app.map_options();
    assert!(live.fog, "the live map draws its fog");
    assert_eq!(live.country_slot, Some(8), "the map starts on the same country as the header");
    assert_eq!(*job.framed.map, live, "the map is exported with the options the live map shows");
    app.step(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(0)));
    assert_eq!(app.export().kind(), "configuring");
    assert_eq!(app.step(AppEvent::Export(crate::export::ExportEvent::PreviewShown { token })), Outcome::Ignored(Ignored::Stale), "the other branch's preview is stale");
    app.step(AppEvent::Export(crate::export::ExportEvent::Destination("/videos/out.mp4".into())));
    let [AppEffect::Export(ExportEffect::Start { ref job, .. })] = app.step(AppEvent::Export(crate::export::ExportEvent::Start)).effects()[..] else { panic!() };
    assert_eq!((job.branch, job.config.from, job.config.to), (0, 0, 50), "the job names the shown branch and covers its hours");
    assert_eq!(job.framed.map.country_slot, Some(7), "switching histories also switches the default country");
}

#[test]
fn an_export_follows_the_shown_revision_of_the_same_campaign() {
    use crate::country::HeaderEvent;
    use crate::export::ExportEvent;
    let mut app = start();
    let first = open(&mut app, 0);
    let (second, token) = opening(&app.step(AppEvent::Load(path(1))).effects());
    let mut continued = recording(&path(0), 2);
    continued.path = path(1);
    continued.revision = "continued".into();
    continued.branches[1].extent.last = 200;
    app.step(AppEvent::Campaign(second, CampaignEvent::Opened { token, recording: continued }));
    app.step(AppEvent::Show(second));
    app.step(AppEvent::Header(second, HeaderEvent::Pick { tag: "GER".into(), slot: 3 }));
    let observer = app.header(second).unwrap().awaiting()[0];
    app.step(AppEvent::Show(first));
    let opening_detail = super::details::sendable(app.details().shown().unwrap()).into_iter().find(|event| matches!(event, crate::details::DetailsEvent::Open(_))).unwrap();
    assert!(app.step(AppEvent::Details(opening_detail)).applied());
    app.step(AppEvent::ExportOf(Target::Map));
    app.step(AppEvent::Export(ExportEvent::Seek(120)));
    let [AppEffect::Export(ExportEffect::RenderPreview { token, .. })] = app.step(AppEvent::Export(ExportEvent::Preview)).effects()[..] else { panic!() };
    app.step(AppEvent::Show(second));
    assert!(app.details().windows().is_empty(), "the first role's detail and backdrop cannot survive switching to another copy");
    assert_eq!(app.step(AppEvent::Export(ExportEvent::PreviewShown { token })), Outcome::Ignored(Ignored::Stale));
    let Exporting::Configuring { job, .. } = app.export().state() else { panic!() };
    assert_eq!((job.extent.last, job.config.to, job.framed.preview), (200, 200, None));
    assert_eq!(job.framed.map.country_slot, Some(3), "the other role can select a different observer of the same campaign");
    app.step(AppEvent::Export(ExportEvent::Seek(140)));
    let [AppEffect::Export(ExportEffect::RenderPreview { token, .. })] = app.step(AppEvent::Export(ExportEvent::Preview)).effects()[..] else { panic!() };
    app.step(AppEvent::Header(second, HeaderEvent::Resolved { token: observer, holder: None }));
    assert_eq!(app.step(AppEvent::Export(ExportEvent::PreviewShown { token })), Outcome::Ignored(Ignored::Stale));
    let Exporting::Configuring { job, .. } = app.export().state() else { panic!() };
    assert_eq!((job.framed.map.country_slot, job.framed.preview), (None, Some(140)), "a dropped pick updates the observer and keeps the preview date");
    let [AppEffect::Export(ExportEffect::Pick { token: picking, .. })] = app.step(AppEvent::Export(ExportEvent::Start)).effects()[..] else { panic!() };
    let (mut newest, token) = followed(&mut app, second);
    newest.revision = "refreshed".into();
    app.step(AppEvent::Campaign(second, CampaignEvent::Opened { token, recording: newest }));
    let picked = ExportEvent::Picked { token: picking, path: Some("/videos/continued.mp4".into()) };
    assert_eq!(app.step(AppEvent::Export(picked)), Outcome::Ignored(Ignored::Stale), "a refresh at the same extent cannot start the previous export");
    let [AppEffect::Export(ExportEffect::RenderPreview { token: preview, ref job })] = app.step(AppEvent::Export(ExportEvent::Preview)).effects()[..] else { panic!() };
    let reader = job.framed.reader.as_ref().unwrap();
    assert_eq!((reader.role, reader.revision.as_str()), (second, "refreshed"));

    let held = app.campaigns().shown().unwrap().0.clone();
    let change = AppEvent::ChooseJoin { role: second, segment: "s1".into(), parent: Some("p1".into()) };
    let (_, token) = opening(&app.step(change).effects());
    app.step(AppEvent::Campaign(second, CampaignEvent::Opened { token, recording: held }));
    assert_eq!(app.step(AppEvent::Export(ExportEvent::PreviewShown { token: preview })), Outcome::Ignored(Ignored::Stale));
    let Exporting::Configuring { job, .. } = app.export().state() else { panic!() };
    assert_eq!(job.framed.reader.as_ref().unwrap().joins["s1"], "p1");
}

#[test]
fn a_refused_clock_open_cannot_split_the_shown_branch() {
    let mut app = start();
    let (role, token) = opening(&app.step(AppEvent::Load(path(0))).effects());
    let mut held = recording(&path(0), 2);
    held.branches[1].extent = playback_clock::Extent { first: 30, last: 9 };
    held.branches[1].main = false;
    held.branches[0].main = true;
    let broken = held.branches[1].clone();
    assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: held })).applied());
    assert!(matches!(app.campaigns().slot(role).map(crate::session::Slot::state), Some(Campaign::Failed { why, .. }) if *why == crate::session::inverted(&broken)), "a branch that ends before it starts is refused by name where the recording enters");
    assert_eq!(app.step(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(1))), Outcome::Ignored(Ignored::NotNow), "no machine holds it, so there is nothing to choose");
    assert_eq!((app.playback().kind(), app.campaigns().shown().is_none()), ("closed", true));
    assert!(app.map().closed());
}

#[test]
fn scripted_edits_obey_the_same_checks() {
    use crate::session::{NoteEdit, NO_JOIN};
    let mut app = start();
    let role = open(&mut app, 0);
    let Some(Campaign::Open { recording, .. }) = app.campaigns().slot(role).map(|slot| slot.state().clone()) else { panic!() };
    let notes = app.notes().clone();
    assert_eq!(app.step(AppEvent::Note(NoteEdit::Join(recording.id.clone(), "s1".into(), Some("p9".into())))), Outcome::refuse(NO_JOIN), "a play the recording does not list is refused by name");
    assert_eq!(*app.notes(), notes);
    let chosen = app.step(AppEvent::Note(NoteEdit::Join(recording.id, "s1".into(), Some("p1".into())))).effects();
    assert!(chosen.iter().any(|e| matches!(e, AppEffect::Campaign(_, CampaignEffect::Open { joins, .. }) if joins.get("s1").map(String::as_str) == Some("p1"))), "the live campaign takes the play it was given: {chosen:?}");
    assert_eq!(app.step(AppEvent::Note(NoteEdit::Join(crate::session::RecordingId("elsewhere".into()), "s1".into(), None))), Outcome::refuse(crate::app::OPEN_TO_CHOOSE_A_PLAY));
    let id = app.pages().placements()[0].id;
    let mut reading = app.pages().placements()[0].clone();
    reading.reads = Reads::Role(Role(9));
    assert_eq!(app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Settings(Box::new(reading))))), Outcome::refuse(crate::session::NO_CAMPAIGN), "a whole placement is checked like the one field it changes");
    let mut next = app.settings().value().clone();
    next.themes.push(crate::settings::Theme { id: "x".into(), name: "battleplan".into(), ..crate::look::built_in_theme(crate::look::reference()) });
    assert_eq!(app.step(AppEvent::Settings(next)), Outcome::refuse(crate::settings::built_in("battleplan")), "a settings document is checked like the theme editor's save");
}

#[test]
fn an_import_cannot_succeed_without_delivering_its_theme() {
    use crate::files::{FilesEffect, FilesEvent, Job};
    use crate::settings::{Theme, ThemeEvent};
    let mut app = start();
    let theme = |id: &str| Theme { id: id.into(), name: id.to_uppercase(), ..crate::look::built_in_theme(crate::look::reference()) };
    let [AppEffect::Files(FilesEffect::Import { token, .. })] = app.step(AppEvent::Files(FilesEvent::Start(Job::ImportTheme { from: "/themes/b.json".into() }))).effects()[..] else { panic!() };
    assert_eq!(app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft: theme("a"), half: crate::settings::Half::Dark })), Outcome::refuse(crate::app::WAIT_FOR_IMPORT), "the editor waits for the import it would hide");
    assert!(app.step(AppEvent::Files(FilesEvent::Imported { token, theme: theme("b") })).applied());
    assert!(matches!(app.theme(), crate::settings::ThemeEditor::Editing { draft, .. } if draft.id == "b"), "the imported theme is delivered: {:?}", app.theme());
}

#[test]
fn a_retried_layout_write_that_lands_leaves_the_saved_layout_on_disk() {
    let mut app = start();
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
    let draft = app.pages().placements().to_vec();
    let first = layout_write(&app.step(AppEvent::Pages(PagesEvent::Save(SaveAs::New))).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::NotWritten(first, "The disk is full.".into())));
    let second = layout_write(&app.step(AppEvent::LayoutsWrite(SaveEvent::Retry)).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(second)));
    assert_eq!((app.pages().kind(), app.layouts().kind()), ("renaming-page", "saved"));
    assert_eq!(app.pages().document().shown().layout().placements, draft, "the new page holds the draft");
    assert_eq!(app.layouts().value(), app.pages().document());
    app.step(AppEvent::Pages(PagesEvent::Back));
    assert_eq!(app.step(AppEvent::Pages(PagesEvent::Done)), Outcome::Ignored(Ignored::NotNow), "there is no draft left to save");
}

#[test]
fn a_tables_choices_are_saved_with_its_layout_read_back_and_reset_with_the_widget() {
    use crate::table::{Bars, ColumnChoice, RowHeight, TableChoices, TableSort, COLUMN_WIDTH};
    let mut app = start();
    let id = app.pages().placements()[0].id;
    let plain = serde_json::to_string(&app.pages().placements()[0]).unwrap();
    assert!(!plain.contains("\"table\":"), "a table at its defaults writes nothing new into the layout: {plain}");
    let chosen = TableChoices {
        height: Some(RowHeight::Comfortable),
        bars: Some(Bars::Off),
        rank: Some(true),
        sort: Some(TableSort { column: "name".into(), descending: false }),
        order: vec!["b".into(), "a".into()],
        columns: [("a".to_owned(), ColumnChoice { shown: Some(false), names: Some(true), width: Some(140) })].into(),
    };
    let effects = app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Table(chosen.clone())))).effects();
    let (token, written) = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Layouts(SaveEffect::Write { token, document }) => Some((*token, serde_json::to_string(&document.0).unwrap())),
            _ => None,
        })
        .expect("the choice is written with the layout");
    let read: crate::layout::PagesDocument = serde_json::from_str(&written).unwrap();
    assert_eq!(*read.shown().layout().placements[0].table, chosen, "the table's choices come back from the saved layout");
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    app.step(AppEvent::ResetWidget(id));
    assert!(app.pages().placements()[0].table.is_empty(), "the widget's reset returns its table to the view's defaults");
    app.step(AppEvent::Frames(FramesEvent::Undo));
    assert_eq!(*app.pages().placements()[0].table, chosen, "and its undo brings them back");
    let narrow = TableChoices { columns: [("a".to_owned(), ColumnChoice { width: Some(20), ..ColumnChoice::default() })].into(), ..TableChoices::default() };
    assert_eq!(app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Table(narrow)))), Outcome::refuse(COLUMN_WIDTH));
    assert_eq!(*app.pages().placements()[0].table, chosen, "a refused width changes nothing");
}

#[test]
fn a_whole_placement_is_checked_like_each_of_its_fields() {
    let mut app = start();
    let id = app.pages().placements()[0].id;
    let refused = app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Zoom(0))));
    assert!(matches!(refused, Outcome::Refused(_)), "{refused:?}");
    let whole = crate::layout::Placement { zoom: 0, ..app.pages().placements()[0].clone() };
    assert_eq!(app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Settings(Box::new(whole))))), refused, "the same zoom through the whole placement is refused the same way");
    assert_ne!(app.pages().placements()[0].zoom, 0);
    let mut document = app.pages().document().clone();
    document.pages[0].layouts[0].placements[0].zoom = 0;
    assert!(crate::document::Document::check(&document).is_err(), "a document holding it is refused where it is read");
}

fn downloaded(app: &mut App) {
    let [AppEffect::Update(UpdateEffect::Check { token })] = app.step(AppEvent::Update(UpdateEvent::Check)).effects()[..] else { panic!() };
    app.step(AppEvent::Update(UpdateEvent::Checked { token, found: Found::Available { version: "2.0.0".into(), offer: Offer::Update } }));
    let [AppEffect::Update(UpdateEffect::Download { token })] = app.step(AppEvent::Update(UpdateEvent::Download)).effects()[..] else { panic!() };
    app.step(AppEvent::Update(UpdateEvent::Downloaded { token, blocked: None }));
}

fn installs(effects: &[AppEffect]) -> bool {
    effects.iter().any(|e| matches!(e, AppEffect::Update(UpdateEffect::Install { .. })))
}

#[test]
fn an_edit_to_a_dirty_draft_after_discarding_for_a_restart_is_refused() {
    let mut app = start();
    downloaded(&mut app);
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
    app.step(AppEvent::Leave(Leave::Restart));
    assert!(installs(&app.step(AppEvent::Leaving(LeavingEvent::Discard)).effects()));
    let id = app.pages().placements()[0].id;
    let draft = app.pages().placements().to_vec();
    assert_eq!(app.step(AppEvent::Pages(PagesEvent::Remove(id))), Outcome::refuse(crate::leaving::LEAVING_NOW), "the app is closing");
    assert_eq!(app.pages().placements(), draft);
}

#[test]
fn stay_cannot_undo_a_restart_whose_install_is_running() {
    let mut app = start();
    downloaded(&mut app);
    assert_eq!(app.step(AppEvent::Leave(Leave::Restart)), Outcome::none());
    assert_eq!(app.prompt().map(|prompt| (prompt.title, prompt.discard)), Some((crate::leaving::RESTART_QUESTION, crate::leaving::RESTART)), "with nothing unsaved the restart still asks first");
    assert!(installs(&app.step(AppEvent::Leaving(LeavingEvent::Discard)).effects()));
    app.step(AppEvent::Leave(Leave::Close));
    app.step(AppEvent::Leaving(LeavingEvent::Stay));
    assert_eq!(app.leaving().kind(), "going", "once the install is asked for, only its own failure returns the app to rest");
}

#[test]
fn a_reply_that_writes_while_a_restart_waits_is_kept_and_the_install_waits_for_it() {
    use crate::files::{FilesEffect, FilesEvent, ImageUse, Job};
    let mut app = start();
    downloaded(&mut app);
    let [AppEffect::Files(FilesEffect::Store { token, .. })] = app.step(AppEvent::Files(FilesEvent::Start(Job::StoreImage { from: "/images/sky.png".into(), use_for: ImageUse::SidebarIcon("library".into()) }))).effects()[..] else { panic!() };
    assert!(!installs(&app.step(AppEvent::Leave(Leave::Restart)).effects()), "a file job is in flight, so the install waits");
    let stored = app.step(AppEvent::Files(FilesEvent::Stored { token, image: "img-1".into() }));
    let effects = stored.clone().effects();
    let Some(write) = effects.iter().find_map(|e| match e { AppEffect::Settings(SaveEffect::Write { token, .. }) => Some(*token), _ => None }) else { panic!("the stored image is written: {stored:?}") };
    assert_eq!(app.files().kind(), "idle");
    assert!(!installs(&effects), "the settings write is in flight, so the install still waits");
    assert!(installs(&app.step(AppEvent::SettingsWrite(SaveEvent::Written(write))).effects()), "with everything settled the install is asked for");
}

#[test]
fn a_channel_change_during_the_restart_prompt_is_refused_and_discarding_installs() {
    let mut app = start();
    downloaded(&mut app);
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
    app.step(AppEvent::Leave(Leave::Restart));
    let mut next = app.settings().value().clone();
    next.channel = crate::settings::Channel::Nightly;
    assert_eq!(app.step(AppEvent::Settings(next)), Outcome::refuse(crate::leaving::LEAVING_NOW));
    assert!(installs(&app.step(AppEvent::Leaving(LeavingEvent::Discard)).effects()), "nothing swallowed the install");
}

#[test]
fn stay_cannot_undo_a_discarded_restart_whose_install_is_running() {
    let mut app = start();
    downloaded(&mut app);
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
    app.step(AppEvent::Leave(Leave::Restart));
    assert!(installs(&app.step(AppEvent::Leaving(LeavingEvent::Discard)).effects()));
    app.step(AppEvent::Leave(Leave::Close));
    app.step(AppEvent::Leaving(LeavingEvent::Stay));
    assert_eq!(app.leaving().kind(), "going", "once the install is asked for, only its own failure returns the app to rest");
}

#[test]
fn an_undo_made_on_one_layout_cannot_write_into_the_layout_saved_from_it() {
    let mut app = start();
    let id = app.pages().placements()[0].id;
    let token = layout_write(&app.step(AppEvent::Frames(FramesEvent::Set(id, Change::Zoom(150)))).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::ResetWidget(id));
    let token = layout_write(&app.step(AppEvent::Pages(PagesEvent::Save(SaveAs::New))).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    app.step(AppEvent::Pages(PagesEvent::Back));
    assert_eq!(app.pages().label(app.pages().document().shown()), crate::layout::NEW_PAGE);
    assert_eq!(app.frames().kind(), "resting", "the undo belonged to the first layout");
    assert_eq!(app.step(AppEvent::Frames(FramesEvent::Undo)), Outcome::Ignored(Ignored::NotNow));
    assert_eq!(app.pages().placements()[0].zoom, 100, "the new layout keeps its own settings");
}

#[test]
fn a_retried_import_cannot_deliver_its_theme_into_nowhere() {
    use crate::files::{FilesEffect, FilesEvent, Job};
    use crate::settings::{Theme, ThemeEvent};
    let mut app = start();
    let theme = |id: &str| Theme { id: id.into(), name: id.to_uppercase(), ..crate::look::built_in_theme(crate::look::reference()) };
    let [AppEffect::Files(FilesEffect::Import { token, .. })] = app.step(AppEvent::Files(FilesEvent::Start(Job::ImportTheme { from: "/themes/b.json".into() }))).effects()[..] else { panic!() };
    app.step(AppEvent::Files(FilesEvent::NotDone { token, why: "Unreadable.".into() }));
    assert!(app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft: theme("a"), half: crate::settings::Half::Dark })).applied());
    assert_eq!(app.step(AppEvent::Files(FilesEvent::Retry)), Outcome::refuse(crate::app::FINISH_THEME), "a retried import meets the same start check");
}

#[test]
fn a_theme_delivered_while_another_is_edited_is_named_in_a_notice() {
    use crate::files::{FilesEffect, FilesEvent, Job};
    use crate::settings::{Theme, ThemeEvent};
    let mut app = start();
    let theme = |id: &str| Theme { id: id.into(), name: id.to_uppercase(), ..crate::look::built_in_theme(crate::look::reference()) };
    let [AppEffect::Files(FilesEffect::Import { token, .. })] = app.step(AppEvent::Files(FilesEvent::Start(Job::ImportTheme { from: "/themes/b.json".into() }))).effects()[..] else { panic!() };
    app.step(AppEvent::Files(FilesEvent::NotDone { token, why: "Unreadable.".into() }));
    app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft: theme("a"), half: crate::settings::Half::Dark }));
    let mut sneaked = app.clone();
    sneaked.editing(crate::settings::ThemeEditor::Closed);
    let [AppEffect::Files(FilesEffect::Import { token, .. })] = sneaked.step(AppEvent::Files(FilesEvent::Retry)).effects()[..] else { panic!() };
    sneaked.editing(app.theme().clone());
    assert!(sneaked.step(AppEvent::Files(FilesEvent::Imported { token, theme: theme("b") })).applied());
    assert!(sneaked.notices().shown().iter().any(|notice| notice.text.contains("“B”")), "the delivered theme is named where the user sees it: {:?}", sneaked.notices());
}

#[test]
fn an_export_ends_only_when_its_recording_is_open_in_no_role() {
    let mut app = start();
    let role = open(&mut app, 0);
    app.step(AppEvent::ExportOf(Target::Map));
    let other = open(&mut app, 1);
    let reopened = app.step(AppEvent::Campaign(other, CampaignEvent::Open(path(0)))).effects();
    let (_, token) = opening(&reopened);
    app.step(AppEvent::Campaign(other, CampaignEvent::Opened { token, recording: recording(&path(0), 2) }));
    app.step(AppEvent::Campaign(other, CampaignEvent::Close));
    assert_eq!(app.export().kind(), "configuring", "role {role:?} still shows the same recording");
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    assert_eq!(app.export().kind(), "idle", "with the recording open in no role the configuration ends");
}

#[test]
fn showing_a_role_that_is_still_opening_keeps_the_export_until_its_recording_is_known() {
    let mut app = start();
    open(&mut app, 0);
    app.step(AppEvent::ExportOf(Target::Map));
    let (second, token) = opening(&app.step(AppEvent::Load(path(1))).effects());
    app.step(AppEvent::Show(second));
    assert_eq!(app.export().kind(), "configuring", "the first recording is still open");
    app.step(AppEvent::Campaign(second, CampaignEvent::Opened { token, recording: recording(&path(1), 2) }));
    let Exporting::Configuring { job, .. } = app.export().state() else { panic!("{:?}", app.export().state()) };
    assert_eq!(Some(&job.recording), app.campaigns().shown().map(|(recording, _)| &recording.id), "the export is re-aimed once the shown recording is known");
}

#[test]
fn closing_the_recording_a_running_export_reads_cancels_it() {
    let mut app = start();
    let role = open(&mut app, 0);
    app.step(AppEvent::ExportOf(Target::Map));
    app.step(AppEvent::Export(crate::export::ExportEvent::Destination("/videos/out.mp4".into())));
    let [AppEffect::Export(ExportEffect::Start { token, .. })] = app.step(AppEvent::Export(crate::export::ExportEvent::Start)).effects()[..] else { panic!() };
    let closed = app.step(AppEvent::Campaign(role, CampaignEvent::Close)).effects();
    assert!(closed.contains(&AppEffect::Export(ExportEffect::Cancel { token })), "{closed:?}");
    assert_eq!(app.export().kind(), "cancelled");
}

fn landed(app: &mut App, effects: Vec<AppEffect>, mut disk: Option<crate::layout::PagesDocument>) -> (Vec<AppEffect>, Option<crate::layout::PagesDocument>) {
    let mut pending: Vec<AppEffect> = effects;
    let mut all = Vec::new();
    while let Some(index) = pending.iter().position(|e| matches!(e, AppEffect::Layouts(SaveEffect::Write { .. }))) {
        let AppEffect::Layouts(SaveEffect::Write { token, document }) = pending.remove(index) else { unreachable!() };
        disk = Some(document.0);
        let next = app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token))).effects();
        all.extend(next.clone());
        pending.extend(next);
    }
    all.extend(pending);
    (all, disk)
}

#[test]
fn leave_save_preserves_both_pages() {
    let mut app = start();
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
    let overview = app.pages().placements().to_vec();
    let token = layout_write(&app.step(AppEvent::Pages(PagesEvent::Show(crate::layout::PageId("land".into())))).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
    let land = app.pages().placements().to_vec();
    let mut effects = app.step(AppEvent::Pages(PagesEvent::Save(SaveAs::New))).effects();
    app.step(AppEvent::Leave(Leave::Close));
    effects.extend(app.step(AppEvent::Leaving(LeavingEvent::Save)).effects());
    let (after, disk) = landed(&mut app, effects, None);
    assert!(after.contains(&AppEffect::Exit), "{after:?}");
    let document = app.pages().document();
    assert_eq!(document.page(&crate::layout::PageId("overview".into())).unwrap().layout().placements, overview, "the Overview draft is saved");
    assert_eq!(document.shown().layout().placements, land, "and so is the page saved from Land's draft");
    assert_eq!(disk.as_ref(), Some(document), "the last write that landed holds both");
}

#[test]
fn discard_requires_confirmation_to_revoke_a_save() {
    let mut app = start();
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Pages(PagesEvent::Remove(app.pages().placements()[0].id)));
    let draft = app.pages().placements().to_vec();
    let mut effects = app.step(AppEvent::Pages(PagesEvent::Save(SaveAs::New))).effects();
    effects.extend(app.step(AppEvent::Pages(PagesEvent::Discard)).effects());
    let (after, disk) = landed(&mut app, effects, None);
    let (_, disk) = landed(&mut app, after, disk);
    app.step(AppEvent::Pages(PagesEvent::Back));
    assert_eq!(app.pages().document().shown().layout().placements, draft, "nothing revoked the save before the user confirmed");
    assert_eq!(disk.as_ref().map(|doc| doc.shown().layout().placements.clone()), Some(draft));
}

#[test]
fn discarding_failed_notes_does_not_discard_a_later_setting() {
    use crate::files::{FilesEffect, FilesEvent, ImageUse, Job};
    let mut app = start();
    let notes = app.step(AppEvent::Note(crate::session::NoteEdit::Rename(crate::session::RecordingId("r".into()), "Plan Z".into()))).effects();
    let Some(token) = notes.iter().find_map(|e| match e { AppEffect::Notes(SaveEffect::Write { token, .. }) => Some(*token), _ => None }) else { panic!("{notes:?}") };
    app.step(AppEvent::NotesWrite(SaveEvent::NotWritten(token, "The disk is full.".into())));
    let [AppEffect::Files(FilesEffect::Store { token: file, .. })] = app.step(AppEvent::Files(FilesEvent::Start(Job::StoreImage { from: "/images/sky.png".into(), use_for: ImageUse::SidebarIcon("library".into()) }))).effects()[..] else { panic!() };
    app.step(AppEvent::Leave(Leave::Close));
    app.step(AppEvent::Leaving(LeavingEvent::Discard));
    let stored = app.step(AppEvent::Files(FilesEvent::Stored { token: file, image: "img-1".into() })).effects();
    let Some(setting) = stored.iter().find_map(|e| match e { AppEffect::Settings(SaveEffect::Write { token, .. }) => Some(*token), _ => None }) else { panic!("{stored:?}") };
    let failed = app.step(AppEvent::SettingsWrite(SaveEvent::NotWritten(setting, "The disk is full.".into()))).effects();
    assert!(!failed.contains(&AppEffect::Exit), "the settings failure was never accepted: {failed:?}");
    assert_eq!(app.leaving().kind(), "asking");
}

#[test]
fn failed_export_reasks_before_exit() {
    use crate::files::{FilesEffect, FilesEvent, Job};
    let mut app = start();
    let theme = crate::settings::Theme { id: "dusk".into(), name: "Dusk".into(), ..crate::look::built_in_theme(crate::look::reference()) };
    let [AppEffect::Files(FilesEffect::Export { token, .. })] = app.step(AppEvent::Files(FilesEvent::Start(Job::ExportTheme { theme, to: "/themes/dusk.json".into() }))).effects()[..] else { panic!() };
    app.step(AppEvent::Leave(Leave::Close));
    let failed = app.step(AppEvent::Files(FilesEvent::NotDone { token, why: "The folder is gone.".into() })).effects();
    assert!(!failed.contains(&AppEffect::Exit), "a failed theme export is asked about: {failed:?}");
    assert_eq!(app.leaving().kind(), "asking");
}

#[test]
fn a_video_export_that_fails_while_its_prompt_is_open_waits_for_the_answer() {
    let mut app = start();
    open(&mut app, 0);
    app.step(AppEvent::ExportOf(Target::Map));
    app.step(AppEvent::Export(crate::export::ExportEvent::Destination("/videos/out.mp4".into())));
    let [AppEffect::Export(ExportEffect::Start { token, .. })] = app.step(AppEvent::Export(crate::export::ExportEvent::Start)).effects()[..] else { panic!() };
    app.step(AppEvent::Leave(Leave::Close));
    let failed = app.step(AppEvent::Export(crate::export::ExportEvent::NotFinished { token, why: "The encoder stopped.".into(), partial: None })).effects();
    assert!(!failed.contains(&AppEffect::Exit), "{failed:?}");
    assert_eq!(app.leaving().kind(), "asking", "the prompt is left only by the user's answer");
}

#[test]
fn undo_cannot_restore_a_discarded_draft_into_a_saved_layout() {
    let mut app = start();
    let chart = app.pages().placements()[1].clone();
    app.step(AppEvent::Pages(PagesEvent::Edit));
    app.step(AppEvent::Frames(FramesEvent::Set(chart.id, Change::View(view("map")))));
    app.step(AppEvent::Frames(FramesEvent::Set(chart.id, Change::Zoom(150))));
    app.step(AppEvent::ResetWidget(chart.id));
    app.step(AppEvent::Pages(PagesEvent::Discard));
    app.step(AppEvent::Pages(PagesEvent::Confirm));
    assert_eq!(app.pages().kind(), "viewing");
    assert_eq!(app.frames().kind(), "resting", "the undo ended with its draft");
    assert_eq!(app.step(AppEvent::Frames(FramesEvent::Undo)), Outcome::Ignored(Ignored::NotNow));
    assert_eq!(app.pages().placements()[1], chart, "the saved chart is untouched");
}

#[test]
fn reset_pages_invalidates_widget_undo() {
    let mut app = start();
    let chart = app.pages().placements()[1].id;
    let token = layout_write(&app.step(AppEvent::Frames(FramesEvent::Set(chart, Change::View(view("map"))))).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    let token = layout_write(&app.step(AppEvent::Frames(FramesEvent::Set(chart, Change::Zoom(150)))).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    let token = layout_write(&app.step(AppEvent::ResetWidget(chart)).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    if let Some(token) = writes(&app.step(AppEvent::Pages(PagesEvent::ResetPages)).effects()).first() {
        app.step(AppEvent::LayoutsWrite(SaveEvent::Written(*token)));
    }
    let rebuilt = app.pages().placements().to_vec();
    assert_eq!(app.frames().kind(), "resting", "rebuilding the pages ends an older undo");
    assert_eq!(app.step(AppEvent::Frames(FramesEvent::Undo)), Outcome::Ignored(Ignored::NotNow));
    assert_eq!(app.pages().placements(), rebuilt, "the default chart stays");
}

#[test]
fn late_image_copy_preserves_newer_backdrop_choice() {
    use crate::files::{FilesEffect, FilesEvent, ImageUse, Job};
    use crate::settings::{Backdrop, Half};
    let mut app = start();
    let mut draft = crate::look::built_in_theme(crate::look::reference());
    draft.style.backdrop = Backdrop::Solid;
    app.step(AppEvent::Theme(ThemeEvent::Begin { base: None, draft: draft.clone(), half: Half::Dark }));
    let [AppEffect::Files(FilesEffect::Store { token: file, .. })] = app.step(AppEvent::Files(FilesEvent::Start(Job::StoreImage { from: "/images/sky.png".into(), use_for: ImageUse::Backdrop }))).effects()[..] else { panic!() };
    let mut next = draft;
    next.style.backdrop = Backdrop::Ambient;
    app.step(AppEvent::Theme(ThemeEvent::Edit(next)));
    let stored = app.step(AppEvent::Files(FilesEvent::Stored { token: file, image: "sky".into() }));
    assert!(stored.applied(), "{stored:?}");
    assert_eq!(app.theme().draft().map(|theme| theme.style.backdrop.clone()), Some(Backdrop::Ambient), "the backdrop chosen after asking for the copy wins");
    assert!(app.notices().shown().iter().any(|notice| notice.text.contains("“sky”")), "the stored image is named: {:?}", app.notices());
}

#[test]
fn toggling_overlays_preserves_saved_aircraft() {
    use crate::map::{MapEvent, MapSurface};
    use crate::session::NoteEdit;
    let mut app = start();
    let role = open(&mut app, 0);
    let Some(Campaign::Open { recording, .. }) = app.campaigns().slot(role).map(|slot| slot.state().clone()) else { panic!() };
    let effects = app.step(AppEvent::Note(NoteEdit::Aircraft(recording.id.clone(), Some("P".into())))).effects();
    let Some(token) = effects.iter().find_map(|e| match e { AppEffect::Notes(SaveEffect::Write { token, .. }) => Some(*token), _ => None }) else { panic!("{effects:?}") };
    app.step(AppEvent::NotesWrite(SaveEvent::Written(token)));
    let camera = app.map().camera().clone();
    assert_eq!(camera.aircraft.as_deref(), Some("P"), "the camera reads the saved aircraft");
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(crate::map::Camera { overlays: !camera.overlays, ..camera })));
    assert_eq!(app.notes().value().of(&recording.id).and_then(|notes| notes.aircraft.as_deref()), Some("P"), "toggling overlays keeps the saved aircraft");
}

#[test]
fn restoring_a_backup_at_the_old_path_cannot_feed_the_open_revision() {
    let (one, archived) = (PathBuf::from("/recordings/one.battleplan"), PathBuf::from("/recordings/archive/one.battleplan"));
    let mut app = start();
    let role = revision_at(&mut app, "/recordings/one.battleplan", "archived", 150);
    let effects = listed(&mut app, &["/recordings/archive/one.battleplan", "/recordings/one.battleplan"]);
    let [(r, token, paths)] = &checks(&effects)[..] else { panic!("the file still listed at the slot's path is checked: {effects:?}") };
    assert_eq!((*r, paths), (role, &vec![one.clone(), archived.clone()]), "the slot's own path first, then every other file of the campaign");
    let effects = app.step(AppEvent::Campaign(role, CampaignEvent::Repointed { token: *token, to: archived.clone() })).effects();
    assert!(matches!(&effects[..], [AppEffect::Campaign(_, CampaignEffect::Repoint { path, .. })] if *path == archived), "the restored file at the old path is another revision, so the reader follows the archived one: {effects:?}");

    let mut app = start();
    let role = revision_at(&mut app, "/recordings/one.battleplan", "archived", 150);
    let effects = listed(&mut app, &["/recordings/one.battleplan"]);
    let [(_, token, _)] = checks(&effects)[..] else { panic!("{effects:?}") };
    assert!(app.step(AppEvent::Campaign(role, CampaignEvent::NotRepointed { token, why: "No file holds this revision.".into() })).applied());
    assert_eq!(app.notices().about(&crate::notice::About::Fact(format!("moved {}", role.0))).map(|notice| notice.text.as_str()), Some("No file holds this revision."), "the user is told by name");
    assert_eq!(app.campaigns().holding(&one), None, "the restored file is a different recording");
    let (opened, _) = opening(&app.step(AppEvent::Load(one)).effects());
    assert_ne!(opened, role, "and opens as one, beside the reader that keeps what it read");
    let effects = listed(&mut app, &["/recordings/archive/one.battleplan", "/recordings/one.battleplan"]);
    let [(_, token, paths)] = &checks(&effects)[..] else { panic!("{effects:?}") };
    assert_eq!(paths, &vec![archived.clone()], "the file the other reader opened is not a candidate");
    assert!(app.step(AppEvent::Campaign(role, CampaignEvent::Repointed { token: *token, to: archived })).applied());
    assert!(app.notices().about(&crate::notice::About::Fact(format!("moved {}", role.0))).is_none(), "finding the revision again ends the notice");
}

#[test]
fn relocation_checks_the_matching_revision_after_an_older_backup() {
    let mut app = start();
    let role = revision_at(&mut app, "/recordings/one.battleplan", "kept", 150);
    let effects = listed(&mut app, &["/recordings/archive/a-backup.battleplan", "/recordings/moved/one.battleplan"]);
    let [(r, token, paths)] = &checks(&effects)[..] else { panic!("{effects:?}") };
    assert_eq!((*r, paths), (role, &["/recordings/one.battleplan", "/recordings/archive/a-backup.battleplan", "/recordings/moved/one.battleplan"].map(PathBuf::from).to_vec()), "every candidate of the campaign is checked, not the first");
    let effects = app.step(AppEvent::Campaign(role, CampaignEvent::Repointed { token: *token, to: PathBuf::from("/recordings/moved/one.battleplan") })).effects();
    assert!(matches!(&effects[..], [AppEffect::Campaign(_, CampaignEffect::Repoint { path, .. })] if path.as_path() == std::path::Path::new("/recordings/moved/one.battleplan")), "{effects:?}");
}


#[test]
fn picking_from_a_pending_list_validates_the_paused_hours_holder() {
    use crate::country::{Followed, HeaderEffect, HeaderEvent};
    let mut app = start();
    let role = open(&mut app, 0);
    app.step(AppEvent::Playback(PlaybackEvent::Seek(130)));
    let shown = app.sample().map(|sample| (sample.branch, sample.hour())).unwrap();
    let picked = app.step(AppEvent::Header(role, HeaderEvent::Pick { tag: "AAA".into(), slot: 7 })).effects();
    let [AppEffect::Header(r, HeaderEffect::Resolve { token, slot: 7, branch, hour })] = picked[..] else { panic!("a pick is checked against the hour shown: {picked:?}") };
    assert_eq!((r, (branch, hour)), (role, shown));
    assert_eq!(app.followed(role), Followed::Player, "held, not committed, while the shown hour's list is read");
    assert!(app.step(AppEvent::Header(role, HeaderEvent::Resolved { token, holder: Some("BBB".into()) })).applied());
    assert_eq!(app.followed(role), Followed::Player, "the arriving list does not hold it, so the pick is dropped");
    assert_eq!(app.notices().about(&crate::notice::About::Fact(format!("header country {}", role.0))).map(|notice| notice.text.clone()), Some(crate::country::not_chosen("AAA")), "and the user is told");
    let picked = app.step(AppEvent::Header(role, HeaderEvent::Pick { tag: "AAA".into(), slot: 7 })).effects();
    let [AppEffect::Header(_, HeaderEffect::Resolve { token, .. })] = picked[..] else { panic!("{picked:?}") };
    app.step(AppEvent::Header(role, HeaderEvent::Resolved { token, holder: Some("AAA".into()) }));
    assert_eq!(app.followed(role), Followed::Country { tag: "AAA", slot: 7 }, "a pick the shown hour's list holds is committed");
}

#[test]
fn a_flip_of_views_keeps_the_options_the_shown_view_does_not_offer_and_reset_widget_clears_them() {
    use crate::layout::{Cell, OptionEntry, OptionKind, OptionValue, PagesDocument, Share, Size, TimeKind, ViewEntry, ViewRef};
    use std::collections::BTreeMap;
    let score = |name: &str| ViewRef { kind: "score".into(), view: name.into() };
    let choice = |name: &str, choices: &[&str]| OptionEntry { name: name.into(), label: name.into(), kind: OptionKind::Choice { choices: choices.iter().map(|c| (*c).to_owned()).collect(), default: choices[0].into() }, single_country: false, when: None };
    let toggle = |name: &str| OptionEntry { name: name.into(), label: name.into(), kind: OptionKind::Toggle { default: false }, single_country: false, when: None };
    let number = |name: &str| OptionEntry { name: name.into(), label: name.into(), kind: OptionKind::Number { min: -1_000, max: 1_000 }, single_country: false, when: None };
    let entry = |name: &str, options: Vec<OptionEntry>| ViewEntry { totals: None, view: score(name), title: "Score".into(), category: "Army".into(), least_rows: 2, size: Size { w: Share::new(4, 12), h: 4 }, options, times: vec![TimeKind::Follow], map: false };
    let mut catalogue = catalogue();
    catalogue.views.push(entry("race", vec![toggle("split"), choice("mode", &["free", "total"])]));
    catalogue.views.push(entry("lines", vec![toggle("log"), choice("mode", &["free", "built"]), number("to")]));
    catalogue.pages[0].views.push((score("race"), Cell { x: Share::ZERO, y: 8, w: Share::new(1, 3), h: 4 }));
    let mut settings = Settings::default();
    settings.folders.recordings = Some(PathBuf::from("/recordings"));
    let (mut app, _) = App::new(Start { catalogue: catalogue.clone(), pages: Restored::Missing, settings: Restored::Read(settings), notes: Restored::Missing, updates_off: None, content_ready: true, launch: None, session: Default::default(), set_aside: Default::default(), paths: PathSyntax::Unix, grid: GRID });
    let id = app.pages().placements().iter().find(|placement| placement.view == score("race")).expect("the score widget is placed").id;
    let set = |app: &mut App, change: Change| {
        let token = layout_write(&app.step(AppEvent::Frames(FramesEvent::Set(id, change))).effects());
        app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    };
    let options = |app: &App| app.pages().placements().iter().find(|placement| placement.id == id).unwrap().options.clone();
    let held = |pairs: &[(&str, OptionValue)]| pairs.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect::<BTreeMap<_, _>>();
    let on = |value: &str| OptionValue::Choice(value.into());

    let fresh = catalogue.placement(&score("race"), id, None).unwrap();
    let switched = catalogue.changed(&fresh, Change::View(score("lines"))).unwrap();
    assert_eq!(catalogue.reset_target(&switched).as_ref(), Some(&switched), "defaults held for another view give the user nothing to reset");

    set(&mut app, Change::Option("split".into(), OptionValue::Toggle(true)));
    set(&mut app, Change::Option("mode".into(), on("total")));
    set(&mut app, Change::View(score("lines")));
    assert_eq!(options(&app), held(&[("log", OptionValue::Toggle(false)), ("mode", on("free")), ("to", OptionValue::Number(None))]), "a shared option whose value the new view does not accept takes the new view's default");
    set(&mut app, Change::Option("log".into(), OptionValue::Toggle(true)));
    set(&mut app, Change::Option("mode".into(), on("built")));
    set(&mut app, Change::Option("to".into(), OptionValue::Number(Some(-40))));
    set(&mut app, Change::View(score("race")));
    assert_eq!(options(&app), held(&[("split", OptionValue::Toggle(true)), ("mode", on("total"))]), "the race view's own option comes back, and the shared option takes the value it set aside");
    set(&mut app, Change::View(score("lines")));
    assert_eq!(options(&app), held(&[("log", OptionValue::Toggle(true)), ("mode", on("built")), ("to", OptionValue::Number(Some(-40)))]), "the lines view's own options come back across the race view");
    let lines = app.pages().placements().iter().find(|placement| placement.id == id).unwrap().clone();
    assert_eq!(catalogue.changed(&lines, Change::Option("to".into(), OptionValue::Number(Some(1_001)))).unwrap_err().0, crate::layout::UNOFFERED, "a number outside the option's range is refused");
    set(&mut app, Change::Option("mode".into(), on("free")));
    set(&mut app, Change::View(score("race")));
    assert_eq!(options(&app)["mode"], on("free"), "a shared value the new view accepts is kept");

    let saved: PagesDocument = serde_json::from_str(&serde_json::to_string(app.pages().document()).unwrap()).unwrap();
    assert_eq!(&saved, app.pages().document(), "a saved layout carries the options set aside");
    let restored = saved.shown().layout().placements.iter().find(|placement| placement.id == id).unwrap();
    let flipped = catalogue.changed(restored, Change::View(score("lines"))).unwrap();
    assert_eq!((&flipped.options["log"], &flipped.options["to"]), (&OptionValue::Toggle(true), &OptionValue::Number(Some(-40))), "a restored layout flips back to the values it set aside");

    let reset = |app: &mut App| {
        let token = layout_write(&app.step(AppEvent::ResetWidget(id)).effects());
        app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    };
    let placed = |app: &App| app.pages().placements().iter().find(|placement| placement.id == id).unwrap().clone();
    let before = placed(&app);
    reset(&mut app);
    assert!(placed(&app).aside.is_empty(), "Reset widget clears the options set aside");
    let token = layout_write(&app.step(AppEvent::Frames(FramesEvent::Undo)).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    assert_eq!(placed(&app), before, "undoing the reset brings them back");
    reset(&mut app);
    set(&mut app, Change::View(score("lines")));
    assert_eq!(options(&app), held(&[("log", OptionValue::Toggle(false)), ("mode", on("free")), ("to", OptionValue::Number(None))]), "after a reset a flip shows the new view's defaults");
}

#[test]
fn an_option_shown_by_another_leaves_the_menu_while_its_rule_fails_and_keeps_its_value_through_save_reset_and_undo() {
    use crate::layout::{Catalogue, Cell, Is, OptionEntry, OptionKind, OptionValue, PagesDocument, Share, Size, TimeKind, ViewEntry, ViewRef, When, COUNTRY_OPTION};
    let losses = ViewRef { kind: "losses".into(), view: "race".into() };
    let kind = OptionEntry { name: "kind".into(), label: "Count".into(), kind: OptionKind::Choice { choices: vec!["ships".into(), "convoys".into(), "both".into()], default: "both".into() }, single_country: false, when: None };
    let split = OptionEntry { name: "split".into(), label: "Split Bars By Kind".into(), kind: OptionKind::Toggle { default: false }, single_country: false, when: Some(When { option: "kind".into(), is: Is::Choices(vec!["both".into()]) }) };
    let names = OptionEntry { name: "names".into(), label: "Names in bars".into(), kind: OptionKind::Toggle { default: true }, single_country: false, when: Some(When { option: "split".into(), is: Is::Toggle(true) }) };
    let country = OptionEntry { name: COUNTRY_OPTION.into(), label: "Country".into(), kind: OptionKind::Country, single_country: true, when: Some(When { option: "kind".into(), is: Is::Choices(vec!["ships".into(), "convoys".into()]) }) };
    let entry = ViewEntry { totals: None, view: losses.clone(), title: "Naval Losses".into(), category: "Navy".into(), least_rows: 2, size: Size { w: Share::new(4, 12), h: 4 }, options: vec![kind, split, names, country], times: vec![TimeKind::Follow], map: false };
    let mut catalogue = catalogue();
    catalogue.views.push(entry.clone());
    catalogue.pages[0].views.push((losses.clone(), Cell { x: Share::ZERO, y: 8, w: Share::new(1, 3), h: 4 }));
    let mut settings = Settings::default();
    settings.folders.recordings = Some(PathBuf::from("/recordings"));
    let (mut app, _) = App::new(Start { catalogue: catalogue.clone(), pages: Restored::Missing, settings: Restored::Read(settings), notes: Restored::Missing, updates_off: None, content_ready: true, launch: None, session: Default::default(), set_aside: Default::default(), paths: PathSyntax::Unix, grid: GRID });
    let id = app.pages().placements().iter().find(|placement| placement.view == losses).expect("the losses widget is placed").id;
    let set = |app: &mut App, change: Change| {
        let token = layout_write(&app.step(AppEvent::Frames(FramesEvent::Set(id, change))).effects());
        app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    };
    let placed = |app: &App| app.pages().placements().iter().find(|placement| placement.id == id).unwrap().clone();
    let menu = |app: &App| Catalogue::shown(&entry, &placed(app).options).iter().map(|option| option.name.clone()).collect::<Vec<_>>();

    assert_eq!(menu(&app), ["kind", "split"], "an option whose rule fails is not in the menu, nor one shown by a hidden option");
    set(&mut app, Change::Option("split".into(), OptionValue::Toggle(true)));
    assert_eq!(menu(&app), ["kind", "split", "names"], "an option shown by a switch appears once the switch is on");
    set(&mut app, Change::Option("names".into(), OptionValue::Toggle(false)));
    set(&mut app, Change::Option("kind".into(), OptionValue::Choice("ships".into())));
    assert_eq!(menu(&app), ["kind", "country"], "one of several values shows an option, and the switch and what it shows leave the menu");
    assert_eq!((placed(&app).options["split"].clone(), placed(&app).options["names"].clone()), (OptionValue::Toggle(true), OptionValue::Toggle(false)), "a hidden option keeps the value it holds in the layout");
    assert!(catalogue.resolve_country(&placed(&app), crate::country::Followed::Player, Some("AAA")).is_some(), "a shown country option is the widget's country");
    set(&mut app, Change::Option("kind".into(), OptionValue::Choice("both".into())));
    assert_eq!(menu(&app), ["kind", "split", "names"], "shown again, each option holds the value it kept");
    assert_eq!(catalogue.resolve_country(&placed(&app), crate::country::Followed::Player, Some("AAA")), None, "a hidden country option binds no country");

    set(&mut app, Change::Option("kind".into(), OptionValue::Choice("convoys".into())));
    let saved: PagesDocument = serde_json::from_str(&serde_json::to_string(app.pages().document()).unwrap()).unwrap();
    let restored = saved.shown().layout().placements.iter().find(|placement| placement.id == id).unwrap();
    assert_eq!(restored.options["split"], OptionValue::Toggle(true), "a saved layout carries a hidden option's value");
    let before = placed(&app);
    let token = layout_write(&app.step(AppEvent::ResetWidget(id)).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    assert_eq!(placed(&app).options["split"], OptionValue::Toggle(false), "Reset widget returns a hidden option to its default like any option");
    assert_eq!(menu(&app), ["kind", "split"]);
    let token = layout_write(&app.step(AppEvent::Frames(FramesEvent::Undo)).effects());
    app.step(AppEvent::LayoutsWrite(SaveEvent::Written(token)));
    assert_eq!(placed(&app), before, "undoing the reset brings back the hidden value with the rest");
}

fn start_with(notes: crate::session::CampaignNotes) -> (App, Vec<AppEffect>) {
    let mut settings = Settings::default();
    settings.folders.recordings = Some(PathBuf::from("/recordings"));
    App::new(Start { catalogue: catalogue(), pages: Restored::Missing, settings: Restored::Read(settings), notes: Restored::Read(notes), updates_off: None, content_ready: true, launch: None, session: Default::default(), set_aside: Default::default(), paths: PathSyntax::Unix, grid: GRID })
}

fn notes_written(effects: &[AppEffect]) -> Option<crate::session::CampaignNotes> {
    effects.iter().rev().find_map(|effect| match effect {
        AppEffect::Notes(SaveEffect::Write { document, .. }) => Some(document.0.clone()),
        _ => None,
    })
}

#[test]
fn opening_from_the_library_shows_the_campaign_opened_in_one_step() {
    let mut app = start();
    let first = open(&mut app, 0);
    let (second, token) = opening(&app.step(AppEvent::Open(path(1))).effects());
    assert_eq!(app.campaigns().shown_role(), Some(second), "the campaign asked for is the one shown, while it opens");
    app.step(AppEvent::Campaign(second, CampaignEvent::Opened { token, recording: recording(&path(1), 2) }));
    assert_eq!(app.campaigns().shown().map(|(recording, _)| recording.path.clone()), Some(path(1)));
    assert!(app.step(AppEvent::Open(path(0))).applied(), "an open campaign is shown by opening it again");
    assert_eq!(app.campaigns().shown_role(), Some(first));
    assert_eq!(app.step(AppEvent::Open(path(0))), Outcome::Ignored(Ignored::Unchanged));
}

#[test]
fn a_chosen_history_is_saved_with_the_recording_and_restored_when_it_is_opened_again() {
    let mut app = start();
    let role = open(&mut app, 0);
    assert_eq!(app.campaigns().shown().map(|(_, branch)| branch.id), Some(1), "the main history is shown first");
    let chosen = app.step(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(0))).effects();
    let notes = notes_written(&chosen).expect("the choice is saved");
    let id = app.campaigns().shown().map(|(recording, _)| recording.id.clone()).unwrap();
    assert_eq!(notes.of(&id).and_then(|notes| notes.branch), Some(0));
    let (mut again, _) = start_with(notes);
    open(&mut again, 0);
    assert_eq!(again.campaigns().shown().map(|(_, branch)| branch.id), Some(0), "opened again, it shows the history chosen");
    assert_eq!(again.sample().map(|sample| sample.branch), Some(0), "and the one clock plays it");
}

#[test]
fn a_changed_parent_makes_the_map_again_on_the_one_selection_the_campaign_holds() {
    use crate::map::{MapEffect, MapSurface};
    let mut app = start();
    let role = open(&mut app, 0);
    let held = app.campaigns().slot(role).and_then(crate::session::Slot::selection).unwrap();
    let showing = app.map().showing().cloned().unwrap();
    assert_eq!((&showing.recording, &showing.revision, showing.branch, &showing.joins), (&held.recording, &held.revision, held.branch, &held.joins), "the map is given the campaign's own selection");
    let effects = app.step(AppEvent::ChooseJoin { role, segment: "s1".into(), parent: Some("p1".into()) }).effects();
    let (_, token) = opening(&effects);
    assert!(effects.iter().any(|e| matches!(e, AppEffect::Map(MapSurface::Page, MapEffect::Destroy { .. }))), "the picture of the old selection is not kept while the new one opens: {effects:?}");
    let opened = app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) })).effects();
    let created: Vec<_> = opened.iter().filter_map(|e| match e { AppEffect::Map(MapSurface::Page, MapEffect::Create { showing, .. }) => Some(showing.clone()), _ => None }).collect();
    let now = app.campaigns().slot(role).and_then(crate::session::Slot::selection).unwrap();
    assert_eq!(now.joins, crate::session::Joins::from([("s1".to_owned(), "p1".to_owned())]));
    assert_eq!(created.iter().map(|showing| (&showing.joins, showing.branch)).collect::<Vec<_>>(), [(&now.joins, now.branch)], "the map is made again on the new selection: {opened:?}");
}

#[test]
fn back_from_settings_returns_to_the_page_it_was_entered_from() {
    use crate::app::Section;
    let mut app = start();
    open(&mut app, 0);
    app.step(AppEvent::Go(Location::Analytics));
    app.step(AppEvent::Go(Location::Settings(Section::Folders)));
    app.step(AppEvent::Go(Location::Settings(Section::Appearance)));
    assert_eq!(app.back(), Location::Analytics, "moving between settings sections keeps where they were entered from");
    app.step(AppEvent::Go(app.back()));
    assert_eq!(app.location(), Location::Analytics);
    app.step(AppEvent::Go(Location::Map));
    app.step(AppEvent::Go(Location::Settings(Section::Folders)));
    assert_eq!(app.back(), Location::Map);
}

#[test]
fn leaving_saves_the_campaigns_place_and_the_next_start_resumes_it_paused() {
    use crate::country::{HeaderEffect, HeaderEvent};
    use crate::session::{Last, Pick, Place};
    let mut app = start();
    let role = open(&mut app, 0);
    let chosen = app.step(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(0))).effects();
    let Some(token) = chosen.iter().find_map(|effect| match effect { AppEffect::Notes(SaveEffect::Write { token, .. }) => Some(*token), _ => None }) else { panic!("{chosen:?}") };
    app.step(AppEvent::NotesWrite(SaveEvent::Written(token)));
    app.step(AppEvent::Playback(PlaybackEvent::Seek(30)));
    let picked = app.step(AppEvent::Header(role, HeaderEvent::Pick { tag: "GER".into(), slot: 3 })).effects();
    let [AppEffect::Header(_, HeaderEffect::Resolve { token, .. })] = picked[..] else { panic!("{picked:?}") };
    app.step(AppEvent::Header(role, HeaderEvent::Resolved { token, holder: Some("GER".into()) }));
    app.step(AppEvent::Go(Location::Analytics));
    app.step(AppEvent::Playback(PlaybackEvent::Play));
    app.step(AppEvent::Tick(0.5));
    let hour = app.sample().unwrap().hour();
    let left = app.step(AppEvent::Leave(Leave::Close)).effects();
    let notes = notes_written(&left).expect("leaving saves where the campaign was");
    let id = app.campaigns().shown().map(|(recording, _)| recording.id.clone()).unwrap();
    assert_eq!(notes.last, Some(Last { path: path(0), recording: id.clone(), location: Location::Analytics }));
    assert_eq!(notes.of(&id).and_then(|notes| notes.place.clone()), Some(Place { hour, header: Some(Pick { tag: "GER".into(), slot: 3 }) }));

    let (mut again, effects) = start_with(notes);
    assert_eq!(again.location(), Location::Analytics, "the next start goes to the page it was left on");
    let (role, token) = opening(&effects);
    let opened = again.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) })).effects();
    let sample = again.sample().unwrap();
    assert_eq!((sample.branch, sample.hour(), sample.playing), (0, hour, false), "on the history and hour it was left at, paused");
    assert!(opened.iter().any(|e| matches!(e, AppEffect::Header(r, HeaderEffect::Resolve { slot: 3, branch: 0, hour: h, .. }) if *r == role && *h == hour)), "the header country is asked for again at that hour: {opened:?}");
}

#[test]
fn a_last_campaign_that_cannot_be_opened_is_named_and_its_place_is_kept() {
    use crate::session::{CampaignNotes, Last};
    let gone = PathBuf::from("/recordings/gone.battleplan");
    let last = Last { path: gone.clone(), recording: crate::session::RecordingId("gone".into()), location: Location::Map };
    let (mut app, effects) = start_with(CampaignNotes { last: Some(last.clone()), ..CampaignNotes::default() });
    let (role, token) = opening(&effects);
    app.step(AppEvent::Campaign(role, CampaignEvent::NotOpened { token, why: format!("The recording {} isn’t there any more.", gone.display()), gone: true }));
    assert!(matches!(app.campaigns().slot(role).map(crate::session::Slot::state), Some(Campaign::Failed { why, .. }) if why.contains("gone.battleplan")), "the failure names the file");
    let left = app.step(AppEvent::Leave(Leave::Close)).effects();
    assert_eq!(notes_written(&left).map_or_else(|| app.notes().value().last.clone(), |notes| notes.last), Some(last), "the saved place is kept for when the file comes back");
}

#[test]
fn aircraft_selection_persists_per_campaign_and_role_or_revision_switch_never_leaks_the_old_model() {
    use crate::map::{AircraftState, AircraftStatus, CameraMode, MapEffect, MapEvent, MapSurface, ViewerChange};
    use crate::session::NoteEdit;
    let mut app = start();
    let role_a = open(&mut app, 0);
    let id_a = app.campaigns().shown().map(|(recording, _)| recording.id.clone()).unwrap();
    let token_a = match app.map().state() {
        crate::map::MapView::Creating { token, .. } => *token,
        other => panic!("expected creating page map: {other:?}"),
    };
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: token_a }));

    let camera = app.map().camera().with_mode(CameraMode::Fly).with_aircraft(Some("zz_kestrel_entity".into()));
    let effects = app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera))).effects();
    let written = notes_written(&effects).expect("selecting an aircraft persists through NoteEdit::Aircraft");
    assert_eq!(written.of(&id_a).and_then(|notes| notes.aircraft.as_deref()), Some("zz_kestrel_entity"));
    assert!(effects.iter().any(|e| matches!(e, AppEffect::Map(MapSurface::Page, MapEffect::Configure { camera, .. }) if camera.aircraft.as_deref() == Some("zz_kestrel_entity"))));
    let gen_a = app.map().generation();
    app.step(AppEvent::Map(
        MapSurface::Page,
        MapEvent::Changed {
            token: token_a,
            generation: gen_a,
            change: ViewerChange::Aircraft(AircraftStatus { aircraft: Some("zz_kestrel_entity".into()), state: AircraftState::Ready }),
        },
    ));
    assert!(app.map().feedback().aircraft.is_some());

    let role_b = open(&mut app, 1);
    let id_b = app.campaigns().slot(role_b).and_then(|slot| slot.shown()).map(|(recording, _)| recording.id.clone()).unwrap();
    app.step(AppEvent::Note(NoteEdit::Aircraft(id_b.clone(), Some("zz_falcon_entity".into()))));

    let switched = app.step(AppEvent::Show(role_b)).effects();
    let created_b = switched
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Create { token, camera, .. }) => Some((*token, camera.clone())),
            _ => None,
        })
        .expect("role switch recreates the page map for the new campaign");
    assert_eq!(created_b.1.aircraft.as_deref(), Some("zz_falcon_entity"), "role switch passes the target campaign's aircraft to Create and never leaks the previous campaign's model");
    assert_eq!(app.map().feedback().aircraft, None, "role switch clears previous campaign's aircraft feedback");
    assert!(!switched.iter().any(|e| matches!(e, AppEffect::Map(MapSurface::Page, MapEffect::Configure { token, .. }) if *token == token_a)), "dying campaign map receives no spurious Configure");

    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token: created_b.0 }));
    let ejected = app.step(AppEvent::Map(MapSurface::Page, MapEvent::Camera(app.map().camera().with_aircraft(None)))).effects();
    assert_eq!(app.notes().value().of(&id_b).and_then(|notes| notes.aircraft.as_deref()), None, "eject clears saved aircraft for the active campaign");
    assert_eq!(app.notes().value().of(&id_a).and_then(|notes| notes.aircraft.as_deref()), Some("zz_kestrel_entity"), "ejecting in campaign B preserves campaign A's saved aircraft");
    assert!(ejected.iter().any(|e| matches!(e, AppEffect::Map(MapSurface::Page, MapEffect::Configure { camera, .. }) if camera.aircraft.is_none())));

    let back = app.step(AppEvent::Show(role_a)).effects();
    let created_back = back
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Map(MapSurface::Page, MapEffect::Create { camera, .. }) => Some(camera.clone()),
            _ => None,
        })
        .expect("switching back to role A recreates map with A's aircraft");
    assert_eq!(created_back.aircraft.as_deref(), Some("zz_kestrel_entity"));

    let rev_role = revision_at(&mut app, "/recordings/rev-two.battleplan", "rev-2", 48);
    let rev_switch = app.step(AppEvent::Show(rev_role)).effects();
    assert!(rev_switch.iter().any(|effect| matches!(effect, AppEffect::Map(MapSurface::Page, MapEffect::Create { camera, showing, .. }) if showing.revision == "rev-2" && camera.aircraft.is_none())), "switching to a different recording revision recreates the map with its own saved aircraft");
}

fn map_tiles(app: &mut App, count: usize) -> Vec<crate::layout::PlacementId> {
    app.step(AppEvent::Pages(PagesEvent::Edit));
    for _ in 0..count {
        app.step(AppEvent::Pages(PagesEvent::Picker));
        assert!(app.step(AppEvent::Pages(PagesEvent::Add(view("map")))).applied());
    }
    app.step(AppEvent::Pages(PagesEvent::Back));
    assert!(app.step(AppEvent::Pages(PagesEvent::Done)).applied());
    let catalogue = app.pages().catalogue().clone();
    app.pages().placements().iter().filter(|p| catalogue.view(&p.view).is_some_and(|entry| entry.map)).map(|p| p.id).collect()
}

fn made_and_dropped(effects: &[AppEffect]) -> (usize, usize) {
    use crate::map::MapEffect;
    let made = effects.iter().filter(|e| matches!(e, AppEffect::Map(_, MapEffect::Create { .. }))).count();
    let dropped = effects.iter().filter(|e| matches!(e, AppEffect::Map(_, MapEffect::Destroy { .. }))).count();
    (made, dropped)
}

fn window_made(app: &mut App, effects: &[AppEffect]) -> Token {
    use crate::map::{PopOutEffect, PopOutEvent};
    let token = effects.iter().find_map(|e| match e { AppEffect::PopOut(PopOutEffect::Make { token }) => Some(*token), _ => None }).unwrap_or_else(|| panic!("the pop-out window is asked for: {effects:?}"));
    assert!(app.step(AppEvent::PopOut(PopOutEvent::Made { token })).applied());
    token
}

#[test]
fn the_one_map_moves_between_the_map_page_tiles_the_battle_window_and_the_pop_out_and_is_made_once() {
    use crate::map::{MapEffect, MapEvent, MapSurface, PopOutEvent, Shows};
    let mut app = start();
    let mut all = Vec::new();
    let mut step = |app: &mut App, event: AppEvent| {
        let effects = app.step(event).effects();
        all.extend(effects.iter().cloned());
        effects
    };
    let (role, token) = opening(&step(&mut app, AppEvent::Load(path(0))));
    let opened = step(&mut app, AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&path(0), 2) }));
    let map = opened.iter().find_map(|e| match e { AppEffect::Map(MapSurface::Page, MapEffect::Create { token, .. }) => Some(*token), _ => None }).expect("the Map page makes the map");
    step(&mut app, AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map }));
    assert_eq!(app.map_place(), Some(MapSurface::Page));
    let tiles = map_tiles(&mut app, 2);
    let [first, second] = tiles[..] else { panic!("two map tiles: {tiles:?}") };
    step(&mut app, AppEvent::Go(Location::Analytics));
    assert_eq!(app.map_place(), Some(MapSurface::Widget(first)), "the first map tile in layout order has the map");
    let mut assigned = app.clone();
    let other = open(&mut assigned, 1);
    let assign = |id| AppEvent::Frames(FramesEvent::Set(id, Change::Reads(Reads::Role(other))));
    assigned.step(AppEvent::MapHere(second));
    assigned.step(AppEvent::MapHere(first));
    assert!(assigned.step(assign(first)).applied());
    assert_eq!(assigned.pages().placement(first).unwrap().reads, Reads::Role(other));
    assert_eq!(assigned.map_place(), Some(MapSurface::Widget(second)), "a chosen tile assigned elsewhere yields to the first eligible map");
    assert_eq!(assigned.step(AppEvent::MapHere(first)), Outcome::Ignored(Ignored::NotNow));
    assert!(assigned.step(assign(second)).applied());
    assert_eq!(assigned.map_place(), None, "no tile can show this role's map");
    assigned.step(AppEvent::Show(other));
    assert_eq!(assigned.map_place(), Some(MapSurface::Widget(first)), "both tiles can show the other role's map");
    assert_eq!(app.map_shows(MapSurface::Widget(second)), Shows::Plate { at: MapSurface::Widget(first) }, "the second tile shows the plate, never refused");
    assert_eq!(app.map_shows(MapSurface::Page), Shows::Plate { at: MapSurface::Widget(first) });
    step(&mut app, AppEvent::MapHere(second));
    assert_eq!(app.map_place(), Some(MapSurface::Widget(second)), "Show map here moves the map to that tile");
    assert_eq!(app.map_shows(MapSurface::Widget(first)), Shows::Plate { at: MapSurface::Widget(second) });
    assert_eq!(app.step(AppEvent::MapHere(second)), Outcome::Ignored(Ignored::Unchanged));
    step(&mut app, AppEvent::Go(Location::Map));
    step(&mut app, AppEvent::Go(Location::Analytics));
    assert_eq!(app.map_place(), Some(MapSurface::Widget(second)), "the page keeps the tile chosen for it");
    let popping = step(&mut app, AppEvent::PopOut(PopOutEvent::Open));
    assert_eq!(app.map_place(), Some(MapSurface::Widget(second)), "the source keeps playing until the window is made");
    window_made(&mut app, &popping);
    assert_eq!(app.map_place(), Some(MapSurface::PopOut));
    for surface in [MapSurface::Widget(first), MapSurface::Widget(second), MapSurface::Page, MapSurface::Battle] {
        assert_eq!(app.map_shows(surface), Shows::Plate { at: MapSurface::PopOut }, "{surface:?} does not play while the pop-out has the map");
    }
    step(&mut app, AppEvent::Go(Location::Map));
    assert_eq!(app.map_shows(MapSurface::Page), Shows::Plate { at: MapSurface::PopOut });
    step(&mut app, AppEvent::Go(Location::Settings(crate::app::Section::Folders)));
    assert_eq!(app.map_place(), Some(MapSurface::PopOut), "the pop-out keeps the map while the app shows Settings");
    step(&mut app, AppEvent::Go(Location::Analytics));
    step(&mut app, AppEvent::PopOut(PopOutEvent::Close));
    assert_eq!(app.map_place(), Some(MapSurface::Widget(second)), "bringing the map back returns it to the place on screen");
    step(&mut app, AppEvent::MapBorrowed(true));
    assert_eq!(app.map_place(), Some(MapSurface::Battle));
    step(&mut app, AppEvent::MapBorrowed(false));
    assert_eq!(app.map_place(), Some(MapSurface::Widget(second)));
    assert_eq!(made_and_dropped(&all), (1, 0), "every move kept the one map: {all:?}");
    assert_eq!(app.map().kind(), "ready");
    let over = app.step(AppEvent::Go(Location::Settings(crate::app::Section::Folders))).effects();
    assert_eq!((made_and_dropped(&over), app.map_place()), ((0, 0), Some(MapSurface::Widget(second))), "Settings opens over the page, so the tile keeps the map under it");
}

#[test]
fn the_pop_out_open_over_a_dashboard_page_with_a_map_tile_leaves_the_tile_a_plate_and_bringing_it_back_closes_the_window() {
    use crate::map::{MapEvent, MapSurface, PopOutEffect, PopOutEvent, Shows};
    let mut app = start();
    open(&mut app, 0);
    let Some(token) = app.map().awaiting().first().copied() else { panic!("{:?}", app.map()) };
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token }));
    let popping = app.step(AppEvent::PopOut(PopOutEvent::Open)).effects();
    window_made(&mut app, &popping);
    let tiles = map_tiles(&mut app, 1);
    let switched = app.step(AppEvent::Go(Location::Analytics)).effects();
    assert_eq!(made_and_dropped(&switched), (0, 0), "{switched:?}");
    assert_eq!(app.map_shows(MapSurface::Widget(tiles[0])), Shows::Plate { at: MapSurface::PopOut }, "the tile does not play while the pop-out has the map");
    assert_eq!(app.step(AppEvent::MapHere(tiles[0])), Outcome::Ignored(Ignored::NotNow), "a tile cannot take the map from the pop-out: its plate brings the map back instead");
    let back = app.step(AppEvent::PopOut(PopOutEvent::Close)).effects();
    assert!(back.iter().any(|e| matches!(e, AppEffect::PopOut(PopOutEffect::Drop { .. }))), "{back:?}");
    assert_eq!(made_and_dropped(&back), (0, 0));
    assert_eq!(app.map_place(), Some(MapSurface::Widget(tiles[0])), "Bring map back closes the window and the tile plays");
}

#[test]
fn the_pop_out_closed_by_the_os_lost_with_its_monitor_or_across_a_device_loss_returns_or_keeps_the_one_map() {
    use crate::map::{MapEffect, MapEvent, MapSurface, PopOutEffect, PopOutEvent, Shows};
    let mut app = start();
    open(&mut app, 0);
    let Some(token) = app.map().awaiting().first().copied() else { panic!("{:?}", app.map()) };
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token }));
    let popping = app.step(AppEvent::PopOut(PopOutEvent::Open)).effects();
    window_made(&mut app, &popping);
    let os = app.step(AppEvent::PopOut(PopOutEvent::Close)).effects();
    assert!(os.iter().any(|e| matches!(e, AppEffect::PopOut(PopOutEffect::Drop { .. }))), "the window's own close button drops it: {os:?}");
    assert!(os.contains(&AppEffect::Map(MapSurface::PopOut, MapEffect::PointerGone)), "the returned map forgets the pop-out hover without waiting for another mouse move: {os:?}");
    assert_eq!((app.map_place(), made_and_dropped(&os)), (Some(MapSurface::Page), (0, 0)));
    let popping = app.step(AppEvent::PopOut(PopOutEvent::Open)).effects();
    let window = window_made(&mut app, &popping);
    let lost = app.step(AppEvent::PopOut(PopOutEvent::Lost { token: window, why: "The window can’t be drawn any more.".into() })).effects();
    assert!(lost.iter().any(|e| matches!(e, AppEffect::PopOut(PopOutEffect::Drop { .. }))), "{lost:?}");
    assert!(lost.contains(&AppEffect::Map(MapSurface::PopOut, MapEffect::PointerGone)));
    assert_eq!((app.popout().kind(), app.map_place(), made_and_dropped(&lost)), ("failed", Some(MapSurface::Page), (0, 0)), "the map comes home and the window's failure is shown there");
    assert_eq!(app.map_shows(MapSurface::Page), Shows::Live);
    let again = app.step(AppEvent::PopOut(PopOutEvent::Retry)).effects();
    let window = window_made(&mut app, &again);
    assert_eq!(app.map_place(), Some(MapSurface::PopOut));
    assert_eq!(app.step(AppEvent::PopOut(PopOutEvent::NextMonitor)).effects(), [AppEffect::PopOut(PopOutEffect::NextMonitor { token: window })]);
    app.step(AppEvent::PopOut(PopOutEvent::NotMoved { token: window, why: "Only one monitor is connected.".into() }));
    assert_eq!(app.popout().refused(), Some("Only one monitor is connected."));
    assert_eq!(app.step(AppEvent::PopOut(PopOutEvent::Retry)).effects(), [AppEffect::PopOut(PopOutEffect::NextMonitor { token: window })], "a refused move is retried");
    app.step(AppEvent::PopOut(PopOutEvent::Moved { token: window }));
    assert_eq!(app.popout().refused(), None);
    let Some(map) = app.map().awaiting().first().copied() else { panic!() };
    let gone = app.step(AppEvent::Map(MapSurface::PopOut, MapEvent::Stopped { token: map, why: "The graphics device was lost.".into() })).effects();
    assert_eq!((app.map().kind(), app.popout().kind(), app.map_place()), ("failed", "open", Some(MapSurface::PopOut)), "a device loss stops the map; the window stays and shows the failure: {gone:?}");
    let retried = app.step(AppEvent::Map(MapSurface::PopOut, MapEvent::Retry)).effects();
    assert_eq!(made_and_dropped(&retried), (1, 0), "Try again makes the one map again, in the pop-out");
}

#[test]
fn the_cursor_follows_the_map_into_the_pop_out() {
    use crate::input::InputEffect;
    use crate::map::{MapEvent, MapSurface, PopOutEvent};
    let mut app = start();
    open(&mut app, 0);
    let Some(token) = app.map().awaiting().first().copied() else { panic!() };
    app.step(AppEvent::Map(MapSurface::Page, MapEvent::Created { token }));
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Map(0))));
    assert_eq!(app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(0), on: true })).effects(), [AppEffect::Input(InputEffect::Grab(true))]);
    let popping = app.step(AppEvent::PopOut(PopOutEvent::Open)).effects();
    let made = {
        let token = popping.iter().find_map(|e| match e { AppEffect::PopOut(crate::map::PopOutEffect::Make { token }) => Some(*token), _ => None }).unwrap();
        app.step(AppEvent::PopOut(PopOutEvent::Made { token })).effects()
    };
    assert!(made.contains(&AppEffect::Input(InputEffect::Grab(false))), "the page's grab ends when the map leaves it: {made:?}");
    assert_eq!(app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(0), on: true })), Outcome::Ignored(Ignored::NotNow), "the Map page holds no map to grab for");
    app.step(AppEvent::Input(InputEvent::Focus(Surface::Map(1))));
    assert_eq!(app.step(AppEvent::Input(InputEvent::Grab { surface: Surface::Map(1), on: true })).effects(), [AppEffect::Input(InputEffect::Grab(true))], "the pop-out's map takes the cursor");
}

#[test]
fn launch_options_choose_the_history_hour_and_camera_of_the_launched_recording_and_name_what_they_cannot() {
    use crate::app::Launch;
    use crate::map::{MapEffect, Place};
    let launched = |launch: Launch| {
        let mut settings = Settings::default();
        settings.folders.recordings = Some(PathBuf::from("/recordings"));
        let at = launch.recording.clone();
        let (mut app, effects) = App::new(Start { catalogue: catalogue(), pages: Restored::Missing, settings: Restored::Read(settings), notes: Restored::Missing, updates_off: None, content_ready: true, launch: Some(launch), session: Default::default(), set_aside: Default::default(), paths: PathSyntax::Unix, grid: GRID });
        let (role, token) = opening(&effects);
        let opened = app.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: recording(&at, 2) })).effects();
        let kept = opened.iter().find_map(|effect| match effect {
            AppEffect::Map(_, MapEffect::Create { kept, .. }) => Some(kept.place),
            _ => None,
        });
        (app, kept)
    };
    let place = Place { x: 1200.0, z: 800.0, height: 450.0 };
    let (app, kept) = launched(Launch { recording: path(1), branch: Some(0), hour: Some(30), camera: Some(place), ..Default::default() });
    assert_eq!(app.campaigns().shown().map(|(_, branch)| branch.id), Some(0), "--branch opens that history, not the main one");
    assert_eq!(app.sample().map(|sample| sample.hour()), Some(30), "--hour opens the clock there");
    assert_eq!(kept, Some(Some(place)), "--camera is where the map opens");
    assert!(app.notices().shown().is_empty(), "{:?}", app.notices().shown());

    let (app, kept) = launched(Launch { recording: path(1), branch: Some(7), hour: Some(999), ..Default::default() });
    assert_eq!(app.campaigns().shown().map(|(_, branch)| branch.id), Some(1), "a history the recording does not hold leaves the usual one");
    assert_eq!(app.sample().map(|sample| sample.hour()), Some(100), "an hour the history does not hold leaves the usual start");
    assert_eq!(kept, Some(None));
    let texts: Vec<&str> = app.notices().shown().iter().map(|notice| notice.text.as_str()).collect();
    assert_eq!(texts, [crate::app::no_launch_branch(7).as_str(), crate::app::no_launch_hour(1, 999).as_str()], "each option it cannot use is named");
}

#[test]
fn launching_a_loaded_campaign_applies_its_history_and_hour_even_when_another_campaign_was_shown() {
    let mut app = start();
    let first = open(&mut app, 0);
    let second = open(&mut app, 1);
    app.step(AppEvent::Show(second));
    for hour in [30, 35] {
        let launch = crate::app::Launch { recording: path(0), branch: Some(0), hour: Some(hour), ..Default::default() };
        app.step(AppEvent::Launch(Box::new(launch)));
        assert_eq!(app.campaigns().shown_role(), Some(first));
        assert_eq!(app.sample().map(|sample| (sample.branch, sample.hour())), Some((0, hour)));
    }
}

#[test]
fn a_failed_launch_cannot_set_the_history_of_the_next_recording_in_that_slot() {
    let mut app = start();
    let launch = crate::app::Launch { recording: path(0), branch: Some(0), hour: Some(30), ..Default::default() };
    let (role, token) = opening(&app.step(AppEvent::Launch(Box::new(launch))).effects());
    app.step(AppEvent::Campaign(role, CampaignEvent::NotOpened { token, why: "damaged".into(), gone: false }));
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    assert_eq!(open(&mut app, 1), role);
    assert_eq!(app.sample().map(|sample| (sample.branch, sample.hour())), Some((1, 100)));
}

fn on_the_dashboard() -> (App, Role) {
    let mut app = start();
    let role = open(&mut app, 0);
    app.step(AppEvent::Go(Location::Analytics));
    (app, role)
}

fn expand(app: &mut App, id: crate::layout::PlacementId) -> Outcome<AppEffect> {
    app.step(AppEvent::Expand(crate::frame::Expand::Toggle(id)))
}

#[test]
fn one_widget_per_page_expands_a_second_takes_its_place_and_the_same_one_restores() {
    let (mut app, _) = on_the_dashboard();
    let [first, second] = [0, 1].map(|at| app.pages().placements()[at].id);
    assert_eq!(app.expanded(), None);
    let effects = expand(&mut app, first).effects();
    assert_eq!(app.expanded(), Some(first));
    assert_eq!(app.input().focus(), Surface::Widget(first), "the keys go to the expanded widget at once: {effects:?}");
    expand(&mut app, second);
    assert_eq!(app.expanded(), Some(second), "expanding a second widget restores the first");
    expand(&mut app, second);
    assert_eq!(app.expanded(), None, "the same control restores it");
    assert_eq!(app.input().focus(), Surface::Widget(second), "and the keys stay with the widget it restored");
    assert_eq!(app.step(AppEvent::Expand(crate::frame::Expand::Restore)), Outcome::Ignored(Ignored::Unchanged), "nothing to restore");
    expand(&mut app, first);
    assert!(app.step(AppEvent::Expand(crate::frame::Expand::Restore)).applied());
    assert_eq!(app.expanded(), None);
    assert_eq!(expand(&mut app, crate::layout::PlacementId(999)), Outcome::refuse(crate::pages::NO_WIDGET), "a widget not on the page is refused by name");
}

#[test]
fn each_page_keeps_its_expanded_widget_in_memory_until_the_campaign_closes_and_the_pages_file_never_hears_of_it() {
    let (mut app, role) = on_the_dashboard();
    let land = crate::layout::PageId("land".into());
    let overview = app.pages().shown().clone();
    let first = app.pages().placements()[0].id;
    let written = serde_json::to_vec(app.pages().document()).unwrap();
    let effects = expand(&mut app, first).effects();
    assert!(!effects.iter().any(|effect| matches!(effect, AppEffect::Layouts(_))), "expanding writes nothing: {effects:?}");
    assert_eq!(serde_json::to_vec(app.pages().document()).unwrap(), written, "the pages document is byte for byte what it was");
    assert_eq!(app.layouts().kind(), "saved");
    app.step(AppEvent::Pages(PagesEvent::Show(land.clone())));
    assert_eq!(app.expanded(), None, "another page shows its own grid");
    let table = app.pages().placements()[0].id;
    expand(&mut app, table);
    app.step(AppEvent::Pages(PagesEvent::Show(overview.clone())));
    assert_eq!(app.expanded(), Some(first), "coming back finds the page as it was left");
    app.step(AppEvent::Pages(PagesEvent::Show(land)));
    assert_eq!(app.expanded(), Some(table), "and each page keeps its own");
    app.step(AppEvent::Campaign(role, CampaignEvent::Close));
    open(&mut app, 0);
    app.step(AppEvent::Go(Location::Analytics));
    assert_eq!(app.expanded(), None, "closing the campaign forgets every page's");
    app.step(AppEvent::Pages(PagesEvent::Show(overview)));
    assert_eq!(app.expanded(), None);
}

#[test]
fn deleting_the_page_of_an_expanded_widget_forgets_it_and_the_other_pages_keep_theirs() {
    let (mut app, _) = on_the_dashboard();
    let land = crate::layout::PageId("land".into());
    let first = app.pages().placements()[0].id;
    expand(&mut app, first);
    app.step(AppEvent::Pages(PagesEvent::Show(land.clone())));
    let table = app.pages().placements()[0].id;
    expand(&mut app, table);
    app.step(AppEvent::Pages(PagesEvent::DeletePage(land.clone())));
    app.step(AppEvent::Pages(PagesEvent::Confirm));
    assert!(app.pages().document().page(&land).is_none());
    assert_eq!(app.expanded(), Some(first), "the page shown after the deletion keeps its own expanded widget");
    app.step(AppEvent::Pages(PagesEvent::ResetPages));
    app.step(AppEvent::Pages(PagesEvent::Show(land)));
    assert_eq!(app.pages().placements()[0].id, table, "the page comes back with a widget of the same id");
    assert_eq!(app.expanded(), None, "but the deleted page's expanded widget is forgotten");
}

#[test]
fn edit_and_add_widget_restore_first_and_edit_mode_never_expands() {
    let (mut app, _) = on_the_dashboard();
    let first = app.pages().placements()[0].id;
    expand(&mut app, first);
    assert!(app.step(AppEvent::Pages(PagesEvent::Edit)).applied());
    assert_eq!((app.expanded(), app.pages().kind()), (None, "editing"), "Edit restores, then edits");
    assert_eq!(expand(&mut app, first), Outcome::Ignored(Ignored::NotNow), "nothing expands while the layout is edited");
    assert_eq!(app.expanded(), None);
    app.step(AppEvent::Pages(PagesEvent::Done));
    expand(&mut app, first);
    assert!(app.step(AppEvent::Pages(PagesEvent::Picker)).applied());
    assert_eq!((app.expanded(), app.pages().kind()), (None, "picking"), "Add Widget restores, then opens the picker");
    app.step(AppEvent::Pages(PagesEvent::Back));
    app.step(AppEvent::Pages(PagesEvent::Done));
    expand(&mut app, first);
    app.step(AppEvent::Pages(PagesEvent::Add(view("chart"))));
    assert_eq!(app.expanded(), None, "a widget added to the page restores the expanded one so it can be seen");
}

#[test]
fn expanding_changes_no_setting_and_a_change_made_while_expanded_stays_after_restore() {
    let (mut app, _) = on_the_dashboard();
    let first = app.pages().placements()[0].clone();
    expand(&mut app, first.id);
    assert_eq!(app.pages().placement(first.id), Some(&first), "expanding is not a setting");
    app.step(AppEvent::Frames(FramesEvent::Set(first.id, Change::Zoom(150))));
    assert_eq!(app.expanded(), Some(first.id), "changing a setting keeps the widget expanded");
    expand(&mut app, first.id);
    assert_eq!(app.pages().placement(first.id).map(|placement| placement.zoom), Some(150), "a change made while expanded is a change to the widget");
}
