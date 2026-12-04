use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use playback_clock::Extent;

use crate::app::{App, AppEvent, Location, Section};
use crate::bake::{BakeEvent, Chain, Exit, Order, Part, Rebaked, Wants};
use crate::document::SaveEvent;
use crate::export::{ExportConfig, ExportEvent, Progress, Target};
use crate::files::{FilesEvent, ImageUse, Job};
use crate::frame::{FramesEvent, Popover};
use crate::input::{Button, Field, InputEvent, Key, Mods, PointerId, Surface};
use crate::layout::{Cell, Change, Countries, Group, LayoutId, OptionValue, PageId, PlacementId, PresetId, Reads, TimeMode};
use crate::leaving::{Leave, LeavingEvent};
use crate::library::{EditsEvent, Entry, Finished, Flags, Job as EditJob, LibraryEvent};
use crate::machine::{Kind, Token};
use crate::map::{Camera, CameraMode, MapEvent, MapSurface, MapToggles, PopOutEvent};
use crate::map_settings::{Counters, MapChange, MapChoices, MapScope, Sound, Switch, Texture, VisualMod};
use crate::notice::{About, Dismissal, NoticeEvent};
use crate::pages::{PagesEvent, SaveAs, Shift};
use crate::playback::{PlaybackEvent, Speed, Step};
use crate::session::{CampaignEvent, ColourSet, Faction, NoteEdit, RecordingId, Rgb, Role, SetEntry};
use crate::settings::{Settings, Theme, ThemeEvent};
use crate::snapshot::{Awaited, Request};
use crate::update::{Found, Offer, UpdateEvent};

use super::pages::view;
use super::session::recording;

fn token(n: u64) -> Token {
    Token::raw(n)
}

