use std::collections::{BTreeMap, BTreeSet};

use proptest::collection::vec;
use proptest::prelude::any;

use crate::app::{App, AppEffect, AppEvent};
use crate::bake::{BakeEffect, BakeEvent, Child, Exit, Holding, Part, Rebaked};
use crate::country::{HeaderEffect, HeaderEvent};
use crate::document::{SaveEffect, SaveEvent};
use crate::export::{ExportEffect, ExportEvent, Progress, Target};
use crate::files::{FilesEffect, FilesEvent, ImageUse, Job};
use crate::leaving::{Leave, LeavingEvent};
use crate::library::{LibraryEffect, LibraryEvent};
use crate::machine::{Ignored, Machine, Outcome, Token};
use crate::pages::{PagesEvent, SaveAs};
use crate::map::{MapEffect, MapEvent, MapSurface, PopOutEffect, PopOutEvent};
use crate::session::{CampaignEffect, CampaignEvent, NoteEdit, RecordingId, Role};
use crate::export::Exporting;
use crate::layout::{LayoutId, PageId, PagesDocument, Placement};
use crate::pages::Edit;
use crate::settings::Theme;
use crate::snapshot::{Awaited, Request};
use crate::update::{Found, Offer, UpdateEffect, UpdateEvent};

fn requests(effects: &[AppEffect]) -> Vec<(Request, Token)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Campaign(role, CampaignEffect::Open { token, .. } | CampaignEffect::Check { token, .. } | CampaignEffect::Follow { token, .. }) => Some((Request::Campaign { role: *role }, *token)),
            AppEffect::CheckFolders { token, .. } => Some((Request::Folders, *token)),
            AppEffect::Bake(BakeEffect::Spawn { token, .. }) => Some((Request::Bake, *token)),
            AppEffect::Bake(BakeEffect::Rebake { token, .. }) => Some((Request::Rebuild, *token)),
            AppEffect::Header(role, HeaderEffect::Resolve { token, .. }) => Some((Request::HeaderCountry { role: *role }, *token)),
            AppEffect::Map(_, MapEffect::Create { token, .. }) => Some((Request::Map, *token)),
            AppEffect::PopOut(PopOutEffect::Make { token }) => Some((Request::PopOut, *token)),
            AppEffect::Library(LibraryEffect::List { token, .. }) => Some((Request::Library, *token)),
            AppEffect::Layouts(SaveEffect::Write { token, .. }) => Some((Request::Layouts, *token)),
            AppEffect::Settings(SaveEffect::Write { token, .. }) => Some((Request::Settings, *token)),
            AppEffect::Notes(SaveEffect::Write { token, .. }) => Some((Request::Notes, *token)),
            AppEffect::Export(ExportEffect::RenderPreview { token, .. } | ExportEffect::Pick { token, .. } | ExportEffect::Start { token, .. } | ExportEffect::SavePartial { token, .. }) => Some((Request::Export, *token)),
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
        AppEvent::Bake(event @ BakeEvent::Rebaked { .. }) => (Request::Rebuild, event.reply()),
        AppEvent::Bake(event) => (Request::Bake, event.reply()),
        AppEvent::Header(role, event) => (Request::HeaderCountry { role: *role }, event.reply()),
        AppEvent::Map(_, event) => (Request::Map, event.reply()),
        AppEvent::PopOut(event) => (Request::PopOut, event.reply()),
        AppEvent::Library(event) => (Request::Library, event.reply()),
        AppEvent::LayoutsWrite(event) => (Request::Layouts, event.reply()),
        AppEvent::SettingsWrite(event) => (Request::Settings, event.reply()),
        AppEvent::FoldersChecked { token, .. } => (Request::Folders, Some(*token)),
        AppEvent::NotesWrite(event) => (Request::Notes, event.reply()),
        AppEvent::Export(event) => (Request::Export, event.reply()),
        AppEvent::Update(event) => (Request::Update, event.reply()),
        AppEvent::Files(event) => (Request::Files, event.reply()),
        AppEvent::Edits(event) => (Request::Edits, event.reply()),
        _ => return None,
    };
    token.map(|token| (request, token))
}

fn awaited(app: &App) -> Vec<(Request, Token)> {
    app.snapshot().awaiting.into_iter().map(|Awaited { request, token }| (request, token)).collect()
}

