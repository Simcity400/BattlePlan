use super::*;
use replay_frame::{branches::{BranchReason, Parentage}, frame::{Frame, Metrics, TableUpdate, TableView}};
use crate::campaign::fixtures;
use replay_journal::columnar_journal::Journal;
use replay_data::{identity::{CaptureMode, SampleBoundary, Verification}, rows::{CampaignRow, ClockRow, TableId, TableRows}};
use replay_capture_spool::spool::Record as Spooled;
use std::collections::{BTreeMap, BTreeSet};

const CAMPAIGN: &[u8; 36] = b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a6";
const SESSION: u64 = 7;
const SOURCE: &str = "session-a";

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("hoi4-live-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn open(&self, capture: u32) -> LiveWriter {
        LiveWriter::open_with(&self.recording(), SOURCE, capture, recorder_derive::writers()).unwrap()
    }

    fn recording(&self) -> PathBuf {
        self.0.join("recording.battleplan")
    }

    fn journal(&self) -> PathBuf {
        self.0.join(SOURCE)
    }

    fn segments(&self) -> Vec<(u32, u32)> {
        replay_journal::columnar_journal::segments(&self.journal())
            .unwrap()
            .into_iter()
            .map(|(capture, segment, _)| (capture, segment))
            .collect()
    }

    fn write(&self, capture: u32, host: &mut Deciding) -> (LiveWriter, Journal, Progress) {
        self.write_until(capture, host, &|| false)
    }

    fn write_until(
        &self,
        capture: u32,
        host: &mut Deciding,
        stop: &dyn Fn() -> bool,
    ) -> (LiveWriter, Journal, Progress) {
        let mut writer = self.open(capture);
        let mut journal = Journal::open(&self.journal(), capture);
        journal.start(writer.segments()).unwrap();
        let progress = writer.advance(&mut journal, host, stop).unwrap();
        (writer, journal, progress)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn session() -> Spooled {
    Spooled::SessionStart(SessionStart {
        id: SESSION,
        process_id: 2,
        process_start_time: 13,
        qpc_frequency: 100,
        sample_boundary: SampleBoundary::EndOfHour,
        capture_mode: CaptureMode::Full,
        identity: Identity {
            game_version: "synthetic".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash: [2; 32],
            dlc: vec![],
            mods: vec![],
            coverage_policy: 1,
            language: "english".into(),
            recorder_version: "test".into(),
            collector_hash: [3; 32],
            verification: Verification::Unchecked,
        },
    })
}

fn branch(id: BranchId, first_hour: Hour) -> Spooled {
    Spooled::BranchStart(BranchStart {
        id,
        session: SESSION,
        loaded_hour: Some(first_hour - 1),
        first_hour,
        parent: Parentage::Unknown,
        reason: match id {
            1 => BranchReason::SessionStart,
            _ => BranchReason::LoadSignal,
        },
    })
}

fn frame(branch: BranchId, hour: Hour, load: i64) -> Frame {
    Frame {
        branch,
        hour,
        keyframe: true,
        metrics: Metrics::default(),
        tables: std::array::from_fn(|index| {
            let rows = match TableId::ALL[index] {
                TableId::Clock => TableRows::Clock(vec![ClockRow {
                    hour,
                    play_session_started_at: load,
                    ..Default::default()
                }]),
                TableId::Campaign => TableRows::Campaign(vec![CampaignRow {
                    id: CAMPAIGN.to_vec(),
                }]),
                table => TableRows::empty(table),
            };
            match replay_frame::frame::current_absence(rows.table()) {
                Some(TableView::NotRecorded { mode }) => TableUpdate::NotRecorded { mode },
                Some(TableView::Unavailable { reason }) => TableUpdate::Unavailable { reason },
                None => TableUpdate::Snapshot(rows),
                _ => unreachable!("absence is an omission or a named refusal"),
            }
        }),
    }
}

fn hours(branch: BranchId, hours: std::ops::RangeInclusive<Hour>, load: i64) -> Vec<Spooled> {
    hours
        .flat_map(|hour| {
            [
                Spooled::Control(ControlRecord::ClockWitness {
                    session: SESSION,
                    qpc: 1_000 + hour as u64,
                    hour,
                    load_signal: Some(load),
                }),
                Spooled::Frame(frame(branch, hour, load)),
            ]
        })
        .collect()
}

fn detach(last_hour: Hour) -> Spooled {
    Spooled::Control(ControlRecord::Detach {
        session: SESSION,
        last_hour: Some(last_hour),
    })
}

#[derive(Default)]
struct Deciding {
    all: bool,
    admitted: BTreeSet<i64>,
    refused: BTreeSet<i64>,
    saves: bool,
    asked: Vec<Asked>,
    skipped: Vec<(Option<i64>, u64)>,
    committed: Vec<Committed>,
    hours: u64,
    facts: Option<Vec<u8>>,
    facts_file: Option<PathBuf>,
    facts_after: Option<Hour>,
    packing: u32,
    last: Option<Hour>,
}

impl Deciding {
    fn offers(&self) -> bool {
        self.packing == 0 && self.facts_after.is_none_or(|after| self.last.is_some_and(|last| last >= after))
    }

    fn pack(&mut self) {
        self.packing = self.packing.saturating_sub(1);
    }

    fn everything(saves: bool) -> Self {
        Self {
            all: true,
            saves,
            ..Self::default()
        }
    }
}

impl Host for Deciding {
    fn admit(&mut self, asked: &Asked) -> Admit {
        self.asked.push(*asked);
        match asked.load {
            _ if self.all => Admit::Write,
            Some(load) if self.admitted.contains(&load) => Admit::Write,
            Some(load) if self.refused.contains(&load) => Admit::Skip,
            _ => Admit::Wait,
        }
    }

    fn saves(&mut self) -> bool {
        self.saves
    }

    fn facts(&mut self, _: &Identity) -> Option<Vec<u8>> {
        let offered = self.offers().then(|| self.facts.clone()).flatten();
        self.pack();
        offered
    }

    fn facts_packing(&mut self) -> bool {
        self.pack();
        self.packing > 0
    }

    fn facts_file(&mut self, identity: &Identity) -> Option<FactsFile> {
        if !self.offers() {
            return None;
        }
        let mut file = File::open(self.facts_file.as_ref()?).ok()?;
        let (offset, length) = crate::campaign::session_facts_place(&mut file, identity).unwrap()?;
        Some(FactsFile { file, offset, length })
    }

    fn hour(&mut self, applied: &Applied<'_>) {
        self.hours += 1;
        self.last = Some(applied.hour);
    }

    fn skipped(&mut self, asked: &Asked, hours: u64) {
        self.skipped.push((asked.load, hours));
    }

    fn committed(&mut self, committed: &Committed) {
        self.committed.push(*committed);
    }
}

struct Kept<'a> {
    journal: &'a mut Journal,
    fail_at: u32,
    retired: u32,
}