fn every_sendable_event() -> Vec<AppEvent> {
    let path = PathBuf::from("/campaigns/one.battleplan");
    let id = PlacementId(3);
    let role = Role(1);
    let theme = Theme { id: "dusk".into(), name: "Dusk".into(), dark: BTreeMap::from([("accent".into(), "#336699".into())]), light: BTreeMap::new() };
    let camera = Camera { mode: CameraMode::Fly, overlays: true, aircraft: Some("bomber".into()) };
    let recording = recording(&path, 2);
    let shown = crate::details::Shown { recording: recording.id.clone(), revision: recording.revision.clone(), branch: 1 };
    let mut events = vec![
        AppEvent::Go(Location::Map),
        AppEvent::Go(Location::Analytics),
        AppEvent::Go(Location::Settings(Section::Folders)),
        AppEvent::Go(Location::Settings(Section::Appearance)),
        AppEvent::Go(Location::Settings(Section::Graphics)),
        AppEvent::Go(Location::Settings(Section::Updates)),
        AppEvent::Go(Location::Settings(Section::Diagnostics)),
        AppEvent::Load(path.clone()),
        AppEvent::Open(path.clone()),
        AppEvent::Show(role),
        AppEvent::ChooseJoin { role, segment: "s1".into(), parent: Some("p1".into()) },
        AppEvent::ChooseJoin { role, segment: "s1".into(), parent: None },
        AppEvent::ResetWidget(id),
        AppEvent::Assign(id, PathBuf::from("other.battleplan")),
        AppEvent::ExportOf(Target::Map),
        AppEvent::ExportOf(Target::Widget(PageId("land".into()), id)),
        AppEvent::ExportOf(Target::Page(PageId("land".into()))),
        AppEvent::Leave(Leave::Close),
        AppEvent::Leave(Leave::Restart),
        AppEvent::Settings(Settings::default()),
        AppEvent::MapChoice(MapScope::Global, MapChange::Switch(Switch::Rivers, Some(false))),
        AppEvent::MapChoice(MapScope::Global, MapChange::Samples(Some(8))),
        AppEvent::MapChoice(MapScope::Global, MapChange::Texture(Some(Texture::Low))),
        AppEvent::MapChoice(MapScope::Global, MapChange::Volume(Sound::Music, Some(40))),
        AppEvent::MapChoice(MapScope::Global, MapChange::Fog(Some(false))),
        AppEvent::MapChoice(MapScope::Global, MapChange::Inherit),
        AppEvent::MapChoice(MapScope::Campaign(RecordingId("r1".into())), MapChange::Counters(Some(Counters::Countries(vec!["GER".into()])))),
        AppEvent::MapChoice(MapScope::Tile(id), MapChange::VisualMods(Some(vec![VisualMod { id: "mod/a.mod".into(), name: "A".into() }]))),
        AppEvent::FoldersChecked { token: token(3), refused: Some("The data folder is inside it.".into()) },
        AppEvent::Visible(true),
        AppEvent::Visible(false),
        AppEvent::Width(1400),
        AppEvent::Tick(0.25),
    ];
    events.extend(
        [
            CampaignEvent::Open(path.clone()),
            CampaignEvent::Retry,
            CampaignEvent::Close,
            CampaignEvent::ChooseBranch(1),
            CampaignEvent::Moved(vec![PathBuf::from("/moved/one.battleplan")]),
            CampaignEvent::Opened { token: token(1), recording },
            CampaignEvent::NotOpened { token: token(1), why: "Not a recording.".into() },
            CampaignEvent::Repointed { token: token(1), to: PathBuf::from("/moved/one.battleplan") },
            CampaignEvent::NotRepointed { token: token(1), why: "Another revision.".into() },
        ]
        .map(|event| AppEvent::Campaign(role, event)),
    );
    events.extend(
        [crate::country::HeaderEvent::Pick { tag: "GER".into(), slot: 3 }, crate::country::HeaderEvent::Follow, crate::country::HeaderEvent::Resolved { token: token(2), holder: Some("DDR".into()) }, crate::country::HeaderEvent::Resolved { token: token(2), holder: None }]
            .map(|event| AppEvent::Header(role, event)),
    );
    for surface in [MapSurface::Page, MapSurface::Widget(id), MapSurface::Battle, MapSurface::PopOut] {
        events.extend(
            [
                MapEvent::Retry,
                MapEvent::Camera(camera.clone()),
                MapEvent::Camera(Camera { mode: CameraMode::Walk, overlays: false, aircraft: None }),
                MapEvent::Camera(Camera::default()),
                MapEvent::Created { token: token(3) },
                MapEvent::NotCreated { token: token(3), why: "No adapter.".into() },
                MapEvent::Stopped { token: token(3), why: "The device was lost.".into() },
                MapEvent::Changed { token: token(3), generation: 1, change: crate::map::ViewerChange::Toggle(crate::map::MapSetting::Fog) },
                MapEvent::Changed { token: token(3), generation: 1, change: crate::map::ViewerChange::Camera { mode: CameraMode::Fly, overlays: true } },
            ]
            .map(|event| AppEvent::Map(surface, event)),
        );
    }
    events.extend(
        [
            PopOutEvent::Open,
            PopOutEvent::Close,
            PopOutEvent::NextMonitor,
            PopOutEvent::Retry,
            PopOutEvent::Made { token: token(4) },
            PopOutEvent::NotMade { token: token(4), why: "No window.".into() },
            PopOutEvent::Lost { token: token(4), why: "The window can’t be drawn any more.".into() },
            PopOutEvent::Moved { token: token(4) },
            PopOutEvent::NotMoved { token: token(4), why: "No other monitor.".into() },
        ]
        .map(AppEvent::PopOut),
    );
    events.push(AppEvent::MapHere(id));
    events.extend(crate::tests::details::sendable(&shown).into_iter().map(AppEvent::Details));
    for about in [About::Document("settings".into()), About::Refusal("playback".into()), About::NotBuilt("export".into()), About::Fact("bake".into())] {
        events.push(AppEvent::Notice(NoticeEvent::Dismiss(about.clone())));
        events.push(AppEvent::Notice(NoticeEvent::End(about.clone())));
        for dismissal in [Dismissal::ByUser, Dismissal::ByUserOrNext, Dismissal::BySender] {
            events.push(AppEvent::Notice(NoticeEvent::Post { about: about.clone(), text: "Preparing the widgets.".into(), dismissal }));
        }
    }
    let images = [ImageUse::Backdrop, ImageUse::WorkspaceBackdrop, ImageUse::SidebarIcon("library".into()), ImageUse::WidgetIcon("bars".into())];
    events.extend(images.map(|use_for| AppEvent::Files(FilesEvent::Start(Job::StoreImage { from: "/images/sky.png".into(), use_for }))));
    events.extend(
        [
            FilesEvent::Start(Job::ImportTheme { from: "/themes/dusk.json".into() }),
            FilesEvent::Start(Job::ExportTheme { theme: theme.clone(), to: "/themes/out.json".into() }),
            FilesEvent::Cancel,
            FilesEvent::Retry,
            FilesEvent::Dismiss,
            FilesEvent::Imported { token: token(4), theme: theme.clone() },
            FilesEvent::Exported { token: token(4) },
            FilesEvent::Stored { token: token(4), image: "img-1".into() },
            FilesEvent::NotDone { token: token(4), why: "Not an image.".into() },
        ]
        .map(AppEvent::Files),
    );
    events.extend(
        [
            LibraryEvent::Refresh,
            LibraryEvent::Retry,
            LibraryEvent::Listed { token: token(5), entries: vec![Entry { id: RecordingId("r1".into()), path, name: "One".into(), unread: None }] },
            LibraryEvent::NotListed { token: token(5), why: "The folder is gone.".into() },
        ]
        .map(AppEvent::Library),
    );
    events.extend(
        [
            EditsEvent::Do(EditJob::Rename { recording: RecordingId("r1".into()), path: "/recordings/one.battleplan".into(), name: "Plan Z".into() }),
            EditsEvent::Do(EditJob::Flag { recording: RecordingId("r1".into()), tag: Some("GER".into()) }),
            EditsEvent::Done { token: token(6), result: Ok(Finished { warning: None, flags: Some(Flags::from([(RecordingId("r1".into()), "GER".to_owned())])) }) },
            EditsEvent::Done { token: token(6), result: Err("Access is denied.".into()) },
            EditsEvent::Retry,
            EditsEvent::Dismiss,
        ]
        .map(AppEvent::Edits),
    );
    let recording_id = RecordingId("r1".into());
    events.extend(
        [
            NoteEdit::Rename(recording_id.clone(), "Plan Z".into()),
            NoteEdit::Flag(recording_id.clone(), Some("GER".into())),
            NoteEdit::Faction(recording_id.clone(), "axis".into(), Faction { colour: Some(Rgb(1, 2, 3)), name: Some("Axis".into()) }),
            NoteEdit::Counter(recording_id.clone(), "land".into(), vec!["GER".into()]),
            NoteEdit::Join(recording_id.clone(), "s1".into(), None),
            NoteEdit::Map(recording_id.clone(), MapToggles { fog: Some(false), choices: Box::new(MapChoices { switches: BTreeMap::from([(Switch::ShowAlliedPlans, true)]), ..MapChoices::default() }) }),
            NoteEdit::MapChoice(recording_id.clone(), MapChange::Switch(Switch::DayNight, Some(false))),
            NoteEdit::Aircraft(recording_id, None),
            NoteEdit::Shared("axis".into(), Some(Rgb(9, 9, 9))),
            NoteEdit::ColourSet(ColourSet { id: "c1".into(), name: "Classic".into(), entries: vec![SetEntry { faction: "axis".into(), colour: Rgb(4, 5, 6), name: None }] }),
            NoteEdit::DropColourSet("c1".into()),
        ]
        .map(AppEvent::Note),
    );
    events.extend([AppEvent::NotesWrite(SaveEvent::Retry), AppEvent::NotesWrite(SaveEvent::Written(token(6))), AppEvent::NotesWrite(SaveEvent::NotWritten(token(6), "The disk is full.".into()))]);
    events.extend([AppEvent::LayoutsWrite(SaveEvent::Retry), AppEvent::LayoutsWrite(SaveEvent::Written(token(6))), AppEvent::LayoutsWrite(SaveEvent::NotWritten(token(6), "The disk is full.".into()))]);
    events.extend([AppEvent::SettingsWrite(SaveEvent::Retry), AppEvent::SettingsWrite(SaveEvent::Written(token(6))), AppEvent::SettingsWrite(SaveEvent::NotWritten(token(6), "The disk is full.".into()))]);
    events.extend(
        [
            PlaybackEvent::Play,
            PlaybackEvent::Pause,
            PlaybackEvent::Toggle,
            PlaybackEvent::Seek(120),
            PlaybackEvent::Step(Step::HourBack),
            PlaybackEvent::Step(Step::HourOn),
            PlaybackEvent::Step(Step::DayBack),
            PlaybackEvent::Step(Step::DayOn),
            PlaybackEvent::Speed(Speed::at(5).unwrap()),
            PlaybackEvent::ScrubBegin(40.5),
            PlaybackEvent::ScrubMove(41.25),
            PlaybackEvent::ScrubEnd,
            PlaybackEvent::Tick(0.015625),
        ]
        .map(AppEvent::Playback),
    );
    let page = PageId("land".into());
    events.extend(
        [
            PagesEvent::Show(page.clone()),
            PagesEvent::AddPage,
            PagesEvent::BeginRename(page.clone()),
            PagesEvent::MovePage(page.clone(), Shift::Up),
            PagesEvent::MovePage(page.clone(), Shift::Down),
            PagesEvent::MovePage(page.clone(), Shift::To(0)),
            PagesEvent::DeletePage(page),
            PagesEvent::ResetPages,
            PagesEvent::ChooseLayout(LayoutId(2)),
            PagesEvent::DeleteLayout(LayoutId(2)),
            PagesEvent::Edit,
            PagesEvent::Done,
            PagesEvent::Discard,
            PagesEvent::Reset,
            PagesEvent::Confirm,
            PagesEvent::Back,
            PagesEvent::Picker,
            PagesEvent::Query("bars".into()),
            PagesEvent::Pick(view("bars")),
            PagesEvent::Add(view("bars")),
            PagesEvent::PickPreset(PresetId("bars:divisions".into())),
            PagesEvent::AddPreset(PresetId("bars:divisions".into())),
            PagesEvent::Move(id, 3, 4),
            PagesEvent::Resize(id, 6, 8),
            PagesEvent::Remove(id),
            PagesEvent::Name("Armies".into()),
            PagesEvent::Save(SaveAs::Update),
            PagesEvent::Save(SaveAs::New),
            PagesEvent::AddBelow { source: id, view: view("chart") },
        ]
        .map(AppEvent::Pages),
    );
    let placement = super::pages::catalogue().placement(&view("chart"), id, Some(Cell { x: 0, y: 0, w: 6, h: 6 })).unwrap();
    let changes = [
        Change::View(view("bars")),
        Change::Option("count".into(), OptionValue::Count(Some(10))),
        Change::Option("mode".into(), OptionValue::Choice("total".into())),
        Change::Option("stacked".into(), OptionValue::Toggle(true)),
        Change::Option("focus".into(), OptionValue::Country(Some("GER".into()))),
        Change::Option("compare".into(), OptionValue::Countries(vec!["GER".into(), "ENG".into()])),
        Change::Countries(Countries::Follow),
        Change::Countries(Countries::All),
        Change::Countries(Countries::All),
        Change::Countries(Countries::Group(Group::Humans)),
        Change::Countries(Countries::Group(Group::Faction("axis".into()))),
        Change::Countries(Countries::Group(Group::War("w1".into()))),
        Change::Countries(Countries::Group(Group::Top(5))),
        Change::Time(TimeMode::Follow),
        Change::Time(TimeMode::Campaign),
        Change::Time(TimeMode::Pin(40)),
        Change::Time(TimeMode::Range { from: 10, to: 90 }),
        Change::Title(Some("Armies".into())),
        Change::Title(None),
        Change::Zoom(150),
        Change::Reads(Reads::Shown),
        Change::Reads(Reads::Role(role)),
        Change::Map(MapToggles::default()),
        Change::MapChoice(MapChange::Fog(Some(false))),
        Change::Table(crate::table::TableChoices {
            height: Some(crate::table::RowHeight::Compact),
            bars: Some(crate::table::Bars::Sorted),
            rank: Some(true),
            sort: Some(crate::table::TableSort { column: "count".into(), descending: false }),
            order: vec!["count".into(), "name".into()],
            columns: [("name".to_owned(), crate::table::ColumnChoice { shown: Some(false), names: Some(true), width: Some(120) })].into(),
        }),
        Change::Settings(placement),
    ];
    events.extend(changes.map(|change| AppEvent::Frames(FramesEvent::Set(id, change))));
    events.extend([Popover::Settings, Popover::Countries, Popover::Time, Popover::View].map(|popover| AppEvent::Frames(FramesEvent::Open(id, popover))));
    events.extend([FramesEvent::Close, FramesEvent::Undo, FramesEvent::Tick(0.5)].map(AppEvent::Frames));
    let config = ExportConfig::new(Extent { first: 0, last: 50 });
    events.extend(
        [
            ExportEvent::Edit(ExportConfig { fps: crate::export::Fps::Thirty, quality: crate::export::Quality::Max, framing: crate::export::Framing::Portrait, ..config }),
            ExportEvent::Edit(ExportConfig { quality: crate::export::Quality::Standard, framing: crate::export::Framing::Viewport, ..config }),
            ExportEvent::Edit(ExportConfig { crop: crate::export::Crop { x: 0.25, y: 0.125, width: 0.5, height: 0.5 }, follow_pinned: true, date_stamp: false, audio: true, ..config }),
            ExportEvent::Viewport([1600, 900]),
            ExportEvent::Preview,
            ExportEvent::PreviewWhole,
            ExportEvent::PreviewShown { token: token(7) },
            ExportEvent::PreviewFailed { token: token(7), why: "No encoder.".into() },
            ExportEvent::Start,
            ExportEvent::Progress { token: token(7), progress: Progress { frame: 10, frames: 100, hour: 20, ..Progress::default() } },
            ExportEvent::Finished { token: token(7), output: "/videos/one.mp4".into(), warnings: vec!["Audio was skipped.".into()] },
            ExportEvent::NotFinished { token: token(7), why: "Cancelled.".into(), partial: Some(40) },
            ExportEvent::Destination("/videos/one.mp4".into()),
            ExportEvent::Picked { token: token(7), path: Some("/videos/two.mp4".into()) },
            ExportEvent::Picked { token: token(7), path: None },
            ExportEvent::SavePartial,
            ExportEvent::Reveal,
            ExportEvent::Cancel,
            ExportEvent::Retry,
            ExportEvent::Dismiss,
        ]
        .map(AppEvent::Export),
    );
    events.extend(
        [
            UpdateEvent::Check,
            UpdateEvent::Download,
            UpdateEvent::Tick(1.0),
            UpdateEvent::Checked { token: token(8), found: Found::UpToDate { version: "1.0.0".into() } },
            UpdateEvent::Checked { token: token(8), found: Found::Available { version: "2.0.0".into(), offer: Offer::Update } },
            UpdateEvent::Checked { token: token(8), found: Found::Available { version: "0.9.0".into(), offer: Offer::Downgrade } },
            UpdateEvent::Checked { token: token(8), found: Found::Disabled { why: "Updates are off.".into() } },
            UpdateEvent::NotChecked { token: token(8), why: "Offline.".into() },
            UpdateEvent::Progress { token: token(8), percent: 40 },
            UpdateEvent::Downloaded { token: token(8), blocked: None },
            UpdateEvent::NotDownloaded { token: token(8), why: "Offline.".into() },
            UpdateEvent::NotInstalled { token: token(8), why: "The installer did not start.".into() },
        ]
        .map(AppEvent::Update),
    );
    events.extend([LeavingEvent::Stay, LeavingEvent::Discard, LeavingEvent::Save].map(AppEvent::Leaving));
    let part = Part { dataset: "army".into(), params: vec![("scope".into(), "land".into())], first: 0, last: 719 };
    events.extend(
        [
            BakeEvent::Started { token: Token::raw(4), pid: 4242 },
            BakeEvent::NotStarted { token: Token::raw(4), why: "Couldn’t start the background bake: Access is denied.".into() },
            BakeEvent::Exited { token: Token::raw(4), exit: Exit { code: Some(3) } },
            BakeEvent::Exited { token: Token::raw(4), exit: Exit { code: None } },
            BakeEvent::Rebaked { token: Token::raw(5), outcome: Rebaked::Done },
            BakeEvent::Rebaked { token: Token::raw(5), outcome: Rebaked::Held("readers present".into()) },
            BakeEvent::Rebaked { token: Token::raw(5), outcome: Rebaked::Failed("Access is denied.".into()) },
        ]
        .map(AppEvent::Bake),
    );
    events.push(AppEvent::Missing { role, revision: "abc".into(), branch: 1, from: Some(40), wants: Wants::default() });
    events.push(AppEvent::RetryBake { role, revision: "abc".into(), branch: 1, from: Some(40), wants: Wants::default() });
    events.push(AppEvent::Damaged { role, revision: "abc".into(), branch: 1, part });
    events.extend([ThemeEvent::Begin { base: Some(theme.clone()), draft: theme.clone() }, ThemeEvent::Edit(theme), ThemeEvent::Save, ThemeEvent::Cancel].map(AppEvent::Theme));
    let surfaces = [Surface::Chrome, Surface::Dashboard, Surface::Map(1), Surface::Widget(id), Surface::Text(Field::Search), Surface::Text(Field::Other(2))];
    events.extend(surfaces.map(|surface| AppEvent::Input(InputEvent::Focus(surface))));
    let pointer = PointerId(1);
    events.extend(
        [
            InputEvent::PointerDown { pointer, button: Button::Primary, over: Surface::Dashboard },
            InputEvent::PointerDown { pointer, button: Button::Secondary, over: Surface::Chrome },
            InputEvent::PointerDown { pointer, button: Button::Middle, over: Surface::Map(0) },
            InputEvent::PointerDown { pointer, button: Button::Other(5), over: Surface::Widget(id) },
            InputEvent::PointerUp { pointer, button: Button::Primary },
            InputEvent::PointerMove { pointer, over: Some(Surface::Dashboard) },
            InputEvent::PointerMove { pointer, over: None },
            InputEvent::Wheel { pointer, over: Surface::Map(0) },
            InputEvent::KeyDown { code: 48, key: Key::Char('b'), mods: Mods { ctrl: true, shift: false, alt: true, logo: false }, repeat: false },
            InputEvent::KeyDown { code: 61, key: Key::F(3), mods: Mods::default(), repeat: true },
            InputEvent::KeyDown { code: 1, key: Key::Escape, mods: Mods::default(), repeat: false },
            InputEvent::KeyDown { code: 99, key: Key::Other(99), mods: Mods { logo: true, ..Mods::default() }, repeat: false },
            InputEvent::KeyUp { code: 48 },
            InputEvent::Text("é".into()),
            InputEvent::Paste("GER".into()),
            InputEvent::Compose("ü".into()),
            InputEvent::FocusLost,
            InputEvent::Grab { surface: Surface::Map(0), on: true },
            InputEvent::Grab { surface: Surface::Map(0), on: false },
            InputEvent::PointerCancel { pointer },
        ]
        .map(AppEvent::Input),
    );
    events
}

