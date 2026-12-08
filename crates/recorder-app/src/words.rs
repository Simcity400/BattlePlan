use crate::{
    fault::{Fault, Fix, Notice},
    flags::FlagImage,
    panel::Prompt,
    recordings::{Saved, Status as Row, Unreadable, Unsaved},
    snapshot::{OmissionReason, OmittedLoads, Phase, Snapshot},
};
use app_update::{Action, ReleaseNotes, Status, UpdateState};
use game_base::calendar::game_date;
use recorder::controller::Trouble;
use replay_settings::recorder_settings::{NextLoad, RecorderSettings};
use widget_core::date::{format_date, short_month};

pub const MODE_FIXED: &str = "Fixed While Connected To The Game";
pub const MODE_CHANGE: &str = "A different mode starts a new recording file.";
pub const FULL_HOLDS: &str = "Map, Battles, Divisions, Dashboards";
pub const MAP_HOLDS: &str = "Map, Battles · No Dashboards Or Divisions";
pub const SMALLER_FILES: &str = "Smaller Files";
pub const AUTO_RECORD_OFF: &str = "Auto Record Off";
pub const AUTO_RECORD_HINT: &str = "Records each campaign when it loads.";
pub const AUTO_SAVE_HINT: &str = "Saves when you load another campaign or close the game.";

pub fn megabytes(bytes: u64) -> String {
    let megabytes = bytes.div_ceil(1 << 20);
    if megabytes < 1024 {
        return format!("{megabytes} MB");
    }
    let tenths = (megabytes * 10 + 512) / 1024;
    if tenths % 10 == 0 { format!("{} GB", tenths / 10) } else { format!("{}.{} GB", tenths / 10, tenths % 10) }
}

pub fn hours_text(hours: u64) -> String {
    if hours == 1 { "1 Hour".to_owned() } else { format!("{hours} Hours") }
}

pub fn date_text(hour: Option<i32>) -> Option<String> {
    hour.and_then(game_date).map(format_date)
}

pub fn size_text(bytes: Option<u64>) -> Option<String> {
    bytes.map(megabytes)
}

pub fn spool_text(bytes: Option<u64>) -> Option<String> {
    bytes.map(|bytes| format!("This Session {}", megabytes(bytes)))
}

pub fn saved_text(bytes: Option<u64>) -> Option<String> {
    bytes.map(|bytes| format!("Saved {}", megabytes(bytes)))
}

pub fn spool_total_text(unsaved: &[Unsaved]) -> Option<String> {
    let known: Vec<u64> = unsaved.iter().filter_map(|row| row.spool_bytes).collect();
    if known.is_empty() {
        return None;
    }
    let lead = if known.len() < unsaved.len() { "At Least " } else { "" };
    Some(format!("On Disk {lead}{}", megabytes(known.iter().sum())))
}

pub fn span_text(first: Option<i32>, last: Option<i32>) -> Option<String> {
    match (first.and_then(game_date), last.and_then(game_date)) {
        (Some(start), Some(end)) => Some(format!("{} – {} {}", start.year, short_month(end.month), end.year)),
        _ => date_text(last),
    }
}

pub fn omitted(omitted: Option<&OmittedLoads>) -> Option<Notice> {
    let omitted = omitted.filter(|omitted| omitted.loads > 0 && omitted.hours > 0)?;
    let notice = Notice::warning("Hours Not Recorded").quantity(hours_text(omitted.hours));
    Some(match omitted.reason {
        Some(OmissionReason::Off) => notice.reason("Auto Record was off."),
        Some(OmissionReason::Elsewhere) => notice.reason("They were recorded in another file."),
        Some(OmissionReason::Settings) => notice.reason("The recorder’s settings couldn’t be read."),
        Some(OmissionReason::NotAdmitted) => notice.reason("The campaign wasn’t identified."),
        None => notice,
    })
}

pub fn dropped_hours(dropped: u64, stalled: u64, details: &str) -> Notice {
    let notice = Notice::warning("Hours Not Recorded").quantity(hours_text(dropped)).details(details);
    if stalled >= dropped {
        notice.reason("The recorder fell behind.")
    } else if stalled > 0 {
        notice.reason(format!("The recorder fell behind for {stalled} of them."))
    } else {
        notice
    }
}

