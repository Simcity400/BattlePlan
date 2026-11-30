use proptest::collection::vec;
use proptest::prelude::any;

use crate::app::{App, AppEffect, AppEvent};
use crate::country::{HeaderEffect, HeaderEvent};
use crate::document::{SaveEffect, SaveEvent};
use crate::export::{ExportEffect, ExportEvent, Progress, Target};
use crate::files::{FilesEffect, FilesEvent, ImageUse, Job};
use crate::leaving::{Leave, LeavingEvent};
use crate::library::{LibraryEffect, LibraryEvent};
use crate::machine::{Ignored, Machine, Outcome, Token};
use crate::map::{MapEffect, MapEvent, MapSurface};
use crate::session::{CampaignEffect, CampaignEvent, NoteEdit, RecordingId, Role};
use crate::settings::Theme;
use crate::snapshot::{Awaited, Request};
use crate::update::{Found, Offer, UpdateEffect, UpdateEvent};

fn requests(effects: &[AppEffect]) -> Vec<(Request, Token)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Campaign(role, CampaignEffect::Open { token, .. }) => Some((Request::Campaign { role: *role }, *token)),
            AppEffect::Header(role, HeaderEffect::Resolve { token, .. }) => Some((Request::HeaderCountry { role: *role }, *token)),
            AppEffect::Map(surface, MapEffect::Create { token, .. }) => Some((Request::Map { surface: *surface }, *token)),
            AppEffect::Library(LibraryEffect::List { token, .. }) => Some((Request::Library, *token)),
            AppEffect::Layouts(SaveEffect::Write { token, .. }) => Some((Request::Layouts, *token)),
            AppEffect::Settings(SaveEffect::Write { token, .. }) => Some((Request::Settings, *token)),
            AppEffect::Notes(SaveEffect::Write { token, .. }) => Some((Request::Notes, *token)),
            AppEffect::Export(ExportEffect::RenderPreview { token, .. } | ExportEffect::Start { token, .. }) => Some((Request::Export, *token)),
            AppEffect::Update(UpdateEffect::Check { token } | UpdateEffect::Download { token } | UpdateEffect::Install { token }) => Some((Request::Update, *token)),
            AppEffect::Files(FilesEffect::Import { token, .. } | FilesEffect::Export { token, .. } | FilesEffect::Store { token, .. }) => Some((Request::Files, *token)),
            _ => None,
        })
        .collect()
}

fn reply_of(event: &AppEvent) -> Option<(Request, Token)> {
    use crate::machine::Event;
    let (request, token) = match event {
        AppEvent::Campaign(role, event) => (Request::Campaign { role: *role }, event.reply()),
        AppEvent::Header(role, event) => (Request::HeaderCountry { role: *role }, event.reply()),
        AppEvent::Map(surface, event) => (Request::Map { surface: *surface }, event.reply()),
        AppEvent::Library(event) => (Request::Library, event.reply()),
        AppEvent::LayoutsWrite(event) => (Request::Layouts, event.reply()),
        AppEvent::SettingsWrite(event) => (Request::Settings, event.reply()),
        AppEvent::NotesWrite(event) => (Request::Notes, event.reply()),
        AppEvent::Export(event) => (Request::Export, event.reply()),
        AppEvent::Update(event) => (Request::Update, event.reply()),
        AppEvent::Files(event) => (Request::Files, event.reply()),
        _ => return None,
    };
    token.map(|token| (request, token))
}

fn awaited(app: &App) -> Vec<(Request, Token)> {
    app.snapshot().awaiting.into_iter().map(|Awaited { request, token }| (request, token)).collect()
}

