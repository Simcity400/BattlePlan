use crate::{
    fault::{Fault, Fix, Notice, Problem, Tone},
    flags::FlagImage,
    panel::Prompt,
    recordings::{Saved, Status as Row, Unreadable, Unsaved},
    snapshot::{OmissionReason, OmittedLoads, Phase, Snapshot},
};
use app_update::{Action, Status, UpdateState};
use game_values::calendar::game_date;
use recorder::controller::Trouble;
use replay_settings::recorder_settings::{NextLoad, RecorderSettings};
use widget_core::date::{format_date, format_date_time, short_month};

pub(crate) const AUTO_RECORD_ON: &str = "Auto Record On";
pub const CLOSE: &str = "Close";
pub const MINIMISE: &str = "Minimise";
pub(crate) const AUTO_RECORD_OFF: &str = "Auto Record Off";
pub(crate) const AUTO_RECORD_HINT: &str = "Records each campaign when it loads";
pub(crate) const AUTO_SAVE_HINT: &str = "Saves when another campaign loads or the game closes";
pub(crate) const NAMED_ON_SAVE: &str = "Named When The Game Is Saved";
pub(crate) const SIZE_ON_DISK: &str = "Size On Disk";
pub(crate) const SHARED_WITH_BATTLEPLAN: &str = "Shared With BattlePlan";
pub(crate) const TEMPORARY_TAIL: &str = "(Recording)";

pub const STOPPED_EARLY: &str = "Recording Stopped Early";
pub const NOT_SAVED: &str = "Recording Not Saved";
pub(crate) const HOURS_NOT_RECORDED: &str = "Hours Not Recorded";
pub(crate) const LOADS_NOT_RECORDED: &str = "Loads Not Recorded";
pub(crate) const FOLDER_UNWRITABLE: &str = "Recordings Folder Unwritable";
pub(crate) const DISK_FULL: &str = "Disk Full";
pub(crate) const NOT_CONNECTED: &str = "Couldn\u{2019}t Connect To The Game";
pub(crate) const NOT_YET: &str = "Not Recording Yet";
pub(crate) const KEEPS_TRYING: &str = "BattlePlan couldn\u{2019}t connect to the game. It keeps trying while the game runs.";
pub(crate) const NEW_FILE: &str = "New File Started";
pub(crate) const ANOTHER_RECORDER: &str = "Another Recorder Is Connected";
pub(crate) const NOTHING_RECORDED: &str = "Nothing Recorded";
pub(crate) const NAME_NOT_APPLIED: &str = "Name Not Applied";
pub(crate) const FOLDERS_UNREADABLE: &str = "Folders Unreadable";
pub(crate) const RECORDING_WITH_GAPS: &str = "Recording With Gaps";
pub(crate) const LAST_SESSION: &str = "Last Session";
pub(crate) const NO_RECORDINGS_YET: &str = "No Recordings Yet";
pub const RECORDINGS_APPEAR: &str = "Saved recordings appear here.";
pub(crate) const FALLING_BEHIND: &str = "Falling Behind";
pub(crate) const FALLING_BEHIND_REASON: &str = "The newest hours aren\u{2019}t written yet. Nothing is lost unless this keeps growing. Slow the game to let it catch up.";
pub(crate) const UNRECOGNISED_BUILD: &str = "Unrecognised Game Build";

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

pub fn size(bytes: u64) -> String {
    if bytes < GIB {
        return format!("{} MB", bytes.div_ceil(MIB));
    }
    let gigabytes = bytes as f64 / GIB as f64;
    let (decimals, band) = if gigabytes < 10.0 {
        (2, 10.0)
    } else if gigabytes < 100.0 {
        (1, 100.0)
    } else {
        (0, f64::INFINITY)
    };
    let scale = 10_f64.powi(decimals as i32);
    let rounded = (gigabytes * scale).round() / scale;
    let shown = if rounded < band { rounded } else { (gigabytes * scale).floor() / scale };
    format!("{shown:.decimals$} GB")
}

pub(crate) fn hours_text(hours: u64) -> String {
    widget_core::format::counted(hours, "Hour", "Hours")
}