pub fn stopped_early(details: &str) -> Notice {
    Notice::failed("Recording Stopped Early").reason("Recovering the captured part.").details(details)
}

pub fn trouble(trouble: Trouble, error: &str) -> Notice {
    let notice = match trouble {
        Trouble::UnknownBuild => Notice::failed("Game Build Not Recognised").reason("Nothing it holds could be checked, so nothing was recorded."),
        Trouble::AnotherRecorder => Notice::failed("Another Recorder Connected").reason("Close the other recorder to record here."),
        Trouble::Unfinished => Notice::failed("Recording Not Finished").reason("The captured data was kept."),
        Trouble::UserFolder => Notice::failed("Paradox User Folder Not Found").fix(Fix::ChooseUserFolder),
        Trouble::Stopped => Notice::failed("Recording Stopped"),
        Trouble::NotStarted => Notice::failed("Recording Couldn’t Start"),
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
    Notice::warning("File Name Not Updated").reason("It’s renamed at the next save.").details(files.join("\n"))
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

pub fn recording_name(name: Option<&str>) -> String {
    name.unwrap_or("New Recording").to_owned()
}

fn joined(parts: &[Option<String>]) -> Option<String> {
    let text = parts.iter().flatten().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
    (!text.is_empty()).then_some(text)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Red,
    Grey,
    Green,
    Spin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadAction {
    Stop,
    Record,
    Open,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub glyph: bool,
    pub flag: Option<FlagImage>,
    pub title: String,
    pub dot: Option<Dot>,
    pub label: Option<String>,
    pub detail: Option<String>,
    pub sizes: Option<String>,
    pub action: Option<HeadAction>,
    pub campaign: bool,
    pub busy: bool,
}

pub fn head(snapshot: &Snapshot) -> Head {
    let title = snapshot.name.clone().unwrap_or_default();
    let named = !title.is_empty();
    let plain = Head { glyph: false, flag: snapshot.flag.clone().filter(|_| named), title, dot: None, label: None, detail: None, sizes: None, action: None, campaign: false, busy: false };
    match snapshot.phase {
        Phase::Waiting => Head { glyph: true, flag: None, title: "Waiting For The Game".into(), detail: (!snapshot.automatic).then(|| AUTO_RECORD_OFF.into()), ..plain },
        Phase::NotRecording if named => Head {
            dot: Some(Dot::Grey),
            label: Some("Not Recording".into()),
            detail: date_text(snapshot.hour),
            action: Some(HeadAction::Record),
            campaign: snapshot.campaign.is_some(),
            ..plain
        },
        Phase::NotRecording => Head { glyph: true, title: "Not Recording".into(), action: Some(HeadAction::Record), ..plain },
        Phase::Recording => Head {
            glyph: !named,
            dot: Some(Dot::Red),
            label: Some("Recording".into()),
            detail: date_text(snapshot.hour),
            sizes: joined(&[spool_text(snapshot.spool_bytes), saved_text(snapshot.saved_bytes)]),
            action: (!snapshot.stopping).then_some(HeadAction::Stop),
            campaign: snapshot.campaign.is_some(),
            ..plain
        },
        Phase::Saving => Head { glyph: !named, dot: Some(Dot::Spin), label: Some("Saving Recording".into()), busy: true, ..plain },
        Phase::Saved => Head {
            glyph: !named,
            dot: Some(Dot::Green),
            label: Some("Saved".into()),
            detail: joined(&[span_text(snapshot.first_hour, snapshot.hour), size_text(snapshot.saved_bytes)]),
            action: snapshot.recording.is_some().then_some(HeadAction::Open),
            ..plain
        },
        Phase::Discarded => Head { glyph: !named, dot: Some(Dot::Grey), label: Some("Session Discarded".into()), action: Some(HeadAction::Record), ..plain },
        Phase::Unsaved => Head { glyph: !named, dot: Some(Dot::Grey), label: Some("Not Saved Yet".into()), detail: date_text(snapshot.hour), sizes: spool_text(snapshot.spool_bytes), ..plain },
    }
}

pub fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Waiting => "Waiting For The Game",
        Phase::NotRecording => "Not Recording",
        Phase::Recording => "Recording",
        Phase::Saving => "Saving Recording",
        Phase::Saved => "Saved",
        Phase::Discarded => "Session Discarded",
        Phase::Unsaved => "Not Saved Yet",
    }
}

pub fn lag_text(hours: u64) -> String {
    format!("Recording Lag {}", hours_text(hours))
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
    if continued { "The earlier recording in this file is kept. This can’t be undone." } else { "This can’t be undone." }
}

pub fn discard_detail(name: Option<&str>, started_at: Option<u64>, now: u64) -> String {
    let of = name.map(|name| format!(" of {name}")).unwrap_or_default();
    format!("Deletes this session’s {}{of}.", session_length(started_at, now))
}

pub fn session_line(name: Option<&str>, started_at: Option<u64>, now: u64) -> String {
    joined(&[name.map(str::to_owned), Some(session_length(started_at, now))]).unwrap_or_default()
}

pub fn waiting_discard_question(continued: bool) -> &'static str {
    if continued { "Discard These Hours?" } else { "Discard This Recording?" }
}