fn failures(request: &Request, token: Token) -> Vec<AppEvent> {
    let why = || "The audit answered with a failure.".to_owned();
    match request {
        Request::Campaign { role } => vec![AppEvent::Campaign(*role, CampaignEvent::NotOpened { token, why: why() })],
        Request::HeaderCountry { role } => vec![AppEvent::Header(*role, HeaderEvent::Resolved { token, holder: None })],
        Request::Map { surface } => vec![AppEvent::Map(*surface, MapEvent::NotCreated { token, why: why() })],
        Request::Library => vec![AppEvent::Library(LibraryEvent::NotListed { token, why: why() })],
        Request::Layouts => vec![AppEvent::LayoutsWrite(SaveEvent::NotWritten(token, why()))],
        Request::Settings => vec![AppEvent::SettingsWrite(SaveEvent::NotWritten(token, why()))],
        Request::Notes => vec![AppEvent::NotesWrite(SaveEvent::NotWritten(token, why()))],
        Request::Export => vec![AppEvent::Export(ExportEvent::PreviewFailed { token, why: why() }), AppEvent::Export(ExportEvent::NotFinished { token, why: why(), partial: None })],
        Request::Update => vec![
            AppEvent::Update(UpdateEvent::NotChecked { token, why: why() }),
            AppEvent::Update(UpdateEvent::NotDownloaded { token, why: why() }),
            AppEvent::Update(UpdateEvent::NotInstalled { token, why: why() }),
        ],
        Request::Files => vec![AppEvent::Files(FilesEvent::NotDone { token, why: why() })],
    }
}

fn resting(app: &App) -> bool {
    awaited(app).is_empty() && app.campaigns().roles().next().is_none() && app.leaving().kind() == "going"
}

const CLOSING_ROUNDS: usize = 6;

fn closes(app: &App) -> Result<(), String> {
    let mut app = app.clone();
    for _ in 0..CLOSING_ROUNDS {
        if resting(&app) {
            return Ok(());
        }
        for (request, token) in awaited(&app) {
            for reply in failures(&request, token) {
                if app.step(reply).applied() {
                    break;
                }
            }
        }
        let roles: Vec<Role> = app.campaigns().roles().map(|(role, _)| role).collect();
        for role in roles {
            app.step(AppEvent::Campaign(role, CampaignEvent::Close));
        }
        app.step(AppEvent::Leave(Leave::Close));
        app.step(AppEvent::Leaving(LeavingEvent::Discard));
    }
    if resting(&app) { Ok(()) } else { Err(format!("{CLOSING_ROUNDS} rounds of the closing script left {:?}", app.snapshot())) }
}

fn token_for(app: &App, want: impl Fn(&Request) -> bool, pick: u32) -> Token {
    let tokens: Vec<Token> = awaited(app).into_iter().filter(|(request, _)| want(request)).map(|(_, token)| token).collect();
    crate::check::token(&tokens, pick)
}