impl Source for Kept<'_> {
    fn start(&mut self, segment: u32) -> io::Result<()> {
        self.journal.start(segment)
    }

    fn record(&mut self) -> io::Result<Option<Record<'_>>> {
        self.journal.record()
    }

    fn advance(&mut self) {
        self.journal.advance();
    }

    fn retire(&mut self, keep: u32) -> io::Result<()> {
        self.retired += 1;
        if self.retired == self.fail_at {
            return Err(io::Error::other("killed before the journal was let go of"));
        }
        self.journal.retire(keep)
    }

    fn finish(&mut self) -> io::Result<()> {
        self.journal.finish()
    }

    fn producing(&mut self) -> io::Result<bool> {
        self.journal.producing()
    }
}

struct Written {
    records: Records,
    runs: Vec<(BranchId, Hour, Hour)>,
}

fn newest(path: &Path) -> Written {
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(File::open(path).unwrap());
    let file = RecordingFile::open(read).unwrap();
    let (records, entries) = read_records(&file).unwrap();
    let runs = entries
        .iter()
        .map(|entry| {
            let held = file.runs().iter().find(|held| held.run == entry.run).expect("a recorded run is in the file");
            (entry.branch, held.first, held.through)
        })
        .collect();
    Written { records, runs }
}

fn recorded(written: &Written) -> u64 {
    written.runs.iter().map(|&(_, first, through)| (through - first + 1) as u64).sum()
}

fn recorded_hours(written: &Written, branch: BranchId) -> Vec<Hour> {
    written.runs.iter().filter(|run| run.0 == branch).flat_map(|&(_, first, through)| first..=through).collect()
}

fn witnessed(records: &Records) -> Vec<Hour> {
    records
        .controls
        .iter()
        .filter_map(|control| match control {
            ControlRecord::ClockWitness { hour, .. } => Some(*hour),
            _ => None,
        })
        .collect()
}