pub fn prompt_title(quitting: bool, discarding: bool) -> &'static str {
    match (discarding, quitting) {
        (true, true) => "Discard And Quit?",
        (true, false) => "Discard This Session?",
        (false, true) => "Quit BattlePlan Recorder?",
        (false, false) => "Stop Recording?",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeStep {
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
    pub update_asked: bool,
    pub confirming_waiting: bool,
    pub prompting: bool,
    pub discarding: bool,
    pub prompt_busy: bool,
    pub up: bool,
}

pub fn escape_step(screen: Screen) -> EscapeStep {
    if screen.update_asked {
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

pub fn what_to_record(settings: &RecorderSettings) -> &'static str {
    if settings.capture_mode == replay_data::scope::CaptureMode::Map { "Map" } else { "Full" }
}

pub fn capture_mode_fixed(snapshot: &Snapshot) -> bool {
    snapshot.capture_mode.is_some()
}

pub fn folder_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    trimmed.rsplit(['\\', '/']).next().filter(|name| !name.is_empty()).unwrap_or(path).to_owned()
}

pub fn row_status(row: &Unsaved) -> &'static str {
    match row.status {
        Row::Recording => "Recording",
        Row::Saving => "Saving…",
        Row::Waiting => "Waiting",
    }
}

pub fn unsaved_meta(row: &Unsaved) -> String {
    let when = if row.status == Row::Recording { date_text(row.last_hour) } else { span_text(row.first_hour, row.last_hour) };
    joined(&[Some(row_status(row).into()), when, size_text(row.spool_bytes)]).unwrap_or_default()
}

pub fn waiting_count(unsaved: &[Unsaved]) -> usize {
    unsaved.iter().filter(|row| row.status != Row::Recording).count()
}

pub fn saved_meta(row: &Saved) -> String {
    joined(&[span_text(row.first_hour, row.last_hour), Some(megabytes(row.bytes))]).unwrap_or_default()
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

fn percent(state: &UpdateState) -> String {
    state.download_percent.map(|percent| format!(" · {}%", percent.floor())).unwrap_or_default()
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
    Some(Fault::from(blocked.to_owned()).reason().unwrap_or("Restart isn’t possible yet.").to_owned())
}

pub fn restart_label(state: Option<&UpdateState>) -> &'static str {
    if state.is_some_and(|state| state.downgrade) { "Restart To Switch" } else { "Restart To Update" }
}

pub fn update_tooltip(state: Option<&UpdateState>) -> String {
    let Some(state) = state else { return "Checking For Updates…".into() };
    if !state.enabled {
        return UPDATES_OFF.into();
    }
    match state.status {
        Status::Checking => return "Checking For Updates…".into(),
        Status::Downloading => return format!("Downloading {} {}{}", offer_title(state), state.available_version.as_deref().unwrap_or_default(), percent(state)).replace("  ", " "),
        _ => {}
    }
    if let Some(failure) = update_failure(Some(state)) {
        return format!("{} · {}", failure.title, Fix::Again.label());
    }
    if let Some(version) = &state.downloaded_version {
        return match blocked_reason(Some(state)) {
            Some(blocked) => format!("{} {version} Downloaded · {blocked}", offer_title(state)),
            None => format!("{} {version} Downloaded · {}", offer_title(state), restart_label(Some(state))),
        };
    }
    if let Some(version) = &state.available_version {
        return format!("{} {version} Available", offer_title(state));
    }
    if state.status == Status::UpToDate {
        return format!("Up To Date · {}", state.current_version);
    }
    "Check For Updates".into()
}