fn event(app: &App, choice: u8, pick: u32) -> AppEvent {
    let theme = Theme { id: format!("t{}", pick % 2), name: format!("Theme {}", pick % 2), dark: Default::default(), light: Default::default() };
    let surface = [MapSurface::Page, MapSurface::PopOut, MapSurface::Widget(crate::layout::PlacementId(pick % 4))][pick as usize % 3];
    let role = Role((pick % 3) as u16);
    match choice % 30 {
        20 => {
            let token = token_for(app, |r| *r == Request::Map { surface }, pick);
            AppEvent::Map(surface, [MapEvent::Created { token }, MapEvent::NotCreated { token, why: "No adapter.".into() }, MapEvent::Stopped { token, why: "Lost.".into() }, MapEvent::Open, MapEvent::Close][pick as usize / 3 % 5].clone())
        }
        21 => {
            let token = token_for(app, |r| *r == Request::HeaderCountry { role }, pick);
            AppEvent::Header(role, [HeaderEvent::Pick { tag: "GER".into(), slot: 3 }, HeaderEvent::Resolved { token, holder: Some("DDR".into()) }, HeaderEvent::Resolved { token, holder: None }][pick as usize / 3 % 3].clone())
        }
        22 => {
            let token = token_for(app, |r| *r == Request::Export, pick);
            AppEvent::Export(
                [
                    ExportEvent::Preview,
                    ExportEvent::PreviewShown { token },
                    ExportEvent::PreviewFailed { token, why: "No encoder.".into() },
                    ExportEvent::Progress { token, progress: Progress { frame: 1, frames: 2, hour: 3 } },
                    ExportEvent::Finished { token, output: "/videos/a.mp4".into(), warnings: Vec::new() },
                    ExportEvent::NotFinished { token, why: "Stopped.".into(), partial: None },
                ][pick as usize / 3 % 6]
                    .clone(),
            )
        }
        23 => {
            let token = token_for(app, |r| *r == Request::Update, pick);
            AppEvent::Update(
                [
                    UpdateEvent::Check,
                    UpdateEvent::Download,
                    UpdateEvent::Checked { token, found: Found::Available { version: "2.0.0".into(), offer: Offer::Update } },
                    UpdateEvent::NotChecked { token, why: "Offline.".into() },
                    UpdateEvent::Downloaded { token, blocked: None },
                    UpdateEvent::NotDownloaded { token, why: "Offline.".into() },
                    UpdateEvent::NotInstalled { token, why: "No installer.".into() },
                ][pick as usize / 3 % 7]
                    .clone(),
            )
        }
        24 => {
            let token = token_for(app, |r| *r == Request::Files, pick);
            AppEvent::Files(
                [
                    FilesEvent::Start(Job::ImportTheme { from: "/themes/a.json".into() }),
                    FilesEvent::Start(Job::StoreImage { from: "/images/a.png".into(), use_for: ImageUse::Backdrop }),
                    FilesEvent::Imported { token, theme: theme.clone() },
                    FilesEvent::Stored { token, image: "img".into() },
                    FilesEvent::NotDone { token, why: "Unreadable.".into() },
                ][pick as usize / 3 % 5]
                    .clone(),
            )
        }
        25 => {
            let token = token_for(app, |r| *r == Request::Notes, pick);
            [AppEvent::NotesWrite(SaveEvent::Written(token)), AppEvent::NotesWrite(SaveEvent::NotWritten(token, "full".into())), AppEvent::NotesWrite(SaveEvent::Retry)][pick as usize / 3 % 3].clone()
        }
        26 => {
            let recording = app.campaigns().shown().map_or(RecordingId("none".into()), |(recording, _)| recording.id.clone());
            [
                AppEvent::Note(NoteEdit::Rename(recording.clone(), format!("Name {}", pick % 3))),
                AppEvent::Note(NoteEdit::Join(recording, "s1".into(), [None, Some("p1".to_owned()), Some("p9".to_owned())][pick as usize / 3 % 3].clone())),
                AppEvent::ChooseJoin { role, segment: "s0".into(), parent: Some("p1".into()) },
            ][pick as usize % 3]
                .clone()
        }
        27 => AppEvent::Theme([crate::settings::ThemeEvent::Begin { base: None, draft: theme.clone() }, crate::settings::ThemeEvent::Save, crate::settings::ThemeEvent::Cancel][pick as usize % 3].clone()),
        28 => AppEvent::ExportOf([Target::Map, Target::Page(crate::layout::PageId("land".into()))][pick as usize % 2].clone()),
        29 => AppEvent::Frames(crate::frame::FramesEvent::Undo),
        _ => super::app::event(app, choice, pick),
    }
}

#[test]
fn whole_app_transitions_are_audited() {
    crate::check::run(160, 0xa0d1_7000, vec((any::<u8>(), any::<u32>()), 0..48), |ops| {
        let mut app = super::app::start();
        let mut asked: Vec<(Request, Token)> = awaited(&app);
        for (choice, pick) in ops {
            let next = event(&app, choice, pick);
            let before = app.snapshot();
            let waiting = awaited(&app);
            let outcome = app.step(next.clone());
            if let Some(reply) = reply_of(&next) {
                if !waiting.contains(&reply) {
                    assert_eq!(outcome, Outcome::Ignored(Ignored::Stale), "the reply {next:?} to nothing awaited was not stale");
                    assert_eq!(app.snapshot(), before, "the stale {next:?} changed the snapshot");
                }
            }
            let made = requests(&outcome.clone().effects());
            let now = awaited(&app);
            for request in &made {
                assert!(now.contains(request), "{request:?}, asked for by {next:?}, is not awaited: {now:?}");
            }
            asked.extend(made);
            for request in &now {
                assert!(asked.contains(request), "{request:?} is awaited but no effect asked for it, after {next:?}");
            }
            if let Err(stuck) = closes(&app) {
                panic!("after {next:?}: {stuck}");
            }
        }
        Ok(())
    });
}