fn failure(app: &App, request: &Request, token: Token) -> AppEvent {
    let why = "The audit answered with a failure.".to_owned();
    let snapshot = app.snapshot();
    match request {
        Request::Campaign { role } if app.campaigns().slot(*role).is_some_and(|slot| slot.kind() == "moving") => AppEvent::Campaign(*role, CampaignEvent::NotRepointed { token, why }),
        Request::Campaign { role } => AppEvent::Campaign(*role, CampaignEvent::NotOpened { token, why }),
        Request::Folders => AppEvent::FoldersChecked { token, refused: Some(why) },
        Request::Bake => match app.bakes().launches().find(|(_, launch)| launch.child.token() == Some(token)).map(|(_, launch)| &launch.child) {
            Some(Child::Starting { .. } | Child::Abandoned { .. } | Child::Unanswered { .. }) => AppEvent::Bake(BakeEvent::NotStarted { token, why }),
            _ => AppEvent::Bake(BakeEvent::Exited { token, exit: Exit { code: None } }),
        },
        Request::Rebuild => AppEvent::Bake(BakeEvent::Rebaked { token, outcome: Rebaked::Failed(why) }),
        Request::HeaderCountry { role } => AppEvent::Header(*role, HeaderEvent::Resolved { token, holder: None }),
        Request::Map => match snapshot.map.as_ref().map(|map| (map.state, map.place)) {
            Some(("ready", place)) => AppEvent::Map(place.unwrap_or(MapSurface::Page), MapEvent::Stopped { token, why }),
            place => AppEvent::Map(place.and_then(|(_, place)| place).unwrap_or(MapSurface::Page), MapEvent::NotCreated { token, why }),
        },
        Request::PopOut => match snapshot.popout.state {
            "open" => AppEvent::PopOut(PopOutEvent::Lost { token, why }),
            _ => AppEvent::PopOut(PopOutEvent::NotMade { token, why }),
        },
        Request::Library => AppEvent::Library(LibraryEvent::NotListed { token, why }),
        Request::Edits => AppEvent::Edits(crate::library::EditsEvent::Done { token, result: Err(why) }),
        Request::Layouts => AppEvent::LayoutsWrite(SaveEvent::NotWritten(token, why)),
        Request::Settings => AppEvent::SettingsWrite(SaveEvent::NotWritten(token, why)),
        Request::Notes => AppEvent::NotesWrite(SaveEvent::NotWritten(token, why)),
        Request::Export => match snapshot.export.state {
            "running" => AppEvent::Export(ExportEvent::NotFinished { token, why, partial: None }),
            _ => AppEvent::Export(ExportEvent::PreviewFailed { token, why }),
        },
        Request::Update => match snapshot.update.state {
            "downloading" => AppEvent::Update(UpdateEvent::NotDownloaded { token, why }),
            "installing" => AppEvent::Update(UpdateEvent::NotInstalled { token, why }),
            _ => AppEvent::Update(UpdateEvent::NotChecked { token, why }),
        },
        Request::Files => AppEvent::Files(FilesEvent::NotDone { token, why }),
    }
}

fn resting(app: &App) -> bool {
    awaited(app).is_empty() && app.leaving().kind() == "going"
}

const CLOSING_ROUNDS: usize = 6;

