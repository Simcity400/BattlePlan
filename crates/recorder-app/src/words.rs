use crate::{
    fault::{Fault, Fix, Notice, Problem, Tone},
    flags::FlagImage,
    panel::Prompt,
    recordings::{Saved, Status as Row, Unreadable, Unsaved},
    snapshot::{OmissionReason, OmittedLoads, Phase, Snapshot},
};
use app_update::{Action, Status, UpdateState};
use game_base::calendar::game_date;
use recorder::controller::Trouble;
use replay_settings::recorder_settings::{NextLoad, RecorderSettings};
use widget_core::date::{format_date, format_date_time, short_month};

pub const AUTO_RECORD_ON: &str = "Auto Record On";
pub const CLOSE: &str = "Close";
pub const MINIMISE: &str = "Minimise";
pub const AUTO_RECORD_OFF: &str = "Auto Record Off";
pub const AUTO_RECORD_HINT: &str = "Records each campaign when it loads";
pub const AUTO_SAVE_HINT: &str = "Saves when another campaign loads or the game closes";
pub const NAMED_ON_SAVE: &str = "Named When The Game Is Saved";
pub const SIZE_ON_DISK: &str = "Size On Disk";
pub const SHARED_WITH_BATTLEPLAN: &str = "Shared With BattlePlan";
pub const TEMPORARY_TAIL: &str = "(Recording)";

pub const STOPPED_EARLY: &str = "Recording Stopped Early";
pub const NOT_SAVED: &str = "Recording Not Saved";
pub const HOURS_NOT_RECORDED: &str = "Hours Not Recorded";
pub const LOADS_NOT_RECORDED: &str = "Loads Not Recorded";
pub const FOLDER_UNWRITABLE: &str = "Recordings Folder Unwritable";
pub const DISK_FULL: &str = "Disk Full";
pub const NOT_CONNECTED: &str = "Couldn\u{2019}t Connect To The Game";
pub const ANOTHER_RECORDER: &str = "Another Recorder Is Connected";
pub const NOTHING_RECORDED: &str = "Nothing Recorded";
pub const NAME_NOT_APPLIED: &str = "Name Not Applied";
pub const FOLDERS_UNREADABLE: &str = "Folders Unreadable";
pub const RECORDING_WITH_GAPS: &str = "Recording With Gaps";
pub const LAST_SESSION: &str = "Last Session";
pub const NO_RECORDINGS_YET: &str = "No Recordings Yet";
pub const FALLING_BEHIND: &str = "Falling Behind";
pub const FALLING_BEHIND_REASON: &str = "The newest hours aren\u{2019}t written yet. Nothing is lost unless this keeps growing. Slow the game to let it catch up.";
pub const UNRECOGNISED_BUILD: &str = "Unrecognised Game Build";

pub fn saved_in(folder: &str) -> String {
    format!("Recordings are saved in {}.", folder_name(folder))
}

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

pub fn hours_text(hours: u64) -> String {
    widget_core::format::counted(hours, "Hour", "Hours")
}

fn loads_text(loads: usize) -> String {
    widget_core::format::counted(loads, "Load", "Loads")
}

pub fn date_text(hour: Option<i32>) -> Option<String> {
    hour.and_then(game_date).map(format_date)
}

pub fn game_clock_text(hour: Option<i32>) -> Option<String> {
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

pub fn dropped_hours(dropped: u64, stalled: u64, details: &str) -> Notice {
    let notice = Notice::failed(HOURS_NOT_RECORDED).problem(Problem::HoursNotRecorded).quantity(hours_text(dropped)).details(details);
    if stalled >= dropped {
        notice.reason("The recorder fell behind.")
    } else if stalled > 0 {
        notice.reason(format!("The recorder fell behind for {stalled} of them."))
    } else {
        notice
    }
}

pub fn stopped_early(details: &str) -> Notice {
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
            Trouble::NotStarted => Notice::failed(NOT_CONNECTED).problem(Problem::NotConnected).fix(Fix::Again),
        }
    };
    notice.details(error)
}

pub fn several_games(count: usize, said: &str) -> Notice {
    let close = if count == 2 { "Close one to record." } else { "Close all but one to record." };
    Notice::failed("Several Games Running").quantity(format!("{count} Games")).reason(close).details(said)
}

pub fn failure_report_kept(report: &std::path::Path) -> Notice {
    Notice::warning("Failure Report Kept").reason("The capture had failed, so nothing of the session was kept.").details(format!("The failure report holds only its diagnostics: {}", report.display()))
}

pub fn name_not_updated(files: &[String]) -> Notice {
    Notice::warning(NAME_NOT_APPLIED).reason("It\u{2019}s named at the next game save.").details(files.join("\n"))
}

pub fn nothing_discarded(cause: &str, why: &str) -> Notice {
    Notice::failed("Nothing Discarded").reason(why).details(cause)
}

pub fn finished_with_warning() -> Notice {
    Notice::warning("Finished With A Warning")
}