fn internal_events() -> Vec<AppEvent> {
    let extent = Extent { first: 0, last: 10 };
    vec![
        AppEvent::Details(crate::details::DetailsEvent::Shown(None)),
        AppEvent::Details(crate::details::DetailsEvent::Transport),
        AppEvent::Campaign(Role(0), CampaignEvent::ChooseJoin { segment: "s1".into(), parent: None }),
        AppEvent::Campaign(Role(0), CampaignEvent::Rejoin(BTreeMap::new())),
        AppEvent::Campaign(Role(0), CampaignEvent::Superseded { revision: "abc".into(), hour: None }),
        AppEvent::Header(Role(0), crate::country::HeaderEvent::At { branch: 0, hour: 1 }),
        AppEvent::Header(Role(0), crate::country::HeaderEvent::Reset),
        AppEvent::Header(Role(0), crate::country::HeaderEvent::Choose { tag: "AAA".into(), slot: 1, branch: 0, hour: 1 }),
        AppEvent::Map(MapSurface::Page, MapEvent::Shows(None)),
        AppEvent::MapBorrowed(true),
        AppEvent::Notice(NoticeEvent::Raise(crate::notice::Notice::refusal("pages", "x"))),
        AppEvent::Notice(NoticeEvent::Applied("pages".into())),
        AppEvent::Library(LibraryEvent::SetFolder("/x".into())),
        AppEvent::Library(LibraryEvent::Clear),
        AppEvent::Edits(EditsEvent::Loaded(Flags::new())),
        AppEvent::Files(FilesEvent::StartUnder(Job::ImportTheme { from: "/x".into() }, crate::settings::Choice::Icon(None))),
        AppEvent::SettingsWrite(SaveEvent::Change(Settings::default())),
        AppEvent::Playback(PlaybackEvent::Open { branch: 0, extent, at: 0 }),
        AppEvent::Playback(PlaybackEvent::Follow { branch: 0, extent }),
        AppEvent::Playback(PlaybackEvent::Close),
        AppEvent::Playback(PlaybackEvent::Follow { branch: 0, extent }),
        AppEvent::Pages(PagesEvent::Change(PlacementId(1), Change::Zoom(100))),
        AppEvent::Pages(PagesEvent::CommitAll),
        AppEvent::Frames(FramesEvent::Chosen(PlacementId(1), Change::Zoom(100))),
        AppEvent::Frames(FramesEvent::Gone(PlacementId(1))),
        AppEvent::Export(ExportEvent::Configure { recording: RecordingId("r".into()), branch: 0, extent, target: Target::Map, framed: crate::export::Framed::default() }),
        AppEvent::Export(ExportEvent::Moved { recording: RecordingId("r".into()), branch: 1, extent }),
        AppEvent::Export(ExportEvent::Closed(RecordingId("r".into()))),
        AppEvent::Update(UpdateEvent::Install),
        AppEvent::Update(UpdateEvent::ChannelChanged),
        AppEvent::Leaving(LeavingEvent::RestartFailed),
        AppEvent::Bake(BakeEvent::Held { held: BTreeSet::new(), leaving: true }),
        AppEvent::Bake(BakeEvent::Missing(Order { chain: Chain { revision: "abc".into(), branch: 1, joins: BTreeMap::new() }, recording: RecordingId("r".into()), path: "/x".into(), from: None, wants: Wants::default() })),
        AppEvent::Bake(BakeEvent::Retry(Order { chain: Chain { revision: "abc".into(), branch: 1, joins: BTreeMap::new() }, recording: RecordingId("r".into()), path: "/x".into(), from: None, wants: Wants::default() })),
        AppEvent::Bake(BakeEvent::Damaged { chain: Chain { revision: "abc".into(), branch: 1, joins: BTreeMap::new() }, part: Part { dataset: "army".into(), params: Vec::new(), first: 0, last: 1 } }),
        AppEvent::Bake(BakeEvent::Tick(1.0)),
    ]
}

