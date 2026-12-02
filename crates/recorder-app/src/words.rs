use crate::{
    compress::Job,
    flags::FlagImage,
    panel::Prompt,
    recordings::{Saved, Status as Row, Unsaved},
    snapshot::{OmissionReason, OmittedLoads, Phase, Problem, Snapshot},
};
use app_update::{Action, ReleaseNotes, Status, UpdateState};
use game_model::calendar::game_date;
use replay_settings::recorder_settings::{NextLoad, RecorderSettings};
use widget_core::date::{format_date, short_month};

pub const COMPRESSION_NOTE: &str = "Low: the recorder keeps pace with the game. High: a smaller file, and the recorder can fall behind at full speed.";
pub const AUTO_COMPRESS_NOTE: &str = "After saving, compresses the recording to High (smaller file) in the background.";
pub const AUTO_COMPRESS_HIGH: &str = "Only with Low compression. High recordings are already compressed as they’re made.";
pub const COMPRESS_TOOLTIP: &str = "Compress in the background";
pub const COMPRESSED_LEVEL: i32 = 19;
pub const UPDATE_READ_FAILED: &str = "Couldn’t check for updates.";
pub const MODE_FIXED: &str = "Fixed while connected to the game, including at its menu. A different mode starts a new recording file.";
pub const MODE_FREE: &str = "A campaign recorded in the other mode continues in a new recording file.";

pub fn megabytes(bytes: u64) -> String {
    let megabytes = bytes.div_ceil(1 << 20);
    if megabytes < 1024 {
        return format!("{megabytes} MB");
    }
    let tenths = (megabytes * 10 + 512) / 1024;
    if tenths % 10 == 0 { format!("{} GB", tenths / 10) } else { format!("{}.{} GB", tenths / 10, tenths % 10) }
}

pub fn date_text(hour: Option<i32>) -> Option<String> {
    hour.and_then(game_date).map(format_date)
}

pub fn size_text(bytes: Option<u64>) -> Option<String> {
    bytes.map(megabytes)
}

pub fn spool_text(bytes: Option<u64>) -> Option<String> {
    bytes.map(|bytes| format!("{} this session", megabytes(bytes)))
}

pub fn saved_text(bytes: Option<u64>) -> Option<String> {
    bytes.map(|bytes| format!("{} saved", megabytes(bytes)))
}

pub fn spool_total_text(unsaved: &[Unsaved]) -> Option<String> {
    let known: Vec<u64> = unsaved.iter().filter_map(|row| row.spool_bytes).collect();
    if known.is_empty() {
        return None;
    }
    let lead = if known.len() < unsaved.len() { "at least " } else { "" };
    Some(format!("{lead}{} on disk", megabytes(known.iter().sum())))
}

pub fn span_text(first: Option<i32>, last: Option<i32>) -> Option<String> {
    match (first.and_then(game_date), last.and_then(game_date)) {
        (Some(start), Some(end)) => Some(format!("{} – {} {}", start.year, short_month(end.month), end.year)),
        _ => date_text(last),
    }
}

pub fn omitted_text(omitted: Option<&OmittedLoads>) -> Option<String> {
    let omitted = omitted.filter(|omitted| omitted.loads > 0)?;
    let one = omitted.loads == 1;
    let count = format!("{} {} not recorded", omitted.loads, if one { "load" } else { "loads" });
    Some(match omitted.reason {
        Some(OmissionReason::Off) => format!("{count} (Auto record was off)"),
        Some(OmissionReason::Elsewhere) => format!("{count} ({} in another file)", if one { "it belongs" } else { "they belong" }),
        Some(OmissionReason::Settings) => format!("{count} (the recorder’s settings couldn’t be read)"),
        Some(OmissionReason::NotAdmitted) => format!("{count} ({} not identified)", if one { "it was" } else { "they were" }),
        None => count,
    })
}

pub fn recording_name(name: Option<&str>) -> String {
    name.unwrap_or("New recording").to_owned()
}

