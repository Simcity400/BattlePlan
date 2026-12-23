
use super::{
    Admissions, Naming, Result, failure, read_file, revision_json, revision_of,
    session_admissions, write_json,
};
use crate::recording_name::{self, Contents};
use replay_recording::records::RecoveryNote;
use replay::campaign::{Revision, file, recorded::{Recorded, Threads, Which}};
use replay_live::{self as live, Admit, Applied, Asked, Committed, Compaction, FactsFile, Host, LiveWriter, Progress};
use replay_journal::columnar_journal::{Journal, Source};
use replay_settings::{packing::{Packing, Phase}, publication, recorder_settings::{RecorderSettings, same_path}};
use replay_files::recording_files::{self, NamesLock};
use recorder_derive_framework::framework::Writers;
use replay_columnar::{manifest::Status, store::Store};
use replay_data::{
    BranchId, Hour, format::FormatVersion, witness::is_campaign_uuid,
    rows::TableId, scope::CaptureMode,
};
use replay_recording::identity::Identity;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const RETRY: Duration = Duration::from_secs(10);

pub(crate) const WRITING_FILE: &str = "writing.json";
const STATE_FILE: &str = "recording.state";
pub(crate) const LOADS_FILE: &str = "loads.json";
pub const RESTARTS_FILE: &str = "recorder-restarts.json";
const RESTART_NOTE: &str = "the recorder restarted: ";

pub fn is_restart(note: &RecoveryNote) -> bool {
    note.reason.starts_with(RESTART_NOTE)
}

fn restart_reasons(session_dir: &Path, campaign: &str) -> Vec<String> {
    let path = session_dir.join(RESTARTS_FILE);
    let restarts = match read_file(&path) {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Array(restarts)) => restarts,
            Ok(_) => Vec::new(),
            Err(error) => {
                eprintln!("{}", failure(&path, format!("the recorder restarts are not noted: {error}")));
                Vec::new()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => {
            eprintln!("{}", failure(&path, format!("the recorder restarts are not noted: {error}")));
            Vec::new()
        }
    };
    restarts
        .iter()
        .filter(|restart| restart["campaign"] == campaign)
        .filter_map(|restart| {
            let recorder = restart["recorder_pid"].as_u64()?;
            let stopped = restart["stopped_pid"]
                .as_u64()
                .map_or_else(|| "a recorder".to_owned(), |pid| format!("recorder {pid}"));
            let at = restart["after_hour"]
                .as_i64()
                .map_or_else(|| "before its first hour was written".to_owned(), |hour| format!("after hour {hour}"));
            Some(format!(
                "{RESTART_NOTE}{stopped} stopped while the game ran and recorder {recorder} took the session up {at}; the collector's journal held every hour meanwhile"
            ))
        })
        .collect()
}