fn loads_text(loads: usize) -> String {
    widget_core::format::counted(loads, "Load", "Loads")
}

pub fn date_text(hour: Option<i32>) -> Option<String> {
    hour.and_then(game_date).map(format_date)
}

pub(crate) fn game_clock_text(hour: Option<i32>) -> Option<String> {
    hour.filter(|hour| game_date(*hour).is_some()).map(format_date_time)
}

pub fn span_text(first: Option<i32>, last: Option<i32>) -> Option<String> {
    match (first.and_then(game_date), last.and_then(game_date)) {
        (Some(start), Some(end)) if start.year == end.year && start.month == end.month => Some(format!("{} {}", short_month(start.month), start.year)),
        (Some(start), Some(end)) => Some(format!("{} {} \u{2013} {} {}", short_month(start.month), start.year, short_month(end.month), end.year)),
        _ => date_text(last),
    }
}

pub fn omitted(omitted: Option<&OmittedLoads>) -> Option<Notice> {
    let omitted = omitted.filter(|omitted| omitted.loads > 0 && omitted.hours > 0)?;
    let notice = |tone| Notice::new(tone, LOADS_NOT_RECORDED).quantity(loads_text(omitted.loads));
    Some(match omitted.reason {
        Some(OmissionReason::Off) => notice(Tone::Quiet).reason("Auto Record was off."),
        Some(OmissionReason::Elsewhere) => notice(Tone::Quiet).reason("They were recorded in another file."),
        Some(OmissionReason::Settings) => notice(Tone::Error).reason("The recorder\u{2019}s settings couldn\u{2019}t be read.").fix(Fix::OpenSettings),
        Some(OmissionReason::NotAdmitted) => notice(Tone::Error).reason("The campaign wasn\u{2019}t identified."),
        None => notice(Tone::Quiet),
    })
}

pub(crate) fn dropped_hours(dropped: u64, stalled: u64, details: &str) -> Notice {
    let notice = Notice::failed(HOURS_NOT_RECORDED).problem(Problem::HoursNotRecorded).quantity(hours_text(dropped)).details(details);
    if stalled >= dropped {
        notice.reason("The recorder fell behind.")
    } else if stalled > 0 {
        notice.reason(format!("The recorder fell behind for {stalled} of them."))
    } else {
        notice
    }
}

pub(crate) fn stopped_early(details: &str) -> Notice {
    Notice::failed(STOPPED_EARLY).problem(Problem::StoppedEarly).reason("Recovering the captured part.").details(details).fix(Fix::ShowFiles)
}

fn disk_full(error: &str) -> bool {
    let lower = error.to_lowercase();
    lower.contains("os error 112") || lower.contains("not enough space on the disk") || lower.contains("no space left")
}

fn folder_unwritable(error: &str) -> bool {
    error.starts_with("Recordings folder ") || error.starts_with("Save folder ")
}

pub fn trouble(trouble: Trouble, error: &str) -> Notice {
    let notice = if disk_full(error) {
        Notice::failed(DISK_FULL).fix(Fix::ShowFolder)
    } else if folder_unwritable(error) {
        Notice::failed(FOLDER_UNWRITABLE).fix(Fix::ChooseFolder)
    } else {
        match trouble {
            Trouble::UnknownBuild => Notice::failed(NOTHING_RECORDED).reason(UNRECOGNISED_BUILD).fix(Fix::CheckForUpdates),
            Trouble::AnotherRecorder => Notice::failed(ANOTHER_RECORDER).reason("Close the other recorder to record here."),
            Trouble::Unfinished => Notice::failed(NOT_SAVED).fix(Fix::ShowFiles),
            Trouble::UserFolder => Notice::failed("Paradox User Folder Not Found").fix(Fix::BrowseUser),
            Trouble::Stopped => Notice::failed(STOPPED_EARLY).problem(Problem::StoppedEarly).fix(Fix::ShowFiles),
            Trouble::NotStarted => Notice::warning(NOT_YET).problem(Problem::NotConnected).reason(KEEPS_TRYING).fix(Fix::Again),
        }
    };
    notice.details(error)
}