pub fn first_sentence(text: &str) -> (String, String) {
    let bytes = text.as_bytes();
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(byte, b'.' | b'!' | b'?') {
            let rest = &text[at + 1..];
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                return (text[..at].to_owned(), rest.trim_start().to_owned());
            }
        }
    }
    (text.to_owned(), String::new())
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
    pub problem: Option<Problem>,
}

pub fn head(snapshot: &Snapshot) -> Head {
    let title = snapshot.name.clone().unwrap_or_default();
    let named = !title.is_empty();
    let plain = Head {
        glyph: false,
        flag: snapshot.flag.clone().filter(|_| named),
        title,
        dot: None,
        label: None,
        detail: None,
        sizes: None,
        action: None,
        campaign: false,
        busy: false,
        problem: None,
    };
    let omitted = omitted_text(snapshot.omitted.as_ref());
    if let Some(problem) = &snapshot.problem
        && (snapshot.phase == Phase::Waiting || (snapshot.phase == Phase::NotRecording && !named))
    {
        let action = (snapshot.phase != Phase::Waiting).then_some(HeadAction::Record);
        if problem.failed {
            let (headline, rest) = first_sentence(&problem.text);
            return Head { glyph: true, flag: None, title: headline, problem: Some(Problem { text: rest, ..problem.clone() }), action, ..plain };
        }
        let title = if action.is_some() { "Couldn’t connect to the game" } else { "Waiting for the game" };
        return Head { glyph: true, flag: None, title: title.into(), problem: Some(problem.clone()), action, ..plain };
    }
    match snapshot.phase {
        Phase::Waiting => Head {
            glyph: true,
            flag: None,
            title: "Waiting for the game".into(),
            detail: Some(if snapshot.automatic { "Records when you load a campaign." } else { "Auto record is off." }.into()),
            ..plain
        },
        Phase::NotRecording if named => Head {
            dot: Some(Dot::Grey),
            detail: omitted.or_else(|| joined(&[Some("Not recording".into()), date_text(snapshot.hour)])),
            action: Some(HeadAction::Record),
            campaign: snapshot.campaign.is_some(),
            ..plain
        },
        Phase::NotRecording => Head { glyph: true, title: "Not recording".into(), detail: omitted, action: Some(HeadAction::Record), ..plain },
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
        Phase::Saving => Head { glyph: !named, dot: Some(Dot::Spin), label: Some("Saving recording…".into()), busy: true, ..plain },
        Phase::Saved => Head {
            glyph: !named,
            dot: Some(Dot::Green),
            label: Some("Saved".into()),
            detail: omitted.or_else(|| joined(&[span_text(snapshot.first_hour, snapshot.hour), size_text(snapshot.saved_bytes)])),
            action: snapshot.recording.is_some().then_some(HeadAction::Open),
            ..plain
        },
        Phase::Discarded => Head { glyph: !named, dot: Some(Dot::Grey), detail: Some("Session discarded".into()), action: Some(HeadAction::Record), ..plain },
        Phase::Unsaved => Head {
            glyph: !named,
            dot: Some(Dot::Grey),
            label: Some("Not saved yet".into()),
            detail: omitted.or_else(|| date_text(snapshot.hour)),
            sizes: spool_text(snapshot.spool_bytes),
            ..plain
        },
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
    if continued { "The earlier recording in this file is kept." } else { "This can’t be undone." }
}

pub fn discard_detail(name: Option<&str>, started_at: Option<u64>, now: u64) -> String {
    let of = name.map(|name| format!(" of {name}")).unwrap_or_default();
    format!("Deletes this session’s {}{of}.", session_length(started_at, now))
}

pub fn waiting_discard_question(continued: bool) -> &'static str {
    if continued { "Discard these hours?" } else { "Discard this recording?" }
}

pub fn prompt_title(quitting: bool, discarding: bool) -> &'static str {
    match (discarding, quitting) {
        (true, true) => "Discard and quit?",
        (true, false) => "Discard this session?",
        (false, true) => "Quit BattlePlan Recorder?",
        (false, false) => "Stop recording?",
    }
}

