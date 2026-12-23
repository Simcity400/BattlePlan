use crate::{
    commands::{self, Pick, SettingsPatch, SettingsView},
    fault::{Cause, Fault, Fix, Notice},
    host::Host,
    recordings::Recordings,
    snapshot::Snapshot,
    words::{self, Asked, EscapeStep, Screen},
};
use app_update::{Action, UpdateState};
use replay_settings::recorder_settings::NextLoad;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Main,
    Settings,
    Recordings,
}

impl View {
    pub fn parent(self) -> Option<View> {
        match self {
            View::Main => None,
            View::Settings | View::Recordings => Some(View::Main),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    View(View),
    ToggleAsk,
    AskDiscard,
    CancelDiscard,
    Stop(bool),
    Record,
    StopTrying,
    Open(Option<String>),
    ShowFiles,
    UserFolder,
    Folder,
    Settings(SettingsPatch),
    Campaign(String, Option<bool>, Option<NextLoad>),
    SaveFolder,
    Waiting { session: String, campaign: String, discard: bool },
    AskDiscardWaiting(Option<String>),
    Reveal(String),
    Relist,
    Dismiss,
    ReadSettings,
    UpdatePress,
    UpdateRestart,
    UpdateDismiss,
    UpdateRetry,
    Retry(Retry),
    Escape,
    PromptSeen,
    Close,
    Minimise,
    RowMenu(Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retry {
    Stop { discard: bool, session_key: u64 },
    Cancel { prompt: u64 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    Stop { discard: bool, session_key: u64 },
    Cancel { prompt: u64 },
    Record,
    StopTrying,
    ReadSettings { asked: u64 },
    Save(Save),
    List { panel: String, visit: u64, open: bool },
    Plain(Plain),
    Waiting { session: String, campaign: String, discard: bool },
    Update(UpdateWork),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Save {
    Patch(SettingsPatch),
    Campaign(String, Option<bool>, Option<NextLoad>),
    SaveFolder,
    UserFolder,
}

impl Save {
    pub fn picks(&self) -> bool {
        matches!(self, Save::SaveFolder | Save::UserFolder)
    }

    fn again(&self) -> Act {
        match self {
            Save::Patch(patch) => Act::Settings(patch.clone()),
            Save::Campaign(campaign, record, next) => Act::Campaign(campaign.clone(), *record, *next),
            Save::SaveFolder => Act::SaveFolder,
            Save::UserFolder => Act::UserFolder,
        }
    }

    fn failed(&self, fault: &Fault) -> Notice {
        match self {
            Save::Campaign(..) if fault.cause == Cause::Gone => Notice::of("Campaign Unavailable", fault).fix(Fix::Dismiss),
            _ => Notice::of("Settings Not Saved", fault).fix(Fix::Again),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Plain {
    Open(Option<String>),
    ShowFiles,
    Folder,
    Reveal(String),
}

impl Plain {
    pub fn failed(&self, fault: &Fault) -> Notice {
        let lost = matches!(fault.cause, Cause::Missing | Cause::Gone | Cause::NotRecording);
        let (title, fix) = match self {
            Plain::Open(Some(_)) => ("Recording Couldn’t Open", if lost { Fix::Refresh } else { Fix::Again }),
            Plain::Open(None) => ("BattlePlan Couldn’t Open", Fix::Again),
            Plain::ShowFiles => ("Session Files Unavailable", if lost { Fix::Dismiss } else { Fix::Again }),
            Plain::Folder => ("Recordings Folder Unavailable", if matches!(fault.cause, Cause::Missing | Cause::Denied) { Fix::ChooseFolder } else { Fix::Again }),
            Plain::Reveal(_) => ("Folder Couldn’t Open", if lost { Fix::Refresh } else { Fix::Again }),
        };
        Notice::of(title, fault).fix(fix)
    }

    fn again(&self) -> Act {
        match self {
            Plain::Open(path) => Act::Open(path.clone()),
            Plain::ShowFiles => Act::ShowFiles,
            Plain::Folder => Act::Folder,
            Plain::Reveal(path) => Act::Reveal(path.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateWork {
    Check,
    Download { from: View },
    Install,
}

impl Retry {
    fn failed(self, fault: &Fault) -> Notice {
        let title = match self {
            Retry::Stop { discard: true, .. } => "Session Not Discarded",
            Retry::Stop { discard: false, .. } => "Recording Not Saved",
            Retry::Cancel { .. } => "Recording Couldn’t Continue",
        };
        Notice::of(title, fault).fix(Fix::Again)
    }
}

#[derive(Debug)]
pub enum Reply {
    Prompt { result: Result<(), Fault>, retry: Retry },
    Recorded(Result<(), Fault>),
    Settings { asked: u64, result: Result<SettingsView, Fault> },
    Saved { result: Result<Option<SettingsView>, Fault>, save: Save },
    Listed(Result<Recordings, Fault>),
    Plain { result: Result<(), Fault>, plain: Plain },
    Waiting { result: Result<Option<String>, Fault>, session: String, campaign: String, discard: bool },
    Update { work: UpdateWork, result: Result<Option<UpdateState>, Fault> },
}

pub fn run(work: Work, host: &Host, pick: Option<Pick<'_>>) -> Reply {
    match work {
        Work::Stop { discard, session_key } => Reply::Prompt { result: host.recorder().stop(host, discard, session_key).map_err(Fault::from), retry: Retry::Stop { discard, session_key } },
        Work::Cancel { prompt } => {
            host.recorder().cancel_prompt(host, prompt);
            Reply::Prompt { result: Ok(()), retry: Retry::Cancel { prompt } }
        }
        Work::Record => {
            host.recorder().record();
            Reply::Recorded(Ok(()))
        }
        Work::StopTrying => {
            host.recorder().stop_trying(host);
            Reply::Recorded(Ok(()))
        }
        Work::ReadSettings { asked } => Reply::Settings { asked, result: commands::recorder_settings() },
        Work::Save(save) => {
            let result = match &save {
                Save::Patch(patch) => commands::update_recorder_settings(host, patch.clone()).map(Some),
                Save::Campaign(campaign, record, next) => commands::set_campaign_choice(host, campaign, *record, *next).map(Some),
                Save::SaveFolder => match pick {
                    Some(pick) => commands::choose_recordings_folder(host, pick),
                    None => Ok(None),
                },
                Save::UserFolder => match pick {
                    Some(pick) => commands::choose_user_folder(host, pick),
                    None => Ok(None),
                },
            };
            Reply::Saved { result, save }
        }
        Work::List { panel, visit, open } => Reply::Listed(commands::recordings(host, &panel, visit, open)),
        Work::Plain(plain) => {
            let result = match &plain {
                Plain::Open(path) => commands::open_replay(path.as_deref()),
                Plain::ShowFiles => commands::show_session_files(host),
                Plain::Folder => commands::open_recordings_folder(),
                Plain::Reveal(path) => commands::reveal_recording(path),
            };
            Reply::Plain { result, plain }
        }
        Work::Waiting { session, campaign, discard } => Reply::Waiting { result: commands::act_on_waiting(host, &session, &campaign, discard), session, campaign, discard },
        Work::Update(work) => {
            let result = match host.updates() {
                Some(Ok(updates)) => update_work(&updates, work),
                Some(Err(error)) => Err(error),
                None => Err("The update checks haven’t started yet.".into()),
            };
            Reply::Update { work, result: result.map_err(Fault::from) }
        }
    }
}

pub fn panel_name(instance: u64) -> String {
    format!("panel-{instance}")
}

fn update_work(updates: &Arc<app_update::Updates>, work: UpdateWork) -> Result<Option<UpdateState>, String> {
    match work {
        UpdateWork::Check => updates.check().map(Some),
        UpdateWork::Download { .. } => updates.download().map(Some),
        UpdateWork::Install => updates.install().map(|()| None),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsQueue {
    saving: u32,
    overlapped: bool,
    started: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drained {
    Show,
    Refresh,
    Wait,
}

impl SettingsQueue {
    pub fn asked(&self) -> u64 {
        self.started
    }

    pub fn current(&self, asked: u64) -> bool {
        asked == self.started && self.saving == 0
    }

    pub fn begin(&mut self) {
        self.overlapped |= self.saving > 0;
        self.saving += 1;
        self.started += 1;
    }

    pub fn end(&mut self, replied: bool) -> Drained {
        self.saving = self.saving.saturating_sub(1);
        if self.saving > 0 {
            return Drained::Wait;
        }
        let refresh = self.overlapped || !replied;
        self.overlapped = false;
        if refresh { Drained::Refresh } else { Drained::Show }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    pub notice: Notice,
    pub again: Option<Act>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptFailure {
    pub notice: Notice,
    pub retry: Retry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskKind {
    Confirm,
    Downloaded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateAsk {
    pub kind: AskKind,
    pub version: String,
    pub from: View,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Stop,
    Discard,
    Opens(View),
    Update,
    UpdateSettings,
    WaitingDiscard,
}

pub struct Model {
    pub panel: String,
    pub compact: bool,
    pub snapshot: Snapshot,
    pub settings: Option<SettingsView>,
    pub queue: SettingsQueue,
    pub recordings: Option<Recordings>,
    pub relisting: bool,
    list_wanted: bool,
    list_out: bool,
    visit: (u64, bool),
    pub view: View,
    pub opened: Option<u64>,
    pub stepped: Option<u64>,
    pub answering: Option<words::Answering>,
    pub prompt_failure: Option<PromptFailure>,
    pub confirming_waiting: Option<String>,
    pub failure: Option<Failed>,
    pub update: Option<UpdateState>,
    pub update_read: Option<String>,
    pub update_pending: bool,
    pub update_ask: Option<UpdateAsk>,
    pub focus: Option<Focus>,
    pub held_size: Option<u64>,
    pub row_menu: Option<String>,
    asked_session: Option<u64>,
    shown_prompt: Option<u64>,
}

pub enum Effect {
    Run(Work),
    Close,
    Hide { keep: bool },
    PromptSeen(u64),
}

impl Model {
    pub fn new(panel: String, snapshot: Snapshot, compact: bool, update: Option<Result<UpdateState, String>>) -> Self {
        let (update, update_read) = match update {
            Some(Ok(state)) => (Some(state), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        Self {
            panel,
            compact,
            asked_session: snapshot.session_key,
            snapshot,
            settings: None,
            queue: SettingsQueue::default(),
            recordings: None,
            relisting: false,
            list_wanted: !compact,
            list_out: false,
            visit: (0, false),
            view: View::Main,
            opened: None,
            stepped: None,
            answering: None,
            prompt_failure: None,
            confirming_waiting: None,
            failure: None,
            update,
            update_read,
            update_pending: false,
            update_ask: None,
            focus: None,
            held_size: None,
            row_menu: None,
            shown_prompt: None,
        }
    }

    pub fn first(&self) -> Vec<Effect> {
        vec![Effect::Run(Work::ReadSettings { asked: self.queue.asked() })]
    }

    pub fn asked(&self) -> Option<Asked> {
        words::asked_prompt(&self.snapshot, self.opened)
    }

    pub fn prompting(&self) -> bool {
        self.asked().is_some()
    }

    pub fn discarding(&self) -> bool {
        words::prompt_discards(self.asked(), self.stepped)
    }

    pub fn quitting(&self) -> bool {
        self.asked().is_some_and(|asked| asked.quitting)
    }

    pub(crate) fn update_asked(&self) -> bool {
        self.update_ask.as_ref().is_some_and(|ask| ask.from == self.view && Some(&ask.version) == self.update.as_ref().and_then(|state| state.downloaded_version.as_ref()))
    }

    fn settled(&self) -> bool {
        !self.prompting() && !self.prompt_busy() && self.failure.is_none() && self.prompt_failure.is_none()
    }

    pub fn closes_itself(&self) -> bool {
        self.compact && self.settled()
    }

    pub fn status(&mut self, next: Snapshot) -> Vec<Effect> {
        if next.revision < self.snapshot.revision {
            return Vec::new();
        }
        let phase = self.snapshot.phase;
        let prompt = self.snapshot.prompt.map(|prompt| prompt.id);
        if next.phase != crate::snapshot::Phase::Saving {
            self.held_size = words::card_size(&next).or(self.held_size.filter(|_| next.phase == crate::snapshot::Phase::Recording));
        }
        self.snapshot = next;
        if self.snapshot.session_key != self.asked_session {
            self.prompt_failure = None;
            self.asked_session = self.snapshot.session_key;
        }
        if let Some(id) = self.snapshot.prompt.map(|prompt| prompt.id)
            && Some(id) != prompt
        {
            self.row_menu = None;
            self.view = View::Main;
        }
        self.shown_prompt = self.snapshot.prompt.filter(|prompt| self.asked() == Some((*prompt).into())).map(|prompt| prompt.id);
        if !self.compact && (self.snapshot.phase != phase || self.view == View::Recordings) {
            self.list_wanted = true;
        }
        Vec::new()
    }

    pub fn recordings_changed(&mut self) {
        self.list_wanted |= !self.compact;
    }

    pub fn settings_used(&mut self) -> Vec<Effect> {
        vec![Effect::Run(Work::ReadSettings { asked: self.queue.asked() })]
    }

    pub fn updated(&mut self, state: UpdateState) {
        if self.update.as_ref().is_some_and(|current| current.revision > state.revision) {
            return;
        }
        self.update = Some(state);
        self.update_read = None;
    }

    pub fn take_listing(&mut self) -> Option<Work> {
        if !self.list_wanted || self.list_out || self.compact {
            return None;
        }
        self.list_wanted = false;
        self.list_out = true;
        let open = self.view == View::Recordings;
        if open && !self.visit.1 {
            self.visit.0 += 1;
        }
        self.visit.1 = open;
        Some(Work::List { panel: self.panel.clone(), visit: self.visit.0, open })
    }

    fn clear_error(&mut self) {
        self.failure = None;
    }

    fn navigate(&mut self, to: View) {
        if self.view.parent() == Some(to) {
            self.focus = Some(Focus::Opens(self.view));
        }
        let was = self.view == View::Recordings;
        self.row_menu = None;
        self.view = to;
        if was != (to == View::Recordings) {
            self.list_wanted |= !self.compact;
        }
    }

    fn save(&mut self, save: Save) -> Vec<Effect> {
        self.clear_error();
        self.queue.begin();
        vec![Effect::Run(Work::Save(save))]
    }

    pub(crate) fn prompt_busy(&self) -> bool {
        self.answering.is_some()
    }

    fn answer_prompt(&mut self, work: Work) -> Vec<Effect> {
        if self.prompt_busy() {
            return Vec::new();
        }
        self.answering = Some(match work {
            Work::Stop { discard: false, .. } => words::Answering::Saving,
            Work::Stop { discard: true, .. } => words::Answering::Discarding,
            _ => words::Answering::Cancelling,
        });
        self.prompt_failure = None;
        vec![Effect::Run(work)]
    }

    fn cancel_prompt(&mut self) -> Vec<Effect> {
        if self.prompt_busy() {
            return Vec::new();
        }
        self.clear_error();
        match self.snapshot.prompt {
            None => {
                self.opened = None;
                self.stepped = None;
                self.prompt_failure = None;
                self.focus = Some(Focus::Stop);
                Vec::new()
            }
            Some(prompt) => self.answer_prompt(Work::Cancel { prompt: prompt.id }),
        }
    }

    fn cancel_discard(&mut self) -> Vec<Effect> {
        if self.prompt_busy() {
            return Vec::new();
        }
        match self.asked() {
            Some(asked) if self.stepped == Some(asked.session_key) => {
                self.stepped = None;
                self.prompt_failure = None;
                self.focus = Some(Focus::Discard);
                Vec::new()
            }
            _ => self.cancel_prompt(),
        }
    }

    fn stop(&mut self, discard: bool, session_key: u64) -> Vec<Effect> {
        if !words::stop_confirmed(self.asked(), self.stepped, discard, session_key) {
            self.prompt_failure = None;
            return Vec::new();
        }
        self.answer_prompt(Work::Stop { discard, session_key })
    }

    fn update_press(&mut self) -> Vec<Effect> {
        self.clear_error();
        if self.update_pending {
            return Vec::new();
        }
        let state = self.update.as_ref();
        let action = words::update_action(state);
        let work = match action {
            Some(Action::Check) => UpdateWork::Check,
            Some(Action::Download) if state.is_some_and(|state| state.available_version.is_some()) => UpdateWork::Download { from: self.view },
            Some(Action::Install) => {
                if let Some(version) = state.and_then(|state| state.downloaded_version.clone()) {
                    self.update_ask = Some(UpdateAsk { kind: AskKind::Confirm, version, from: self.view });
                }
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        self.update_pending = true;
        vec![Effect::Run(Work::Update(work))]
    }

    fn dismiss_update(&mut self) {
        self.focus = Some(if self.update_ask.as_ref().is_some_and(|ask| ask.from == View::Settings) { Focus::UpdateSettings } else { Focus::Update });
        self.update_ask = None;
    }

    pub fn act(&mut self, act: Act, revision: u64) -> Vec<Effect> {
        match act {
            Act::View(view) => {
                self.navigate(view);
                Vec::new()
            }
            Act::ToggleAsk => {
                if !self.prompting() {
                    self.opened = self.snapshot.session_key;
                    self.stepped = None;
                    self.prompt_failure = None;
                    return Vec::new();
                }
                self.cancel_prompt()
            }
            Act::AskDiscard => {
                self.stepped = self.asked().map(|asked| asked.session_key);
                Vec::new()
            }
            Act::CancelDiscard => self.cancel_discard(),
            Act::Stop(discard) => {
                let Some(asked) = self.asked() else { return Vec::new() };
                self.clear_error();
                self.stop(discard, asked.session_key)
            }
            Act::Retry(Retry::Stop { discard, session_key }) => self.stop(discard, session_key),
            Act::Retry(Retry::Cancel { .. }) => self.cancel_prompt(),
            Act::Record => {
                self.clear_error();
                vec![Effect::Run(Work::Record)]
            }
            Act::StopTrying => vec![Effect::Run(Work::StopTrying)],
            Act::Open(path) => self.plain(Plain::Open(path)),
            Act::ShowFiles => self.plain(Plain::ShowFiles),
            Act::UserFolder => self.save(Save::UserFolder),
            Act::Folder => self.plain(Plain::Folder),
            Act::Reveal(path) => {
                self.row_menu = None;
                self.plain(Plain::Reveal(path))
            }
            Act::RowMenu(path) => {
                self.row_menu = path;
                Vec::new()
            }
            Act::Settings(patch) => self.save(Save::Patch(patch)),
            Act::Campaign(campaign, record, next) => self.save(Save::Campaign(campaign, record, next)),
            Act::SaveFolder => self.save(Save::SaveFolder),
            Act::Waiting { session, campaign, discard } => {
                self.confirming_waiting = None;
                self.clear_error();
                vec![Effect::Run(Work::Waiting { session, campaign, discard })]
            }
            Act::AskDiscardWaiting(key) => {
                if key.is_none() && self.confirming_waiting.is_some() {
                    self.focus = Some(Focus::WaitingDiscard);
                }
                self.confirming_waiting = key;
                Vec::new()
            }
            Act::Relist => {
                self.clear_error();
                self.relisting = true;
                self.list_wanted = !self.compact;
                Vec::new()
            }
            Act::Dismiss => {
                self.clear_error();
                Vec::new()
            }
            Act::ReadSettings => {
                self.clear_error();
                vec![Effect::Run(Work::ReadSettings { asked: self.queue.asked() })]
            }
            Act::UpdatePress => self.update_press(),
            Act::UpdateRestart => {
                self.update_ask = None;
                self.clear_error();
                if self.update_pending {
                    return Vec::new();
                }
                self.update_pending = true;
                vec![Effect::Run(Work::Update(UpdateWork::Install))]
            }
            Act::UpdateDismiss => {
                self.dismiss_update();
                Vec::new()
            }
            Act::UpdateRetry => {
                self.update_read = None;
                Vec::new()
            }
            Act::PromptSeen => self.shown_prompt.map(Effect::PromptSeen).into_iter().collect(),
            Act::Close => vec![Effect::Hide { keep: false }],
            Act::Minimise => vec![Effect::Hide { keep: true }],
            Act::Escape => {
                let screen = Screen {
                    row_menu: self.row_menu.is_some(),
                    update_asked: self.update_asked(),
                    confirming_waiting: self.confirming_waiting.is_some(),
                    prompting: self.prompting(),
                    discarding: self.discarding(),
                    prompt_busy: self.prompt_busy(),
                    up: self.view.parent().is_some(),
                };
                match words::escape_step(screen) {
                    EscapeStep::RowMenu => self.act(Act::RowMenu(None), revision),
                    EscapeStep::Update => {
                        self.dismiss_update();
                        Vec::new()
                    }
                    EscapeStep::Waiting => self.act(Act::AskDiscardWaiting(None), revision),
                    EscapeStep::Discard => self.cancel_discard(),
                    EscapeStep::Prompt => self.cancel_prompt(),
                    EscapeStep::Up => {
                        if let Some(up) = self.view.parent() {
                            self.navigate(up);
                        }
                        Vec::new()
                    }
                    EscapeStep::Close => vec![Effect::Close],
                    EscapeStep::None => Vec::new(),
                }
            }
        }
    }

    fn plain(&mut self, plain: Plain) -> Vec<Effect> {
        self.clear_error();
        vec![Effect::Run(Work::Plain(plain))]
    }

    pub fn offers(&self, act: &Act) -> bool {
        let repeated = match act {
            Act::Stop(discard) => self.prompt_failure.as_ref().is_some_and(|failed| matches!(failed.retry, Retry::Stop { discard: tried, .. } if tried == *discard)),
            _ => self.failure.as_ref().is_some_and(|failed| failed.again.as_ref() == Some(act)),
        };
        !repeated
    }

    fn fail(&mut self, notice: Notice, again: impl Into<Option<Act>>) {
        let again = again.into().filter(|_| notice.fix == Some(Fix::Again));
        self.failure = Some(Failed { notice, again });
    }

    pub fn reply(&mut self, reply: Reply) -> Vec<Effect> {
        match reply {
            Reply::Prompt { result, retry } => {
                self.answering = None;
                match result {
                    Ok(()) => {
                        self.opened = None;
                        self.stepped = None;
                        self.focus = Some(Focus::Stop);
                    }
                    Err(fault) => self.prompt_failure = Some(PromptFailure { notice: retry.failed(&fault), retry }),
                }
                Vec::new()
            }
            Reply::Recorded(result) => {
                if let Err(fault) = result {
                    self.fail(Notice::of("Recording Couldn’t Start", &fault).fix(Fix::Again), Act::Record);
                }
                Vec::new()
            }
            Reply::Settings { asked, result } => {
                if self.queue.current(asked) {
                    match result {
                        Ok(view) => {
                            self.settings = Some(view);
                            self.list_wanted |= !self.compact;
                        }
                        Err(fault) => self.fail(Notice::of("Settings Unavailable", &fault).fix(Fix::Again), Act::ReadSettings),
                    }
                }
                Vec::new()
            }
            Reply::Saved { result, save } => {
                let replied = matches!(result, Ok(Some(_)));
                let mut shown = None;
                match result {
                    Ok(Some(view)) => {
                        if let Some(warning) = &view.warning {
                            self.fail(Notice::warning("Save Not Confirmed").reason("Windows didn’t confirm the change reached the disk.").details(warning.as_str()).fix(Fix::Dismiss), None::<Act>);
                        }
                        shown = Some(view);
                    }
                    Ok(None) => {}
                    Err(fault) => self.fail(save.failed(&fault), save.again()),
                }
                match self.queue.end(replied) {
                    Drained::Show => {
                        self.settings = shown.or(self.settings.take());
                        self.list_wanted |= !self.compact;
                        Vec::new()
                    }
                    Drained::Refresh => {
                        self.list_wanted |= !self.compact;
                        vec![Effect::Run(Work::ReadSettings { asked: self.queue.asked() })]
                    }
                    Drained::Wait => Vec::new(),
                }
            }
            Reply::Listed(result) => {
                self.list_out = false;
                self.relisting = false;
                match result {
                    Ok(recordings) => {
                        if let Some(path) = &self.row_menu
                            && !recordings.saved.iter().any(|row| row.path == *path)
                        {
                            self.row_menu = None;
                        }
                        self.recordings = Some(recordings);
                    }
                    Err(fault) => self.fail(Notice::of("Recordings Unavailable", &fault).fix(Fix::Again), Act::Relist),
                }
                Vec::new()
            }
            Reply::Plain { result, plain } => {
                if let Err(fault) = result {
                    self.fail(plain.failed(&fault), plain.again());
                }
                Vec::new()
            }
            Reply::Waiting { result, session, campaign, discard } => {
                match result {
                    Ok(Some(why)) => self.fail(words::country_tags(&why), None::<Act>),
                    Ok(None) => {}
                    Err(fault) => {
                        let title = if discard { "Recording Not Discarded" } else { "Recording Not Saved" };
                        let lost = matches!(fault.cause, Cause::Missing | Cause::Gone);
                        self.fail(Notice::of(title, &fault).fix(if lost { Fix::Refresh } else { Fix::Again }), Act::Waiting { session, campaign, discard });
                    }
                }
                Vec::new()
            }
            Reply::Update { work, result } => {
                self.update_pending = false;
                match result {
                    Ok(state) => {
                        if let Some(state) = state {
                            self.updated(state);
                        }
                        if let UpdateWork::Download { from } = work
                            && let Some(version) = self.update.as_ref().and_then(|state| state.downloaded_version.clone())
                        {
                            self.update_ask = Some(UpdateAsk { kind: AskKind::Downloaded, version, from });
                        }
                    }
                    Err(fault) => {
                        if words::update_failure(self.update.as_ref()).is_none() {
                            let title = match work {
                                UpdateWork::Check => words::UPDATE_CHECK_FAILED,
                                UpdateWork::Download { .. } => "Update Not Downloaded",
                                UpdateWork::Install => "Update Not Installed",
                            };
                            self.fail(Notice::of(title, &fault).fix(Fix::Again), Act::UpdatePress);
                        }
                    }
                }
                Vec::new()
            }
        }
    }
}