pub(crate) fn not_continued(refused: &recorder::controller::NotContinued) -> Notice {
    Notice::new(Tone::Quiet, NEW_FILE)
        .problem(Problem::NewFile)
        .reason("The earlier recording couldn\u{2019}t be continued. It is still there.")
        .details(refused.reason.as_str())
}

pub(crate) fn never_connected(notice: &Notice) -> Notice {
    Notice { quantity: None, details: notice.details.clone(), ..Notice::failed(NOTHING_RECORDED).reason(NOT_CONNECTED) }
}

pub(crate) fn several_games(count: usize, said: &str) -> Notice {
    let close = if count == 2 { "Close one to record." } else { "Close all but one to record." };
    Notice::failed("Several Games Running").quantity(format!("{count} Games")).reason(close).details(said)
}

pub(crate) fn failure_report_kept(report: &std::path::Path) -> Notice {
    Notice::warning("Failure Report Kept").reason("The capture had failed, so nothing of the session was kept.").details(format!("The failure report holds only its diagnostics: {}", report.display()))
}

pub(crate) fn name_not_updated(files: &[String]) -> Notice {
    Notice::warning(NAME_NOT_APPLIED).reason("It\u{2019}s named at the next game save.").details(files.join("\n"))
}

pub(crate) fn nothing_discarded(cause: &str, why: &str) -> Notice {
    Notice::failed("Nothing Discarded").reason(why).details(cause)
}

pub(crate) fn finished_with_warning() -> Notice {
    Notice::warning("Finished With A Warning")
}

pub fn country_tags(why: &str) -> Notice {
    Notice::warning("Country Names Unavailable").reason("Saved. Countries show by tag.").details(why).fix(Fix::Dismiss)
}

pub fn unreadable(unreadable: &Unreadable) -> Notice {
    let title = if unreadable.whole { "Recordings Folder Unreadable" } else { "Some Folders Unreadable" };
    Notice::failed(title).details(&unreadable.detail).fix(Fix::Again)
}

pub(crate) fn folders_unreadable(error: &str) -> Notice {
    Notice::new(Tone::Quiet, FOLDERS_UNREADABLE).details(error)
}

pub fn recording_name(name: Option<&str>) -> String {
    name.unwrap_or("New Recording").to_owned()
}

fn joined(parts: &[Option<String>]) -> Option<String> {
    let text = parts.iter().flatten().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" \u{b7} ");
    (!text.is_empty()).then_some(text)
}

pub fn temporary(name: &str) -> bool {
    name.ends_with(TEMPORARY_TAIL)
}

fn year_token(word: &str) -> bool {
    let mut years = word.split(['\u{2013}', '-']);
    let year = |part: Option<&str>| part.is_some_and(|part| part.len() == 4 && part.bytes().all(|byte| byte.is_ascii_digit()));
    year(years.next()) && years.all(|part| year(Some(part)))
}

pub(crate) fn name_parts(name: &str) -> (&str, &str) {
    let mut rest = name.trim_end();
    if rest.ends_with(')')
        && let Some(open) = rest.rfind(" (")
    {
        rest = &rest[..open];
    }
    match rest.rsplit_once(' ') {
        Some((country, year)) if year_token(year) && !country.is_empty() => (country, &name[country.len()..]),
        _ => (rest, &name[rest.len()..]),
    }
}