pub fn stop_question(name: Option<&str>, started_at: Option<u64>, now: u64) -> String {
    let of = name.map(|name| format!(" of {name}")).unwrap_or_default();
    format!("Save this session{of} ({})?", session_length(started_at, now))
}

pub fn ask_question(quitting: bool, discarding: bool, length: &str) -> String {
    if discarding {
        format!("Discard this session ({length}){}?", if quitting { " and quit" } else { "" })
    } else {
        format!("Save this session ({length}){}?", if quitting { " before quitting" } else { "" })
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

fn kept_clause(reason: &str) -> &str {
    reason.split(": ").next().unwrap_or(reason)
}

pub fn compress_text(job: Option<&Job>) -> Option<String> {
    Some(match job? {
        Job::Queued => "Waiting to compress".into(),
        Job::Compressing { units, total } => format!("Compressing {}%", units * 100 / (*total).max(1)),
        Job::Unconfirmed { reason } => format!("Compression not confirmed: {}", kept_clause(reason).trim_end_matches('.')),
        Job::Kept { reason } => format!("Kept as recorded: {}", kept_clause(reason).trim_end_matches('.')),
    })
}

pub fn compress_detail(job: Option<&Job>) -> Option<String> {
    match job? {
        Job::Kept { reason } | Job::Unconfirmed { reason } if kept_clause(reason) != reason => Some(reason.clone()),
        _ => None,
    }
}

pub fn compress_kept(job: Option<&Job>) -> bool {
    matches!(job, Some(Job::Kept { .. } | Job::Unconfirmed { .. }))
}

pub fn compress_offered(settings: Option<&RecorderSettings>, row: &Saved) -> bool {
    settings.is_some_and(|settings| settings.compression == replay_settings::compression::Compression::Low)
        && row.level != Some(COMPRESSED_LEVEL)
        && (row.job.is_none() || compress_kept(row.job.as_ref()))
}

pub fn saved_meta(row: &Saved) -> String {
    joined(&[span_text(row.first_hour, row.last_hour), Some(megabytes(row.bytes)), compress_text(row.job.as_ref())]).unwrap_or_default()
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub text: String,
    pub detail: Option<String>,
}

fn product_lead(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_uppercase)
        && text.contains(char::is_whitespace)
        && !text.contains(['\\', '/'])
        && !text.as_bytes().windows(2).any(|pair| pair[0] == b'.' && (pair[1] as char).is_alphabetic())
}

fn product_sentence(text: &str) -> bool {
    product_lead(text) && text.ends_with(['.', '!', '?']) && !text.contains([':', '(', ')', '[', ']'])
}

pub fn plain_failure(message: &str) -> Failure {
    let mut depth = 0_usize;
    for (at, character) in message.char_indices() {
        match character {
            '(' | '[' => depth += 1,
            ')' | ']' if depth > 0 => depth -= 1,
            ':' if depth == 0 && at > 0 && message[at + 1..].starts_with(' ') => {
                let head = message[..at].trim_end().trim_end_matches('.');
                return if product_lead(head) {
                    Failure { text: format!("{head}."), detail: Some(message.to_owned()) }
                } else {
                    Failure { text: message.to_owned(), detail: None }
                };
            }
            _ => {}
        }
    }
    Failure { text: message.to_owned(), detail: None }
}

pub fn action_failure(title: &str, raw: &str) -> Failure {
    let message = raw.trim();
    let plain = plain_failure(message);
    if plain.detail.is_some() {
        return plain;
    }
    if product_sentence(message) {
        return Failure { text: message.to_owned(), detail: None };
    }
    Failure { text: format!("{}.", title.trim().trim_end_matches('.')), detail: Some(raw.to_owned()) }
}

pub fn update_failure(state: Option<&UpdateState>) -> Option<Failure> {
    let state = state.filter(|state| state.enabled && !matches!(state.status, Status::Checking | Status::Downloading))?;
    let detail = state.message.clone();
    if let Some(version) = &state.downloaded_version {
        return (state.error_context == Some(Action::Install)).then(|| Failure { text: format!("Couldn’t install update {version}."), detail });
    }
    if let Some(version) = &state.available_version {
        return (state.error_context == Some(Action::Download)).then(|| Failure { text: format!("Couldn’t download update {version}."), detail });
    }
    if state.error_context.is_some() || state.status == Status::Error {
        return Some(Failure { text: UPDATE_READ_FAILED.into(), detail });
    }
    detail.map(|detail| Failure { text: "Couldn’t read the update channel.".into(), detail: Some(detail) })
}

pub fn blocked_reason(state: Option<&UpdateState>) -> Option<String> {
    state.and_then(|state| state.install_blocked.as_deref()).map(|blocked| plain_failure(blocked).text)
}

fn offer(state: &UpdateState) -> &'static str {
    if state.downgrade { "version" } else { "update" }
}