fn note_restarts(session_dir: &Path, campaign: &str, writer: &mut LiveWriter) -> Result<()> {
    if writer.finished() {
        return Ok(());
    }
    let reasons = restart_reasons(session_dir, campaign);
    if reasons.is_empty() {
        return Ok(());
    }
    let held = match writer.created() {
        true => Recorded::open_newest(writer.path()).map_err(|error| failure(writer.path(), error))?.recovery_notes,
        false => Vec::new(),
    };
    let session = read_file(session_dir.join("bin/collector.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|config| config["session_id"].as_u64());
    for reason in reasons {
        if held.iter().any(|note| note.reason == reason) {
            continue;
        }
        let note = RecoveryNote {
            session,
            segment: writer.segments(),
            valid_bytes: 0,
            reason,
        };
        writer.note(note).map_err(|error| failure(writer.path(), error))?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Writing {
    before: Option<Revision>,
    saved: Option<Revision>,
    discarding: bool,
    target: Option<PathBuf>,
}

impl Writing {
    fn checkpoint(&self) -> Option<Revision> {
        latest(self.before, self.saved)
    }

    fn discard_target(&self, session: &Path) -> Result<PathBuf> {
        if let Some(target) = &self.target {
            return Ok(target.clone());
        }
        let path = session.join("bin/collector.json");
        let bytes = read_file(&path).map_err(|error| failure(&path, error))?;
        let config: Value = serde_json::from_slice(&bytes).map_err(|error| failure(&path, error))?;
        config["replay_dir"].as_str().filter(|folder| !folder.is_empty()).map(PathBuf::from)
            .ok_or_else(|| failure(&path, "no recording folder for the discard; journal retained"))
    }
}

fn read_writing(campaign_dir: &Path) -> Result<Option<Writing>> {
    let path = campaign_dir.join(WRITING_FILE);
    let bytes = match read_file(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        bytes => bytes.map_err(|error| failure(&path, error))?,
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|error| failure(&path, error))?;
    let revision = |key: &str| match value.get(key) {
        Some(Value::Null) => Some(None),
        Some(revision) => revision_of(revision).map(Some),
        None => None,
    };
    match (revision("before"), revision("saved"), value["discarding"].as_bool()) {
        (Some(before), Some(saved), Some(discarding)) => Ok(Some(Writing {
            before,
            saved,
            discarding,
            target: value["target"].as_str().map(PathBuf::from),
        })),
        _ => Err(failure(
            &path,
            "invalid note of the recording being written; journal retained",
        )),
    }
}

fn write_writing(campaign_dir: &Path, writing: Writing) -> Result<()> {
    write_json(
        &campaign_dir.join(WRITING_FILE),
        &json!({
            "before": writing.before.map(revision_json),
            "saved": writing.saved.map(revision_json),
            "discarding": writing.discarding,
            "target": writing.target,
        }),
    )
}

fn source_of(session_dir: &Path) -> Result<String> {
    session_dir
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| failure(session_dir, "session folder has no name"))
}

pub fn is_unsaved_recording(recording: &Path) -> bool {
    recording.parent()
        == Some(&publication::unsaved_folder(
            recording
                .parent()
                .and_then(Path::parent)
                .unwrap_or(Path::new("")),
        ))
}

pub fn locate(replay_dir: &Path, campaign: &str) -> Result<Option<PathBuf>> {
    let unsaved = recording_files::unsaved_recording(replay_dir, campaign.as_bytes())
        .map_err(|error| failure(replay_dir, error))?;
    let saved = recording_files::recording_of(replay_dir, campaign.as_bytes())
        .map_err(|error| failure(replay_dir, error))?;
    match (unsaved, saved) {
        (Some(unsaved), Some(saved)) => Err(failure(
            &saved,
            format!(
                "a recording of this campaign is here while hours of it wait in {}; move one of them away",
                unsaved.display()
            ),
        )),
        (unsaved, saved) => Ok(unsaved.or(saved)),
    }
}

fn recording_of(own: Option<PathBuf>, replay_dir: &Path, campaign: &str) -> Result<Option<PathBuf>> {
    own.map_or_else(|| locate(replay_dir, campaign), |own| Ok(Some(own)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Load {
    pub qpc: u64,
    pub campaign: String,
    pub load: i64,
}

pub(crate) fn session_loads(session_dir: &Path) -> Vec<Load> {
    let Ok(bytes) = read_file(session_dir.join(LOADS_FILE)) else {
        return Vec::new();
    };
    let Ok(Value::Array(entries)) = serde_json::from_slice(&bytes) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            Some(Load {
                qpc: entry["qpc"].as_u64()?,
                campaign: entry["campaign"].as_str()?.to_owned(),
                load: entry["load"].as_i64()?,
            })
        })
        .collect()
}

pub fn recorded_before_load(session_dir: &Path, campaign: &str, load: i64) -> bool {
    session_loads(session_dir)
        .iter()
        .any(|seen| seen.campaign == campaign && seen.load != load)
}

pub fn first_loaded_campaign(session_dir: &Path) -> Option<String> {
    session_loads(session_dir)
        .into_iter()
        .filter(|load| is_campaign_uuid(load.campaign.as_bytes()))
        .min_by_key(|load| load.qpc)
        .map(|load| load.campaign)
}

pub fn journal_campaigns(session_dir: &Path) -> Result<Vec<String>> {
    let mut campaigns = Vec::new();
    for entry in fs::read_dir(session_dir).map_err(|error| failure(session_dir, error))? {
        let entry = entry.map_err(|error| failure(session_dir, error))?;
        let path = entry.path();
        if !entry
            .file_type()
            .map_err(|error| failure(&path, error))?
            .is_dir()
        {
            continue;
        }
        let held =
            replay_journal::columnar_journal::segments(&path).map_err(|error| failure(&path, error))?;
        if !held.is_empty()
            && let Some(name) = entry.file_name().to_str()
        {
            campaigns.push(name.to_owned());
        }
    }
    campaigns.sort();
    Ok(campaigns)
}

pub fn written_campaigns(session_dir: &Path) -> Result<Vec<String>> {
    let mut campaigns = journal_campaigns(session_dir)?;
    for entry in fs::read_dir(session_dir).map_err(|error| failure(session_dir, error))? {
        let entry = entry.map_err(|error| failure(session_dir, error))?;
        if entry.path().join(WRITING_FILE).is_file()
            && let Some(name) = entry.file_name().to_str()
            && !campaigns.iter().any(|known| known == name)
        {
            campaigns.push(name.to_owned());
        }
    }
    campaigns.sort();
    Ok(campaigns)
}

fn trim_spool(campaign_dir: &Path, all: bool) {
    let Ok(mut segments) = super::spool_segments(campaign_dir) else {
        return;
    };
    if !all {
        segments.pop();
    }
    for path in segments {
        let _ = fs::remove_file(path);
    }
}

#[derive(Default)]
struct Observed {
    unsaved: u64,
    unsaved_span: Option<(Hour, Hour)>,
    span: Option<(Hour, Hour)>,
    roster_hours: Option<u64>,
    multiplayer: bool,
    roster_lost: bool,
    latest: Option<(BranchId, Hour)>,
}

fn widen(span: &mut Option<(Hour, Hour)>, hour: Hour) {
    *span = Some(span.map_or((hour, hour), |(first, last)| {
        (first.min(hour), last.max(hour))
    }));
}

impl Observed {
    fn hour(&mut self, hour: &Applied<'_>) {
        if let Some(hours) = &mut self.roster_hours {
            *hours += 1;
        }
        self.unsaved += 1;
        widen(&mut self.unsaved_span, hour.hour);
        widen(&mut self.span, hour.hour);
        self.latest = Some((hour.branch, hour.hour));
        match roster(hour.store) {
            Some(multiplayer) => self.multiplayer |= multiplayer,
            None => self.roster_lost = true,
        }
    }

    fn complete_roster(&self, recorded: &Recorded) -> Option<bool> {
        (!self.roster_lost && self.roster_hours == Some(recorded.hours()) && self.span == recorded.hour_span())
            .then_some(self.multiplayer)
    }
}

fn roster(store: &Store) -> Option<bool> {
    let players = store.view(TableId::Players.index());
    match players.status() {
        Status::Complete => Some(players.live().count() > 1),
        Status::Truncated { .. } if players.view().is_some_and(|slots| slots.len() > 1) => Some(true),
        _ => None,
    }
}

struct SessionHost<'a> {
    session_dir: &'a Path,
    campaign: &'a str,
    saves: bool,
    admissions: &'a Option<Admissions>,
    last: bool,
    observed: &'a mut Observed,
    loads: &'a mut Vec<Load>,
    omitted: &'a mut Vec<(Option<i64>, u64)>,
    committed: &'a mut Vec<Committed>,
    facts_refused: bool,
    facts_packing: bool,
    stop: &'a dyn Fn() -> bool,
}

impl Host for SessionHost<'_> {
    fn admit(&mut self, asked: &Asked) -> Admit {
        if let (Some(load), Some(qpc)) = (asked.load, asked.qpc)
            && !self
                .loads
                .iter()
                .any(|seen| seen.campaign == self.campaign && seen.load == load)
        {
            self.loads.push(Load {
                qpc,
                campaign: self.campaign.to_owned(),
                load,
            });
            let listed: Vec<Value> = self
                .loads
                .iter()
                .map(|load| json!({"qpc": load.qpc, "campaign": load.campaign, "load": load.load}))
                .collect();
            let _ = write_json(&self.session_dir.join(LOADS_FILE), &Value::Array(listed));
        }
        let Some(admissions) = self.admissions else {
            return Admit::Write;
        };
        match asked.load {
            Some(load) if admitted(admissions, self.campaign, load) => Admit::Write,
            Some(load)
                if admissions
                    .refused
                    .contains_key(&(self.campaign.to_owned(), load)) =>
            {
                Admit::Skip
            }
            Some(_) if self.last => Admit::Skip,
            None if asked.last || (self.last && asked.hour) => Admit::Skip,
            _ => Admit::Wait,
        }
    }

    fn saves(&mut self) -> bool {
        self.saves
    }

    fn facts_file(&mut self, identity: &Identity) -> Option<FactsFile> {
        if self.facts_refused {
            return None;
        }
        let mut file = fs::File::open(self.session_dir.join(replay::campaign::SESSION_FACTS_FILE)).ok()?;
        let place = replay::campaign::session_facts_place(&mut file, identity).ok().flatten();
        self.facts_refused = place.is_none();
        place.map(|(offset, length)| FactsFile { file, offset, length })
    }

    fn facts_packing(&mut self) -> bool {
        self.facts_packing
    }

    fn hour(&mut self, hour: &Applied<'_>) {
        self.observed.hour(hour);
    }

    fn skipped(&mut self, asked: &Asked, hours: u64) {
        match self
            .omitted
            .iter_mut()
            .find(|(load, _)| *load == asked.load)
        {
            Some((_, total)) => *total += hours,
            None => self.omitted.push((asked.load, hours)),
        }
    }

    fn stopping(&self) -> bool {
        (self.stop)()
    }

    fn committed(&mut self, committed: &Committed) {
        if committed.saved {
            self.observed.unsaved = 0;
            self.observed.unsaved_span = None;
        }
        self.committed.push(*committed);
    }
}

fn admitted(admissions: &Admissions, campaign: &str, load: i64) -> bool {
    admissions
        .loads
        .get(campaign)
        .is_some_and(|loads| loads.contains(&load))
}

#[derive(Default)]
struct Campaign {
    writer: Option<(u32, LiveWriter, Journal)>,
    done: BTreeSet<u32>,
    observed: Observed,
    waiting: Option<Asked>,
    omitted: Vec<(Option<i64>, u64)>,
    committed: Vec<Committed>,
    error: Option<(String, Instant)>,
    saving: bool,
    base: Option<Option<Contents>>,
    capture_mode: Option<CaptureMode>,
    pace: Option<Arc<dyn live::Pace>>,
    cycle_hours: Option<u64>,
    cadence: Option<(Hour, u64)>,
    batch_hours: Option<Hour>,
    defer_compactions: bool,
    parallel_compression: bool,
    game_saved: Option<Hour>,
    wrote: Option<live::Wrote>,
    renamed: bool,
}

enum Named<'a> {
    Live,
    Ended { through: Option<Hour>, observed: Option<&'a Observed> },
    Saved(String),
}

fn report(campaign: &str, outcome: &Compaction) {
    println!("Campaign {campaign}: {outcome}");
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reached {
    Journal,
    Paused,
    Undecided,
}

impl Campaign {
    fn advance(
        &mut self,
        session_dir: &Path,
        replay_dir: &Path,
        campaign: &str,
        loads: &mut Vec<Load>,
        saves: bool,
        ended: bool,
        set_aside: Option<&NamesLock>,
        facts_packing: bool,
        stop: &dyn Fn() -> bool,
        writers: fn() -> Writers,
    ) -> Result<Reached> {
        let campaign_dir = session_dir.join(campaign);
        loop {
            if self.writer.is_none() {
                let captures = Journal::captures(&campaign_dir)
                    .map_err(|error| failure(&campaign_dir, error))?;
                let Some(capture) = captures
                    .into_iter()
                    .find(|capture| !self.done.contains(capture))
                else {
                    return Ok(Reached::Journal);
                };
                self.open(session_dir, replay_dir, campaign, capture, ended, set_aside, writers)?;
            }
            let admissions = session_admissions(session_dir)?;
            let (capture, writer, journal) = self.writer.as_mut().expect("opened");
            let capture = *capture;
            writer.set_finalizing(ended);
            if ended {
                writer.set_batch_hours(720);
                writer.set_cadence(1440, 256 << 20);
            } else {
                if let Some(hours) = self.batch_hours {
                    writer.set_batch_hours(hours);
                }
                if let Some((hours, bytes)) = self.cadence {
                    writer.set_cadence(hours, bytes);
                }
            }
            writer.defer_compactions(ended || self.defer_compactions);
            writer.set_parallel_compression(ended || self.parallel_compression);
            self.capture_mode = writer.capture_mode().or(self.capture_mode);
            let mut host = SessionHost {
                session_dir,
                campaign,
                saves,
                admissions: &admissions,
                last: ended,
                observed: &mut self.observed,
                loads,
                omitted: &mut self.omitted,
                committed: &mut self.committed,
                facts_refused: false,
                facts_packing,
                stop,
            };
            let path = writer.path().to_owned();
            let at = |error| failure(&path, error);
            let progress = if writer.finished() {
                journal.finish().map_err(at)?;
                Progress::Finished
            } else {
                writer.advance(journal, &mut host, stop).map_err(at)?
            };
            self.waiting = None;
            match progress {
                Progress::Finished => {}
                Progress::Paused => return Ok(Reached::Paused),
                Progress::AwaitsFacts => return Ok(Reached::Journal),
                Progress::Undecided(asked) => {
                    self.waiting = Some(asked);
                    return Ok(Reached::Undecided);
                }
                Progress::Waiting => {
                    let later = Journal::captures(&campaign_dir)
                        .map_err(|error| failure(&campaign_dir, error))?
                        .into_iter()
                        .any(|other| other > capture);
                    if !ended && set_aside.is_none() && !later {
                        return Ok(Reached::Journal);
                    }
                    if !later
                        && journal
                            .producing()
                            .map_err(|error| failure(&campaign_dir, error))?
                    {
                        if !ended {
                            return Ok(Reached::Journal);
                        }
                        return Err(failure(
                            &campaign_dir,
                            "its journal is held open, so this ended session's hours wait for it; journal retained",
                        ));
                    }
                    match writer.advance(journal, &mut host, stop).map_err(at)? {
                        Progress::Finished => {}
                        Progress::Paused => return Ok(Reached::Paused),
                        Progress::AwaitsFacts => return Ok(Reached::Journal),
                        Progress::Undecided(asked) => {
                            self.waiting = Some(asked);
                            return Ok(Reached::Undecided);
                        }
                        Progress::Waiting => writer
                            .finish_stopped(
                                journal,
                                &mut host,
                                "the collector ended before finishing this file",
                            )
                            .map_err(at)?,
                    }
                }
            }
            for outcome in writer.compactions() {
                report(campaign, &outcome);
            }
            self.done.insert(capture);
            self.let_go();
        }
    }

    fn let_go(&mut self) {
        if let Some((_, writer, _)) = self.writer.take() {
            self.wrote = writer.into_wrote().or(self.wrote.take());
        }
    }

    fn reported(&mut self, campaign: &str) {
        if let Some((_, writer, _)) = &mut self.writer {
            for outcome in writer.compactions() {
                report(campaign, &outcome);
            }
        }
    }

    fn open(
        &mut self,
        session_dir: &Path,
        replay_dir: &Path,
        campaign: &str,
        capture: u32,
        ended: bool,
        names_lock: Option<&NamesLock>,
        writers: fn() -> Writers,
    ) -> Result<()> {
        let campaign_dir = session_dir.join(campaign);
        let _lock = match names_lock {
            Some(_) => None,
            None => Some(NamesLock::wait(replay_dir).map_err(|error| failure(replay_dir, error))?),
        };
        finish_discard(&campaign_dir, replay_dir, campaign, self.own_place())?;
        self.renamed |= self.wrote().is_some_and(live::Wrote::renamed_by_others);
        let located = recording_of(self.own_place(), replay_dir, campaign)?;
        let path = match &located {
            Some(path) => path.clone(),
            None => {
                publication::create_unsaved_folder(replay_dir)
                    .map_err(|error| failure(replay_dir, error))?;
                publication::unsaved_path(replay_dir, campaign)
            }
        };
        let source = source_of(session_dir)?;
        let writing = read_writing(&campaign_dir)?;
        let kept = match &writing {
            Some(writing) => live::Kept::Through(writing.checkpoint()),
            None => live::Kept::Newest,
        };
        let open = || {
            let mut cycles = live::Cycles::new(live::CODEC);
            if let Some(hours) = self.cycle_hours {
                cycles = cycles.every(hours);
            }
            if let Some(pace) = &self.pace {
                cycles.paced(Arc::clone(pace));
            }
            LiveWriter::open_for_session(&path, &source, capture, writers(), cycles, kept, ended)
        };
        let opened = match open() {
            Err(error)
                if error.kind() == std::io::ErrorKind::InvalidData
                    && is_unsaved_recording(&path)
                    && writing.as_ref().is_some_and(|writing| {
                        writing.checkpoint().is_none()
                            && writing.target.as_deref().is_some_and(|target| same_path(target, replay_dir))
                    })
                    && no_revision(&path)
                    && replay_journal::columnar_journal::segments(&campaign_dir)
                        .is_ok_and(|held| held.first().is_some_and(|(capture, segment, _)| (*capture, *segment) == (0, 0))) =>
            {
                fs::remove_file(&path).map_err(|error| failure(&path, error))?;
                open()
            }
            opened => opened,
        };
        let mut writer = opened.map_err(|error| failure(&path, error))?;
        self.observed.roster_hours = (located.is_none() && self.observed.span.is_none()).then_some(0);
        if let Some((hours, bytes)) = self.cadence {
            writer.set_cadence(hours, bytes);
        } else {
            writer.set_cadence(168, 48 << 20);
        }
        if let Some(hours) = self.batch_hours {
            writer.set_batch_hours(hours);
        }
        if writing.is_none() {
            write_writing(
                &campaign_dir,
                Writing {
                    before: writer.kept(),
                    saved: None,
                    discarding: false,
                    target: Some(replay_dir.to_path_buf()),
                },
            )?;
        }
        note_restarts(session_dir, campaign, &mut writer)?;
        let mut journal = Journal::open(&campaign_dir, capture);
        journal
            .start(writer.segments())
            .map_err(|error| failure(&campaign_dir, error))?;
        self.writer = Some((capture, writer, journal));
        Ok(())
    }

    fn wrote(&mut self) -> Option<&mut live::Wrote> {
        match &mut self.writer {
            Some((_, writer, _)) => Some(writer.wrote()),
            None => self.wrote.as_mut(),
        }
    }

    fn own_place(&mut self) -> Option<PathBuf> {
        self.wrote()?.now()
    }

    fn keep_chosen_name(&mut self, replay_dir: &Path, campaign: &str, settings: &Path) -> Result<()> {
        self.renamed |= self.wrote().is_some_and(live::Wrote::renamed_by_others);
        if self.renamed {
            let folder = fs::canonicalize(replay_dir).map_err(|error| failure(replay_dir, error))?;
            let applied = RecorderSettings::update_at(settings, |settings| settings.choose_name(&folder, campaign, true)).map_err(|error| failure(settings, error))?;
            drop(applied.logged("The recording’s chosen name"));
            self.renamed = false;
        }
        Ok(())
    }

    fn path(&self) -> Option<&Path> {
        self.writer.as_ref().map(|(_, writer, _)| writer.path())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unsaved {
    pub hours: u64,
    pub first_hour: Option<Hour>,
    pub last_hour: Option<Hour>,
    pub bytes: u64,
    pub undecided: bool,
}

pub struct Live {
    writers: fn() -> Writers,
    campaigns: BTreeMap<String, Box<Campaign>>,
    loads: Vec<Load>,
    facts_packing: Option<Arc<AtomicBool>>,
    pace: Option<Arc<dyn live::Pace>>,
    cycle_hours: Option<u64>,
    cadence: Option<(Hour, u64)>,
    batch_hours: Option<Hour>,
    defer_compactions: bool,
    parallel_compression: bool,
}

impl Live {
    pub fn new(writers: fn() -> Writers) -> Self {
        Live {
            writers,
            campaigns: BTreeMap::new(),
            loads: Vec::new(),
            facts_packing: None,
            pace: None,
            cycle_hours: None,
            cadence: None,
            batch_hours: None,
            defer_compactions: false,
            parallel_compression: false,
        }
    }

    pub fn wait_for_facts(&mut self, packing: Arc<AtomicBool>) {
        self.facts_packing = Some(packing);
    }

    pub fn paced(&mut self, pace: Arc<dyn live::Pace>) {
        self.pace = Some(pace);
    }

    pub fn cycle_hours(&mut self, hours: u64) {
        self.cycle_hours = Some(hours);
    }

    pub fn cadence(&mut self, hours: Hour, bytes: u64) {
        self.cadence = Some((hours, bytes));
    }

    pub fn batch_hours(&mut self, hours: Hour) {
        self.batch_hours = Some(hours);
    }

    pub fn defer_compactions(&mut self, defer: bool) {
        self.defer_compactions = defer;
    }

    pub fn parallel_compression(&mut self, enabled: bool) {
        self.parallel_compression = enabled;
    }

    pub fn unread_bytes(&self) -> u64 {
        self.campaigns.values()
            .filter_map(|campaign| campaign.writer.as_ref())
            .filter_map(|(_, _, journal)| journal.unread_bytes().ok())
            .sum()
    }

    pub fn advance(
        &mut self,
        session_dir: &Path,
        replay_dir: &Path,
        saves: &dyn Fn(&str) -> bool,
        naming: Naming<'_>,
        stop: &dyn Fn() -> bool,
    ) -> Result<bool> {
        if self.loads.is_empty() {
            self.loads = session_loads(session_dir);
        }
        let mut grew = false;
        for (name, campaign) in &mut self.campaigns {
            campaign.reported(name);
        }
        for name in journal_campaigns(session_dir)? {
            if stop() {
                break;
            }
            let campaign = self.campaigns.entry(name.clone()).or_default();
            campaign.pace.clone_from(&self.pace);
            campaign.cycle_hours = self.cycle_hours;
            campaign.cadence = self.cadence;
            campaign.batch_hours = self.batch_hours;
            campaign.defer_compactions = self.defer_compactions;
            campaign.parallel_compression = self.parallel_compression;
            if campaign
                .error
                .as_ref()
                .is_some_and(|(_, retry)| Instant::now() < *retry)
            {
                continue;
            }
            let failed = campaign.error.take().map(|(error, _)| error);
            let before = campaign.observed.span.map(|_| campaign.observed.latest);
            let saves = campaign.saving || saves(&name);
            let packing = self.facts_packing.as_ref().is_some_and(|packing| packing.load(Ordering::Acquire));
            let reached = campaign.advance(
                session_dir,
                replay_dir,
                &name,
                &mut self.loads,
                saves,
                false,
                None,
                packing,
                stop,
                self.writers,
            );
            grew |= before != campaign.observed.span.map(|_| campaign.observed.latest);
            match reached {
                Ok(_) => {
                    place_saved(campaign, replay_dir, &name, naming);
                    if !campaign.committed.is_empty() {
                        trim_spool(&session_dir.join(&name), false);
                        campaign.committed.clear();
                    }
                }
                Err(error) => {
                    if failed.as_ref() != Some(&error) {
                        eprintln!(
                            "Campaign {name} is not being written; it is tried again: {error}"
                        );
                    }
                    campaign.let_go();
                    campaign.error = Some((error, Instant::now() + RETRY));
                }
            }
        }
        for (name, campaign) in &mut self.campaigns {
            if campaign.writer.is_none() && campaign.game_saved.is_some() {
                place_saved(campaign, replay_dir, name, naming);
            }
        }
        Ok(grew)
    }

    pub fn recordings(&self) -> BTreeMap<String, PathBuf> {
        self.campaigns
            .iter()
            .filter_map(|(name, campaign)| Some((name.clone(), campaign.path()?.to_path_buf())))
            .collect()
    }

    pub fn game_saved(&mut self, campaign: &str, hour: Hour) {
        self.campaigns.entry(campaign.to_owned()).or_default().game_saved = Some(hour);
    }

    pub fn undecided(&self) -> Vec<Load> {
        let mut waiting: Vec<Load> = self
            .campaigns
            .iter()
            .filter_map(|(name, campaign)| {
                let asked = campaign.waiting?;
                Some(Load {
                    qpc: asked.qpc?,
                    campaign: name.clone(),
                    load: asked.load?,
                })
            })
            .collect();
        waiting.sort_by_key(|load| load.qpc);
        waiting
    }

    pub fn has_more_to_read(&self, campaign: &str) -> bool {
        self.campaigns
            .get(campaign)
            .is_none_or(|held| held.waiting.is_some() || held.error.is_some())
    }

    pub fn unsaved(&self, campaign: &str) -> Option<Unsaved> {
        let held = self.campaigns.get(campaign)?;
        let undecided = held.waiting.is_some();
        if held.observed.unsaved == 0 && !undecided {
            return None;
        }
        Some(Unsaved {
            hours: held.observed.unsaved,
            first_hour: held.observed.unsaved_span.map(|(first, _)| first),
            last_hour: held.observed.unsaved_span.map(|(_, last)| last),
            bytes: waiting_bytes(held.path()),
            undecided,
        })
    }

    pub fn unsaved_campaigns(&self) -> Vec<String> {
        self.campaigns
            .keys()
            .filter(|campaign| self.unsaved(campaign).is_some())
            .cloned()
            .collect()
    }

    pub fn retry(&mut self) {
        for campaign in self.campaigns.values_mut() {
            campaign.error = None;
        }
    }

    pub fn names(&mut self, replay_dir: &Path, naming: Naming<'_>) -> BTreeMap<String, String> {
        let mut names = BTreeMap::new();
        for (name, campaign) in &mut self.campaigns {
            if campaign.waiting.is_some() || campaign.error.is_some() {
                continue;
            }
            if let Some(file) = predicted(campaign, replay_dir, naming) {
                names.insert(name.clone(), file);
            }
        }
        names
    }

    pub fn save(
        &mut self,
        session_dir: &Path,
        replay_dir: &Path,
        campaign: &str,
        naming: Naming<'_>,
    ) -> Result<Option<PathBuf>> {
        let lock = NamesLock::wait(replay_dir).map_err(|error| failure(replay_dir, error))?;
        let held = self.campaigns.entry(campaign.to_owned()).or_default();
        finish_discard(&session_dir.join(campaign), replay_dir, campaign, held.own_place())?;
        if let Some((error, _)) = &held.error {
            return Err(format!(
                "{error}; its hours are not written yet, so nothing was saved"
            ));
        }
        if held.writer.is_some() {
            let waits = |why: &str| Err(failure(&session_dir.join(campaign), why));
            match held.advance(
                session_dir,
                replay_dir,
                campaign,
                &mut self.loads,
                true,
                false,
                Some(&lock),
                false,
                &|| false,
                self.writers,
            )? {
                Reached::Undecided => {
                    return waits(
                        "a load of it is not decided; it can be saved once recording stops",
                    );
                }
                Reached::Paused => {
                    return waits("its hours are still being written; save it again");
                }
                Reached::Journal if held.writer.is_some() => {
                    held.saving = true;
                    return waits(
                        "the game still holds its last hours; it is saved when recording stops",
                    );
                }
                Reached::Journal => {}
            }
        }
        let saved = match recording_of(held.own_place(), replay_dir, campaign)? {
            Some(path) => Some(save_located(replay_dir, campaign, &path, naming, &Named::Live)?),
            None => None,
        };
        if let Some((path, _)) = &saved {
            if let Some(wrote) = held.wrote() {
                wrote.moved(path);
            }
            note_saved(&session_dir.join(campaign), path)?;
        } else if held.observed.unsaved != 0 {
            return Err(failure(replay_dir, format!("no recording of campaign {campaign}; nothing saved")));
        }
        held.observed.unsaved = 0;
        held.observed.unsaved_span = None;
        Ok(saved.map(report_saved))
    }

    pub fn forget_save(&mut self, campaign: &str) {
        if let Some(held) = self.campaigns.get_mut(campaign) {
            held.saving = false;
        }
    }

    pub fn discard(
        &mut self,
        session_dir: &Path,
        replay_dir: &Path,
        campaign: &str,
        dropped: Discarded,
    ) -> Result<bool> {
        let held = self.campaigns.entry(campaign.to_owned()).or_default();
        held.let_go();
        let campaign_dir = session_dir.join(campaign);
        if producing(&campaign_dir)? {
            return Err(failure(
                &campaign_dir,
                "the game still holds it; discard it once recording stops",
            ));
        }
        **held = Campaign { wrote: held.wrote.take(), ..Campaign::default() };
        let _lock = NamesLock::wait(replay_dir).map_err(|error| failure(replay_dir, error))?;
        let own = held.own_place();
        let wrote = own.is_some();
        note_discard_locked(&campaign_dir, replay_dir, campaign, dropped, own.clone())?;
        finish_discard(&campaign_dir, replay_dir, campaign, own)?;
        if dropped == Discarded::Unsaved && let Some(own) = held.own_place() {
            cut(&own, campaign, Keep::Saved)?;
        }
        self.campaigns.remove(campaign);
        Ok(wrote)
    }
}

fn producing(campaign_dir: &Path) -> Result<bool> {
    let newest = Journal::captures(campaign_dir)
        .map_err(|error| failure(campaign_dir, error))?
        .into_iter()
        .next_back();
    match newest {
        Some(capture) => Journal::open(campaign_dir, capture)
            .producing()
            .map_err(|error| failure(campaign_dir, error)),
        None => Ok(false),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discarded {
    Unsaved,
    Session,
}

fn waiting_bytes(path: Option<&Path>) -> u64 {
    let Some(path) = path else {
        return 0;
    };
    let Ok(newest) = file::newest(path) else {
        return 0;
    };
    newest.revision.length - newest.saved.map_or(0, |saved| saved.length)
}

fn live_contents(held: &mut Campaign, through: Option<Hour>) -> Option<Contents> {
    let existing = held.own_place();
    let (_, writer, _) = held.writer.as_ref()?;
    let base = held.base.get_or_insert_with(|| {
        let recorded = Recorded::open_newest(existing.as_deref()?).ok()?;
        Contents::for_prediction(&recorded).ok()
    });
    let added = match (held.observed.span, held.observed.latest) {
        (Some(span), Some((branch, hour))) => {
            if held.observed.roster_lost && !held.observed.multiplayer {
                return None;
            }
            let mode = held.capture_mode?;
            let store = writer.store();
            let frame = |at: Hour| {
                recording::columns::stored_frame(
                    recording_name::name_tables().iter().map(|&table| (table, store.view(table.index()))),
                    (branch, at),
                    mode,
                    FormatVersion::CURRENT.version(),
                )
            };
            let saved_at = through.map_or(hour, |through| through.min(hour));
            let frame = frame(saved_at).or_else(|_| frame(hour)).ok()?;
            Some(Contents::recording(span, held.observed.multiplayer, &frame))
        }
        _ => None,
    };
    let contents = match (base.clone(), added) {
        (Some(base), Some(added)) => base.then(added),
        (base, added) => base.or(added)?,
    };
    Some(match through {
        Some(through) => contents.through(through),
        None => contents,
    })
}

fn predicted(
    held: &mut Campaign,
    replay_dir: &Path,
    naming: Naming<'_>,
) -> Option<String> {
    let writing = held.writer.as_ref()?.1.path();
    if !is_unsaved_recording(writing) {
        return writing.file_stem()?.to_str().map(str::to_owned);
    }
    let contents = live_contents(held, None)?;
    let predicted = contents.predicted(naming.localisation)?;
    if let Some(report) = naming.report {
        report(predicted.by_tag.as_deref());
    }
    let path = recording_files::unique_path(replay_dir, &predicted.temporary_stem(), None).ok()?;
    path.file_stem()?.to_str().map(str::to_owned)
}

fn name_of(
    contents: &Contents,
    replay_dir: &Path,
    campaign: &str,
    existing: Option<PathBuf>,
    naming: Naming<'_>,
) -> Option<String> {
    let predicted = contents.predicted(naming.localisation)?;
    if let Some(report) = naming.report {
        report(predicted.by_tag.as_deref());
    }
    let stem = predicted.stem();
    let folder = fs::canonicalize(replay_dir).ok()?;
    let settings = RecorderSettings::load_from(naming.settings).ok()?;
    let saved = existing.filter(|path| !is_unsaved_recording(path));
    let temporary = |path: &Path| {
        path.file_stem()
            .and_then(|current| current.to_str())
            .is_some_and(|current| recording_files::stem_is(current, &predicted.temporary_stem()))
    };
    let path = match saved {
        Some(saved)
            if !temporary(&saved)
                || super::keeps_name(&saved, &stem, &settings, &folder, campaign.as_bytes()) =>
        {
            saved
        }
        saved => recording_files::unique_path(replay_dir, &stem, saved.as_deref()).ok()?,
    };
    path.file_stem()?.to_str().map(str::to_owned)
}

pub fn waiting_name(replay_dir: &Path, campaign: &str, naming: Naming<'_>) -> Option<String> {
    let path = locate(replay_dir, campaign).ok()??;
    let newest = Recorded::open_newest(&path).ok()?;
    let contents = Contents::for_prediction(&newest).ok()?;
    name_of(&contents, replay_dir, campaign, Some(path), naming)
}

fn save_reached(held: &Campaign) -> Option<Hour> {
    let saved = held.game_saved?;
    let latest = held.observed.latest.map(|(_, hour)| hour);
    let finished = held.writer.as_ref().is_none_or(|(_, writer, _)| writer.finished());
    (finished || latest.is_some_and(|latest| latest >= saved)).then_some(saved)
}

fn saved_stem(held: &mut Campaign, naming: Naming<'_>) -> Option<String> {
    let through = save_reached(held)?;
    let contents = live_contents(held, Some(through))?;
    let name = contents.predicted(naming.localisation)?;
    if let Some(report) = naming.report {
        report(name.by_tag.as_deref());
    }
    Some(name.stem())
}

fn place_saved(held: &mut Campaign, replay_dir: &Path, campaign: &str, naming: Naming<'_>) {
    if (save_reached(held).is_some() || !held.committed.is_empty())
        && let Err(error) = held.keep_chosen_name(replay_dir, campaign, naming.settings)
    {
        eprintln!("Campaign {campaign} has a new name that could not be kept yet: {error}");
        return;
    }
    if held.writer.is_none() {
        let Some(hour) = save_reached(held).filter(|_| held.observed.span.is_some()) else { return };
        held.game_saved = None;
        let placed = NamesLock::wait(replay_dir)
            .map_err(|error| failure(replay_dir, error))
            .and_then(|_lock| {
                let path = match held.wrote() {
                    Some(wrote) => wrote.now(),
                    None => locate(replay_dir, campaign)?,
                };
                let Some(path) = path.filter(|path| !is_unsaved_recording(path)) else { return Ok(None) };
                let named = Named::Ended { through: Some(hour), observed: Some(&held.observed) };
                place(replay_dir, campaign, &path, naming, &named).map(Some)
            });
        match placed {
            Ok(Some((path, unrenamed))) => {
                println!("Campaign {campaign}: the recording is now {}", path.display());
                if let Some(wrote) = held.wrote() {
                    wrote.moved(&path);
                }
                if let Some(unrenamed) = unrenamed {
                    eprintln!("{unrenamed}");
                }
            }
            Ok(None) => {}
            Err(error) => eprintln!("Campaign {campaign} keeps its name until the next game save: {error}"),
        }
        return;
    }
    let saved = saved_stem(held, naming);
    let Some((_, writer, _)) = &mut held.writer else {
        return;
    };
    let unsaved = is_unsaved_recording(writer.path());
    if unsaved && writer.saved().is_none() {
        return;
    }
    let named = match saved {
        Some(stem) => Named::Saved(stem),
        None if unsaved => Named::Live,
        None => return,
    };
    let renaming = matches!(named, Named::Saved(_));
    let placed = NamesLock::wait(replay_dir)
        .map_err(|error| failure(replay_dir, error))
        .and_then(|_lock| {
            let path = writer.wrote().now().ok_or("where its file is now is not known")?;
            place(replay_dir, campaign, &path, naming, &named)
        });
    match placed {
        Ok((path, unrenamed)) => {
            if path != writer.path() {
                println!("Campaign {campaign}: the recording is now {}", path.display());
            }
            writer.wrote().moved(&path);
            if let Some(unrenamed) = unrenamed {
                eprintln!("{unrenamed}");
            }
        }
        Err(error) => eprintln!("Campaign {campaign} keeps its place until its next save: {error}"),
    }
    if renaming {
        held.game_saved = None;
    }
}

fn place(
    replay_dir: &Path,
    campaign: &str,
    path: &Path,
    naming: Naming<'_>,
    named: &Named<'_>,
) -> Result<(PathBuf, Option<String>)> {
    let unsaved = is_unsaved_recording(path);
    let current = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_owned();
    let name = |path: &Path| -> Result<recording_name::RecordingName> {
        let recorded = Recorded::open_path_immediate(path, Threads::Global).map_err(|error| failure(path, error))?;
        let observed = match named {
            Named::Ended { observed: Some(observed), .. } => observed.complete_roster(&recorded),
            _ => None,
        };
        let multiplayer = match observed {
            Some(multiplayer) => multiplayer,
            None => super::roster(&recorded, path)?,
        };
        match named {
            Named::Ended { through: Some(hour), .. } => Contents::of(&recorded, multiplayer)
                .map(|contents| contents.through(*hour).name(naming.localisation))
                .map_err(|error| failure(path, error)),
            _ => super::recording_name(&recorded, naming, multiplayer),
        }
    };
    let stem = match named {
        Named::Saved(stem) => stem.clone(),
        Named::Ended { through: Some(_), .. } => name(path)?.stem(),
        Named::Live if unsaved => name(path)?.temporary_stem(),
        Named::Live => return Ok((path.to_owned(), None)),
        Named::Ended { through: None, .. } => {
            let name = name(path)?;
            if !unsaved && !recording_files::stem_is(&current, &name.temporary_stem()) {
                return Ok((path.to_owned(), None));
            }
            name.stem()
        }
    };
    let folder = fs::canonicalize(replay_dir).map_err(|error| failure(replay_dir, error))?;
    let settings = RecorderSettings::load_from(naming.settings)
        .map_err(|error| failure(naming.settings, error))?;
    if unsaved {
        if settings.name_chosen(&folder, campaign.as_bytes()) {
            drop(
                RecorderSettings::update_at(naming.settings, |settings| settings.choose_name(&folder, campaign, false))
                    .map_err(|error| failure(naming.settings, error))?
                    .logged("The recording’s chosen name"),
            );
        }
        let placed = recording_files::place_new(path, replay_dir, &stem)
            .map_err(|error| failure(path, error))?;
        return Ok((placed, None));
    }
    if super::keeps_name(path, &stem, &settings, &folder, campaign.as_bytes()) {
        return Ok((path.to_owned(), None));
    }
    Ok(match recording_files::rename(path, &stem) {
        Ok(renamed) => (renamed, None),
        Err(error) => (
            path.to_owned(),
            Some(format!(
                "{}: not renamed to {stem} ({error}); the next game save tries again",
                path.display()
            )),
        ),
    })
}

fn save_locked(
    replay_dir: &Path,
    campaign: &str,
    naming: Naming<'_>,
    named: &Named<'_>,
) -> Result<Option<(PathBuf, Option<String>)>> {
    let Some(path) = locate(replay_dir, campaign)? else {
        return Ok(None);
    };
    save_located(replay_dir, campaign, &path, naming, named).map(Some)
}

fn save_located(
    replay_dir: &Path,
    campaign: &str,
    path: &Path,
    naming: Naming<'_>,
    named: &Named<'_>,
) -> Result<(PathBuf, Option<String>)> {
    live::save_recording(path, campaign.as_bytes())
        .map_err(|error| failure(path, format!("{error}; nothing saved")))?;
    place(replay_dir, campaign, path, naming, named)
}

fn report_saved((path, unrenamed): (PathBuf, Option<String>)) -> PathBuf {
    if let Some(unrenamed) = unrenamed {
        println!("{unrenamed}");
    }
    path
}

pub fn save_waiting(
    replay_dir: &Path,
    campaign: &str,
    naming: Naming<'_>,
) -> Result<Option<PathBuf>> {
    let _lock = NamesLock::wait(replay_dir).map_err(|error| failure(replay_dir, error))?;
    Ok(save_locked(replay_dir, campaign, naming, &Named::Ended { through: None, observed: None })?.map(report_saved))
}

pub fn save_recovered(
    session: &Path,
    session_id: u64,
    replay_dir: &Path,
    campaign: &str,
) -> Result<PathBuf> {
    let _lock = NamesLock::wait(replay_dir).map_err(|error| failure(replay_dir, error))?;
    let path = locate(replay_dir, campaign)?
        .ok_or_else(|| failure(replay_dir, format!("no recording of campaign {campaign}")))?;
    let recording = Recorded::open_as(&path, Which::IntactNewest).map_err(|error| failure(&path, error))?;
    let source = source_of(session)?;
    if recording.cursors.last().is_none_or(|cursor| {
        !cursor.finished || cursor.source != source || cursor.session != session_id
    }) {
        return Err(failure(&path, "the latest hours do not belong to this finished session"));
    }
    if !recording.unsaved() && !is_unsaved_recording(&path) {
        return Ok(path);
    }
    drop(recording);
    let naming = Naming {
        localisation: None,
        settings: &RecorderSettings::path(),
        report: None,
    };
    save_located(replay_dir, campaign, &path, naming, &Named::Ended { through: None, observed: None }).map(report_saved)
}

pub fn discard_waiting(replay_dir: &Path, campaign: &str) -> Result<()> {
    let _lock = NamesLock::wait(replay_dir).map_err(|error| failure(replay_dir, error))?;
    let Some(path) =
        locate(replay_dir, campaign).map_err(|error| format!("{error}; nothing discarded"))?
    else {
        return Ok(());
    };
    cut(&path, campaign, Keep::Saved)
}

#[derive(Clone, Copy)]
enum Keep<'a> {
    Saved,
    Session(Option<Revision>, &'a str),
}

fn cut(path: &Path, campaign: &str, keep: Keep<'_>) -> Result<()> {
    let changed = || std::io::Error::other("the recording changed; nothing discarded");
    if !matches!(keep, Keep::Session(Some(_), _)) && is_unsaved_recording(path) && no_revision(path) {
        return publication::discard_recording(path, || no_revision(path).then_some(()).ok_or_else(changed))
            .map_err(|error| failure(path, error));
    }
    let newest = file::intact_newest(path).map_err(|error| failure(path, error))?;
    if newest.campaign.as_ref().is_some_and(|held| !held.eq_ignore_ascii_case(campaign.as_bytes())) {
        return Err(failure(
            path,
            "the recording belongs to a different campaign; nothing discarded",
        ));
    }
    let kept = match keep {
        Keep::Saved => newest.saved,
        Keep::Session(checkpoint, _) => checkpoint,
    };
    match kept {
        None => publication::discard_recording(path, || {
            let held = file::intact_newest(path)?;
            if held.revision != newest.revision {
                return Err(changed());
            }
            if let Keep::Session(_, source) = keep {
                let recording = Recorded::open_newest(path)?;
                if recording.cursors.is_empty() || recording.cursors.iter().any(|cursor| cursor.source != source) {
                    return Err(std::io::Error::other("the recording does not belong to this session; nothing discarded"));
                }
            }
            Ok(())
        }).map_err(|error| failure(path, error)),
        Some(kept) => {
            let source = match keep {
                Keep::Saved => None,
                Keep::Session(_, source) => Some(source),
            };
            live::discard_tail(path, newest.revision, kept, source).map_err(|error| failure(path, error))
        }
    }
}

pub fn note_discard(session_dir: &Path, replay_dir: &Path, campaign: &str) -> Result<()> {
    let _lock = NamesLock::wait(replay_dir).map_err(|error| failure(replay_dir, error))?;
    note_discard_locked(&session_dir.join(campaign), replay_dir, campaign, Discarded::Session, None)
}

fn note_discard_locked(
    campaign_dir: &Path,
    replay_dir: &Path,
    campaign: &str,
    dropped: Discarded,
    own: Option<PathBuf>,
) -> Result<()> {
    let newest = || -> Result<Option<file::Newest>> {
        recording_of(own.clone(), replay_dir, campaign)?
            .map(|path| file::intact_newest(&path).map_err(|error| failure(&path, error)))
            .transpose()
    };
    let writing = match read_writing(campaign_dir)? {
        Some(writing) => writing,
        None if campaign_dir.is_dir() => Writing {
            before: newest()?.map(|newest| newest.revision),
            saved: None,
            discarding: false,
            target: Some(replay_dir.to_path_buf()),
        },
        None => return Ok(()),
    };
    let saved = match dropped {
        Discarded::Session => writing.saved,
        Discarded::Unsaved => latest(writing.saved, newest()?.and_then(|newest| newest.saved)),
    };
    write_writing(
        campaign_dir,
        Writing {
            saved,
            discarding: true,
            ..writing
        },
    )
}

fn latest(one: Option<Revision>, other: Option<Revision>) -> Option<Revision> {
    [one, other].into_iter().flatten().max_by_key(|revision| revision.number)
}

pub fn noted_discards(session_dir: &Path) -> Result<Vec<String>> {
    let mut campaigns = Vec::new();
    for entry in fs::read_dir(session_dir).map_err(|error| failure(session_dir, error))? {
        let entry = entry.map_err(|error| failure(session_dir, error))?;
        if entry.path().join(WRITING_FILE).is_file()
            && let Some(campaign) = entry.file_name().to_str()
            && read_writing(&entry.path())?.is_some_and(|writing| writing.discarding)
        {
            campaigns.push(campaign.to_owned());
        }
    }
    campaigns.sort();
    Ok(campaigns)
}

fn note_saved(campaign_dir: &Path, path: &Path) -> Result<()> {
    let Some(writing) = read_writing(campaign_dir)? else {
        return Ok(());
    };
    let saved = file::intact_newest(path).map_err(|error| failure(path, error))?.revision;
    write_writing(
        campaign_dir,
        Writing {
            saved: latest(writing.saved, Some(saved)),
            ..writing
        },
    )
}

fn finish_discard(campaign_dir: &Path, replay_dir: &Path, campaign: &str, own: Option<PathBuf>) -> Result<()> {
    let Some(writing) = read_writing(campaign_dir)?.filter(|writing| writing.discarding) else {
        return Ok(());
    };
    let session_dir = campaign_dir.parent().ok_or_else(|| failure(campaign_dir, "no session folder"))?;
    let target = writing.discard_target(session_dir)?;
    if !same_path(&target, replay_dir) {
        return Err(failure(replay_dir, format!("the discard belongs to {}; journal retained", target.display())));
    }
    let checkpoint = writing.checkpoint();
    let located = recording_of(own, replay_dir, campaign)?;
    if let Some(path) = &located {
        cut(path, campaign, Keep::Session(checkpoint, &source_of(session_dir)?))?;
    } else if checkpoint.is_some() {
        return Err(failure(replay_dir, format!("no recording of campaign {campaign}; journal retained")));
    }
    if producing(campaign_dir)? {
        return Ok(());
    }
    let gone = |path: &Path| match publication::posix_delete(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failure(path, error)),
        _ => Ok(()),
    };
    gone(&campaign_dir.join(STATE_FILE))?;
    for (_, _, path) in replay_journal::columnar_journal::segments(campaign_dir)
        .map_err(|error| failure(campaign_dir, error))?
    {
        gone(&path)?;
    }
    for path in super::spool_segments(campaign_dir)? {
        gone(&path)?;
    }
    gone(&campaign_dir.join(WRITING_FILE))?;
    if checkpoint != writing.before && let Some(path) = located {
        let _ = attach_facts(session_dir, &path);
    }
    Ok(())
}

pub fn reconcile_session(session_dir: &Path, replay_dir: &Path) -> Result<()> {
    let _lock = NamesLock::wait(replay_dir).map_err(|error| failure(replay_dir, error))?;
    for entry in fs::read_dir(session_dir).map_err(|error| failure(session_dir, error))? {
        let entry = entry.map_err(|error| failure(session_dir, error))?;
        if entry.path().join(WRITING_FILE).is_file()
            && let Some(campaign) = entry.file_name().to_str()
        {
            finish_discard(&entry.path(), replay_dir, campaign, None)?;
        }
    }
    Ok(())
}

pub fn unsaved(replay_dir: &Path, campaign: &str) -> Result<Option<Unsaved>> {
    let Some(path) = locate(replay_dir, campaign)? else {
        return Ok(None);
    };
    let newest = Recorded::open_as(&path, Which::IntactNewest).map_err(|error| failure(&path, error))?;
    if !newest.unsaved() {
        return Ok(None);
    }
    let saved: BTreeMap<u32, Hour> = match newest.saved_revision() {
        None => BTreeMap::new(),
        Some(_) => Recorded::open_path_immediate(&path, Threads::Global)
            .map_err(|error| failure(&path, error))?
            .index
            .iter()
            .map(|span| (span.run.0, span.last_hour))
            .collect(),
    };
    let mut summary = Unsaved {
        bytes: newest.revision().length - newest.saved_revision().map_or(0, |saved| saved.length),
        ..Unsaved::default()
    };
    let mut span = None;
    for held in &newest.index {
        let first = saved.get(&held.run.0).map_or(held.first_hour, |&last| held.first_hour.max(last + 1));
        if first > held.last_hour {
            continue;
        }
        summary.hours += (held.last_hour - first + 1) as u64;
        widen(&mut span, first);
        widen(&mut span, held.last_hour);
    }
    summary.first_hour = span.map(|(first, _)| first);
    summary.last_hour = span.map(|(_, last)| last);
    Ok(Some(summary))
}

pub fn unsaved_bytes(session_dir: &Path, replay_dir: &Path, campaign: &str) -> Option<u64> {
    let mut bytes = 0;
    for (_, _, path) in replay_journal::columnar_journal::segments(&session_dir.join(campaign)).ok()? {
        bytes += fs::metadata(&path).ok()?.len();
    }
    if let Some(path) = locate(replay_dir, campaign).ok()? {
        let newest = file::newest(&path).ok()?;
        bytes += newest.revision.length - newest.saved.map_or(0, |saved| saved.length);
    }
    Some(bytes)
}

#[derive(Debug, Default)]
pub(super) struct Ended {
    pub recording: Option<PathBuf>,
    pub saved: bool,
    pub unrenamed: Option<String>,
    pub omitted: Vec<(Option<i64>, u64)>,
    pub hours: u64,
}

pub(super) fn end_campaign(
    live: &mut Live,
    session_dir: &Path,
    replay_dir: &Path,
    campaign: &str,
    save: bool,
    naming: Naming<'_>,
    progress: &dyn Fn() -> std::io::Result<()>,
    after: &dyn Fn(Option<&Path>) -> Result<Option<PathBuf>>,
) -> Result<Ended> {
    let campaign_dir = session_dir.join(campaign);
    let mut held = live.campaigns.remove(campaign).unwrap_or_default();
    held.error = None;
    let save = save || held.saving;
    let before = held.committed.len();
    let stop = || progress().is_err();
    let pack = Packing::phase(Phase::Pack);
    let reached = held.advance(
        session_dir,
        replay_dir,
        campaign,
        &mut live.loads,
        save,
        true,
        None,
        false,
        &stop,
        live.writers,
    );
    drop(pack);
    held.reported(campaign);
    progress().map_err(|error| failure(&campaign_dir, error))?;
    match reached? {
        Reached::Journal => {}
        Reached::Paused => {
            return Err(failure(
                &campaign_dir,
                "the save was interrupted; journal retained",
            ));
        }
        Reached::Undecided => {
            return Err(failure(
                &campaign_dir,
                "a load of it was never decided; journal retained",
            ));
        }
    }
    let hours = held.committed[before.min(held.committed.len())..]
        .iter()
        .map(|committed| committed.hours)
        .sum();
    let omitted = std::mem::take(&mut held.omitted);
    let observed = std::mem::take(&mut held.observed);
    let named = Named::Ended { through: held.game_saved, observed: Some(&observed) };
    held.let_go();
    held.base = None;
    let _write = Packing::phase(Phase::Write);
    let _lock = NamesLock::wait(replay_dir).map_err(|error| failure(replay_dir, error))?;
    held.keep_chosen_name(replay_dir, campaign, naming.settings)?;
    let writing = read_writing(&campaign_dir)?;
    let located = recording_of(held.own_place(), replay_dir, campaign)?;
    drop(held);
    let created = after(located.as_deref())?;
    let mut ended = Ended {
        omitted,
        hours,
        ..Ended::default()
    };
    if let Some(path) = created.as_ref().or(located.as_ref()) {
        let revision = |path: &Path| {
            file::intact_newest(path)
                .map(|newest| (newest.revision, newest.saved == Some(newest.revision)))
                .map_err(|error| failure(path, error))
        };
        let (written, _) = revision(path)?;
        let wrote =
            created.is_some() || writing.is_some_and(|writing| writing.before != Some(written));
        if wrote {
            attach_facts(session_dir, path)?;
        }
        let path = if save {
            let (path, unrenamed) = save_located(replay_dir, campaign, path, naming, &named)?;
            ended.unrenamed = unrenamed;
            path
        } else {
            path.clone()
        };
        let (left, saved) = revision(&path)?;
        if wrote || left != written {
            ended.saved = saved;
            ended.recording = Some(path);
        }
    }
    trim_spool(&campaign_dir, true);
    for name in [STATE_FILE, WRITING_FILE] {
        let _ = fs::remove_file(campaign_dir.join(name));
    }
    Ok(ended)
}

pub(super) fn attach_facts(session_dir: &Path, path: &Path) -> Result<bool> {
    let facts = session_dir.join(replay::campaign::SESSION_FACTS_FILE);
    let bytes = match fs::read(&facts) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(failure(&facts, format!("{error}; the game facts are kept"))),
    };
    replay_live::attach_facts(path, &bytes).map_err(|error| failure(path, error))
}

fn no_revision(path: &Path) -> bool {
    file::holds_no_revision(path)
}