pub fn update_news(state: Option<&UpdateState>) -> bool {
    matches!(update_action(state), Some(Action::Download | Action::Install))
        || state.is_some_and(|state| state.status == Status::Downloading)
        || update_failure(state).is_some()
}

pub fn update_button_label(state: Option<&UpdateState>) -> String {
    match state.map(|state| state.status) {
        Some(Status::Checking) => return "Checking…".into(),
        Some(Status::Downloading) => {
            let shown = state.and_then(|state| state.download_percent).map(|percent| format!(" {}%", percent.floor())).unwrap_or_default();
            return format!("Downloading…{shown}");
        }
        _ => {}
    }
    match update_action(state) {
        Some(Action::Install) => restart_label(state).into(),
        Some(Action::Download) => "Download".into(),
        _ if state.is_some_and(|state| state.status == Status::UpToDate) => "Check Again".into(),
        _ => "Check For Updates".into(),
    }
}

pub fn update_state(state: Option<&UpdateState>) -> Option<(String, Option<String>)> {
    let Some(state) = state else { return Some(("Reading Update State…".into(), None)) };
    if !state.enabled {
        let why = state.message.as_deref().and_then(|message| Fault::from(message.to_owned()).reason().map(str::to_owned));
        return Some((UPDATES_OFF.into(), why.or_else(|| Some("This build doesn’t update.".into()))));
    }
    if let Some(version) = &state.downloaded_version {
        return Some((format!("{} {version} Downloaded", offer_title(state)), blocked_reason(Some(state))));
    }
    if let Some(version) = &state.available_version {
        return Some((if state.downgrade { format!("Older Version {version} Available") } else { format!("Update {version} Available") }, None));
    }
    (state.status == Status::UpToDate).then(|| ("Up To Date".into(), state.checked_at.map(|at| format!("Checked at {}.", clock(at)))))
}

fn clock(milliseconds: u64) -> String {
    let local = milliseconds as i64 / 1000 + local_offset_seconds();
    let of_day = local.rem_euclid(86_400);
    format!("{:02}:{:02}", of_day / 3600, of_day % 3600 / 60)
}

fn local_offset_seconds() -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: the structure is valid for the call to fill.
    let kind = unsafe { GetTimeZoneInformation(&raw mut zone) };
    let bias = zone.Bias + if kind == TIME_ZONE_ID_DAYLIGHT { zone.DaylightBias } else { zone.StandardBias };
    -i64::from(bias) * 60
}

pub fn channel_locked(state: Option<&UpdateState>, pending: bool) -> bool {
    !state.is_some_and(|state| state.enabled) || pending || state.is_some_and(|state| state.status == Status::Downloading)
}

pub fn channel_label(channel: app_update::Channel) -> &'static str {
    match channel {
        app_update::Channel::Stable => "Stable",
        app_update::Channel::Nightly => "Nightly",
    }
}

pub fn channel_notice(state: Option<&UpdateState>) -> Option<Notice> {
    let warning = state?.channel_warning.as_deref()?;
    Some(Notice::warning("Channel Change Not Confirmed").reason("Windows didn’t confirm the choice reached the disk.").details(warning))
}

pub fn restart_question(version: &str, downgrade: bool) -> String {
    if downgrade { format!("Restart To Switch To {version}?") } else { format!("Restart To Update To {version}?") }
}

pub fn confirm_install(version: &str, downgrade: bool) -> String {
    if downgrade {
        format!("BattlePlan and BattlePlan Recorder close, switch to {version}, an older version, and reopen. Recordings made with this build may not open in it.")
    } else {
        format!("BattlePlan and BattlePlan Recorder close, update to {version} and reopen.")
    }
}

pub const CHANGES_NOT_LISTED: &str = "Changes Not Listed";
pub const EARLIER_NOT_LISTED: &str = "Earlier Releases Not Listed";
pub const RELEASE_LINK: &str = "Release On GitHub";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseView {
    pub items: Vec<(Option<String>, String)>,
    pub footer: Option<String>,
}