fn offer_title(state: &UpdateState) -> &'static str {
    if state.downgrade { "Version" } else { "Update" }
}

fn percent(state: &UpdateState) -> String {
    state.download_percent.map(|percent| format!(" ({}%)", percent.floor())).unwrap_or_default()
}

pub fn restart_label(state: Option<&UpdateState>) -> &'static str {
    if state.is_some_and(|state| state.downgrade) { "Restart to switch" } else { "Restart to update" }
}

pub fn update_tooltip(state: Option<&UpdateState>) -> String {
    let Some(state) = state else { return "Checking for updates…".into() };
    if !state.enabled {
        return state.message.as_deref().map_or_else(|| "Updates are off in this build.".into(), |message| plain_failure(message).text);
    }
    match state.status {
        Status::Checking => return "Checking for updates…".into(),
        Status::Downloading => {
            return format!("Downloading {} {}{}", offer(state), state.available_version.as_deref().unwrap_or_default(), percent(state)).replace("  ", " ");
        }
        _ => {}
    }
    if let Some(failure) = update_failure(Some(state)) {
        return format!("{} · Try again", failure.text.trim_end_matches('.'));
    }
    if let Some(version) = &state.downloaded_version {
        return match blocked_reason(Some(state)) {
            Some(blocked) => format!("{} {version} downloaded. {blocked}", offer_title(state)),
            None => format!("{} {version} downloaded · {}", offer_title(state), restart_label(Some(state))),
        };
    }
    if let Some(version) = &state.available_version {
        return format!("{} {version} ready to download", offer_title(state));
    }
    if state.status == Status::UpToDate {
        return format!("Up to date · {}", state.current_version);
    }
    "Check for updates".into()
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
        _ if state.is_some_and(|state| state.status == Status::UpToDate) => "Check again".into(),
        _ => "Check for updates".into(),
    }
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