pub(crate) fn fitted_name(name: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(name) {
        return name.to_owned();
    }
    let (country, tail) = name_parts(name);
    let mut kept: Vec<char> = country.chars().collect();
    while !kept.is_empty() {
        kept.pop();
        let shown = format!("{}\u{2026}{tail}", kept.iter().collect::<String>().trim_end());
        if fits(&shown) {
            return shown;
        }
    }
    format!("\u{2026}{tail}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Red,
    Grey,
    Green,
    Spin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAction {
    Stop,
    StopTrying,
    Record,
    Open,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub flag: Option<FlagImage>,
    pub name: String,
    pub temporary: bool,
    pub dot: Dot,
    pub state: &'static str,
    pub when: Option<String>,
    pub action: Option<CardAction>,
    pub size: Option<u64>,
}

pub(crate) fn card_size(snapshot: &Snapshot) -> Option<u64> {
    match snapshot.phase {
        Phase::Recording | Phase::Unsaved => snapshot.size_bytes,
        Phase::Saved | Phase::NotRecording => snapshot.size_bytes.or(snapshot.saved_bytes),
        Phase::Saving | Phase::NoGame | Phase::WaitingForCampaign | Phase::Connecting | Phase::Discarded => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answering {
    Saving,
    Discarding,
    Cancelling,
}

pub fn save_label(quitting: bool, answering: Option<Answering>) -> &'static str {
    match (answering, quitting) {
        (Some(Answering::Saving), _) => "Saving\u{2026}",
        (_, true) => "Save And Quit",
        (_, false) => "Save",
    }
}

pub(crate) fn discard_label(answering: Option<Answering>) -> &'static str {
    if answering == Some(Answering::Discarding) { "Discarding\u{2026}" } else { "Discard" }
}

pub fn card(snapshot: &Snapshot, held: Option<u64>, answering: Option<Answering>) -> Option<Card> {
    let in_game = matches!(snapshot.phase, Phase::NotRecording | Phase::Connecting | Phase::Recording | Phase::Saving) && snapshot.campaign.is_some();
    let name = snapshot.name.clone().filter(|name| !name.is_empty()).or_else(|| in_game.then(|| recording_name(None)))?;
    let stopped_early = snapshot.problem.as_ref().is_some_and(|problem| problem.is(Problem::StoppedEarly));
    let (dot, state, when, action) = match snapshot.phase {
        Phase::NoGame | Phase::WaitingForCampaign => return None,
        Phase::Connecting => (Dot::Spin, "Connecting", None, snapshot.trying.then_some(CardAction::StopTrying)),
        Phase::NotRecording if snapshot.trying => (Dot::Spin, NOT_YET, game_clock_text(snapshot.hour), Some(CardAction::StopTrying)),
        Phase::NotRecording => (Dot::Grey, "Not Recording", game_clock_text(snapshot.hour), Some(CardAction::Record)),
        Phase::Recording => match answering {
            Some(Answering::Saving) => (Dot::Spin, "Saving", game_clock_text(snapshot.hour), None),
            Some(Answering::Discarding) => (Dot::Spin, "Discarding", game_clock_text(snapshot.hour), None),
            Some(Answering::Cancelling) | None => {
                let gaps = snapshot.problem.as_ref().is_some_and(|problem| problem.is(Problem::HoursNotRecorded));
                (Dot::Red, if gaps { RECORDING_WITH_GAPS } else { "Recording" }, game_clock_text(snapshot.hour), (!snapshot.stopping).then_some(CardAction::Stop))
            }
        },
        Phase::Saving => (Dot::Spin, "Saving", game_clock_text(snapshot.hour), None),
        Phase::Saved => (Dot::Green, "Saved", span_text(snapshot.first_hour, snapshot.hour), snapshot.recording.is_some().then_some(CardAction::Open)),
        Phase::Discarded => (Dot::Grey, "Session Discarded", None, Some(CardAction::Record)),
        Phase::Unsaved if stopped_early => (Dot::Red, "Stopped Early", date_text(snapshot.hour), None),
        Phase::Unsaved => (Dot::Grey, "Not Saved Yet", date_text(snapshot.hour), None),
    };
    let size = if snapshot.phase == Phase::Saving { held } else { card_size(snapshot) };
    Some(Card { flag: snapshot.flag.clone(), temporary: temporary(&name), name, dot, state, when, action, size })
}

pub(crate) fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::NoGame => "Game Not Running",
        Phase::NotRecording => "Not Recording",
        Phase::Connecting => "Connecting To The Game",
        Phase::WaitingForCampaign => "Game Running",
        Phase::Recording => "Recording",
        Phase::Saving => "Saving",
        Phase::Saved => "Saved",
        Phase::Discarded => "Session Discarded",
        Phase::Unsaved => "Not Saved Yet",
    }
}

pub(crate) struct GameLine {
    pub dot: Dot,
    pub title: &'static str,
    pub hint: Option<&'static str>,
}

