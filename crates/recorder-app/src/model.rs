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
    Open(Option<String>),
    ShowFiles,
    Recover,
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
            Save::Patch(patch) => Act::Settings(*patch),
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
    Recover,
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
            Plain::Recover => ("Recovery Unavailable", Fix::Again),
            Plain::Folder => ("Recordings Folder Unavailable", if matches!(fault.cause, Cause::Missing | Cause::Denied) { Fix::ChooseFolder } else { Fix::Again }),
            Plain::Reveal(_) => ("Folder Couldn’t Open", if lost { Fix::Refresh } else { Fix::Again }),
        };
        Notice::of(title, fault).fix(fix)
    }

    fn again(&self) -> Act {
        match self {
            Plain::Open(path) => Act::Open(path.clone()),
            Plain::ShowFiles => Act::ShowFiles,
            Plain::Recover => Act::Recover,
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
        Work::ReadSettings { asked } => Reply::Settings { asked, result: commands::recorder_settings() },
        Work::Save(save) => {
            let result = match &save {
                Save::Patch(patch) => commands::update_recorder_settings(host, *patch).map(Some),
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
                Plain::Recover => host.recorder().recover(host).map_err(Fault::from),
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

    pub fn update_asked(&self) -> bool {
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

    pub fn prompt_busy(&self) -> bool {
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
            Act::Open(path) => self.plain(Plain::Open(path)),
            Act::ShowFiles => self.plain(Plain::ShowFiles),
            Act::Recover => self.plain(Plain::Recover),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{panel::Prompt, snapshot::Phase};

    fn live(session_key: u64) -> Snapshot {
        Snapshot { phase: Phase::Recording, campaign: Some("00000000-0000-4000-8000-000000000000".into()), session_key: Some(session_key), revision: 1, ..Snapshot::default() }
    }

    fn work(effects: &[Effect]) -> Vec<Work> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Run(work) => Some(work.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_settings_save_is_sent_at_once_and_overlapping_saves_end_in_one_read_of_what_is_stored() {
        let mut queue = SettingsQueue::default();
        queue.begin();
        queue.begin();
        assert_eq!(queue.end(true), Drained::Wait, "a reply while another save is out shows nothing yet");
        assert_eq!(queue.end(true), Drained::Refresh, "once both are answered the panel reads what is stored, whichever committed first");
        queue.begin();
        assert_eq!(queue.end(true), Drained::Show, "a save on its own shows its reply");
        queue.begin();
        assert_eq!(queue.end(false), Drained::Refresh, "a failed save is followed by a read of what is stored");
        let asked = queue.asked();
        queue.begin();
        assert!(!queue.current(asked), "a read that started before a later save never replaces what that save shows");
        queue.end(true);
        assert!(!queue.current(asked));
        assert!(queue.current(queue.asked()));
    }

    #[test]
    fn the_panels_own_stop_asks_about_the_session_it_shows_and_a_reply_for_an_old_session_never_acts() {
        let mut model = Model::new("a".into(), live(3), false, None);
        assert!(model.act(Act::ToggleAsk, 1).is_empty());
        assert_eq!(model.asked(), Some(Asked { quitting: false, discarding: false, session_key: 3 }));
        assert_eq!(work(&model.act(Act::Stop(false), 1)), [Work::Stop { discard: false, session_key: 3 }]);
        assert!(model.act(Act::Stop(false), 1).is_empty(), "a second Save while the first is out sends nothing");
        model.reply(Reply::Prompt { result: Err("BattlePlan Recorder had already begun saving this session, so nothing was changed.".to_owned().into()), retry: Retry::Stop { discard: false, session_key: 3 } });
        let failure = model.prompt_failure.clone().expect("the failure is shown in the prompt");
        assert_eq!((failure.notice.title.as_str(), failure.notice.fix), ("Recording Not Saved", Some(Fix::Again)), "the failed operation and its recovery lead");
        assert_eq!(failure.notice.reason.as_deref(), Some("BattlePlan Recorder had already begun saving this session, so nothing was changed."), "the recorder’s own sentence is the reason, on hover");
        assert!(!model.offers(&Act::Stop(false)) && model.offers(&Act::Stop(true)), "Try Again is the one way to repeat the save; Discard stays");
        assert_eq!(work(&model.act(Act::Retry(failure.retry), 1)), [Work::Stop { discard: false, session_key: 3 }], "Try Again repeats the save");
        assert_eq!(model.prompt_failure, None, "the failure and its Try Again leave while the save is out");
        let named = Snapshot { name: Some("Spain 1936".into()), ..model.snapshot.clone() };
        let card = words::card(&named, None, model.answering).expect("the session keeps its card");
        assert_eq!((card.state, card.dot, card.action), ("Saving", words::Dot::Spin, None), "the card says the save is running again, not Recording");
        assert_eq!(words::save_label(false, model.answering), "Saving\u{2026}", "and the held Save says it is busy");
        assert!(model.act(Act::Retry(failure.retry), 1).is_empty(), "a second Try Again while the first is out sends nothing");
        model.reply(Reply::Prompt { result: Err("the drive is busy".to_owned().into()), retry: failure.retry });
        assert!(model.prompt_failure.is_some() && !model.prompt_busy(), "a failed retry offers Try Again once more");
        assert_eq!(words::card(&named, None, model.answering).map(|card| card.state), Some("Recording"), "a failed save leaves the session recording, as it is");
        let waiting = Act::Waiting { session: "s".into(), campaign: "c".into(), discard: false };
        model.reply(Reply::Waiting { result: Err("the drive is busy".to_owned().into()), session: "s".into(), campaign: "c".into(), discard: false });
        assert!(!model.offers(&waiting) && model.offers(&Act::Waiting { session: "t".into(), campaign: "c".into(), discard: false }), "a waiting row whose save failed offers Try Again alone; other rows keep Save");
        model.status(Snapshot { revision: 2, ..live(4) });
        assert_eq!(model.prompt_failure, None, "a new session clears the old session’s failure");
        assert!(model.act(Act::Retry(failure.retry), 2).is_empty(), "and its Try again acts on nothing");
    }

    #[test]
    fn discard_takes_a_second_step_that_escape_steps_back_from() {
        let mut model = Model::new("a".into(), live(5), false, None);
        model.act(Act::ToggleAsk, 1);
        model.act(Act::AskDiscard, 1);
        assert!(model.discarding());
        assert!(work(&model.act(Act::Stop(false), 1)).is_empty(), "the confirmation step offers no Save");
        assert!(model.act(Act::Escape, 1).is_empty());
        assert!(!model.discarding() && model.prompting(), "Escape steps back to Save or Discard");
        assert_eq!(model.focus, Some(Focus::Discard));
        model.act(Act::Escape, 1);
        assert!(!model.prompting(), "and then closes the question");
        assert!(matches!(model.act(Act::Escape, 1).as_slice(), [Effect::Close]), "and then the panel");
    }

    #[test]
    fn a_compact_prompt_closes_itself_once_answered_and_only_reports_a_prompt_the_user_acted_on() {
        let asked = Prompt { id: 9, quitting: true, discarding: false, session_key: 2 };
        let mut model = Model::new("a".into(), Snapshot::default(), true, None);
        model.status(Snapshot { prompt: Some(asked), revision: 3, ..live(2) });
        assert_eq!(model.view, View::Main);
        assert!(!model.closes_itself(), "a prompt still asked keeps the panel open");
        assert_eq!(model.shown_prompt, Some(9));
        assert!(matches!(model.act(Act::PromptSeen, 3).as_slice(), [Effect::PromptSeen(9)]));
        assert_eq!(work(&model.act(Act::Escape, 3)), [Work::Cancel { prompt: 9 }], "Escape cancels the recorder’s own question");
        model.reply(Reply::Prompt { result: Ok(()), retry: Retry::Cancel { prompt: 9 } });
        model.status(Snapshot { prompt: None, revision: 4, ..live(2) });
        assert!(model.closes_itself());
        assert!(model.take_listing().is_none(), "a compact panel lists nothing");
        assert!(model.status(Snapshot { revision: 1, ..Snapshot::default() }).is_empty());
        assert_eq!(model.snapshot.revision, 4, "an older status never replaces a newer one");
    }

    #[test]
    fn the_size_holds_its_last_live_value_while_saving_and_takes_the_published_size_after() {
        use crate::snapshot::Phase;
        let mb = 1 << 20;
        let mut model = Model::new("a".into(), live(3), false, None);
        model.status(Snapshot { size_bytes: Some(900 * mb), revision: 2, ..live(3) });
        assert_eq!(model.held_size, Some(900 * mb));
        model.status(Snapshot { phase: Phase::Saving, size_bytes: None, revision: 3, ..live(3) });
        assert_eq!(words::card(&Snapshot { name: Some("Spain 1936 (Recording)".into()), ..model.snapshot.clone() }, model.held_size, None).and_then(|card| card.size), Some(900 * mb));
        model.status(Snapshot { phase: Phase::Saved, saved_bytes: Some(850 * mb), revision: 4, ..live(3) });
        assert_eq!(model.held_size, Some(850 * mb));
    }

    #[test]
    fn the_row_menu_opens_for_one_recording_and_closes_on_its_choice() {
        let mut model = Model::new("a".into(), Snapshot::default(), false, None);
        model.act(Act::View(View::Recordings), 0);
        model.act(Act::RowMenu(Some("x".into())), 0);
        assert_eq!(model.row_menu.as_deref(), Some("x"));
        assert_eq!(work(&model.act(Act::Reveal("x".into()), 0)), [Work::Plain(Plain::Reveal("x".into()))]);
        assert_eq!(model.row_menu, None, "choosing a row action closes its menu");

        model.act(Act::RowMenu(Some("x".into())), 0);
        model.act(Act::Escape, 0);
        assert_eq!((model.view, model.row_menu.as_deref()), (View::Recordings, None), "Escape closes the menu before leaving Recordings");

        model.act(Act::RowMenu(Some("x".into())), 0);
        model.act(Act::View(View::Main), 0);
        model.act(Act::View(View::Recordings), 0);
        assert_eq!(model.row_menu, None, "a new visit starts without a menu");

        model.act(Act::RowMenu(Some("x".into())), 0);
        model.reply(Reply::Listed(Ok(Recordings::default())));
        assert_eq!(model.row_menu, None, "refreshing away the selected recording dismisses its menu");
    }

    #[test]
    fn the_recordings_list_is_read_one_at_a_time_and_each_visit_is_counted_once() {
        let mut model = Model::new("a".into(), Snapshot::default(), false, None);
        assert_eq!(model.take_listing(), Some(Work::List { panel: "a".into(), visit: 0, open: false }));
        model.act(Act::View(View::Recordings), 0);
        assert_eq!(model.take_listing(), None, "one read at a time");
        model.reply(Reply::Listed(Ok(Recordings::default())));
        assert_eq!(model.take_listing(), Some(Work::List { panel: "a".into(), visit: 1, open: true }));
        model.recordings_changed();
        model.reply(Reply::Listed(Ok(Recordings::default())));
        assert_eq!(model.take_listing(), Some(Work::List { panel: "a".into(), visit: 1, open: true }), "the same visit, read again");
        model.reply(Reply::Listed(Err("the folder vanished".to_owned().into())));
        let failed = model.failure.clone().expect("a failed listing is shown");
        assert_eq!((failed.notice.title.as_str(), failed.notice.details.as_deref(), failed.again), ("Recordings Unavailable", Some("the folder vanished"), Some(Act::Relist)));
        model.act(Act::Escape, 0);
        assert_eq!((model.view, model.focus), (View::Main, Some(Focus::Opens(View::Recordings))));
    }

    #[test]
    fn an_update_asks_before_it_restarts_and_a_failure_the_state_already_shows_isnt_shown_twice() {
        let mut model = Model::new("a".into(), Snapshot::default(), false, None);
        assert!(model.act(Act::UpdatePress, 0).is_empty(), "nothing to press before the state is read");
        model.update_read = Some("synthetic".into());
        model.act(Act::UpdateRetry, 0);
        assert_eq!(model.update_read, None);
        model.reply(Reply::Update { work: UpdateWork::Check, result: Err("offline".to_owned().into()) });
        assert_eq!(model.failure.as_ref().map(|failed| failed.notice.title.as_str()), Some("Update Check Failed"));
    }

    fn os(code: i32) -> Fault {
        let error = std::io::Error::from_raw_os_error(code);
        Fault::io(&error, format!(r"C:\Users\Player\Recordings\Spain.battleplan: {error}"))
    }

    fn faults() -> Vec<Fault> {
        vec![
            os(2),
            os(5),
            os(32),
            Fault::new(Cause::NotRecording, r"C:\Users\Player\notes.txt"),
            Fault::new(Cause::Gone, r"C:\Users\Player\Recordings\sessions\7"),
            Fault::from(r"spool retained at C:\Recordings\sessions\7: access is denied (os error 5)".to_owned()),
            Fault::from("BattlePlan Recorder is quitting, so it starts nothing more.".to_owned()),
        ]
    }

    fn shown_notices() -> Vec<(Notice, Option<Act>)> {
        use crate::{recordings::Unreadable, snapshot::{OmissionReason, OmittedLoads}};
        use recorder::controller::Trouble;
        let mut shown = Vec::new();
        let mut take = |model: &mut Model| {
            if let Some(failed) = model.failure.take() {
                shown.push((failed.notice, failed.again));
            }
            if let Some(failed) = model.prompt_failure.take() {
                shown.push((failed.notice, Some(Act::Retry(failed.retry))));
            }
        };
        for fault in faults() {
            let mut model = Model::new("a".into(), live(3), false, None);
            for plain in [Plain::Open(Some("x".into())), Plain::Open(None), Plain::ShowFiles, Plain::Folder, Plain::Reveal("x".into())] {
                model.reply(Reply::Plain { result: Err(fault.clone()), plain });
                take(&mut model);
            }
            model.reply(Reply::Recorded(Err(fault.clone())));
            take(&mut model);
            model.reply(Reply::Settings { asked: model.queue.asked(), result: Err(fault.clone()) });
            take(&mut model);
            for save in [Save::Patch(SettingsPatch::default()), Save::Campaign("x".into(), Some(true), None), Save::SaveFolder] {
                model.queue.begin();
                model.reply(Reply::Saved { result: Err(fault.clone()), save });
                take(&mut model);
            }
            model.reply(Reply::Listed(Err(fault.clone())));
            take(&mut model);
            for discard in [false, true] {
                model.reply(Reply::Waiting { result: Err(fault.clone()), session: "s".into(), campaign: "c".into(), discard });
                take(&mut model);
            }
            for work in [UpdateWork::Check, UpdateWork::Download { from: View::Main }, UpdateWork::Install] {
                model.reply(Reply::Update { work, result: Err(fault.clone()) });
                take(&mut model);
            }
            for retry in [Retry::Stop { discard: false, session_key: 3 }, Retry::Stop { discard: true, session_key: 3 }, Retry::Cancel { prompt: 1 }] {
                model.reply(Reply::Prompt { result: Err(fault.clone()), retry });
                take(&mut model);
            }
        }
        let mut model = Model::new("a".into(), live(3), false, None);
        model.reply(Reply::Waiting { result: Ok(Some(r"C:\game\localisation: unreadable (os error 5)".into())), session: "s".into(), campaign: "c".into(), discard: false });
        take(&mut model);
        let error = r"spool retained at C:\Recordings\sessions\7: access is denied (os error 5)";
        for trouble in [Trouble::UnknownBuild, Trouble::AnotherRecorder, Trouble::Unfinished, Trouble::UserFolder, Trouble::Stopped, Trouble::NotStarted] {
            let snapshot = Snapshot { problem: Some(words::trouble(trouble, error)), ..live(3) };
            shown.extend(crate::view::rows(&snapshot).into_iter().filter(|row| row.0 == "problem").map(|(_, notice, again)| (notice, again)));
        }
        shown.extend(
            [
                words::several_games(3, "3 games are running: hoi4.exe (4120, 13:05), hoi4.exe (5120, 13:07). Close all but one to record."),
                words::failure_report_kept(std::path::Path::new(r"C:\Recordings\sessions\7\failure.json")),
                words::name_not_updated(&[r"C:\Recordings\Spain.battleplan".to_owned()]),
                words::nothing_discarded("the campaign in progress couldn’t be identified", "Stop couldn’t read which campaign was loaded, so every hour was kept."),
                words::finished_with_warning().with_details(error),
                words::stopped_early(error),
                words::dropped_hours(5, 3, "queue full"),
                words::unreadable(&Unreadable { whole: true, detail: r"C:\Recordings: Access is denied. (os error 5)".into() }),
                words::unreadable(&Unreadable { whole: false, detail: r"C:\Recordings\old: Access is denied. (os error 5)".into() }),
                words::updates_unavailable("error sending request for url (https://example.invalid/feed.json)"),
            ]
            .into_iter()
            .map(|notice| (notice, Some(Act::Relist))),
        );
        for reason in [None, Some(OmissionReason::Off), Some(OmissionReason::Elsewhere), Some(OmissionReason::Settings), Some(OmissionReason::NotAdmitted)] {
            shown.extend(words::omitted(Some(&OmittedLoads { loads: 2, hours: 12, reason })).map(|notice| (notice, None)));
        }
        shown
    }

    #[test]
    fn every_notice_leads_with_a_title_case_operation_and_keeps_paths_and_os_text_behind_details() {
        use crate::words::tests::{plain_face, title_case};
        let shown = shown_notices();
        assert!(shown.len() > 150, "every failure path is walked: {}", shown.len());
        for (notice, again) in &shown {
            let title = notice.title.as_str();
            assert!(title_case(title) && plain_face(title), "the title names the failed operation in Title Case: {title:?}");
            assert!(notice.quantity.as_deref().is_none_or(title_case), "{title}: {:?}", notice.quantity);
            assert!(notice.reason.as_deref().is_none_or(plain_face), "{title}: the reason is short and plain: {:?}", notice.reason);
            assert!(notice.fix.is_none_or(|fix| title_case(fix.label())), "{title}");
            assert!(notice.fix != Some(Fix::Again) || again.is_some(), "{title}: Try Again repeats something");
        }
        for fault in faults().into_iter().filter(|fault| fault.details.is_some()) {
            let mut model = Model::new("a".into(), live(3), false, None);
            model.reply(Reply::Plain { result: Err(fault.clone()), plain: Plain::Folder });
            assert_eq!(model.failure.map(|failed| failed.notice.details), Some(fault.details), "the technical text is kept, copyable, behind Details");
        }
    }

    #[test]
    fn a_failure_offers_the_recovery_that_fits_its_cause() {
        let mut model = Model::new("a".into(), live(3), false, None);
        let mut fix = |plain: Plain, fault: Fault| {
            model.reply(Reply::Plain { result: Err(fault), plain });
            model.failure.take().map(|failed| (failed.notice.title, failed.notice.fix, failed.again))
        };
        assert_eq!(fix(Plain::Folder, os(5)), Some(("Recordings Folder Unavailable".into(), Some(Fix::ChooseFolder), None)));
        assert_eq!(fix(Plain::Folder, os(32)), Some(("Recordings Folder Unavailable".into(), Some(Fix::Again), Some(Act::Folder))));
        assert_eq!(fix(Plain::Open(Some("x".into())), os(2)), Some(("Recording Couldn’t Open".into(), Some(Fix::Refresh), None)));
        assert_eq!(fix(Plain::ShowFiles, Fault::bare(Cause::Gone)), Some(("Session Files Unavailable".into(), Some(Fix::Dismiss), None)));
        model.reply(Reply::Plain { result: Err(os(2)), plain: Plain::Reveal("x".into()) });
        model.act(Act::Relist, 0);
        assert_eq!((model.failure.as_ref(), model.relisting), (None, true), "Refresh Recordings answers the failure that offered it");
        model.queue.begin();
        model.reply(Reply::Saved { result: Err(Fault::new(Cause::Gone, "\"x\" isn’t a campaign identifier")), save: Save::Campaign("x".into(), Some(true), None) });
        let stale = model.failure.take().expect("a stale campaign choice is shown");
        assert_eq!((stale.notice.title.as_str(), stale.notice.fix), ("Campaign Unavailable", Some(Fix::Dismiss)), "never “Unknown campaign”");
        model.queue.begin();
        model.reply(Reply::Saved { result: Err(os(5)), save: Save::Patch(SettingsPatch { auto_save: Some(true), ..SettingsPatch::default() }) });
        let unsaved = model.failure.take().expect("a failed save is shown");
        assert_eq!((unsaved.notice.title.as_str(), unsaved.again), ("Settings Not Saved", Some(Act::Settings(SettingsPatch { auto_save: Some(true), ..SettingsPatch::default() }))), "Try Again sends the same change");
    }
}