#[test]
fn a_capture_is_written_once_into_its_recording() {
    let folder = Folder::new("once");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=829, 19));
    records.push(Spooled::Gap(Gap { branch: 1, first_hour: 830, last_hour: 899, reason: "synthetic loss".into() }));
    records.extend(hours(1, 900..=905, 19));
    records.push(detach(905));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records.clone()], true).unwrap();
    assert_eq!(folder.segments(), [(0, 0), (0, 1), (0, 2), (0, 3)]);

    let mut host = Deciding::everything(true);
    let (writer, _, progress) = folder.write(0, &mut host);
    assert_eq!(progress, Progress::Finished);
    assert!(writer.finished());
    assert!(folder.segments().is_empty(), "every segment is let go of");
    assert_eq!(host.committed.iter().map(|committed| committed.hours).sum::<u64>(), 736);
    assert!(host.committed.last().is_some_and(|committed| committed.finished));
    assert!(host.committed.iter().all(|committed| committed.hours <= 24), "a revision every game day at most: {:?}", host.committed);
    assert_eq!(host.hours, 736);

    let written = newest(&folder.recording());
    assert_eq!(written.runs, [(1, 100, 829), (1, 900, 905)]);
    assert_eq!(written.records.sessions.len(), 1);
    assert_eq!(written.records.branches.iter().map(|branch| branch.id).collect::<Vec<_>>(), [1]);
    assert_eq!(written.records.gaps.len(), 1);
    assert_eq!(witnessed(&written.records), (100..=829).chain(900..=905).collect::<Vec<_>>());
    let cursor = written.records.cursors.iter().rev().find(|cursor| cursor.source == SOURCE && cursor.capture == 0).unwrap();
    assert!(cursor.finished && cursor.session == SESSION);
    let (again, ..) = folder.write(0, &mut Deciding::everything(true));
    assert!(again.finished());
}

#[test]
fn a_killed_writer_goes_on_from_its_newest_revision_to_the_unbroken_file() {
    let whole = Folder::new("unbroken");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=1_539, 19));
    records.push(branch(2, 2_000));
    records.extend(hours(2, 2_000..=2_100, 23));
    records.push(detach(2_100));
    fixtures::write_journal(&whole.journal(), 0, CAMPAIGN, &[records.clone()], true).unwrap();
    let (_, _, progress) = whole.write(0, &mut Deciding::everything(true));
    assert_eq!(progress, Progress::Finished);
    let expected = fs::read(whole.recording()).unwrap();
    assert_eq!(recorded(&newest(&whole.recording())), 1_440 + 101);

    let taken = std::cell::Cell::new(0_u32);
    let taken = &taken;
    let after = |records: u32| {
        taken.set(0);
        move || {
            taken.set(taken.get() + 1);
            taken.get() >= records
        }
    };
    for (at, stops) in [vec![5], vec![300], vec![1_000, 37], vec![2_900], vec![2_950, 30, 11]].into_iter().enumerate() {
        let folder = Folder::new(&format!("killed-{at}"));
        fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records.clone()], true).unwrap();
        for stop in stops {
            let (writer, _, progress) = folder.write_until(0, &mut Deciding::everything(true), &after(stop));
            assert_eq!(progress, Progress::Paused);
            let committed_segment = writer.segments();
            drop(writer);
            assert!(
                folder.segments().iter().all(|&(_, segment)| segment + 1 >= committed_segment),
                "killed at {at}: only the segment the last commit stands in and the ones after it are kept: {:?}",
                folder.segments()
            );
            if folder.recording().exists() {
                let mut torn = fs::OpenOptions::new().append(true).open(folder.recording()).unwrap();
                io::Write::write_all(&mut torn, &[0xa5; 4_000]).unwrap();
            }
        }
        let (writer, _, progress) = folder.write(0, &mut Deciding::everything(true));
        assert_eq!(progress, Progress::Finished);
        assert!(writer.finished() && folder.segments().is_empty());
        drop(writer);
        let resumed = fs::read(folder.recording()).unwrap();
        let differs = resumed.iter().zip(&expected).position(|(a, b)| a != b);
        assert!(resumed == expected, "killed at {at}: the resumed file is the unbroken one, byte for byte: {} bytes against {}, first differing at {differs:?}", resumed.len(), expected.len());
    }

    let folder = Folder::new("killed-letting-go");
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records.clone()], true).unwrap();
    let mut host = Deciding::everything(true);
    let mut writer = folder.open(0);
    let mut journal = Journal::open(&folder.journal(), 0);
    journal.start(writer.segments()).unwrap();
    let mut kept = Kept { journal: &mut journal, fail_at: 2, retired: 0 };
    assert!(writer.advance(&mut kept, &mut host, &|| false).is_err());
    drop(writer);
    assert!(!folder.segments().contains(&(0, 0)), "a segment a commit covers is let go of while its run goes on");
    let (writer, _, progress) = folder.write(0, &mut Deciding::everything(true));
    assert_eq!(progress, Progress::Finished);
    drop(writer);
    assert!(fs::read(folder.recording()).unwrap() == expected, "a writer killed while letting go of the journal resumes to the unbroken file");
}