pub(crate) fn game_line(snapshot: &Snapshot) -> GameLine {
    let line = |dot, title, hint| GameLine { dot, title, hint };
    match snapshot.phase {
        Phase::NoGame if snapshot.automatic => line(Dot::Grey, phase_name(Phase::NoGame), Some("Recording starts when a campaign loads.")),
        Phase::NoGame => line(Dot::Grey, phase_name(Phase::NoGame), Some("Start the game, then press Record.")),
        Phase::NotRecording if snapshot.trying => line(Dot::Spin, NOT_YET, None),
        Phase::NotRecording => line(Dot::Grey, "Game Running", Some("Not recording. No campaign is loaded.")),
        Phase::Connecting => line(Dot::Spin, phase_name(Phase::Connecting), None),
        Phase::WaitingForCampaign => line(Dot::Green, phase_name(Phase::WaitingForCampaign), Some("Waiting for a campaign to load.")),
        Phase::Recording => line(Dot::Red, phase_name(Phase::Recording), None),
        Phase::Saving => line(Dot::Spin, phase_name(Phase::Saving), None),
        Phase::Saved => line(Dot::Green, phase_name(Phase::Saved), None),
        phase @ (Phase::Discarded | Phase::Unsaved) => line(Dot::Grey, phase_name(phase), None),
    }
}

pub(crate) fn session_length(started_at: Option<u64>, now: u64) -> String {
    let minutes = started_at.map_or(0, |started| now.saturating_sub(started) / 60_000);
    let (hours, rest) = (minutes / 60, minutes % 60);
    match (hours, rest) {
        (0, rest) => format!("{} min", rest.max(1)),
        (hours, 0) => format!("{hours} h"),
        (hours, rest) => format!("{hours} h {rest} min"),
    }
}

pub fn until_next_minute(started_at: Option<u64>, now: u64) -> u64 {
    let elapsed = started_at.map_or(0, |started| now.saturating_sub(started));
    60_000 - elapsed % 60_000
}

pub(crate) fn discard_consequence(continued: bool) -> &'static str {
    if continued { "The earlier recording in this file is kept." } else { "This can\u{2019}t be undone." }
}

pub(crate) fn waiting_discard_question(continued: bool) -> &'static str {
    if continued { "Discard these hours? The earlier recording in this file is kept." } else { "Discard this recording? This can\u{2019}t be undone." }
}