pub fn country_tags(why: &str) -> Notice {
    Notice::warning("Country Names Unavailable").reason("Saved. Countries show by tag.").details(why).fix(Fix::Dismiss)
}

pub fn unreadable(unreadable: &Unreadable) -> Notice {
    let title = if unreadable.whole { "Recordings Folder Unreadable" } else { "Some Folders Unreadable" };
    Notice::failed(title).details(&unreadable.detail).fix(Fix::Again)
}

pub fn folders_unreadable(error: &str) -> Notice {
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

pub fn name_parts(name: &str) -> (&str, &str) {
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

pub fn fitted_name(name: &str, fits: impl Fn(&str) -> bool) -> String {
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

pub fn card_size(snapshot: &Snapshot) -> Option<u64> {
    match snapshot.phase {
        Phase::Recording | Phase::Unsaved => snapshot.size_bytes,
        Phase::Saved | Phase::NotRecording => snapshot.size_bytes.or(snapshot.saved_bytes),
        Phase::Saving | Phase::Waiting | Phase::Discarded => None,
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

pub fn discard_label(answering: Option<Answering>) -> &'static str {
    if answering == Some(Answering::Discarding) { "Discarding\u{2026}" } else { "Discard" }
}

pub fn card(snapshot: &Snapshot, held: Option<u64>, answering: Option<Answering>) -> Option<Card> {
    let name = snapshot.name.clone().filter(|name| !name.is_empty())?;
    let stopped_early = snapshot.problem.as_ref().is_some_and(|problem| problem.is(Problem::StoppedEarly));
    let (dot, state, when, action) = match snapshot.phase {
        Phase::Waiting => return None,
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

pub fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Waiting => "Waiting For The Game",
        Phase::NotRecording => "Not Recording",
        Phase::Recording => "Recording",
        Phase::Saving => "Saving",
        Phase::Saved => "Saved",
        Phase::Discarded => "Session Discarded",
        Phase::Unsaved => "Not Saved Yet",
    }
}

pub fn session_length(started_at: Option<u64>, now: u64) -> String {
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

pub fn discard_consequence(continued: bool) -> &'static str {
    if continued { "The earlier recording in this file is kept." } else { "This can\u{2019}t be undone." }
}

pub fn waiting_discard_question(continued: bool) -> &'static str {
    if continued { "Discard these hours? The earlier recording in this file is kept." } else { "Discard this recording? This can\u{2019}t be undone." }
}

pub fn prompt_title(quitting: bool, discarding: bool, continued: bool) -> &'static str {
    match (discarding, quitting) {
        (true, true) => "Discard And Quit?",
        (true, false) if continued => "Discard This Session?",
        (true, false) => "Discard This Recording?",
        (false, true) => "Quit BattlePlan Recorder?",
        (false, false) => "Stop Recording?",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeStep {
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

pub fn escape_step(screen: Screen) -> EscapeStep {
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

pub fn stop_prompt_visible(asking: bool, snapshot: &Snapshot) -> bool {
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

pub fn asked_prompt(snapshot: &Snapshot, opened: Option<u64>) -> Option<Asked> {
    let session_key = snapshot.session_key.filter(|_| snapshot.phase == Phase::Recording && !snapshot.stopping)?;
    if let Some(prompt) = snapshot.prompt {
        return Some(prompt.into());
    }
    (opened == Some(session_key)).then_some(Asked { quitting: false, discarding: false, session_key })
}

pub fn prompt_discards(asked: Option<Asked>, stepped: Option<u64>) -> bool {
    asked.is_some_and(|asked| asked.discarding || stepped == Some(asked.session_key))
}

pub fn stop_confirmed(asked: Option<Asked>, stepped: Option<u64>, discard: bool, session_key: u64) -> bool {
    asked.is_some_and(|known| known.session_key == session_key) && prompt_discards(asked, stepped) == discard
}

pub fn records_automatically(settings: &RecorderSettings, campaign: &str) -> bool {
    settings.campaigns.get(campaign).and_then(|choice| choice.record).unwrap_or(settings.record_every_campaign)
}

pub fn next_load(settings: &RecorderSettings, campaign: &str) -> NextLoad {
    settings.campaigns.get(campaign).map(|choice| choice.next).unwrap_or_default()
}

pub fn folder_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    trimmed.rsplit(['\\', '/']).next().filter(|name| !name.is_empty()).unwrap_or(path).to_owned()
}

pub fn unsaved_meta(row: &Unsaved) -> String {
    let when = if row.status == Row::Recording { date_text(row.last_hour) } else { span_text(row.first_hour, row.last_hour) };
    joined(&[when, row.spool_bytes.map(size)]).unwrap_or_default()
}

pub fn waiting_count(unsaved: &[Unsaved]) -> usize {
    unsaved.iter().filter(|row| row.status != Row::Recording).count()
}

pub fn saved_meta(row: &Saved) -> String {
    joined(&[span_text(row.first_hour, row.last_hour), Some(size(row.bytes))]).unwrap_or_default()
}

pub fn recording_display_name(path: &str) -> String {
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

pub fn distinguishing_folders(paths: &[String]) -> Vec<Option<String>> {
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

pub fn qualified_name(folder: Option<&str>, path: &str) -> String {
    let name = recording_display_name(path);
    folder.map_or_else(|| name.clone(), |folder| format!("{name} in {folder}"))
}

pub fn update_action(state: Option<&UpdateState>) -> Option<Action> {
    let state = state.filter(|state| state.enabled && !matches!(state.status, Status::Checking | Status::Downloading))?;
    Some(if state.downloaded_version.is_some() {
        Action::Install
    } else if state.available_version.is_some() {
        Action::Download
    } else {
        Action::Check
    })
}

pub fn update_disabled(state: Option<&UpdateState>) -> bool {
    match update_action(state) {
        None => true,
        Some(Action::Install) => state.is_some_and(|state| state.install_blocked.is_some()),
        Some(_) => false,
    }
}

pub const UPDATE_CHECK_FAILED: &str = "Update Check Failed";
pub const UPDATES_OFF: &str = "Updates Off";
pub const UPDATES_UNAVAILABLE: &str = "Updates Unavailable";

fn offer_title(state: &UpdateState) -> &'static str {
    if state.downgrade { "Version" } else { "Update" }
}

pub fn update_failure(state: Option<&UpdateState>) -> Option<Notice> {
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

pub fn updates_unavailable(error: &str) -> Notice {
    Notice::of(UPDATES_UNAVAILABLE, &Fault::from(error.to_owned())).fix(Fix::Again)
}

pub fn blocked_reason(state: Option<&UpdateState>) -> Option<String> {
    let blocked = state.and_then(|state| state.install_blocked.as_deref())?;
    Some(Fault::from(blocked.to_owned()).reason().unwrap_or("Restart isn\u{2019}t possible yet.").to_owned())
}

pub fn restart_label(state: Option<&UpdateState>) -> &'static str {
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
pub struct UpdatePill {
    pub glyph: chrome_controls::update::Glyph,
    pub name: String,
    pub tip: Option<String>,
    pub enabled: bool,
    pub failed: bool,
}

pub fn update_pill(state: Option<&UpdateState>, pending: bool) -> Option<UpdatePill> {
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

pub fn update_line(state: Option<&UpdateState>, pending: bool) -> Option<Notice> {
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

pub fn restart_question(version: &str, downgrade: bool) -> String {
    if downgrade { format!("Restart To Switch To {version}?") } else { format!("Restart To Update To {version}?") }
}

pub fn confirm_install(version: &str, downgrade: bool) -> String {
    if downgrade { format!("BattlePlan and BattlePlan Recorder close, switch to {version} and reopen.") } else { "BattlePlan and BattlePlan Recorder close, update and reopen.".to_owned() }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use game_base::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS};

    const CAMPAIGN: &str = "00000000-0000-4000-8000-000000000000";
    const MB: u64 = 1 << 20;

    pub(crate) fn title_case(text: &str) -> bool {
        text.split([' ', '/', '-']).all(|word| word.chars().find(|c| c.is_alphabetic()).is_none_or(char::is_uppercase))
    }

    pub(crate) fn plain_face(text: &str) -> bool {
        !text.contains(['\\', '/']) && !text.contains("os error") && !text.contains(": ") && !text.contains(".battleplan")
    }

    fn hour(year: i32, month: usize, day: i32) -> i32 {
        let days = year * DAYS_PER_YEAR + MONTH_LENGTHS[..month - 1].iter().sum::<i32>() + day - 1;
        HOUR_EPOCH + days * HOURS_PER_DAY
    }

    fn recording() -> Snapshot {
        Snapshot {
            phase: Phase::Recording,
            campaign: Some(CAMPAIGN.into()),
            recording: Some(format!("C:\\Recordings\\{CAMPAIGN}.battleplan")),
            name: Some("Kestrel Union 1936\u{2013}1943".into()),
            continued: true,
            hour: Some(hour(1943, 6, 12)),
            spool_bytes: Some(1229 * MB),
            saved_bytes: Some(214 * MB),
            automatic: true,
            ..Snapshot::default()
        }
    }

    #[test]
    fn the_card_names_the_state_in_title_case_and_a_problem_never_takes_its_place() {
        let problem = trouble(Trouble::AnotherRecorder, "claimed");
        assert_eq!(card(&Snapshot { problem: Some(problem.clone()), automatic: true, ..Snapshot::default() }, None, None), None, "with no campaign a status row replaces the card");
        for phase in [Phase::NotRecording, Phase::Recording, Phase::Saving, Phase::Saved, Phase::Discarded, Phase::Unsaved] {
            let shown = card(&Snapshot { phase, problem: Some(problem.clone()), ..recording() }, None, None).unwrap();
            assert_eq!(shown.name, "Kestrel Union 1936\u{2013}1943", "{phase:?}");
            assert!(title_case(shown.state), "{phase:?}: {}", shown.state);
            assert!(title_case(phase_name(phase)), "{phase:?}");
        }
        let actions: Vec<_> = [Phase::NotRecording, Phase::Recording, Phase::Saving, Phase::Saved, Phase::Discarded].into_iter().map(|phase| card(&Snapshot { phase, ..recording() }, None, None).unwrap().action).collect();
        assert_eq!(actions, [Some(CardAction::Record), Some(CardAction::Stop), None, Some(CardAction::Open), Some(CardAction::Record)]);
        let early = card(&Snapshot { phase: Phase::Unsaved, problem: Some(stopped_early("collector crashed")), ..recording() }, None, None).unwrap();
        assert_eq!((early.state, early.dot), ("Stopped Early", Dot::Red));
    }

    #[test]
    fn the_live_size_is_one_number_for_the_recording_the_card_names_and_unknown_is_never_zero() {
        assert_eq!(card(&Snapshot { size_bytes: Some(1443 * MB), ..recording() }, None, None).unwrap().size, Some(1443 * MB), "one true size: the recording file and its spool");
        assert_eq!(card(&Snapshot { size_bytes: None, ..recording() }, None, None).unwrap().size, None, "an unread size is left out, never a part of it");
        assert_eq!(card(&recording(), None, None).unwrap().when.as_deref(), Some("12 Jun 1943 \u{b7} 01:00"), "the game\u{2019}s own clock, to the hour");
        assert_eq!(card(&Snapshot { phase: Phase::Saving, ..recording() }, Some(1500 * MB), None).unwrap().size, Some(1500 * MB), "saving holds the last live value");
        assert_eq!(card(&Snapshot { phase: Phase::Saved, saved_bytes: Some(1300 * MB), ..recording() }, Some(1500 * MB), None).unwrap().size, Some(1300 * MB), "the published size replaces it, smaller after finalising");
        assert_eq!(card(&Snapshot { phase: Phase::NotRecording, saved_bytes: Some(935 * MB), ..recording() }, None, None).unwrap().size, Some(935 * MB), "loaded but not recording: the file it would continue");
        assert_eq!(card(&Snapshot { phase: Phase::Discarded, ..recording() }, None, None).unwrap().size, None);
    }

    #[test]
    fn sizes_read_whole_megabytes_below_a_gibibyte_then_gigabytes_with_fewer_decimals_as_they_grow() {
        assert_eq!(size(979_406_431), "935 MB", "the real Spain recording");
        assert_eq!(size(1), "1 MB");
        assert_eq!(size(0), "0 MB");
        assert_eq!(size(GIB - 1), "1024 MB");
        assert_eq!(size(GIB), "1.00 GB");
        assert_eq!(size((1.06 * GIB as f64) as u64), "1.06 GB");
        assert_eq!(size(10 * GIB - MB), "9.99 GB");
        assert_eq!(size(10 * GIB), "10.0 GB");
        assert_eq!(size((12.4 * GIB as f64) as u64), "12.4 GB");
        assert_eq!(size(100 * GIB), "100 GB");
        assert_ne!(size(GIB + 5 * MB), size(GIB + 16 * MB), "it moves visibly about every 10 MB");
    }

    #[test]
    fn a_long_name_keeps_its_year_and_bracketed_tail_and_cuts_only_the_country() {
        assert_eq!(name_parts("Nationalist Spain 1943 (Recording)"), ("Nationalist Spain", " 1943 (Recording)"));
        assert_eq!(name_parts("SPR 1936\u{2013}1943 (Multiplayer)"), ("SPR", " 1936\u{2013}1943 (Multiplayer)"));
        assert_eq!(name_parts("Kestrel Union 1936\u{2013}1943"), ("Kestrel Union", " 1936\u{2013}1943"));
        assert_eq!(name_parts("New Recording"), ("New Recording", ""));
        let fits = |room: usize| move |text: &str| text.chars().count() <= room;
        assert_eq!(fitted_name("Nationalist Spain 1943 (Recording)", fits(40)), "Nationalist Spain 1943 (Recording)");
        assert_eq!(fitted_name("Nationalist Spain 1943 (Recording)", fits(29)), "Nationalist\u{2026} 1943 (Recording)");
        assert_eq!(fitted_name("Nationalist Spain 1943 (Recording)", fits(28)), "Nationalis\u{2026} 1943 (Recording)");
        assert_eq!(fitted_name("Nationalist Spain 1943 (Recording)", fits(10)), "\u{2026} 1943 (Recording)", "the year and tail always stay");
        assert!(temporary("Nationalist Spain 1943 (Recording)") && !temporary("Spain 1936\u{2013}1943 (Multiplayer)"));
    }

    #[test]
    fn the_stop_prompt_keeps_what_discard_deletes_and_its_consequence_in_view() {
        let started = 1_790_000_000_000;
        let now = started + (2 * 60 + 14) * 60_000 + 59_000;
        assert_eq!(session_length(Some(started), now), "2 h 14 min");
        assert_eq!(session_length(Some(started), started + 3 * 3_600_000), "3 h");
        assert_eq!(session_length(Some(started), started + 20_000), "1 min");
        assert_eq!(session_length(None, started), "1 min");
        assert_eq!(until_next_minute(Some(started), now), 1_000);
        assert_eq!(session_length(Some(started), now + until_next_minute(Some(started), now)), "2 h 15 min");
        assert_eq!(discard_consequence(true), "The earlier recording in this file is kept.");
        assert_eq!(discard_consequence(false), "This can\u{2019}t be undone.");
        assert_eq!(prompt_title(false, false, true), "Stop Recording?");
        assert_eq!(prompt_title(true, false, true), "Quit BattlePlan Recorder?");
        assert_eq!(prompt_title(false, true, true), "Discard This Session?");
        assert_eq!(prompt_title(false, true, false), "Discard This Recording?");
        assert_eq!(prompt_title(true, true, false), "Discard And Quit?");
        for (quitting, discarding, continued) in [(false, false, true), (true, false, true), (false, true, true), (false, true, false), (true, true, true)] {
            assert!(title_case(prompt_title(quitting, discarding, continued)));
        }
        assert_eq!(confirm_install("0.1.410", true), "BattlePlan and BattlePlan Recorder close, switch to 0.1.410 and reopen.");
        assert!(stop_prompt_visible(true, &recording()));
        assert!(!stop_prompt_visible(false, &recording()));
        assert!(!stop_prompt_visible(true, &Snapshot { stopping: true, ..recording() }));
        assert!(!stop_prompt_visible(true, &Snapshot { phase: Phase::Saving, ..recording() }));
    }

    #[test]
    fn escape_never_seems_to_cancel_a_save_or_discard_already_sent() {
        let screen = Screen { prompting: true, discarding: true, ..Screen::default() };
        assert_eq!(escape_step(screen), EscapeStep::Discard);
        assert_eq!(escape_step(Screen { prompt_busy: true, ..screen }), EscapeStep::None);
        assert_eq!(escape_step(Screen { discarding: false, prompt_busy: true, ..screen }), EscapeStep::None);
        assert_eq!(escape_step(Screen { discarding: false, ..screen }), EscapeStep::Prompt);
        assert_eq!(escape_step(Screen { prompting: false, prompt_busy: true, up: true, ..screen }), EscapeStep::Up);
        assert_eq!(escape_step(Screen { prompting: false, ..screen }), EscapeStep::Close);
        assert_eq!(escape_step(Screen { update_asked: true, prompt_busy: true, ..screen }), EscapeStep::Update);
        assert_eq!(escape_step(Screen { confirming_waiting: true, ..screen }), EscapeStep::Waiting);
    }

    #[test]
    fn unknown_parts_are_left_out_rather_than_guessed() {
        let unknown = card(&Snapshot { hour: None, size_bytes: None, saved_bytes: None, ..recording() }, None, None).unwrap();
        assert_eq!((unknown.when, unknown.size), (None, None));
        assert_eq!(card(&Snapshot { stopping: true, ..recording() }, None, None).unwrap().action, None);
        assert_eq!(span_text(None, Some(hour(1943, 6, 12))).as_deref(), Some("12 Jun 1943"));
        assert_eq!(span_text(Some(hour(1936, 1, 1)), Some(hour(1943, 6, 12))).as_deref(), Some("Jan 1936 \u{2013} Jun 1943"));
        assert_eq!(span_text(Some(hour(1943, 6, 1)), Some(hour(1943, 6, 12))).as_deref(), Some("Jun 1943"));
        assert_eq!(span_text(None, None), None);
        assert_eq!(date_text(Some(HOUR_EPOCH - 1)), None, "an hour before the calendar starts is no date");
        assert_eq!(omitted(Some(&OmittedLoads { loads: 1, hours: 0, reason: None })), None, "a load that lost no hours isn\u{2019}t a gap");
    }

    #[test]
    fn loads_and_hours_not_recorded_are_counted_states_with_their_cause_on_hover() {
        let off = omitted(Some(&OmittedLoads { loads: 2, hours: 46, reason: Some(OmissionReason::Off) })).expect("lost loads are shown");
        assert_eq!((off.tone, off.title.as_str(), off.quantity.as_deref(), off.reason.as_deref()), (Tone::Quiet, LOADS_NOT_RECORDED, Some("2 Loads"), Some("Auto Record was off.")));
        let unread = omitted(Some(&OmittedLoads { loads: 1, hours: 3, reason: Some(OmissionReason::Settings) })).unwrap();
        assert_eq!((unread.tone, unread.quantity.as_deref()), (Tone::Error, Some("1 Load")), "loads lost without the user\u{2019}s choice are an error");
        let dropped = dropped_hours(1, 1, "queue full");
        assert_eq!((dropped.tone, dropped.title.as_str(), dropped.quantity.as_deref()), (Tone::Error, HOURS_NOT_RECORDED, Some("1 Hour")), "lost hours are recording damage");
        for reason in [OmissionReason::Off, OmissionReason::Elsewhere, OmissionReason::Settings, OmissionReason::NotAdmitted] {
            let shown = omitted(Some(&OmittedLoads { loads: 1, hours: 3, reason: Some(reason) })).unwrap();
            assert!(shown.reason.as_deref().is_some_and(|reason| !reason.contains('(')), "{reason:?}: a cause, never a parenthesis");
        }
    }

    #[test]
    fn a_recording_failure_is_named_by_what_it_did_to_the_recording() {
        let named = |trouble_kind, error: &str| {
            let notice = trouble(trouble_kind, error);
            (notice.title, notice.fix)
        };
        assert_eq!(named(Trouble::NotStarted, r"Recordings folder D:\Rec: Access is denied. (os error 5)"), (FOLDER_UNWRITABLE.to_owned(), Some(Fix::ChooseFolder)));
        assert_eq!(named(Trouble::Stopped, "spool write: There is not enough space on the disk. (os error 112)"), (DISK_FULL.to_owned(), Some(Fix::ShowFolder)));
        assert_eq!(named(Trouble::NotStarted, "the collector did not attach"), (NOT_CONNECTED.to_owned(), Some(Fix::Again)));
        assert_eq!(named(Trouble::AnotherRecorder, "claimed").0, ANOTHER_RECORDER);
        assert_eq!(named(Trouble::UnknownBuild, "withheld").0, NOTHING_RECORDED);
        assert_eq!(named(Trouble::Unfinished, "spool retained"), (NOT_SAVED.to_owned(), Some(Fix::ShowFiles)));
        assert_eq!(named(Trouble::UserFolder, "missing").1, Some(Fix::BrowseUser));
        assert_eq!(named(Trouble::Stopped, "collector crashed").0, STOPPED_EARLY);
        for title in [STOPPED_EARLY, NOT_SAVED, HOURS_NOT_RECORDED, LOADS_NOT_RECORDED, FOLDER_UNWRITABLE, DISK_FULL, NOT_CONNECTED, ANOTHER_RECORDER, NOTHING_RECORDED, NAME_NOT_APPLIED, FOLDERS_UNREADABLE] {
            assert!(title_case(title), "{title}");
        }
    }

    #[test]
    fn the_panel_tells_a_gap_in_the_recording_apart_and_names_where_to_go_when_something_can_be_done() {
        assert_eq!(card(&recording(), None, None).unwrap().state, "Recording");
        let gaps = Snapshot { problem: Some(dropped_hours(2, 2, "queue full")), ..recording() };
        assert_eq!(card(&gaps, None, None).unwrap().state, RECORDING_WITH_GAPS, "hours lost while recording go on recording, with gaps");
        let unread = omitted(Some(&OmittedLoads { loads: 2, hours: 46, reason: Some(OmissionReason::Settings) })).unwrap();
        assert_eq!(unread.fix, Some(Fix::OpenSettings), "settings that couldn\u{2019}t be read send the user to Settings");
        let unknown = trouble(Trouble::UnknownBuild, "withheld");
        assert_eq!(unknown.fix, Some(Fix::CheckForUpdates));
        assert_eq!(unknown.reason.as_deref(), Some(UNRECOGNISED_BUILD));
        assert!(FALLING_BEHIND_REASON.contains("written") && FALLING_BEHIND_REASON.contains("Slow the game"), "falling behind says what it means for the recording and what to do");
        assert!(title_case(RECORDING_WITH_GAPS) && title_case(LAST_SESSION) && title_case(NO_RECORDINGS_YET));
    }

    #[test]
    fn an_update_that_waits_is_one_line_with_its_action_and_a_busy_or_settled_one_is_none() {
        let base = UpdateState {
            enabled: true,
            status: Status::Available,
            channel: app_update::Channel::Stable,
            build: app_update::Build::Stable,
            current_version: "0.1.412",
            available_version: Some("0.1.418".into()),
            downloaded_version: None,
            releases: Vec::new(),
            unlisted: false,
            download_percent: None,
            checked_at: None,
            message: None,
            error_context: None,
            install_blocked: None,
            manual: None,
            channel_warning: None,
            downgrade: false,
            revision: 1,
        };
        let line = |state: &UpdateState| update_line(Some(state), false).map(|notice| (notice.tone, notice.title, notice.fix, notice.reason));
        assert_eq!(line(&base), Some((Tone::Quiet, "Update 0.1.418 Available".into(), Some(Fix::Download), None)));
        let ready = UpdateState { downloaded_version: Some("0.1.418".into()), ..base.clone() };
        assert_eq!(line(&ready), Some((Tone::Quiet, "Update 0.1.418 Ready".into(), Some(Fix::Restart), None)));
        let blocked = UpdateState { install_blocked: Some("BattlePlan Recorder is recording. Stop the recording, then restart.".into()), ..ready };
        let held = line(&blocked).expect("a blocked restart shows");
        assert_eq!((held.0, held.2), (Tone::Warning, None), "a blocked restart is a warning whose reason is its next step");
        assert_eq!(held.3, blocked_reason(Some(&blocked)));
        let failed = UpdateState { status: Status::Error, error_context: Some(Action::Download), message: Some("Update 0.1.418 couldn\u{2019}t be downloaded: the connection was reset.".into()), ..base.clone() };
        assert_eq!(line(&failed).map(|shown| (shown.0, shown.2)), Some((Tone::Error, Some(Fix::Again))));
        for quiet in [UpdateState { status: Status::UpToDate, available_version: None, ..base.clone() }, UpdateState { status: Status::Checking, ..base.clone() }, UpdateState { status: Status::Downloading, ..base.clone() }, UpdateState { enabled: false, ..base.clone() }] {
            assert_eq!(line(&quiet), None, "{:?}", quiet.status);
        }
        assert!(update_line(Some(&base), true).is_some_and(|notice| notice.fix.is_none()), "a pending press offers nothing to press twice");
    }

    #[test]
    fn the_version_row_shows_one_status_and_one_button_for_each_update_state() {
        let state = |status: Status, available: Option<&str>, downloaded: Option<&str>| UpdateState {
            enabled: true,
            status,
            channel: app_update::Channel::Stable,
            build: app_update::Build::Stable,
            current_version: "0.1.412",
            available_version: available.map(str::to_owned),
            downloaded_version: downloaded.map(str::to_owned),
            releases: Vec::new(),
            unlisted: false,
            download_percent: Some(42.7),
            checked_at: None,
            message: None,
            error_context: None,
            install_blocked: None,
            manual: None,
            channel_warning: None,
            downgrade: false,
            revision: 1,
        };
        let shown = |state: UpdateState| {
            let row = version(Some(&state), false);
            (row.status, row.quantity, row.button, row.enabled)
        };
        assert_eq!(shown(state(Status::UpToDate, None, None)), ("Up To Date".into(), None, Some("Check"), true));
        assert_eq!(shown(state(Status::NoStableRelease, None, None)), ("No Stable Release".into(), None, Some("Check"), true));
        assert_eq!(shown(state(Status::Checking, None, None)), ("Checking".into(), None, Some("Check"), false));
        assert_eq!(shown(state(Status::Available, Some("0.1.418"), None)), ("0.1.418 Available".into(), None, Some("Download"), true));
        assert_eq!(shown(state(Status::Downloading, Some("0.1.418"), None)), ("Downloading".into(), Some("42%".into()), Some("Download"), false));
        assert_eq!(shown(state(Status::Available, Some("0.1.418"), Some("0.1.418"))), ("0.1.418 Ready".into(), None, Some("Restart To Update"), true));
        assert!(version(None, false).busy);
        let blocked = UpdateState { install_blocked: Some("BattlePlan Recorder is recording. Stop the recording, then restart.".into()), ..state(Status::Available, Some("0.1.418"), Some("0.1.418")) };
        let row = version(Some(&blocked), false);
        assert_eq!((row.button, row.enabled), (Some("Restart To Update"), false));
        assert!(row.blocked.is_some() && row.blocked == blocked_reason(Some(&blocked)), "a held restart says why beside it: {:?}", row.blocked);
        assert_eq!(version(Some(&state(Status::Available, Some("0.1.418"), Some("0.1.418"))), false).blocked, None);
    }

    #[test]
    fn the_stop_prompt_asks_what_the_recorder_asked_or_the_panels_own_stop_and_nothing_once_it_stops() {
        let live = Snapshot { session_key: Some(3), ..recording() };
        assert_eq!(asked_prompt(&live, None), None);
        assert_eq!(asked_prompt(&live, Some(3)), Some(Asked { quitting: false, discarding: false, session_key: 3 }));
        let asked = Prompt { id: 7, quitting: true, discarding: false, session_key: 3 };
        assert_eq!(asked_prompt(&Snapshot { prompt: Some(asked), ..live.clone() }, None), Some(asked.into()));
        assert_eq!(asked_prompt(&Snapshot { prompt: Some(asked), stopping: true, ..live.clone() }, Some(3)), None);
        assert_eq!(asked_prompt(&Snapshot { session_key: None, ..live }, Some(3)), None);
        let first = Snapshot { session_key: Some(3), ..recording() };
        let next = Snapshot { session_key: Some(4), ..recording() };
        assert!(prompt_discards(asked_prompt(&first, Some(3)), Some(3)));
        assert_eq!(asked_prompt(&next, Some(3)), None, "a Stop opened for one session asks nothing about the next");
        let quit = Prompt { id: 8, quitting: true, discarding: false, session_key: 4 };
        let carried = asked_prompt(&Snapshot { prompt: Some(quit), ..next.clone() }, Some(3));
        assert!(!prompt_discards(carried, Some(3)), "the Quit asked again about the new session asks to save");
        assert!(prompt_discards(Some(Prompt { discarding: true, ..quit }.into()), None));
        let asked = asked_prompt(&first, Some(3));
        assert!(stop_confirmed(asked, Some(3), true, 3));
        assert!(!stop_confirmed(asked, None, true, 3), "a Discard cancelled back to Save or Discard is retired, Try Again included");
        assert!(stop_confirmed(asked, None, false, 3));
        assert!(!stop_confirmed(asked, Some(3), false, 3));
        assert!(!stop_confirmed(asked_prompt(&next, Some(4)), Some(4), true, 3));
        assert!(!stop_confirmed(asked_prompt(&first, None), Some(3), true, 3));
    }

    #[test]
    fn campaign_choices_follow_the_global_default_until_set() {
        let mut settings = RecorderSettings::default();
        settings.campaigns.insert(CAMPAIGN.into(), replay_settings::recorder_settings::CampaignChoice { record: Some(false), next: NextLoad::NewFile, ..Default::default() });
        assert!(!records_automatically(&settings, CAMPAIGN));
        assert_eq!(next_load(&settings, CAMPAIGN), NextLoad::NewFile);
        assert!(records_automatically(&settings, "other"));
        settings.record_every_campaign = false;
        assert!(!records_automatically(&settings, "other"));
        assert_eq!(next_load(&settings, "other"), NextLoad::Continue);
    }

    #[test]
    fn same_named_recordings_are_described_without_guessing() {
        let paths = [r"C:\a\x\One.battleplan".to_owned(), r"C:\b\x\one.battleplan".to_owned(), r"C:\a\Two.battleplan".to_owned()];
        assert_eq!(distinguishing_folders(&paths), [Some(r"a\x".to_owned()), Some(r"b\x".to_owned()), None]);
        assert_eq!(recording_display_name(&paths[0]), "One");
        assert_eq!(recording_display_name(r"C:\a\Three.BATTLEPLAN"), "Three");
        assert_eq!(qualified_name(Some(r"a\x"), &paths[0]), r"One in a\x");
        let twice = [r"C:\a\One.battleplan".to_owned(), r"c:\A\one.battleplan".to_owned()];
        assert_eq!(distinguishing_folders(&twice), [None, None], "one file listed twice needs no folder");
        assert_eq!(folder_name(r"C:\Recordings\"), "Recordings");
    }

    #[test]
    fn the_tray_update_button_walks_the_same_stages_as_the_sidebar_and_a_block_keeps_restart_closed() {
        use chrome_controls::update::Glyph;
        let state = |status: Status, available: Option<&str>, downloaded: Option<&str>| UpdateState {
            enabled: true,
            status,
            channel: app_update::Channel::Nightly,
            build: app_update::Build::Nightly,
            current_version: "0.1.412",
            available_version: available.map(str::to_owned),
            downloaded_version: downloaded.map(str::to_owned),
            releases: Vec::new(),
            unlisted: false,
            download_percent: Some(42.4),
            checked_at: None,
            message: None,
            error_context: None,
            install_blocked: None,
            manual: None,
            channel_warning: None,
            downgrade: false,
            revision: 1,
        };
        let pill = |state: &UpdateState| update_pill(Some(state), false).expect("updates are on");
        assert_eq!(update_pill(Some(&UpdateState { enabled: false, ..state(Status::Disabled, None, None) }), false), None);
        assert_eq!((pill(&state(Status::UpToDate, None, None)).glyph, pill(&state(Status::UpToDate, None, None)).name.as_str()), (Glyph::Check, "Check For Updates"));
        assert!(!pill(&state(Status::Checking, None, None)).enabled);
        assert_eq!(pill(&state(Status::Available, Some("0.1.418"), None)).name, "Download Update 0.1.418");
        assert_eq!(pill(&state(Status::Downloading, Some("0.1.418"), None)).glyph, Glyph::Downloading(42));
        let ready = pill(&state(Status::Downloaded, Some("0.1.418"), Some("0.1.418")));
        assert_eq!((ready.glyph, ready.name.as_str(), ready.enabled), (Glyph::Ready, "Restart To Update To 0.1.418", true));
        let blocked = pill(&UpdateState { install_blocked: Some("BattlePlan Recorder is recording.".into()), ..state(Status::Downloaded, Some("0.1.418"), Some("0.1.418")) });
        assert!(!blocked.enabled && blocked.failed && blocked.tip.as_deref() == Some("BattlePlan Recorder is recording."), "a recording keeps the restart closed and says why: {blocked:?}");
        let switch = pill(&UpdateState { downgrade: true, ..state(Status::Available, Some("0.1.300"), Some("0.1.300")) });
        assert_eq!(switch.name, "Restart To Switch To 0.1.300");
        for shown in [ready.name, switch.name, "Check For Updates".to_owned()] {
            assert!(title_case(&shown), "{shown}");
        }
    }
}