const INTERNAL: [(&str, &[&str]); 20] = [
    ("campaign", &["choose-join", "rejoin", "superseded"]),
    ("bake child", &["unwanted", "tick"]),
    ("header country", &["at", "reset", "choose"]),
    ("library", &["set-folder", "clear"]),
    ("library edits", &["loaded"]),
    ("persisted document", &["change"]),
    ("playback", &["open", "follow", "close"]),
    ("pages", &["change", "commit-all"]),
    ("widget frames", &["chosen", "reset", "gone", "shown"]),
    ("export", &["configure", "moved", "closed"]),
    ("update", &["install", "channel-changed"]),
    ("leaving", &["request", "unsaved", "restart-failed", "tick"]),
    ("theme editor", &[]),
    ("appearance files", &[]),
    ("input", &[]),
    ("map view", &["shows", "open", "close"]),
    ("pop-out window", &[]),
    ("notices", &["raise", "applied"]),
    ("campaign notes", &["change"]),
    ("detail windows", &["shown", "transport"]),
];

fn machine_of(event: &AppEvent) -> Option<(&'static str, &'static str)> {
    Some(match event {
        AppEvent::Campaign(_, event) => ("campaign", event.kind()),
        AppEvent::Bake(event) => ("bake child", event.kind()),
        AppEvent::Header(_, event) => ("header country", event.kind()),
        AppEvent::Map(_, event) => ("map view", event.kind()),
        AppEvent::PopOut(event) => ("pop-out window", event.kind()),
        AppEvent::Notice(event) => ("notices", event.kind()),
        AppEvent::Files(event) => ("appearance files", event.kind()),
        AppEvent::Library(event) => ("library", event.kind()),
        AppEvent::Edits(event) => ("library edits", event.kind()),
        AppEvent::NotesWrite(event) => ("campaign notes", event.kind()),
        AppEvent::LayoutsWrite(event) => ("persisted document", event.kind()),
        AppEvent::SettingsWrite(event) => ("persisted document", event.kind()),
        AppEvent::Playback(event) => ("playback", event.kind()),
        AppEvent::Pages(event) => ("pages", event.kind()),
        AppEvent::Frames(event) => ("widget frames", event.kind()),
        AppEvent::Export(event) => ("export", event.kind()),
        AppEvent::Update(event) => ("update", event.kind()),
        AppEvent::Leaving(event) => ("leaving", event.kind()),
        AppEvent::Theme(event) => ("theme editor", event.kind()),
        AppEvent::Input(event) => ("input", event.kind()),
        AppEvent::Details(event) => ("detail windows", event.kind()),
        AppEvent::Go(_) | AppEvent::Load(_) | AppEvent::Open(_) | AppEvent::Show(_) | AppEvent::ChooseJoin { .. } | AppEvent::Note(_) | AppEvent::ResetWidget(_) | AppEvent::Assign(..) | AppEvent::ExportOf(_) | AppEvent::Leave(_) | AppEvent::Settings(_) | AppEvent::MapChoice(..) | AppEvent::FoldersChecked { .. } | AppEvent::Visible(_) | AppEvent::MapBorrowed(_) | AppEvent::MapHere(_) | AppEvent::Width(_) | AppEvent::Tick(_) | AppEvent::Missing { .. } | AppEvent::RetryBake { .. } | AppEvent::Damaged { .. } => return None,
    })
}