pub(crate) fn prompt_title(quitting: bool, discarding: bool, continued: bool) -> &'static str {
    match (discarding, quitting) {
        (true, true) => "Discard And Quit?",
        (true, false) if continued => "Discard This Session?",
        (true, false) => "Discard This Recording?",
        (false, true) => "Quit BattlePlan Recorder?",
        (false, false) => "Stop Recording?",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EscapeStep {
    RowMenu,
    Update,
    Waiting,
    Discard,
    Prompt,
    Up,
    Close,
    None,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Screen {
    pub row_menu: bool,
    pub update_asked: bool,
    pub confirming_waiting: bool,
    pub prompting: bool,
    pub discarding: bool,
    pub prompt_busy: bool,
    pub up: bool,
}

pub(crate) fn escape_step(screen: Screen) -> EscapeStep {
    if screen.row_menu {
        EscapeStep::RowMenu
    } else if screen.update_asked {
        EscapeStep::Update
    } else if screen.confirming_waiting {
        EscapeStep::Waiting
    } else if screen.prompting {
        if screen.prompt_busy {
            EscapeStep::None
        } else if screen.discarding {
            EscapeStep::Discard
        } else {
            EscapeStep::Prompt
        }
    } else if screen.up {
        EscapeStep::Up
    } else {
        EscapeStep::Close
    }
}

pub(crate) fn stop_prompt_visible(asking: bool, snapshot: &Snapshot) -> bool {
    asking && snapshot.phase == Phase::Recording && !snapshot.stopping
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    pub quitting: bool,
    pub discarding: bool,
    pub session_key: u64,
}

impl From<Prompt> for Asked {
    fn from(prompt: Prompt) -> Self {
        Self { quitting: prompt.quitting, discarding: prompt.discarding, session_key: prompt.session_key }
    }
}

pub(crate) fn asked_prompt(snapshot: &Snapshot, opened: Option<u64>) -> Option<Asked> {
    let session_key = snapshot.session_key.filter(|_| snapshot.phase == Phase::Recording && !snapshot.stopping)?;
    if let Some(prompt) = snapshot.prompt {
        return Some(prompt.into());
    }
    (opened == Some(session_key)).then_some(Asked { quitting: false, discarding: false, session_key })
}

pub(crate) fn prompt_discards(asked: Option<Asked>, stepped: Option<u64>) -> bool {
    asked.is_some_and(|asked| asked.discarding || stepped == Some(asked.session_key))
}

pub(crate) fn stop_confirmed(asked: Option<Asked>, stepped: Option<u64>, discard: bool, session_key: u64) -> bool {
    asked.is_some_and(|known| known.session_key == session_key) && prompt_discards(asked, stepped) == discard
}

pub(crate) fn records_automatically(settings: &RecorderSettings, campaign: &str) -> bool {
    settings.campaigns.get(campaign).and_then(|choice| choice.record).unwrap_or(settings.record_every_campaign)
}

pub(crate) fn next_load(settings: &RecorderSettings, campaign: &str) -> NextLoad {
    settings.campaigns.get(campaign).map(|choice| choice.next).unwrap_or_default()
}

pub fn folder_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    trimmed.rsplit(['\\', '/']).next().filter(|name| !name.is_empty()).unwrap_or(path).to_owned()
}

pub(crate) fn unsaved_meta(row: &Unsaved) -> String {
    let when = if row.status == Row::Recording { date_text(row.last_hour) } else { span_text(row.first_hour, row.last_hour) };
    joined(&[when, row.spool_bytes.map(size)]).unwrap_or_default()
}

pub(crate) fn waiting_count(unsaved: &[Unsaved]) -> usize {
    unsaved.iter().filter(|row| row.status != Row::Recording).count()
}

pub(crate) fn saved_meta(row: &Saved) -> String {
    joined(&[span_text(row.first_hour, row.last_hour), Some(size(row.bytes))]).unwrap_or_default()
}

pub(crate) fn recording_display_name(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let cut = name.len().checked_sub(".battleplan".len()).filter(|&at| name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".battleplan"));
    cut.map_or(name, |at| &name[..at]).to_owned()
}

fn path_key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

fn parent_segments(path: &str) -> Vec<&str> {
    let mut segments: Vec<&str> = path.split(['\\', '/']).filter(|segment| !segment.is_empty()).collect();
    segments.pop();
    segments
}

fn tail(segments: &[&str], count: usize) -> String {
    segments[segments.len().saturating_sub(count)..].join("\\")
}

pub(crate) fn distinguishing_folders(paths: &[String]) -> Vec<Option<String>> {
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for path in paths {
        if !seen.insert(path_key(path)) {
            continue;
        }
        let name = recording_display_name(path).to_lowercase();
        match groups.iter_mut().find(|(known, _)| *known == name) {
            Some((_, group)) => group.push(path),
            None => groups.push((name, vec![path.as_str()])),
        }
    }
    let mut qualifiers = std::collections::BTreeMap::new();
    for (_, group) in groups.iter().filter(|(_, group)| group.len() > 1) {
        let mut parents: Vec<(String, Vec<&str>)> = Vec::new();
        for path in group {
            let segments = parent_segments(path);
            let key = tail(&segments, usize::MAX).to_lowercase();
            if !parents.iter().any(|(known, _)| *known == key) {
                parents.push((key, segments));
            }
        }
        if parents.len() < 2 {
            continue;
        }
        for (key, segments) in &parents {
            let unique = (1..=segments.len()).find(|&count| {
                let suffix = tail(segments, count).to_lowercase();
                parents.iter().all(|(other, at)| other == key || tail(at, count).to_lowercase() != suffix)
            });
            if let Some(count) = unique {
                for path in group.iter().filter(|path| tail(&parent_segments(path), usize::MAX).to_lowercase() == *key) {
                    qualifiers.insert(path_key(path), tail(segments, count));
                }
            }
        }
    }
    paths.iter().map(|path| qualifiers.get(&path_key(path)).cloned()).collect()
}