fn more(count: u32) -> String {
    format!("+{count} More {}", if count == 1 { "Change" } else { "Changes" })
}

pub fn release_view(notes: &ReleaseNotes, shown: usize) -> ReleaseView {
    if notes.changes == 0 {
        let text = if notes.since.is_some() { "No Changes" } else { "First Release" };
        return ReleaseView { items: Vec::new(), footer: Some(text.into()) };
    }
    if let Some(highlights) = &notes.highlights {
        let extra = notes.more.unwrap_or(0);
        let footer = if extra > 0 {
            Some(more(extra))
        } else if highlights.is_empty() {
            Some("No User-Facing Changes".into())
        } else {
            None
        };
        return ReleaseView { items: highlights.iter().map(|highlight| (Some(highlight.label.clone()), highlight.detail.clone())).collect(), footer };
    }
    let items: Vec<(Option<String>, String)> = notes.pulls.iter().take(shown).map(|pull| (None, pull.title.clone())).collect();
    let rest = notes.changes.saturating_sub(u32::try_from(items.len()).unwrap_or(u32::MAX));
    ReleaseView { items, footer: (rest > 0).then(|| more(rest)) }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_cycle - 719_468
}

pub fn parse_utc(text: &str) -> Option<u64> {
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13).unwrap_or(0), number(14..16).unwrap_or(0), number(17..19).unwrap_or(0));
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    u64::try_from(seconds).ok().map(|seconds| seconds * 1000)
}

pub fn release_age(date: Option<&str>, now: u64) -> Option<String> {
    let at = parse_utc(date?)?;
    let minutes = now.saturating_sub(at) / 60_000;
    Some(match minutes {
        0 => "just now".into(),
        1..60 => format!("{minutes}m ago"),
        _ if minutes / 60 < 24 => format!("{}h ago", minutes / 60),
        _ => format!("{}d ago", minutes / 60 / 24),
    })
}