fn closes(app: &App) -> Result<(), String> {
    let mut app = app.clone();
    for _ in 0..CLOSING_ROUNDS {
        if resting(&app) {
            return Ok(());
        }
        for (request, token) in awaited(&app) {
            let reply = failure(&app, &request, token);
            if !app.step(reply.clone()).applied() {
                return Err(format!("{reply:?}, the failure its state takes, was not applied: {:?}", app.snapshot()));
            }
        }
        if matches!(app.leaving().kind(), "asking" | "finishing") {
            app.step(AppEvent::Leaving(LeavingEvent::Stay));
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

fn documents_hold(app: &App, effects: &[AppEffect]) {
    let mut held: Vec<&Placement> = Vec::new();
    let written: Vec<&PagesDocument> = effects.iter().filter_map(|e| match e {
        AppEffect::Layouts(SaveEffect::Write { document, .. }) => Some(&document.0),
        _ => None,
    }).collect();
    for document in [app.pages().document(), app.layouts().value()].into_iter().chain(written) {
        held.extend(document.pages.iter().flat_map(|page| &page.layouts).flat_map(|layout| &layout.placements));
    }
    for page in &app.pages().document().pages {
        if let crate::pages::Edit::Editing { draft, .. } = app.pages().edit(&page.id) {
            held.extend(draft);
        }
    }
    for placement in held {
        if let Err(broken) = placement.check() {
            panic!("I5: {placement:?}: {broken}");
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Work {
    location: crate::app::Location,
    document: PagesDocument,
    edits: Vec<crate::pages::Edit>,
    theme: crate::settings::ThemeEditor,
    settings: crate::settings::Settings,
    notes: crate::session::CampaignNotes,
    export: crate::export::Exporting,
    campaigns: crate::session::Campaigns,
}

fn work(app: &App) -> Work {
    Work {
        location: app.location(),
        document: app.pages().document().clone(),
        edits: app.pages().document().pages.iter().map(|page| app.pages().edit(&page.id).clone()).collect(),
        theme: app.theme().clone(),
        settings: app.settings().value().clone(),
        notes: app.notes().value().clone(),
        export: app.export().state().clone(),
        campaigns: app.campaigns().clone(),
    }
}

fn holds(app: &App, effects: &[AppEffect]) {
    let on = app.frames().on();
    assert_eq!((&on.page, on.layout), (app.pages().shown(), app.pages().document().shown().current), "I1: the frames are not on the page and layout shown");
    let open = |recording: &RecordingId| app.campaigns().roles().any(|(_, slot)| slot.shown().is_some_and(|(held, _)| held.id == *recording));
    let job = match app.export().state() {
        Exporting::Configuring { job, .. } => Some((job, true)),
        Exporting::Running { job, .. } => Some((job, false)),
        _ => None,
    };
    if let Some((job, configuring)) = job {
        assert!(open(&job.recording), "I4: the export names {:?}, which is open in no role", job.recording);
        if let (true, Some((recording, branch))) = (configuring, app.campaigns().shown()) {
            assert_eq!((&job.recording, job.branch), (&recording.id, branch.id), "I4: the configured export is not on the shown recording and branch");
        }
    }
    documents_hold(app, effects);
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Item {
    Page(PageId),
    Theme(String),
    Write(&'static str, &'static str),
    File(&'static str),
    Export(&'static str),
    Bake,
}

fn items(app: &App) -> BTreeSet<Item> {
    let mut items: BTreeSet<Item> = app.pages().unsaved().into_iter().map(|(page, _)| Item::Page(page)).collect();
    items.extend(app.theme().unsaved().map(|name| Item::Theme(name.to_owned())));
    for (document, kind) in [("settings", app.settings().kind()), ("layouts", app.layouts().kind()), ("notes", app.notes().kind())] {
        if kind != "saved" {
            items.insert(Item::Write(document, kind));
        }
    }
    if app.files().kind() != "idle" {
        items.insert(Item::File(app.files().kind()));
    }
    if matches!(app.export().kind(), "running" | "failed") {
        items.insert(Item::Export(app.export().kind()));
    }
    items
}

type Context = (PageId, LayoutId, u32);

struct Oracle {
    ledger: BTreeMap<(PageId, LayoutId), Vec<Placement>>,
    written: PagesDocument,
    writing: BTreeMap<Token, PagesDocument>,
    answered: BTreeSet<Item>,
    epochs: BTreeMap<PageId, u32>,
    undo: Option<Context>,
    asked_image: Option<(ImageUse, String)>,
}

fn editing(app: &App) -> Vec<(PageId, bool)> {
    app.pages().document().pages.iter().map(|page| (page.id.clone(), matches!(app.pages().edit(&page.id), Edit::Editing { .. }))).collect()
}

fn ledger(document: &PagesDocument) -> BTreeMap<(PageId, LayoutId), Vec<Placement>> {
    document.pages.iter().flat_map(|page| page.layouts.iter().map(move |layout| ((page.id.clone(), layout.id), layout.placements.clone()))).collect()
}

struct Before {
    kind: &'static str,
    leaving: &'static str,
    editing: Vec<(PageId, bool)>,
    saved: Option<((PageId, LayoutId), Vec<Placement>)>,
    drafts: Vec<(PageId, Vec<Placement>)>,
    undone: Option<Vec<Placement>>,
    prompted: BTreeSet<Item>,
    settings: crate::settings::Settings,
    notes: crate::session::CampaignNotes,
    aircraft: Option<Option<String>>,
}

fn prompted(app: &App) -> BTreeSet<Item> {
    let crate::leaving::Leaving::Asking { unsaved, .. } = app.leaving() else { return BTreeSet::new() };
    listed(unsaved)
}

fn unfinished(app: &App) -> BTreeSet<Item> {
    let crate::leaving::Leaving::Going { unfinished, .. } = app.leaving() else { return BTreeSet::new() };
    listed(unfinished)
}

fn listed(unsaved: &crate::leaving::Unsaved) -> BTreeSet<Item> {
    use crate::leaving::{Item as Listed, Pending};
    let state = |pending: &Pending| if *pending == Pending::InFlight { "saving" } else { "failed" };
    unsaved
        .items
        .iter()
        .map(|item| match item {
            Listed::Page { page, .. } => Item::Page(page.clone()),
            Listed::Theme { name } => Item::Theme(name.clone()),
            Listed::Write { document, state: pending } => Item::Write(match *document { "settings" => "settings", "campaign notes" => "notes", _ => "layouts" }, state(pending)),
            Listed::File { state: pending, .. } => Item::File(if *pending == Pending::InFlight { "busy" } else { "failed" }),
            Listed::Export { failed } => Item::Export(if *failed { "failed" } else { "running" }),
            Listed::Bake => Item::Bake,
        })
        .collect()
}

fn target(settings: &crate::settings::Settings, use_for: &ImageUse) -> String {
    match use_for {
        ImageUse::Backdrop => format!("{:?}", settings.appearance.backdrop.kind),
        ImageUse::WorkspaceBackdrop => format!("{:?}", settings.appearance.workspace_backdrop.as_ref().map(|backdrop| &backdrop.kind)),
        ImageUse::SidebarIcon(id) => format!("{:?}", settings.sidebar_icons.get(id).map(|style| &style.icon)),
        ImageUse::WidgetIcon(kind) => format!("{:?}", settings.widget_icons.get(kind).map(|style| &style.icon)),
    }
}

impl Oracle {
    fn new(app: &App) -> Oracle {
        Oracle { ledger: ledger(app.pages().document()), written: app.pages().document().clone(), writing: BTreeMap::new(), answered: BTreeSet::new(), epochs: BTreeMap::new(), undo: None, asked_image: None }
    }

    fn context(&self, app: &App) -> Context {
        let page = app.pages().shown().clone();
        let epoch = self.epochs.get(&page).copied().unwrap_or(0);
        (page, app.pages().document().shown().current, epoch)
    }

    fn before(&self, app: &App, next: &AppEvent) -> Before {
        let dirty = app.pages().dirty(app.pages().shown());
        let saved = match (next, app.pages().edit(app.pages().shown())) {
            (AppEvent::Pages(PagesEvent::Save(SaveAs::New)), Edit::Editing { draft, .. }) => Some(((app.pages().document().fresh_page(), LayoutId(1)), draft.clone())),
            (AppEvent::Pages(PagesEvent::Save(SaveAs::Update)), Edit::Editing { draft, .. }) => Some(((app.pages().shown().clone(), app.pages().document().shown().current), draft.clone())),
            (AppEvent::Pages(PagesEvent::Done), Edit::Editing { draft, .. }) if dirty => Some(((app.pages().shown().clone(), app.pages().document().shown().current), draft.clone())),
            _ => None,
        };
        let drafts = app.pages().document().pages.iter().filter_map(|page| match app.pages().edit(&page.id) {
            Edit::Editing { draft, .. } => Some((page.id.clone(), draft.clone())),
            Edit::Viewing => None,
        }).collect();
        let undone = match (app.frames(), app.pages().kind()) {
            (crate::frame::Frames::Undoable { placement, before, .. }, "viewing") => Some(
                app.pages().placements().iter().map(|held| if held.id == *placement { Placement { cell: held.cell, ..(**before).clone() } } else { held.clone() }).collect(),
            ),
            _ => None,
        };
        let aircraft = Some(app.map()).filter(|map| !map.closed()).map(|map| map.camera().aircraft.clone());
        Before {
            kind: app.pages().kind(),
            leaving: app.leaving().kind(),
            editing: editing(app),
            saved,
            drafts,
            undone,
            prompted: prompted(app),
            settings: app.settings().value().clone(),
            notes: app.notes().value().clone(),
            aircraft,
        }
    }

    fn after(&mut self, app: &App, next: &AppEvent, before: Before, outcome: &Outcome<AppEffect>) {
        let effects = outcome.clone().effects();
        if outcome.applied() {
            for ((page, was), (_, now)) in before.editing.iter().zip(editing(app)) {
                if *was != now {
                    *self.epochs.entry(page.clone()).or_default() += 1;
                }
            }
            let reset = match (before.kind, next) {
                ("confirming-reset", AppEvent::Pages(PagesEvent::Confirm)) => true,
                ("editing", AppEvent::Pages(PagesEvent::Reset)) => app.pages().kind() == "editing",
                _ => false,
            };
            if reset {
                *self.epochs.entry(app.pages().shown().clone()).or_default() += 1;
            }
            if *next == AppEvent::Pages(PagesEvent::ResetPages) {
                for page in &app.pages().document().pages {
                    *self.epochs.entry(page.id.clone()).or_default() += 1;
                }
            }
            let shown = (app.pages().shown().clone(), app.pages().document().shown().current);
            let current = app.pages().document().shown().layout().placements.clone();
            match next {
                AppEvent::Pages(PagesEvent::Save(_) | PagesEvent::Done) => {
                    if let Some((key, placements)) = before.saved {
                        self.ledger.insert(key, placements);
                    }
                }
                AppEvent::Frames(crate::frame::FramesEvent::Undo) => {
                    assert_eq!(self.undo.take(), Some(self.context(app)), "O1: an undo crossed out of the draft, layout or reset it was made in");
                    if let Some(undone) = before.undone {
                        self.ledger.insert(shown, undone);
                    }
                }
                AppEvent::ResetWidget(_) => {
                    self.undo = Some(self.context(app));
                    if before.kind == "viewing" {
                        self.ledger.insert(shown, current);
                    }
                }
                AppEvent::Frames(_) | AppEvent::Pages(PagesEvent::AddBelow { .. }) if before.kind == "viewing" => {
                    self.ledger.insert(shown, current);
                }
                AppEvent::Pages(PagesEvent::ResetPages) => self.ledger = ledger(app.pages().document()),
                AppEvent::Leaving(LeavingEvent::Save) => {
                    for (page, draft) in before.drafts {
                        if let Some(entry) = app.pages().document().page(&page) {
                            self.ledger.insert((page, entry.current), draft);
                        }
                    }
                }
                AppEvent::Files(FilesEvent::Start(Job::StoreImage { use_for, .. })) => self.asked_image = Some((use_for.clone(), target(&before.settings, use_for))),
                AppEvent::Files(FilesEvent::Retry) => {
                    if let Some(Job::StoreImage { use_for, .. }) = app.files().job() {
                        self.asked_image = Some((use_for.clone(), target(&before.settings, use_for)));
                    }
                }
                _ => {}
            }
            if before.kind == "confirming-delete" {
                self.ledger.retain(|(page, _), _| app.pages().document().page(page).is_some());
            }
        }
        for ((page, layout), placements) in &self.ledger {
            let held = app.pages().document().page(page).and_then(|entry| entry.layouts.iter().find(|held| held.id == *layout)).map(|held| &held.placements);
            assert_eq!(held, Some(placements), "O1: the saved layout {layout:?} of {page:?} was revoked after {next:?}");
        }
        if let (true, AppEvent::LayoutsWrite(SaveEvent::Written(token))) = (outcome.applied(), next) {
            self.written = self.writing.remove(token).expect("a write landed that was asked for");
        }
        for effect in &effects {
            if let AppEffect::Layouts(SaveEffect::Write { token, document }) = effect {
                self.writing.insert(*token, document.0.clone());
            }
        }
        if app.layouts().kind() == "saved" {
            assert_eq!(&self.written, app.pages().document(), "O1: nothing is being written and the disk does not hold the document, after {next:?}");
        }
        match (outcome.applied(), next) {
            (true, AppEvent::Leaving(LeavingEvent::Discard | LeavingEvent::Save)) => self.answered = before.prompted.clone(),
            (true, AppEvent::Leave(_)) => self.answered = BTreeSet::new(),
            _ => {}
        }
        if effects.iter().any(|effect| matches!(effect, AppEffect::Exit | AppEffect::Update(UpdateEffect::Install { .. }))) {
            let named = unfinished(app);
            let unasked: Vec<Item> = items(app).into_iter().filter(|item| !self.answered.contains(item) && !named.contains(item)).collect();
            assert!(unasked.is_empty(), "O2: the app left over {unasked:?}, which the user was not asked about and the deadline did not name, after {next:?}");
            assert!(named.is_empty() || matches!(next, AppEvent::Tick(_)), "O2: only the finishing deadline leaves work unfinished, after {next:?}");
        }
        if app.settings().value() != &before.settings {
            let named = match next {
                AppEvent::Settings(_) | AppEvent::Theme(_) | AppEvent::Input(_) | AppEvent::Leaving(LeavingEvent::Save) => true,
                AppEvent::Files(FilesEvent::Stored { .. }) => self.asked_image.as_ref().is_some_and(|(use_for, asked)| target(&before.settings, use_for) == *asked),
                _ => false,
            };
            assert!(named, "O3: the settings were changed by {next:?}, which does not name them (or chose over the user's newer choice)");
        }
        if app.notes().value() != &before.notes {
            let named = match next {
                AppEvent::Note(_) | AppEvent::ChooseJoin { .. } | AppEvent::Campaign(_, CampaignEvent::ChooseBranch(_)) | AppEvent::Leave(_) => true,
                AppEvent::Map(_, MapEvent::Camera(camera)) => Some(&camera.aircraft) != before.aircraft.as_ref(),
                _ => false,
            };
            assert!(named, "O3: the campaign notes were changed by {next:?}, which does not name them");
        }
        if before.leaving == "asking" && app.leaving().kind() != "asking" {
            assert!(matches!(next, AppEvent::Leave(_) | AppEvent::Leaving(_)), "O2: the prompt was left by {next:?}, not by the user's answer");
        }
    }
}

fn token_for(app: &App, want: impl Fn(&Request) -> bool, pick: u32) -> Token {
    let tokens: Vec<Token> = awaited(app).into_iter().filter(|(request, _)| want(request)).map(|(_, token)| token).collect();
    crate::check::token(&tokens, pick)
}

fn event(app: &App, choice: u8, pick: u32) -> AppEvent {
    let theme = Theme { id: format!("t{}", pick % 2), name: format!("Theme {}", pick % 2), dark: Default::default(), light: Default::default() };
    let surface = [MapSurface::Page, MapSurface::PopOut, MapSurface::Widget(crate::layout::PlacementId(pick % 4)), MapSurface::Battle][pick as usize % 4];
    let role = Role((pick % 3) as u16);
    if pick % 5 == 0 {
        return baking(app, pick / 5);
    }
    match choice % 64 {
        20 => {
            let token = token_for(app, |r| *r == Request::Map, pick);
            let window = token_for(app, |r| *r == Request::PopOut, pick);
            match pick / 3 % 12 {
                0..5 => AppEvent::Map(surface, [MapEvent::Created { token }, MapEvent::NotCreated { token, why: "No adapter.".into() }, MapEvent::Stopped { token, why: "Lost.".into() }, MapEvent::Open, MapEvent::Close][pick as usize / 3 % 5].clone()),
                5 => AppEvent::MapHere(crate::layout::PlacementId(pick % 4)),
                n => AppEvent::PopOut([PopOutEvent::Open, PopOutEvent::Close, PopOutEvent::Made { token: window }, PopOutEvent::NotMade { token: window, why: "No window.".into() }, PopOutEvent::Lost { token: window, why: "Gone.".into() }, PopOutEvent::NextMonitor, PopOutEvent::NotMoved { token: window, why: "One monitor.".into() }][n as usize % 7].clone()),
            }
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
                    ExportEvent::Progress { token, progress: Progress { frame: 1, frames: 2, hour: 3, ..Progress::default() } },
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
                    FilesEvent::Imported { token, theme },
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
        27 => AppEvent::Theme([crate::settings::ThemeEvent::Begin { base: None, draft: theme }, crate::settings::ThemeEvent::Save, crate::settings::ThemeEvent::Cancel][pick as usize % 3].clone()),
        28 => AppEvent::ExportOf([Target::Map, Target::Page(crate::layout::PageId("land".into()))][pick as usize % 2].clone()),
        29 => AppEvent::Frames(crate::frame::FramesEvent::Undo),
        30 => AppEvent::Pages([PagesEvent::Name("Copy".into()), PagesEvent::Save(SaveAs::New), PagesEvent::Save(SaveAs::Update), PagesEvent::Discard, PagesEvent::Confirm][pick as usize % 5].clone()),
        31 => {
            let token = token_for(app, |r| *r == Request::Layouts, pick);
            [AppEvent::LayoutsWrite(SaveEvent::Retry), AppEvent::LayoutsWrite(SaveEvent::Written(token)), AppEvent::LayoutsWrite(SaveEvent::NotWritten(token, "full".into()))][pick as usize / 3 % 3].clone()
        }
        32 => {
            let Some(placement) = app.pages().placements().first().cloned() else { return AppEvent::Pages(PagesEvent::Edit) };
            let zoom = [0, 150, 100][pick as usize % 3];
            AppEvent::Frames(crate::frame::FramesEvent::Set(placement.id, crate::layout::Change::Settings(Placement { zoom, ..placement })))
        }
        33 => AppEvent::Files(FilesEvent::Retry),
        34 => [AppEvent::Leave(Leave::Restart), AppEvent::Leaving(LeavingEvent::Save), AppEvent::Leaving(LeavingEvent::Stay)][pick as usize % 3].clone(),
        35 => AppEvent::ResetWidget(app.pages().placements().first().map_or(crate::layout::PlacementId(1), |p| p.id)),
        36..=60 => weighted(app, choice, pick),
        61..=63 => baking(app, pick),
        _ => super::app::event(app, choice, pick),
    }
}

fn weighted(app: &App, choice: u8, pick: u32) -> AppEvent {
    let first = app.pages().placements().first().map_or(crate::layout::PlacementId(1), |p| p.id);
    let theme = Theme { id: "t9".into(), name: "Theme 9".into(), dark: Default::default(), light: Default::default() };
    let page = PageId(["overview", "land"][pick as usize % 2].into());
    let dirty = app.pages().dirty(app.pages().shown());
    let zoomed = AppEvent::Frames(crate::frame::FramesEvent::Set(first, crate::layout::Change::Zoom(150)));
    match choice % 49 {
        0..=3 => match (app.pages().kind(), pick % 5) {
            (_, 0) => AppEvent::Pages(PagesEvent::Show(page)),
            ("viewing", _) => AppEvent::Pages(PagesEvent::Edit),
            ("editing", 1) => AppEvent::Frames(crate::frame::FramesEvent::Set(first, crate::layout::Change::Zoom(150))),
            ("editing", _) if !dirty => AppEvent::Pages(PagesEvent::Remove(first)),
            ("editing", 2) => AppEvent::Pages(PagesEvent::Save([SaveAs::New, SaveAs::Update][pick as usize / 5 % 2])),
            ("editing", _) => AppEvent::Pages(PagesEvent::Done),
            ("renaming-page", 1) => AppEvent::Pages(PagesEvent::Name(["X", "Y"][pick as usize / 5 % 2].into())),
            ("confirming-discard" | "confirming-reset" | "confirming-delete", _) => AppEvent::Pages(PagesEvent::Confirm),
            _ => AppEvent::Pages(PagesEvent::Back),
        },
        4 => {
            let token = token_for(app, |r| *r == Request::Layouts, pick | 1);
            [AppEvent::LayoutsWrite(SaveEvent::Written(token)), AppEvent::LayoutsWrite(SaveEvent::NotWritten(token, "full".into()))][pick as usize / 2 % 2].clone()
        }
        5 => AppEvent::Pages([PagesEvent::Discard, PagesEvent::Back, PagesEvent::Confirm, PagesEvent::Reset][pick as usize % 4].clone()),
        6 => [AppEvent::ResetWidget(first), AppEvent::Frames(crate::frame::FramesEvent::Undo)][pick as usize % 2].clone(),
        7 => AppEvent::Files(FilesEvent::Start([Job::StoreImage { from: "/images/a.png".into(), use_for: ImageUse::Backdrop }, Job::ExportTheme { theme, to: "/themes/x.json".into() }][pick as usize % 2].clone())),
        8 => {
            let token = token_for(app, |r| *r == Request::Files, pick | 1);
            AppEvent::Files([FilesEvent::NotDone { token, why: "Unreadable.".into() }, FilesEvent::Stored { token, image: "img".into() }, FilesEvent::Exported { token }][pick as usize / 2 % 3].clone())
        }
        9 => {
            let (settings, notes) = (token_for(app, |r| *r == Request::Settings, pick | 1), token_for(app, |r| *r == Request::Notes, pick | 1));
            [
                AppEvent::SettingsWrite(SaveEvent::NotWritten(settings, "full".into())),
                AppEvent::SettingsWrite(SaveEvent::Written(settings)),
                AppEvent::NotesWrite(SaveEvent::NotWritten(notes, "full".into())),
                AppEvent::Note(NoteEdit::Rename(RecordingId("r".into()), format!("Name {}", pick % 5))),
            ][pick as usize / 2 % 4]
                .clone()
        }
        10 | 11 => match app.leaving().kind() {
            "staying" => AppEvent::Leave([Leave::Close, Leave::Restart][pick as usize % 2]),
            _ => AppEvent::Leaving([LeavingEvent::Discard, LeavingEvent::Save, LeavingEvent::Discard, LeavingEvent::Stay][pick as usize % 4].clone()),
        },
        13..=16 => {
            let zoom = app.pages().placements().first().map_or(100, |p| p.zoom);
            match (app.frames().kind(), app.pages().kind()) {
                (_, "confirming-discard" | "confirming-reset") => AppEvent::Pages(PagesEvent::Confirm),
                ("undoable", "viewing") => [AppEvent::Pages(PagesEvent::Edit), AppEvent::Frames(crate::frame::FramesEvent::Undo), AppEvent::Pages(PagesEvent::ResetPages)][pick as usize % 3].clone(),
                ("undoable", "editing") => AppEvent::Pages([PagesEvent::Discard, PagesEvent::Reset, PagesEvent::Done][pick as usize % 3].clone()),
                (_, "viewing" | "editing") if zoom != 150 => zoomed,
                (_, "viewing" | "editing") => AppEvent::ResetWidget(first),
                _ => AppEvent::Pages(PagesEvent::Back),
            }
        }
        17..=20 => {
            let failed = |request: Request| token_for(app, |r| *r == request, pick | 1);
            match (app.leaving().kind(), app.files().kind(), pick % 3) {
                ("staying", "idle", 0) => AppEvent::Note(NoteEdit::Rename(RecordingId("r".into()), format!("Name {}", pick % 7))),
                ("staying", "idle", _) => AppEvent::Files(FilesEvent::Start([Job::StoreImage { from: "/images/a.png".into(), use_for: ImageUse::Backdrop }, Job::ExportTheme { theme, to: "/themes/x.json".into() }][pick as usize / 3 % 2].clone())),
                ("staying", ..) => AppEvent::Leave(Leave::Close),
                ("asking", ..) => AppEvent::Leaving([LeavingEvent::Discard, LeavingEvent::Discard, LeavingEvent::Save][pick as usize % 3].clone()),
                (_, "busy", 0) => AppEvent::Files(FilesEvent::NotDone { token: failed(Request::Files), why: "Unreadable.".into() }),
                (_, "busy", _) => AppEvent::Files(FilesEvent::Stored { token: failed(Request::Files), image: "img".into() }),
                (_, _, 0) => AppEvent::NotesWrite(SaveEvent::NotWritten(failed(Request::Notes), "full".into())),
                _ => AppEvent::SettingsWrite(SaveEvent::NotWritten(failed(Request::Settings), "full".into())),
            }
        }
        37..=48 => {
            let (zoom, map) = app.pages().placements().first().map_or((100, false), |p| (p.zoom, p.view.kind == "map"));
            match (app.frames().kind(), app.pages().kind()) {
                ("undoable", "viewing") => [AppEvent::Pages(PagesEvent::ResetPages), AppEvent::Frames(crate::frame::FramesEvent::Undo)][pick as usize % 2].clone(),
                (_, "viewing") if !map => AppEvent::Frames(crate::frame::FramesEvent::Set(first, crate::layout::Change::View(super::pages::view("map")))),
                (_, "viewing") if zoom != 150 => zoomed,
                (_, "viewing") => AppEvent::ResetWidget(first),
                _ => AppEvent::Pages([PagesEvent::Back, PagesEvent::Discard, PagesEvent::Confirm][pick as usize % 3].clone()),
            }
        }
        21..=28 => match (app.files().kind(), pick % 3) {
            ("idle", _) => AppEvent::Files(FilesEvent::Start(Job::StoreImage { from: "/images/sky.png".into(), use_for: ImageUse::Backdrop })),
            ("busy", 0) => {
                let mut next = app.settings().value().clone();
                next.appearance.backdrop.kind = [crate::settings::BackdropKind::Ambient, crate::settings::BackdropKind::Solid][pick as usize / 3 % 2].clone();
                AppEvent::Settings(next)
            }
            ("busy", 1) => AppEvent::SettingsWrite(SaveEvent::Written(token_for(app, |r| *r == Request::Settings, pick | 1))),
            ("busy", _) => AppEvent::Files(FilesEvent::Stored { token: token_for(app, |r| *r == Request::Files, pick | 1), image: "sky".into() }),
            _ => AppEvent::Files([FilesEvent::Retry, FilesEvent::Dismiss][pick as usize % 2].clone()),
        },
        29..=36 => match app.campaigns().shown() {
            None => match awaited(app).into_iter().find(|(request, _)| matches!(request, Request::Campaign { .. })) {
                Some((Request::Campaign { role }, token)) => AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: super::session::recording(&std::path::PathBuf::from("campaign-0.battleplan"), 2) }),
                _ => AppEvent::Load("campaign-0.battleplan".into()),
            },
            Some((recording, _)) => {
                let camera = app.map().camera().clone();
                let saved = app.notes().value().of(&recording.id).and_then(|notes| notes.aircraft.clone());
                match (saved.as_deref(), pick % 4) {
                    (Some("P"), 0) => AppEvent::NotesWrite(SaveEvent::Written(token_for(app, |r| *r == Request::Notes, pick | 1))),
                    (Some("P"), _) => AppEvent::Map(MapSurface::Page, MapEvent::Camera(crate::map::Camera { overlays: !camera.overlays, ..camera })),
                    (_, 0) => AppEvent::Map(MapSurface::Page, MapEvent::Camera(crate::map::Camera { aircraft: Some("Q".into()), ..camera })),
                    _ => AppEvent::Note(NoteEdit::Aircraft(recording.id.clone(), Some("P".into()))),
                }
            }
        },
        _ => {
            let token = token_for(app, |r| *r == Request::Export, pick | 1);
            [AppEvent::ExportOf(Target::Map), AppEvent::Export(ExportEvent::Destination("/videos/out.mp4".into())), AppEvent::Export(ExportEvent::Start), AppEvent::Export(ExportEvent::NotFinished { token, why: "Stopped.".into(), partial: None })][pick as usize % 4].clone()
        }
    }
}

fn baking(app: &App, pick: u32) -> AppEvent {
    let shown = app.campaigns().shown_role().zip(app.campaigns().shown()).map(|(role, (recording, branch))| (role, recording.revision.clone(), branch.id));
    let Some((role, revision, branch)) = shown else {
        return match awaited(app).into_iter().find(|(request, _)| matches!(request, Request::Campaign { .. })) {
            Some((Request::Campaign { role }, token)) => AppEvent::Campaign(role, CampaignEvent::Opened { token, recording: super::session::recording(&std::path::PathBuf::from(format!("campaign-{}.battleplan", pick % 2)), 2) }),
            _ => AppEvent::Load(format!("campaign-{}.battleplan", pick % 2).into()),
        };
    };
    let child = app.bakes().launches().filter_map(|(_, launch)| launch.child.token().map(|token| (token, launch.child.kind()))).nth(pick as usize / 16 % 2);
    let part = Part { dataset: "army".into(), params: Vec::new(), first: 0, last: 719 + (pick / 7 % 2) as i32 };
    let exit = Exit { code: [Some(0), Some(3), None][pick as usize / 8 % 3] };
    match (pick % 10, child) {
        (0 | 1, Some((token, "starting" | "exited-early" | "abandoned" | "unanswered"))) => AppEvent::Bake(if pick / 10 % 3 == 0 { BakeEvent::NotStarted { token, why: "Couldn’t start the background bake: Access is denied.".into() } } else { BakeEvent::Started { token, pid: 100 + pick % 50 } }),
        (0 | 1 | 2, Some((token, _))) => AppEvent::Bake(BakeEvent::Exited { token, exit }),
        (0..=2, None) => AppEvent::Missing { role, revision, branch, from: None, wants: super::bake::wants_of(pick / 4) },
        (3, None) => AppEvent::RetryBake { role, revision, branch, from: None, wants: super::bake::wants_of(pick / 4) },
        (3, Some(_)) => AppEvent::Missing { role, revision: [revision, "other".into()][pick as usize / 10 % 2].clone(), branch, from: None, wants: super::bake::wants_of(pick / 4) },
        (4, _) => [AppEvent::Campaign(role, CampaignEvent::Close), AppEvent::ChooseJoin { role, segment: "s1".into(), parent: [None, Some("p1".to_owned())][pick as usize / 10 % 2].clone() }, AppEvent::Campaign(role, CampaignEvent::ChooseBranch(u64::from(pick / 10 % 2)))][pick as usize / 20 % 3].clone(),
        (5, _) => AppEvent::Damaged { role, revision, branch, part },
        (6, _) => AppEvent::Bake(BakeEvent::Rebaked { token: token_for(app, |r| *r == Request::Rebuild, pick), outcome: [Rebaked::Done, Rebaked::Held("readers present".into()), Rebaked::Held("readers present".into()), Rebaked::Failed("Access is denied.".into())][pick as usize / 10 % 4].clone() }),
        (7, _) => AppEvent::Tick([1.0, 2.5, 6.0][pick as usize / 10 % 3]),
        (8, _) => match app.leaving().kind() {
            "staying" => AppEvent::Leave(Leave::Close),
            _ => AppEvent::Leaving([LeavingEvent::Stay, LeavingEvent::Discard][pick as usize / 10 % 2].clone()),
        },
        _ => AppEvent::Load(format!("campaign-{}.battleplan", pick / 10 % 3).into()),
    }
}

#[derive(Default)]
struct Children {
    alive: BTreeMap<Token, crate::bake::Chain>,
    started: BTreeSet<Token>,
    stopped: BTreeSet<Token>,
}

impl Children {
    fn after(&mut self, app: &App, next: &AppEvent, outcome: &Outcome<AppEffect>) {
        let effects = outcome.clone().effects();
        if outcome.applied() {
            match next {
                AppEvent::Bake(BakeEvent::Started { token, .. }) => {
                    self.started.insert(*token);
                }
                AppEvent::Bake(BakeEvent::NotStarted { token, .. } | BakeEvent::Exited { token, .. }) => {
                    self.alive.remove(token);
                }
                AppEvent::Damaged { revision, branch, .. } => self.alive.retain(|_, chain| chain.revision != *revision || chain.branch != *branch),
                _ => {}
            }
        }
        for effect in &effects {
            match effect {
                AppEffect::Bake(BakeEffect::Spawn { token, order }) => {
                    self.alive.insert(*token, order.chain.clone());
                }
                AppEffect::Bake(BakeEffect::Stop { token }) => {
                    assert!(self.started.contains(token), "B1: {token:?} was stopped before its spawn was answered, after {next:?}");
                    assert!(self.stopped.insert(*token), "B1: {token:?} was stopped twice, after {next:?}");
                }
                _ => {}
            }
        }
        let open: BTreeSet<Holding> = app.campaigns().roles().filter_map(|(_, slot)| match slot.state() {
            crate::session::Campaign::Open { recording, joins, .. } => Some(Holding { revision: recording.revision.clone(), joins: joins.clone() }),
            _ => None,
        }).collect();
        let staying = !matches!(app.leaving().kind(), "finishing" | "going");
        self.alive.retain(|_, chain| staying && open.contains(&Holding { revision: chain.revision.clone(), joins: chain.joins.clone() }));
        let believed: BTreeMap<Token, crate::bake::Chain> = app.bakes().launches().filter(|(_, launch)| matches!(launch.child, Child::Starting { exited: None, .. } | Child::Running { .. })).map(|(token, launch)| (token, launch.order.chain.clone())).collect();
        assert_eq!(believed, self.alive, "B2: the children the bake machine believes alive are not the ones the open campaigns asked for, after {next:?}");
        let keys: BTreeSet<&crate::bake::Chain> = believed.values().collect();
        assert_eq!(keys.len(), believed.len(), "B2: two children bake one revision, branch and join chain, after {next:?}");
        let mut acting = BTreeSet::new();
        for (_, launch) in app.bakes().launches().filter(|(_, launch)| launch.child.holds_files()) {
            assert!(acting.insert(launch.order.chain.clone()), "B4: a child starts while another of its chain may still run, after {next:?}");
        }
        for rebuild in app.bakes().rebuilds().iter().filter(|rebuild| matches!(rebuild.now, crate::bake::Try::Running { .. })) {
            assert!(acting.insert(rebuild.chain.clone()), "B4: a discard acts beside a child or another discard of its chain, after {next:?}");
        }
        if effects.iter().any(|effect| matches!(effect, AppEffect::Exit | AppEffect::Update(UpdateEffect::Install { .. }))) {
            assert!(!app.bakes().in_flight(), "B3: the app left with a bake child in flight, after {next:?}");
        }
    }
}

#[test]
fn whole_app_transitions_are_audited() {
    let baked = std::cell::RefCell::new(BTreeSet::new());
    crate::check::run(160, 0xa0d1_7000, vec((any::<u8>(), any::<u32>()), 0..48), |ops| {
        let (mut app, started) = super::app::started(crate::settings::PathSyntax::Unix, crate::settings::Folders { recordings: Some("/recordings".into()), ..Default::default() });
        let mut asked: Vec<(Request, Token)> = requests(&started);
        let mut oracle = Oracle::new(&app);
        let mut children = Children::default();
        for (choice, pick) in ops {
            let next = event(&app, choice, pick);
            let before = app.snapshot();
            let waiting = awaited(&app);
            let (modal, worked) = (app.leaving().kind() != "staying", work(&app));
            let prior = oracle.before(&app, &next);
            let outcome = app.step(next.clone());
            oracle.after(&app, &next, prior, &outcome);
            children.after(&app, &next, &outcome);
            for effect in outcome.clone().effects() {
                if let AppEffect::Bake(effect) = effect {
                    baked.borrow_mut().insert(crate::machine::Kind::kind(&effect));
                }
            }
            if let (AppEvent::Bake(event), true) = (&next, outcome.applied()) {
                baked.borrow_mut().insert(crate::machine::Kind::kind(event));
            }
            let leaving_event = matches!(next, AppEvent::Leave(_) | AppEvent::Leaving(_));
            if modal && !leaving_event && reply_of(&next).is_none() {
                assert_eq!(work(&app), worked, "I3: {next:?} changed the user's work while leaving");
            }
            if let (AppEvent::Files(FilesEvent::Imported { theme, .. }), true) = (&next, outcome.applied()) {
                let editing = matches!(app.theme(), crate::settings::ThemeEditor::Editing { draft, .. } if draft == theme);
                let kept = app.settings().value().themes.contains(theme);
                let named = app.notices().shown().iter().any(|notice| notice.text.contains(&theme.name));
                assert!(editing || kept || named, "I6: the delivered theme {theme:?} is nowhere");
            }
            holds(&app, &outcome.clone().effects());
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
    let baked = baked.into_inner();
    for kind in ["spawn", "stop", "rebake", "started", "not-started", "exited", "rebaked"] {
        assert!(baked.contains(kind), "the audit never saw a bake {kind}: {baked:?}");
    }
}