pub(crate) fn qualified_name(folder: Option<&str>, path: &str) -> String {
    let name = recording_display_name(path);
    folder.map_or_else(|| name.clone(), |folder| format!("{name} in {folder}"))
}

pub(crate) fn update_action(state: Option<&UpdateState>) -> Option<Action> {
    let state = state.filter(|state| state.enabled && !matches!(state.status, Status::Checking | Status::Downloading))?;
    Some(if state.downloaded_version.is_some() {
        Action::Install
    } else if state.available_version.is_some() {
        Action::Download
    } else {
        Action::Check
    })
}

pub(crate) fn update_disabled(state: Option<&UpdateState>) -> bool {
    match update_action(state) {
        None => true,
        Some(Action::Install) => state.is_some_and(|state| state.install_blocked.is_some()),
        Some(_) => false,
    }
}

pub const UPDATE_CHECK_FAILED: &str = "Update Check Failed";
pub(crate) const UPDATES_OFF: &str = "Updates Off";
pub(crate) const UPDATES_UNAVAILABLE: &str = "Updates Unavailable";

fn offer_title(state: &UpdateState) -> &'static str {
    if state.downgrade { "Version" } else { "Update" }
}

pub(crate) fn update_failure(state: Option<&UpdateState>) -> Option<Notice> {
    let state = state.filter(|state| state.enabled && !matches!(state.status, Status::Checking | Status::Downloading))?;
    let fault = Fault::from(state.message.clone().unwrap_or_default());
    let failed = |title: String| Notice::of(title, &fault).fix(Fix::Again);
    if let Some(version) = &state.downloaded_version {
        return (state.error_context == Some(Action::Install)).then(|| failed(format!("{} {version} Not Installed", offer_title(state))));
    }
    if let Some(version) = &state.available_version {
        return (state.error_context == Some(Action::Download)).then(|| failed(format!("{} {version} Not Downloaded", offer_title(state))));
    }
    if state.error_context.is_some() || state.status == Status::Error {
        return Some(failed(UPDATE_CHECK_FAILED.into()));
    }
    state.message.as_ref().map(|_| Notice::of("Update Channel Unreadable", &fault))
}

pub(crate) fn updates_unavailable(error: &str) -> Notice {
    Notice::of(UPDATES_UNAVAILABLE, &Fault::from(error.to_owned())).fix(Fix::Again)
}

pub fn blocked_reason(state: Option<&UpdateState>) -> Option<String> {
    let blocked = state.and_then(|state| state.install_blocked.as_deref())?;
    Some(Fault::from(blocked.to_owned()).reason().unwrap_or("Restart isn\u{2019}t possible yet.").to_owned())
}

pub(crate) fn restart_label(state: Option<&UpdateState>) -> &'static str {
    if state.is_some_and(|state| state.downgrade) { "Restart To Switch" } else { "Restart To Update" }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub status: String,
    pub busy: bool,
    pub quantity: Option<String>,
    pub button: Option<&'static str>,
    pub restarts: bool,
    pub enabled: bool,
    pub blocked: Option<String>,
}