#[test]
fn every_event_a_user_or_a_script_can_send_round_trips_as_data_and_internal_ones_cannot_be_sent() {
    let events = every_sendable_event();
    for event in &events {
        let text = serde_json::to_string(event).unwrap_or_else(|error| panic!("{event:?} does not serialise: {error}"));
        let back: AppEvent = serde_json::from_str(&text).unwrap_or_else(|error| panic!("{text} does not read back: {error}"));
        assert_eq!(&back, event, "{text}");
    }
    for event in internal_events() {
        assert!(serde_json::to_string(&event).is_err(), "the internal {event:?} serialised");
    }
    let areas: BTreeSet<&str> = events.iter().map(AppEvent::area).collect();
    let all = ["navigation", "campaign", "bake", "header country", "map", "notices", "appearance files", "library", "campaign notes", "playback", "pages", "widget", "export", "update", "leaving", "settings", "input", "visibility", "width", "tick", "details"];
    assert_eq!(areas, all.into_iter().collect(), "an example of every kind of app event");
    let sent: BTreeSet<(&str, &str)> = events.iter().filter_map(machine_of).collect();
    for (name, table, _) in crate::tables() {
        let internal = INTERNAL.iter().find(|(machine, _)| *machine == name).map(|(_, kinds)| *kinds).unwrap_or_else(|| panic!("{name} is not listed"));
        for row in table {
            assert!(sent.contains(&(name, row.event)) || internal.contains(&row.event), "no example sends {name} {:?}, and it is not internal", row.event);
        }
        for kind in internal {
            assert!(!sent.contains(&(name, kind)), "{name} {kind:?} is internal but an example sends it");
        }
    }
    assert!(serde_json::from_str::<AppEvent>(r#"{"Playback":{"Speed":8}}"#).is_err(), "a speed outside the eight is refused when read");
}

fn awaited(app: &App, request: &Request) -> Token {
    let Some(Awaited { token, .. }) = app.snapshot().awaiting.into_iter().find(|awaited| awaited.request == *request) else { panic!("nothing awaits {request:?}") };
    token
}

#[test]
fn a_scripted_session_replayed_from_its_serialised_events_reaches_the_same_snapshot() {
    let (mut app, _) = super::app::started(crate::settings::PathSyntax::Unix, crate::settings::Folders { recordings: Some("/recordings".into()), ..Default::default() });
    let first = PathBuf::from("/recordings/one.battleplan");
    let second = PathBuf::from("/recordings/two.battleplan");
    let mut script = Vec::new();
    let mut send = |app: &mut App, event: AppEvent| {
        script.push(event.clone());
        app.step(event);
    };
    send(&mut app, AppEvent::Width(1400));
    let listed = awaited(&app, &Request::Library);
    send(&mut app, AppEvent::Library(LibraryEvent::Listed { token: listed, entries: Vec::new() }));
    send(&mut app, AppEvent::Load(first.clone()));
    let opening = awaited(&app, &Request::Campaign { role: Role(0) });
    send(&mut app, AppEvent::Campaign(Role(0), CampaignEvent::Opened { token: opening, recording: recording(&first, 2) }));
    let map = awaited(&app, &Request::Map);
    send(&mut app, AppEvent::Map(MapSurface::Page, MapEvent::Created { token: map }));
    for event in [
        AppEvent::Go(Location::Analytics),
        AppEvent::Playback(PlaybackEvent::Seek(120)),
        AppEvent::Playback(PlaybackEvent::Speed(Speed::at(3).unwrap())),
        AppEvent::Playback(PlaybackEvent::Play),
        AppEvent::Tick(0.5),
        AppEvent::Tick(0.25),
        AppEvent::Playback(PlaybackEvent::Seek(9000)),
        AppEvent::Pages(PagesEvent::Edit),
        AppEvent::Pages(PagesEvent::Picker),
        AppEvent::Pages(PagesEvent::Add(view("chart"))),
        AppEvent::Pages(PagesEvent::Back),
        AppEvent::Pages(PagesEvent::Show(PageId("land".into()))),
    ] {
        send(&mut app, event);
    }
    let layouts = awaited(&app, &Request::Layouts);
    send(&mut app, AppEvent::LayoutsWrite(SaveEvent::Written(layouts)));
    let id = app.pages().placements()[0].id;
    send(&mut app, AppEvent::Frames(FramesEvent::Open(id, Popover::Time)));
    send(&mut app, AppEvent::Load(second.clone()));
    let opening = awaited(&app, &Request::Campaign { role: Role(1) });
    let mut wide = recording(&second, 3);
    wide.branches[2].extent = Extent { first: 0, last: 250 };
    send(&mut app, AppEvent::Campaign(Role(1), CampaignEvent::Opened { token: opening, recording: wide }));
    send(&mut app, AppEvent::Show(Role(1)));
    send(&mut app, AppEvent::Playback(PlaybackEvent::ScrubBegin(51.248178375505404)));
    let snapshot = app.snapshot();
    assert_eq!(snapshot.playback.position, Some(51.248178375505404), "a fractional scrub is held exactly");
    assert_eq!(snapshot.shown.as_ref().map(|shown| (&shown.recording, shown.branch)), Some((&RecordingId(format!("id-{}", second.display())), 2)));
    assert!(snapshot.map.as_ref().is_none_or(|map| map.place != Some(MapSurface::Page)), "an analytics page holds no page map: {:?}", snapshot.map);
    assert!(snapshot.notices.is_empty(), "the scrub, the next playback step, ended the playback refusal: {:?}", snapshot.notices);
    assert!(snapshot.page.widgets.iter().any(|widget| widget.placement == id && widget.frame == "open" && widget.popover == Some(Popover::Time)));
    let text = serde_json::to_string_pretty(&script).unwrap();
    let replayed: Vec<AppEvent> = serde_json::from_str(&text).unwrap();
    let (mut again, _) = super::app::started(crate::settings::PathSyntax::Unix, crate::settings::Folders { recordings: Some("/recordings".into()), ..Default::default() });
    for event in replayed {
        again.step(event);
    }
    assert_eq!(again.snapshot(), snapshot);
    assert_eq!(serde_json::to_string(&again.snapshot()).unwrap(), serde_json::to_string(&snapshot).unwrap());
}

#[test]
fn the_snapshot_names_are_a_contract() {
    let (app, _) = super::app::started(crate::settings::PathSyntax::Unix, crate::settings::Folders::default());
    let value = serde_json::to_value(app.snapshot()).unwrap();
    let keys = |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<BTreeSet<String>>();
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<BTreeSet<String>>();
    assert_eq!(keys(&value), names(&["location", "shown", "campaigns", "bakes", "library", "playback", "header_countries", "page", "pages", "map", "popout", "notices", "settings", "unsaved", "writes", "export", "update", "leaving", "theme_editor", "files", "input", "awaiting"]));
    assert_eq!(keys(&value["page"]), names(&["id", "label", "state", "layout", "unsaved", "columns", "height", "widgets"]));
    assert_eq!(keys(&value["page"]["widgets"][0]), names(&["placement", "kind", "view", "title", "cell", "rect", "frame", "popover", "undo_seconds"]));
    assert_eq!(keys(&value["settings"]), names(&["folders", "session", "appearance", "map"]));
    assert_eq!(value["settings"]["appearance"]["contrast"], serde_json::json!(100.0));
    assert_eq!(keys(&value["playback"]), names(&["state", "branch", "position", "hour", "playing", "hours_per_second", "speed", "first", "last"]));
    let awaited = serde_json::to_value(Awaited { request: Request::Map, token: Token::raw(9) }).unwrap();
    assert_eq!(awaited, serde_json::json!({ "for": "Map", "token": 9 }));
    let awaited = serde_json::to_value(Awaited { request: Request::PopOut, token: Token::raw(9) }).unwrap();
    assert_eq!(awaited, serde_json::json!({ "for": "PopOut", "token": 9 }));
}

#[test]
fn fractional_scrubs_replay_exactly() {
    let event = AppEvent::Playback(PlaybackEvent::ScrubBegin(51.248178375505404));
    let back: AppEvent = serde_json::from_str(&serde_json::to_string(&event).unwrap()).unwrap();
    assert_eq!(back, event, "a scrub position reads back to the same bits");
}