#[test]
fn a_note_added_mid_run_is_committed_once_and_survives_a_kill() {
    let whole = Folder::new("noted-unbroken");
    let folder = Folder::new("noted-killed");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=2_269, 19));
    records.push(detach(2_269));
    for target in [&whole, &folder] {
        fixtures::write_journal(&target.journal(), 0, CAMPAIGN, &[records.clone()], true).unwrap();
    }
    let taken = std::cell::Cell::new(0_u32);
    let taken = &taken;
    let after = |records: u32| {
        taken.set(0);
        move || {
            taken.set(taken.get() + 1);
            taken.get() >= records
        }
    };
    let note = |segment: u32| RecoveryNote { session: Some(SESSION), segment, valid_bytes: 0, reason: "the recorder restarted: recorder 1 stopped while the game ran".into() };

    let mut host = Deciding::everything(true);
    let (mut writer, mut journal, progress) = whole.write_until(0, &mut host, &after(1_000));
    assert_eq!(progress, Progress::Paused);
    let noted = note(writer.segments());
    writer.note(noted.clone()).unwrap();
    assert_eq!(writer.advance(&mut journal, &mut host, &|| false).unwrap(), Progress::Finished);
    drop(writer);
    assert_eq!(newest(&whole.recording()).records.notes, std::slice::from_ref(&noted));
    let expected = fs::read(whole.recording()).unwrap();

    let mut host = Deciding::everything(true);
    let (mut writer, mut journal, progress) = folder.write_until(0, &mut host, &after(1_000));
    assert_eq!(progress, Progress::Paused);
    assert_eq!(note(writer.segments()), noted);
    writer.note(noted.clone()).unwrap();
    let committed = host.committed.len();
    let mut kept = Kept { journal: &mut journal, fail_at: 1, retired: 0 };
    assert!(writer.advance(&mut kept, &mut host, &|| false).is_err());
    drop(writer);
    assert!(host.committed.len() > committed);
    assert_eq!(newest(&folder.recording()).records.notes, std::slice::from_ref(&noted));
    let (writer, _, progress) = folder.write(0, &mut Deciding::everything(true));
    assert_eq!(progress, Progress::Finished);
    drop(writer);
    assert_eq!(newest(&folder.recording()).records.notes, [noted]);
    assert!(fs::read(folder.recording()).unwrap() == expected, "the resumed file is the unbroken one");
}

#[test]
fn a_branch_waits_for_its_load_to_be_decided_and_a_refused_one_is_never_written() {
    let folder = Folder::new("admission");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=105, 19));
    records.push(branch(2, 200));
    records.extend(hours(2, 200..=203, 23));
    records.push(branch(3, 300));
    records.extend(hours(3, 300..=302, 29));
    records.push(detach(302));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], true).unwrap();

    let mut host = Deciding { admitted: [19].into(), refused: [29].into(), saves: true, ..Deciding::default() };
    let (writer, _, progress) = folder.write(0, &mut host);
    let Progress::Undecided(asked) = progress else {
        panic!("{progress:?}");
    };
    assert_eq!((asked.branch, asked.load, asked.qpc, asked.last), (2, Some(23), Some(1_200), false));
    let held = newest(&folder.recording());
    assert_eq!(held.records.branches.iter().map(|branch| branch.id).collect::<Vec<_>>(), [1]);
    assert_eq!(recorded_hours(&held, 1), (100..=105).collect::<Vec<_>>());
    assert!(folder.segments().ends_with(&[(0, 2), (0, 3)]), "the waiting branch's hours stay in the journal: {:?}", folder.segments());
    drop(writer);

    host.admitted.insert(23);
    host.asked.clear();
    let (writer, _, progress) = folder.write(0, &mut host);
    assert_eq!(progress, Progress::Finished);
    assert!(writer.finished() && folder.segments().is_empty());
    assert_eq!(host.skipped, [(Some(29), 3)]);
    let written = newest(&folder.recording());
    assert_eq!(written.records.branches.iter().map(|branch| branch.id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(recorded_hours(&written, 2), (200..=203).collect::<Vec<_>>());
    assert_eq!(recorded(&written), 10);
    assert_eq!(witnessed(&written.records), (100..=105).chain(200..=203).collect::<Vec<_>>());

    let mut more = vec![session(), branch(1, 100)];
    more.extend(hours(1, 106..=108, 31));
    fixtures::write_journal(&folder.journal(), 1, CAMPAIGN, &[more], true).unwrap();
    let mut host = Deciding { saves: true, ..Deciding::default() };
    let (_, _, progress) = folder.write(1, &mut host);
    assert_eq!(progress, Progress::Finished);
    assert!(host.asked.is_empty(), "{:?}", host.asked);
    assert_eq!(recorded_hours(&newest(&folder.recording()), 1), (100..=108).collect::<Vec<_>>());
}