pub fn version(state: Option<&UpdateState>, pending: bool) -> Version {
    let Some(state) = state else { return Version { status: "Checking".into(), busy: true, quantity: None, button: None, restarts: false, enabled: false, blocked: None } };
    if !state.enabled {
        return Version { status: UPDATES_OFF.into(), busy: false, quantity: None, button: None, restarts: false, enabled: false, blocked: None };
    }
    let enabled = !update_disabled(Some(state)) && !pending;
    match state.status {
        Status::Checking => return Version { status: "Checking".into(), busy: true, quantity: None, button: Some("Check"), restarts: false, enabled: false, blocked: None },
        Status::Downloading => return Version { status: "Downloading".into(), busy: true, quantity: state.download_percent.map(|percent| widget_core::format::percent_text(percent.floor())), button: Some("Download"), restarts: false, enabled: false, blocked: None },
        _ => {}
    }
    if let Some(version) = &state.downloaded_version {
        return Version { status: format!("{version} Ready"), busy: false, quantity: None, button: Some(restart_label(Some(state))), restarts: true, enabled, blocked: blocked_reason(Some(state)) };
    }
    if let Some(version) = &state.available_version {
        return Version { status: format!("{version} Available"), busy: false, quantity: None, button: Some("Download"), restarts: false, enabled, blocked: None };
    }
    let status = match state.status {
        Status::NoStableRelease => "No Stable Release",
        Status::UpToDate => "Up To Date",
        _ => "Not Checked",
    };
    Version { status: status.into(), busy: false, quantity: None, button: Some("Check"), restarts: false, enabled, blocked: None }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdatePill {
    pub glyph: chrome_controls::update::Glyph,
    pub name: String,
    pub tip: Option<String>,
    pub enabled: bool,
    pub failed: bool,
}

pub(crate) fn update_pill(state: Option<&UpdateState>, pending: bool) -> Option<UpdatePill> {
    use chrome_controls::update::Glyph;
    let state = state.filter(|state| state.enabled)?;
    let pill = |glyph, name: String| UpdatePill { glyph, name, tip: None, enabled: !pending, failed: false };
    let failed = |mut pill: UpdatePill| {
        pill.failed = true;
        pill.tip = state.message.clone();
        pill
    };
    Some(match state.status {
        Status::Checking => UpdatePill { enabled: false, ..pill(Glyph::Checking, "Checking For Updates".into()) },
        Status::Downloading => {
            let percent = state.download_percent.map_or(0, |percent| percent.floor().clamp(0.0, 100.0) as u8);
            UpdatePill { enabled: false, ..pill(Glyph::Downloading(percent), format!("Downloading Update \u{b7} {}", widget_core::format::percent_text(percent))) }
        }
        _ => match (&state.downloaded_version, &state.available_version) {
            (Some(version), _) => {
                let shown = pill(Glyph::Ready, format!("{} To {version}", restart_label(Some(state))));
                match &state.install_blocked {
                    Some(blocked) => UpdatePill { enabled: false, tip: Some(blocked.clone()), failed: true, ..shown },
                    None if state.error_context == Some(Action::Install) => failed(shown),
                    None => shown,
                }
            }
            (None, Some(version)) => {
                let shown = pill(Glyph::Available, if state.downgrade { format!("Download {version}") } else { format!("Download Update {version}") });
                if state.error_context == Some(Action::Download) { failed(shown) } else { shown }
            }
            (None, None) => pill(Glyph::Check, "Check For Updates".into()),
        },
    })
}

pub(crate) fn update_line(state: Option<&UpdateState>, pending: bool) -> Option<Notice> {
    let state = state.filter(|state| state.enabled && !matches!(state.status, Status::Checking | Status::Downloading))?;
    let offered = |fix: Fix| (!pending).then_some(fix);
    if let Some(failure) = update_failure(Some(state)) {
        let fix = failure.fix.and_then(offered);
        return Some(Notice { fix, ..failure });
    }
    if let Some(version) = &state.downloaded_version {
        let title = format!("{} {version} Ready", offer_title(state));
        return Some(match blocked_reason(Some(state)) {
            Some(reason) => Notice::warning(title).reason(reason),
            None => Notice::new(Tone::Quiet, title).fix(offered(if state.downgrade { Fix::Switch } else { Fix::Restart })),
        });
    }
    let version = state.available_version.as_ref()?;
    Some(Notice::new(Tone::Quiet, format!("{} {version} Available", offer_title(state))).fix(offered(Fix::Download)))
}

pub(crate) fn restart_question(version: &str, downgrade: bool) -> String {
    if downgrade { format!("Restart To Switch To {version}?") } else { format!("Restart To Update To {version}?") }
}

pub(crate) fn confirm_install(version: &str, downgrade: bool) -> String {
    if downgrade { format!("BattlePlan and BattlePlan Recorder close, switch to {version} and reopen.") } else { "BattlePlan and BattlePlan Recorder close, update and reopen.".to_owned() }
}