pub fn update_description(state: Option<&UpdateState>) -> String {
    let Some(state) = state else { return "Reading the update state…".into() };
    if !state.enabled {
        return state.message.as_deref().map_or_else(|| "Updates are off in this build.".into(), |message| plain_failure(message).text);
    }
    if let (Some(blocked), Some(version)) = (blocked_reason(Some(state)), &state.downloaded_version) {
        return format!("{} {version} is downloaded. {blocked}", offer_title(state));
    }
    if let Some(version) = &state.downloaded_version {
        return if state.downgrade {
            format!("Version {version} is downloaded. Restart to switch both apps to it.")
        } else {
            format!("Update {version} is downloaded. Restart to install it in both apps.")
        };
    }
    if let Some(version) = &state.available_version {
        return if state.downgrade {
            format!("Version {version} is available on this channel. It’s older than {}.", state.current_version)
        } else {
            format!("Update {version} is available.")
        };
    }
    if state.status == Status::UpToDate {
        return format!("Up to date{}.", state.checked_at.map(|at| format!(" (checked {})", clock(at))).unwrap_or_default());
    }
    "BattlePlan and BattlePlan Recorder update together.".into()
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

pub fn channel_description(state: Option<&UpdateState>) -> Option<String> {
    let state = state?;
    if state.channel_warning.is_some() {
        return Some(format!("Changed to {}, but Windows didn’t confirm the choice reached the disk.", channel_label(state.channel)));
    }
    if !state.enabled {
        return Some("This build doesn’t update, so its channel has no effect.".into());
    }
    Some(match state.channel {
        app_update::Channel::Nightly => "Nightly: a build of each day’s changes for BattlePlan and the recorder.".into(),
        app_update::Channel::Stable => "Stable: tested releases for BattlePlan and the recorder.".into(),
    })
}

pub fn restart_question(version: &str, downgrade: bool) -> String {
    if downgrade { format!("Restart to switch to {version}?") } else { format!("Restart to update to {version}?") }
}

pub fn confirm_install(version: &str, downgrade: bool) -> String {
    if downgrade {
        format!("BattlePlan and BattlePlan Recorder close, switch to {version}, an older version, and reopen. Recordings made with this build may not open in it.")
    } else {
        format!("BattlePlan and BattlePlan Recorder close, update to {version} and reopen.")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseView {
    pub items: Vec<(Option<String>, String)>,
    pub footer: Option<(String, bool)>,
}

fn plural(count: u32, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

pub fn release_view(notes: &ReleaseNotes, shown: usize) -> ReleaseView {
    let quiet = |text: String| Some((text, false));
    if notes.changes == 0 {
        let text = if notes.since.is_some() { "No changes since the previous release." } else { "The first release on this channel." };
        return ReleaseView { items: Vec::new(), footer: quiet(text.into()) };
    }
    if let Some(highlights) = &notes.highlights {
        let more = notes.more.unwrap_or(0);
        let unmerged = notes.changes.saturating_sub(u32::try_from(notes.pulls.len()).unwrap_or(u32::MAX));
        let footer = if more > 0 {
            Some((format!("Plus {}.", plural(more, "more fix or improvement", "more fixes and improvements")), true))
        } else if !highlights.is_empty() {
            None
        } else if unmerged > 0 {
            quiet(format!("{} made without a pull request.", plural(unmerged, "change", "changes")))
        } else {
            quiet("Nothing you’ll notice in the app: these changes are internal.".into())
        };
        return ReleaseView { items: highlights.iter().map(|highlight| (Some(highlight.label.clone()), highlight.detail.clone())).collect(), footer };
    }
    let items: Vec<(Option<String>, String)> = notes.pulls.iter().take(shown).map(|pull| (None, pull.title.clone())).collect();
    let rest = notes.changes.saturating_sub(u32::try_from(items.len()).unwrap_or(u32::MAX));
    ReleaseView { items, footer: (rest > 0).then(|| (format!("And {}.", plural(rest, "more change", "more changes")), false)) }
}

pub fn release_link(notes: &ReleaseNotes) -> String {
    if notes.changes > 0 { format!("{} on GitHub", plural(notes.changes, "change", "changes")) } else { "Release on GitHub".into() }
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
mod tests {
    use super::*;
    use game_model::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS};

    const CAMPAIGN: &str = "00000000-0000-4000-8000-000000000000";
    const MB: u64 = 1 << 20;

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
    fn a_problem_with_no_campaign_to_name_becomes_the_status_under_a_short_headline_and_the_usual_status_returns_once_it_clears() {
        let problem = Problem::failure("Another recorder is connected to this game. Close the other recorder to record here.", "claimed");
        let shown = head(&Snapshot { problem: Some(problem.clone()), automatic: true, ..Snapshot::default() });
        assert_eq!(shown.title, "Another recorder is connected to this game");
        assert_eq!(shown.problem.as_ref().map(|problem| problem.text.as_str()), Some("Close the other recorder to record here."));
        assert_eq!(shown.action, None);
        assert!(shown.glyph);
        let idle = head(&Snapshot { phase: Phase::NotRecording, problem: Some(problem.clone()), ..Snapshot::default() });
        assert_eq!((idle.title.as_str(), idle.action), ("Another recorder is connected to this game", Some(HeadAction::Record)));
        let caveat = Problem::caveat("2 hours couldn’t be recorded.", "");
        assert_eq!(head(&Snapshot { problem: Some(caveat.clone()), ..Snapshot::default() }).title, "Waiting for the game", "only a caveat keeps the idle headline");
        assert_eq!(head(&Snapshot { phase: Phase::NotRecording, problem: Some(caveat), ..Snapshot::default() }).title, "Couldn’t connect to the game");
        for phase in [Phase::NotRecording, Phase::Recording, Phase::Saving, Phase::Saved] {
            let named = head(&Snapshot { phase, problem: Some(problem.clone()), ..recording() });
            assert_eq!(named.title, "Kestrel Union 1936–1943", "{phase:?}");
            assert_eq!(named.problem, None, "{phase:?}");
        }
    }

    #[test]
    fn a_recording_is_named_by_its_file_or_a_placeholder_and_its_questions_name_the_session() {
        assert_eq!(recording_name(Some("Kestrel Union 1936–1943")), "Kestrel Union 1936–1943");
        assert_eq!(recording_name(None), "New recording");
        assert_eq!(head(&Snapshot { recording: None, continued: false, saved_bytes: None, ..recording() }).sizes.as_deref(), Some("1.2 GB this session"));
        assert_eq!(stop_question(Some("Kestrel Union 1936–1943"), Some(0), (2 * 60 + 14) * 60_000), "Save this session of Kestrel Union 1936–1943 (2 h 14 min)?");
        assert_eq!(stop_question(None, Some(0), 5 * 60_000), "Save this session (5 min)?");
        assert_eq!(ask_question(false, false, "2 h 14 min"), "Save this session (2 h 14 min)?");
        assert_eq!(ask_question(true, false, "2 h 14 min"), "Save this session (2 h 14 min) before quitting?");
        assert_eq!(ask_question(false, true, "2 h 14 min"), "Discard this session (2 h 14 min)?");
        assert_eq!(ask_question(true, true, "2 h 14 min"), "Discard this session (2 h 14 min) and quit?");
        assert_eq!(prompt_title(false, false), "Stop recording?");
        assert_eq!(prompt_title(true, false), "Quit BattlePlan Recorder?");
        assert_eq!(prompt_title(false, true), "Discard this session?");
        assert_eq!(prompt_title(true, true), "Discard and quit?");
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
        assert_eq!(spool_text(Some(380 * MB)).as_deref(), Some("380 MB this session"));
        assert_eq!(spool_text(Some(1229 * MB)).as_deref(), Some("1.2 GB this session"));
        assert_eq!(saved_text(Some(214 * MB)).as_deref(), Some("214 MB saved"));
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
        assert_eq!(spool_total_text(&[unsaved(Some(1229 * MB)), unsaved(Some(2253 * MB))]).as_deref(), Some("3.4 GB on disk"));
        assert_eq!(spool_total_text(&[unsaved(Some(1229 * MB)), unsaved(None)]).as_deref(), Some("at least 1.2 GB on disk"));
        assert_eq!(spool_total_text(&[unsaved(None)]), None);
        assert_eq!(spool_total_text(&[]), None);
    }

    #[test]
    fn unknown_parts_are_left_out_rather_than_guessed() {
        let unknown = head(&Snapshot { hour: None, spool_bytes: None, saved_bytes: None, ..recording() });
        assert_eq!((unknown.detail, unknown.sizes), (None, None));
        let unnamed = head(&Snapshot { recording: None, name: None, ..recording() });
        assert_eq!((unnamed.title.as_str(), unnamed.glyph), ("", true));
        let idle = head(&Snapshot { phase: Phase::NotRecording, ..Snapshot::default() });
        assert_eq!((idle.title.as_str(), idle.detail, idle.action, idle.glyph), ("Not recording", None, Some(HeadAction::Record), true));
        assert_eq!(head(&Snapshot::default()).detail.as_deref(), Some("Auto record is off."));
        assert_eq!(head(&Snapshot { stopping: true, ..recording() }).action, None);
        assert_eq!(span_text(None, Some(hour(1943, 6, 12))).as_deref(), Some("12 Jun 1943"));
        assert_eq!(span_text(Some(hour(1936, 1, 1)), Some(hour(1943, 6, 12))).as_deref(), Some("1936 – Jun 1943"));
        assert_eq!(span_text(None, None), None);
        assert_eq!(date_text(Some(HOUR_EPOCH - 1)), None, "an hour before the calendar starts is no date");
    }

    #[test]
    fn the_stop_prompt_asks_about_this_session_and_says_what_discard_deletes() {
        let started = 1_790_000_000_000;
        let now = started + (2 * 60 + 14) * 60_000 + 59_000;
        assert_eq!(session_length(Some(started), now), "2 h 14 min");
        assert_eq!(session_length(Some(started), started + 3 * 3_600_000), "3 h");
        assert_eq!(session_length(Some(started), started + 20_000), "1 min");
        assert_eq!(session_length(None, started), "1 min");
        assert_eq!(until_next_minute(Some(started), now), 1_000);
        assert_eq!(session_length(Some(started), now + until_next_minute(Some(started), now)), "2 h 15 min");
        assert_eq!(until_next_minute(None, started), 60_000);
        assert_eq!(discard_consequence(true), "The earlier recording in this file is kept.");
        assert_eq!(discard_consequence(false), "This can’t be undone.");
        assert_eq!(discard_detail(Some("Kestrel Union 1936–1943"), Some(started), now), "Deletes this session’s 2 h 14 min of Kestrel Union 1936–1943.");
        assert_eq!(discard_detail(None, Some(started), now), "Deletes this session’s 2 h 14 min.");
        assert_eq!(waiting_discard_question(true), "Discard these hours?");
        assert_eq!(waiting_discard_question(false), "Discard this recording?");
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
        assert_eq!(asked_prompt(&Snapshot { session_key: None, ..live.clone() }, Some(3)), None);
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
        assert!(!stop_confirmed(asked, None, true, 3), "a Discard cancelled back to Save or Discard is retired, Try again included");
        assert!(stop_confirmed(asked, None, false, 3));
        assert!(!stop_confirmed(asked, Some(3), false, 3));
        assert!(!stop_confirmed(asked_prompt(&next, Some(4)), Some(4), true, 3));
        assert!(!stop_confirmed(asked_prompt(&first, None), Some(3), true, 3));
    }

    #[test]
    fn compression_and_same_named_recordings_are_described_without_guessing() {
        assert_eq!(compress_text(Some(&Job::Compressing { units: 1, total: 3 })).as_deref(), Some("Compressing 33%"));
        assert_eq!(compress_text(Some(&Job::Compressing { units: 1, total: 0 })).as_deref(), Some("Compressing 100%"));
        let kept = Job::Kept { reason: "The disk is full: 3 MB free.".into() };
        assert_eq!(compress_text(Some(&kept)).as_deref(), Some("Kept as recorded: The disk is full"));
        assert_eq!(compress_detail(Some(&kept)).as_deref(), Some("The disk is full: 3 MB free."));
        assert_eq!(compress_detail(Some(&Job::Kept { reason: "Already small.".into() })), None);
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
    fn failures_lead_with_a_sentence_and_keep_the_cause_as_detail() {
        assert_eq!(action_failure("Couldn’t open BattlePlan.", "access is denied"), Failure { text: "Couldn’t open BattlePlan.".into(), detail: Some("access is denied".into()) });
        assert_eq!(action_failure("Couldn’t open BattlePlan.", "This session’s files are no longer on disk."), Failure { text: "This session’s files are no longer on disk.".into(), detail: None });
        let cause = "Couldn’t find BattlePlan: C:\\x\\battleplan.exe is missing.";
        assert_eq!(action_failure("Couldn’t open BattlePlan.", cause), Failure { text: "Couldn’t find BattlePlan.".into(), detail: Some(cause.into()) });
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