pub fn release_heading(version: &str, releases: &[ReleaseNotes], now: u64) -> String {
    let date = releases.iter().find(|notes| notes.version == version).and_then(|notes| notes.date.as_deref());
    match release_age(date, now) {
        Some(age) => format!("{version} · {age}"),
        None => version.to_owned(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fault::Tone;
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
            name: Some("Kestrel Union 1936–1943".into()),
            continued: true,
            hour: Some(hour(1943, 6, 12)),
            spool_bytes: Some(1229 * MB),
            saved_bytes: Some(214 * MB),
            automatic: true,
            ..Snapshot::default()
        }
    }

    #[test]
    fn the_head_names_the_state_in_title_case_and_a_problem_never_takes_its_place() {
        let problem = trouble(Trouble::AnotherRecorder, "claimed");
        let waiting = head(&Snapshot { problem: Some(problem.clone()), automatic: true, ..Snapshot::default() });
        assert_eq!((waiting.title.as_str(), waiting.detail, waiting.action, waiting.glyph), ("Waiting For The Game", None, None, true));
        let idle = head(&Snapshot { phase: Phase::NotRecording, problem: Some(problem.clone()), ..Snapshot::default() });
        assert_eq!((idle.title.as_str(), idle.action), ("Not Recording", Some(HeadAction::Record)));
        for phase in [Phase::NotRecording, Phase::Recording, Phase::Saving, Phase::Saved, Phase::Discarded, Phase::Unsaved] {
            let named = head(&Snapshot { phase, problem: Some(problem.clone()), ..recording() });
            assert_eq!(named.title, "Kestrel Union 1936–1943", "{phase:?}");
            assert!(named.label.as_deref().is_some_and(title_case), "{phase:?}: {:?}", named.label);
            assert!(title_case(phase_name(phase)), "{phase:?}");
        }
        assert_eq!(head(&Snapshot::default()).detail.as_deref(), Some(AUTO_RECORD_OFF), "a state, not an explanation");
    }

    #[test]
    fn a_recording_is_named_by_its_file_or_a_placeholder_and_its_prompts_are_titled_questions() {
        assert_eq!(recording_name(Some("Kestrel Union 1936–1943")), "Kestrel Union 1936–1943");
        assert_eq!(recording_name(None), "New Recording");
        assert_eq!(head(&Snapshot { recording: None, continued: false, saved_bytes: None, ..recording() }).sizes.as_deref(), Some("This Session 1.2 GB"));
        assert_eq!(session_line(Some("Kestrel Union 1936–1943"), Some(0), (2 * 60 + 14) * 60_000), "Kestrel Union 1936–1943 · 2 h 14 min");
        assert_eq!(session_line(None, Some(0), 5 * 60_000), "5 min");
        assert_eq!(prompt_title(false, false), "Stop Recording?");
        assert_eq!(prompt_title(true, false), "Quit BattlePlan Recorder?");
        assert_eq!(prompt_title(false, true), "Discard This Session?");
        assert_eq!(prompt_title(true, true), "Discard And Quit?");
        for (quitting, discarding) in [(false, false), (true, false), (false, true), (true, true)] {
            assert!(title_case(prompt_title(quitting, discarding)));
        }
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
    fn sizes_say_whose_they_are_and_the_spool_total_never_counts_the_unknown_as_nothing() {
        assert_eq!(spool_text(Some(380 * MB)).as_deref(), Some("This Session 380 MB"));
        assert_eq!(spool_text(Some(1229 * MB)).as_deref(), Some("This Session 1.2 GB"));
        assert_eq!(saved_text(Some(214 * MB)).as_deref(), Some("Saved 214 MB"));
        assert_eq!(megabytes(2048 * MB), "2 GB");
        assert_eq!(megabytes(1), "1 MB");
        assert_eq!((spool_text(None), saved_text(None)), (None, None));
        let unsaved = |spool_bytes| Unsaved {
            session: "s".into(),
            campaign: CAMPAIGN.into(),
            recording: None,
            name: None,
            first_hour: None,
            last_hour: None,
            spool_bytes,
            status: Row::Waiting,
            flag: None,
        };
        assert_eq!(spool_total_text(&[unsaved(Some(1229 * MB)), unsaved(Some(2253 * MB))]).as_deref(), Some("On Disk 3.4 GB"));
        assert_eq!(spool_total_text(&[unsaved(Some(1229 * MB)), unsaved(None)]).as_deref(), Some("On Disk At Least 1.2 GB"));
        assert_eq!(spool_total_text(&[unsaved(None)]), None);
        assert_eq!(spool_total_text(&[]), None);
    }

    #[test]
    fn unknown_parts_are_left_out_rather_than_guessed() {
        let unknown = head(&Snapshot { hour: None, spool_bytes: None, saved_bytes: None, ..recording() });
        assert_eq!((unknown.detail, unknown.sizes), (None, None));
        let unnamed = head(&Snapshot { recording: None, name: None, ..recording() });
        assert_eq!((unnamed.title.as_str(), unnamed.glyph), ("", true));
        assert_eq!(head(&Snapshot { stopping: true, ..recording() }).action, None);
        assert_eq!(span_text(None, Some(hour(1943, 6, 12))).as_deref(), Some("12 Jun 1943"));
        assert_eq!(span_text(Some(hour(1936, 1, 1)), Some(hour(1943, 6, 12))).as_deref(), Some("1936 – Jun 1943"));
        assert_eq!(span_text(None, None), None);
        assert_eq!(date_text(Some(HOUR_EPOCH - 1)), None, "an hour before the calendar starts is no date");
        assert_eq!(omitted(Some(&OmittedLoads { loads: 1, hours: 0, reason: None })), None, "a load that lost no hours isn’t a gap");
    }

    #[test]
    fn hours_not_recorded_is_one_counted_state_with_its_cause_on_hover() {
        let lost = omitted(Some(&OmittedLoads { loads: 2, hours: 46, reason: Some(OmissionReason::Off) })).expect("lost hours are shown");
        assert_eq!((lost.tone, lost.title.as_str(), lost.quantity.as_deref(), lost.reason.as_deref()), (Tone::Warning, "Hours Not Recorded", Some("46 Hours"), Some("Auto Record was off.")));
        let dropped = dropped_hours(1, 1, "queue full");
        assert_eq!((dropped.title.as_str(), dropped.quantity.as_deref()), (lost.title.as_str(), Some("1 Hour")), "lost loads and dropped hours read the same");
        for reason in [OmissionReason::Off, OmissionReason::Elsewhere, OmissionReason::Settings, OmissionReason::NotAdmitted] {
            let shown = omitted(Some(&OmittedLoads { loads: 1, hours: 3, reason: Some(reason) })).unwrap();
            assert!(shown.reason.as_deref().is_some_and(|reason| !reason.contains('(')), "{reason:?}: a cause, never a parenthesis");
        }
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
        assert_eq!(until_next_minute(None, started), 60_000);
        assert_eq!(discard_consequence(true), "The earlier recording in this file is kept. This can’t be undone.");
        assert_eq!(discard_consequence(false), "This can’t be undone.");
        assert_eq!(discard_detail(Some("Kestrel Union 1936–1943"), Some(started), now), "Deletes this session’s 2 h 14 min of Kestrel Union 1936–1943.");
        assert_eq!(discard_detail(None, Some(started), now), "Deletes this session’s 2 h 14 min.");
        assert_eq!(waiting_discard_question(true), "Discard These Hours?");
        assert_eq!(waiting_discard_question(false), "Discard This Recording?");
        assert!(confirm_install("0.1.410", true).contains("Recordings made with this build may not open in it."), "a rollback keeps its compatibility consequence at the decision");
        assert!(stop_prompt_visible(true, &recording()));
        assert!(!stop_prompt_visible(false, &recording()));
        assert!(!stop_prompt_visible(true, &Snapshot { stopping: true, ..recording() }));
        assert!(!stop_prompt_visible(true, &Snapshot { phase: Phase::Saving, ..recording() }));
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
        assert_eq!(what_to_record(&settings), "Full");
        settings.capture_mode = replay_data::scope::CaptureMode::Map;
        assert_eq!(what_to_record(&settings), "Map");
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
    fn release_notes_list_published_changes_and_never_describe_pull_requests_or_the_updater() {
        let notes = |changes, since: Option<&str>, highlights: Option<Vec<app_update::Highlight>>, more, pulls: &[&str]| ReleaseNotes {
            version: "0.1.418".into(),
            since: since.map(str::to_owned),
            date: None,
            changes,
            highlights,
            more,
            pulls: pulls.iter().enumerate().map(|(at, title)| app_update::Pull { number: at as u64, title: (*title).to_owned() }).collect(),
        };
        assert_eq!(release_view(&notes(0, Some("0.1.417"), None, None, &[]), 6).footer.as_deref(), Some("No Changes"));
        assert_eq!(release_view(&notes(0, None, None, None, &[]), 6).footer.as_deref(), Some("First Release"));
        assert_eq!(release_view(&notes(2, Some("0.1.417"), Some(Vec::new()), None, &[]), 6).footer.as_deref(), Some("No User-Facing Changes"));
        let highlighted = release_view(&notes(5, Some("0.1.417"), Some(vec![app_update::Highlight { label: "Tray".into(), detail: "Lists recordings faster.".into() }]), Some(3), &[]), 6);
        assert_eq!((highlighted.items.len(), highlighted.footer.as_deref()), (1, Some("+3 More Changes")));
        let pulled = release_view(&notes(3, Some("0.1.417"), None, None, &["One", "Two"]), 6);
        assert_eq!((pulled.items.len(), pulled.footer.as_deref()), (2, Some("+1 More Change")));
        for view in [highlighted, pulled] {
            assert!(view.footer.iter().all(|footer| !footer.contains("pull request") && !footer.contains("internal") && title_case(footer)));
        }
        assert!(title_case(RELEASE_LINK) && title_case(CHANGES_NOT_LISTED) && title_case(EARLIER_NOT_LISTED));
    }

    #[test]
    fn a_release_says_how_long_ago_it_was_published() {
        let at = parse_utc("2026-12-01T10:00:00Z").unwrap();
        assert_eq!(at, 1_796_119_200_000);
        assert_eq!(release_age(Some("2026-12-01T10:00:00Z"), at + 3 * 3_600_000).as_deref(), Some("3h ago"));
        assert_eq!(release_age(Some("2026-12-01T10:00:00Z"), at + 30_000).as_deref(), Some("just now"));
        assert_eq!(release_age(Some("2026-12-01T10:00:00Z"), at + 2 * 86_400_000).as_deref(), Some("2d ago"));
        assert_eq!(release_age(Some("not a date"), at), None);
    }
}
