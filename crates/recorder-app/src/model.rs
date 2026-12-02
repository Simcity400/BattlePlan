use crate::{
    commands::{self, Pick, SettingsPatch, SettingsView},
    host::Host,
    recordings::Recordings,
    snapshot::Snapshot,
    words::{self, Asked, EscapeStep, Failure, Screen},
};
use app_update::{Action, Channel, UpdateState};
use replay_settings::recorder_settings::NextLoad;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Main,
    Settings,
    Record,
    Recordings,
}

impl View {
    pub fn parent(self) -> Option<View> {
        match self {
            View::Main => None,
            View::Settings | View::Recordings => Some(View::Main),
            View::Record => Some(View::Settings),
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
    Folder,
    Settings(SettingsPatch),
    Campaign(String, Option<bool>, Option<NextLoad>),
    SaveFolder,
    UserFolder(bool),
    Waiting { session: String, campaign: String, discard: bool },
    AskDiscardWaiting(Option<String>),
    Reveal(String),
    Compress(String),
    Relist,
    Dismiss,
    Disclose(Option<String>),
    UpdatePress,
    UpdateRestart,
    UpdateDismiss,
    UpdateChannel(Channel),
    UpdateRetry,
    OpenRelease(String),
    Retry(Retry),
    Escape,
    PromptSeen,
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
    UserFolder(bool),
}

impl Save {
    pub fn picks(&self) -> bool {
        matches!(self, Save::SaveFolder | Save::UserFolder(true))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Plain {
    Open(Option<String>),
    ShowFiles,
    Folder,
    Reveal(String),
    Compress(String),
    OpenRelease(String),
}

impl Plain {
    fn sentence(&self) -> &'static str {
        match self {
            Plain::Open(Some(_)) => "Couldn’t open the recording in BattlePlan.",
            Plain::Open(None) => "Couldn’t open BattlePlan.",
            Plain::ShowFiles => "Couldn’t show the session’s files.",
            Plain::Folder => "Couldn’t open the recordings folder.",
            Plain::Reveal(_) => "Couldn’t show the recording in its folder.",
            Plain::Compress(_) => "Couldn’t compress the recording.",
            Plain::OpenRelease(_) => "Couldn’t open the release notes.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateWork {
    Check,
    Download { from: View },
    Install,
    Channel(Channel),
}

#[derive(Debug)]
pub enum Reply {
    Prompt { result: Result<(), String>, sentence: &'static str, retry: Retry },
    Recorded(Result<(), String>),
    Settings { asked: u64, result: Result<SettingsView, String> },
    Saved { result: Result<Option<SettingsView>, String>, picked: bool },
    Listed(Result<Recordings, String>),
    Plain { result: Result<(), String>, sentence: &'static str },
    Waiting { result: Result<Option<String>, String>, discard: bool },
    Update { work: UpdateWork, result: Result<Option<UpdateState>, String> },
}

pub fn run(work: Work, host: &Host, pick: Option<Pick<'_>>) -> Reply {
    match work {
        Work::Stop { discard, session_key } => Reply::Prompt {
            result: host.recorder().stop(host, discard, session_key),
            sentence: if discard { "Couldn’t discard the session." } else { "Couldn’t save the recording." },
            retry: Retry::Stop { discard, session_key },
        },
        Work::Cancel { prompt } => {
            host.recorder().cancel_prompt(host, prompt);
            Reply::Prompt { result: Ok(()), sentence: "Couldn’t keep recording.", retry: Retry::Cancel { prompt } }
        }
        Work::Record => {
            host.recorder().record();
            Reply::Recorded(Ok(()))
        }
        Work::ReadSettings { asked } => Reply::Settings { asked, result: commands::recorder_settings() },
        Work::Save(save) => {
            let picked = save.picks();
            let result = match save {
                Save::Patch(patch) => commands::update_recorder_settings(host, patch).map(Some),
                Save::Campaign(campaign, record, next) => commands::set_campaign_choice(host, &campaign, record, next).map(Some),
                Save::SaveFolder => match pick {
                    Some(pick) => commands::choose_save_folder(host, pick),
                    None => Ok(None),
                },
                Save::UserFolder(choose) => commands::set_user_folder(host, pick.filter(|_| choose)),
            };
            Reply::Saved { result, picked }
        }
        Work::List { panel, visit, open } => Reply::Listed(commands::recordings(host, &panel, visit, open)),
        Work::Plain(plain) => {
            let sentence = plain.sentence();
            let result = match plain {
                Plain::Open(path) => commands::open_replay(path.as_deref()),
                Plain::ShowFiles => commands::show_session_files(host),
                Plain::Folder => commands::open_recordings_folder(),
                Plain::Reveal(path) => commands::reveal_recording(&path),
                Plain::Compress(path) => commands::compress_recording(host, &path),
                Plain::OpenRelease(version) => app_update::open_release(&version),
            };
            Reply::Plain { result, sentence }
        }
        Work::Waiting { session, campaign, discard } => Reply::Waiting { result: commands::act_on_waiting(host, &session, &campaign, discard), discard },
        Work::Update(work) => {
            let result = match host.updates() {
                Some(Ok(updates)) => update_work(&updates, work),
                Some(Err(error)) => Err(error),
                None => Err("The update checks haven’t started yet.".into()),
            };
            Reply::Update { work, result }
        }
    }
}

pub fn panel_name(instance: u64) -> String {
    format!("panel-{instance}")
}

fn update_work(updates: &Arc<app_update::Updates>, work: UpdateWork) -> Result<Option<UpdateState>, String> {
    match work {
        UpdateWork::Check => updates.check_now().map(Some),
        UpdateWork::Download { .. } => updates.download_now().map(Some),
        UpdateWork::Install => updates.install().map(|()| None),
        UpdateWork::Channel(channel) => updates.choose_channel(channel).map(Some),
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    pub detail: Option<String>,
    pub caveat: bool,
}

impl From<Failure> for Shown {
    fn from(failure: Failure) -> Self {
        Self { text: failure.text, detail: failure.detail, caveat: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptFailure {
    pub failure: Failure,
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
    pub prompt_busy: bool,
    pub prompt_failure: Option<PromptFailure>,
    pub confirming_waiting: Option<String>,
    pub failure: Option<Shown>,
    pub disclosed: Option<String>,
    pub update: Option<UpdateState>,
    pub update_read: Option<String>,
    pub update_pending: bool,
    pub update_ask: Option<UpdateAsk>,
    pub focus: Option<Focus>,
    asked_session: Option<u64>,
    shown_prompt: Option<u64>,
}

pub enum Effect {
    Run(Work),
    Close,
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
            prompt_busy: false,
            prompt_failure: None,
            confirming_waiting: None,
            failure: None,
            disclosed: None,
            update,
            update_read,
            update_pending: false,
            update_ask: None,
            focus: None,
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

    pub fn shown_prompt(&self) -> Option<u64> {
        self.shown_prompt
    }

    fn settled(&self) -> bool {
        !self.prompting() && !self.prompt_busy && self.failure.is_none() && self.prompt_failure.is_none()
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
        self.snapshot = next;
        if self.snapshot.session_key != self.asked_session {
            self.prompt_failure = None;
            self.asked_session = self.snapshot.session_key;
        }
        if let Some(id) = self.snapshot.prompt.map(|prompt| prompt.id)
            && Some(id) != prompt
        {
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

    fn answer_prompt(&mut self, work: Work) -> Vec<Effect> {
        if self.prompt_busy {
            return Vec::new();
        }
        self.prompt_busy = true;
        self.prompt_failure = None;
        vec![Effect::Run(work)]
    }

    fn cancel_prompt(&mut self) -> Vec<Effect> {
        if self.prompt_busy {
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
        if self.prompt_busy {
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
            Act::Folder => self.plain(Plain::Folder),
            Act::Reveal(path) => self.plain(Plain::Reveal(path)),
            Act::Compress(path) => self.plain(Plain::Compress(path)),
            Act::OpenRelease(version) => self.plain(Plain::OpenRelease(version)),
            Act::Settings(patch) => self.save(Save::Patch(patch)),
            Act::Campaign(campaign, record, next) => self.save(Save::Campaign(campaign, record, next)),
            Act::SaveFolder => self.save(Save::SaveFolder),
            Act::UserFolder(choose) => self.save(Save::UserFolder(choose)),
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
                self.relisting = true;
                self.list_wanted = !self.compact;
                Vec::new()
            }
            Act::Dismiss => {
                self.clear_error();
                Vec::new()
            }
            Act::Disclose(detail) => {
                self.disclosed = if self.disclosed == detail { None } else { detail };
                Vec::new()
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
            Act::UpdateChannel(channel) => {
                let state = self.update.as_ref();
                if state.is_none_or(|state| state.channel == channel) || words::channel_locked(state, self.update_pending) {
                    return Vec::new();
                }
                self.clear_error();
                self.update_pending = true;
                vec![Effect::Run(Work::Update(UpdateWork::Channel(channel)))]
            }
            Act::UpdateRetry => {
                self.update_read = None;
                Vec::new()
            }
            Act::PromptSeen => self.shown_prompt.map(Effect::PromptSeen).into_iter().collect(),
            Act::Escape => {
                let screen = Screen {
                    update_asked: self.update_asked(),
                    confirming_waiting: self.confirming_waiting.is_some(),
                    prompting: self.prompting(),
                    discarding: self.discarding(),
                    prompt_busy: self.prompt_busy,
                    up: self.view.parent().is_some(),
                };
                match words::escape_step(screen) {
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

    fn fail(&mut self, sentence: &str, error: &str) {
        self.failure = Some(words::action_failure(sentence, error).into());
    }

    pub fn reply(&mut self, reply: Reply) -> Vec<Effect> {
        match reply {
            Reply::Prompt { result, sentence, retry } => {
                self.prompt_busy = false;
                match result {
                    Ok(()) => {
                        self.opened = None;
                        self.stepped = None;
                        self.focus = Some(Focus::Stop);
                    }
                    Err(error) => self.prompt_failure = Some(PromptFailure { failure: words::action_failure(sentence, &error), retry }),
                }
                Vec::new()
            }
            Reply::Recorded(result) => {
                if let Err(error) = result {
                    self.fail("Couldn’t start recording.", &error);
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
                        Err(error) => self.fail("Couldn’t read the recorder settings.", &error),
                    }
                }
                Vec::new()
            }
            Reply::Saved { result, .. } => {
                let replied = matches!(result, Ok(Some(_)));
                let mut shown = None;
                match result {
                    Ok(Some(view)) => {
                        if let Some(warning) = &view.warning {
                            self.failure = Some(Shown { text: "Saved, but Windows didn’t confirm the change reached the disk.".into(), detail: Some(warning.clone()), caveat: false });
                        }
                        shown = Some(view);
                    }
                    Ok(None) => {}
                    Err(error) => self.fail("Couldn’t save the recorder settings.", &error),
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
                    Ok(recordings) => self.recordings = Some(recordings),
                    Err(error) => self.fail("Couldn’t list the recordings.", &error),
                }
                Vec::new()
            }
            Reply::Plain { result, sentence } => {
                if let Err(error) = result {
                    self.fail(sentence, &error);
                }
                Vec::new()
            }
            Reply::Waiting { result, discard } => {
                match result {
                    Ok(Some(caveat)) => {
                        let plain = words::plain_failure(&caveat);
                        self.failure = Some(Shown { text: plain.text, detail: plain.detail, caveat: true });
                    }
                    Ok(None) => {}
                    Err(error) => self.fail(if discard { "Couldn’t discard the recording." } else { "Couldn’t save the recording." }, &error),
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
                    Err(error) => {
                        let tracked = !matches!(work, UpdateWork::Channel(_));
                        if !(tracked && words::update_failure(self.update.as_ref()).is_some()) {
                            let sentence = match work {
                                UpdateWork::Check => "Couldn’t check for updates.",
                                UpdateWork::Download { .. } => "Couldn’t download the update.",
                                UpdateWork::Install => "Couldn’t install the update.",
                                UpdateWork::Channel(_) => "Couldn’t change the update channel.",
                            };
                            self.fail(sentence, &error);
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
        model.reply(Reply::Prompt { result: Err("BattlePlan Recorder had already begun saving this session, so nothing was changed.".into()), sentence: "Couldn’t save the recording.", retry: Retry::Stop { discard: false, session_key: 3 } });
        let failure = model.prompt_failure.clone().expect("the failure is shown in the prompt");
        assert_eq!(failure.failure.text, "BattlePlan Recorder had already begun saving this session, so nothing was changed.");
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
        assert_eq!(model.shown_prompt(), Some(9));
        assert!(matches!(model.act(Act::PromptSeen, 3).as_slice(), [Effect::PromptSeen(9)]));
        assert_eq!(work(&model.act(Act::Escape, 3)), [Work::Cancel { prompt: 9 }], "Escape cancels the recorder’s own question");
        model.reply(Reply::Prompt { result: Ok(()), sentence: "Couldn’t keep recording.", retry: Retry::Cancel { prompt: 9 } });
        model.status(Snapshot { prompt: None, revision: 4, ..live(2) });
        assert!(model.closes_itself());
        assert!(model.take_listing().is_none(), "a compact panel lists nothing");
        assert!(model.status(Snapshot { revision: 1, ..Snapshot::default() }).is_empty());
        assert_eq!(model.snapshot.revision, 4, "an older status never replaces a newer one");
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
        model.reply(Reply::Listed(Err("the folder vanished".into())));
        assert_eq!(model.failure.as_ref().map(|shown| shown.text.as_str()), Some("Couldn’t list the recordings."));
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
        model.reply(Reply::Update { work: UpdateWork::Check, result: Err("offline".into()) });
        assert_eq!(model.failure.as_ref().map(|shown| shown.text.as_str()), Some("Couldn’t check for updates."));
    }
}
