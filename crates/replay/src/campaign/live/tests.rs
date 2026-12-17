use super::*;
use replay_frame::{branches::{BranchReason, Parentage}, frame::{Frame, Metrics, TableUpdate, TableView}};
use crate::campaign::fixtures;
use replay_journal::columnar_journal::Journal;
use replay_data::{identity::{CaptureMode, SampleBoundary, Verification}, rows::{CampaignRow, ClockRow, TableId, TableRows}};
use replay_capture_spool::spool::Record as Spooled;
use std::collections::BTreeSet;

mod joins;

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
        self.open_cycled(capture, Cycles::new(CODEC).timed(Timing::Inline))
    }

    fn open_cycled(&self, capture: u32, cycles: Cycles) -> LiveWriter {
        LiveWriter::open_compacting(&self.recording(), SOURCE, capture, recorder_derive::writers(), cycles, super::Kept::Through(None)).unwrap()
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
        self.write_cycled(capture, host, stop, Cycles::new(CODEC).timed(Timing::Inline))
    }

    fn write_cycled(&self, capture: u32, host: &mut Deciding, stop: &dyn Fn() -> bool, cycles: Cycles) -> (LiveWriter, Journal, Progress) {
        let mut writer = self.open_cycled(capture, cycles);
        let mut journal = Journal::open(&self.journal(), capture);
        journal.start(writer.segments()).unwrap();
        let progress = writer.advance(&mut journal, host, stop).unwrap();
        (writer, journal, progress)
    }

    fn copy_journal_from(&self, template: &Folder) {
        fs::create_dir_all(self.journal()).unwrap();
        for entry in fs::read_dir(template.journal()).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), self.journal().join(entry.file_name())).unwrap();
        }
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
                    start: Default::default(),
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
    holds_back: bool,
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

    fn stopping(&self) -> bool {
        self.holds_back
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

fn opened(path: &Path) -> RecordingFile {
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(File::open(path).unwrap());
    RecordingFile::open(read).unwrap()
}

fn live_forms() -> BTreeSet<&'static str> {
    recorder_forms::decl::DECLS.iter().filter(|decl| decl.not_live.is_none()).map(|decl| decl.name).collect()
}

fn forms_in_every_run(path: &Path) -> BTreeSet<&'static str> {
    let recorded = crate::campaign::recorded::Recorded::open_path(path).unwrap();
    let reader = recorded.reader();
    let primary = reader.file().unwrap();
    let run_ids: Vec<RunId> = primary.runs().iter().map(|held| held.run).collect();
    assert!(!run_ids.is_empty(), "the recording holds a run");
    let mut files: Vec<&RecordingFile> = vec![primary];
    files.extend(reader.overlay_files().iter().map(|ov| ov.recording_file()));
    let mut per_run: Vec<BTreeSet<String>> = vec![BTreeSet::new(); run_ids.len()];
    for file in files {
        let names: Vec<&str> = file.root().forms.iter().map(|decl| decl.name.split('?').next().unwrap_or(&decl.name)).collect();
        for (slot, &run_id) in run_ids.iter().enumerate() {
            let Ok(dir) = file.run_dir(run_id) else { continue };
            for held in &dir.tables {
                if let recording_format::TableId::Form(form) = held.spec.table
                    && let Some(&name) = names.get(usize::from(form.0))
                {
                    per_run[slot].insert(name.to_owned());
                }
            }
        }
    }
    live_forms()
        .into_iter()
        .filter(|name| per_run.iter().all(|held| held.contains(*name)))
        .collect()
}

fn table_title(file: &RecordingFile, table: recording_format::TableId) -> String {
    match table {
        recording_format::TableId::Form(form) | recording_format::TableId::Carry(form) => {
            let name = file.root().forms.get(usize::from(form.0)).map_or("an undeclared form", |decl| decl.name.as_str());
            format!("{table:?} {name}")
        }
        recording_format::TableId::Recorded(_) => format!("{table:?}"),
    }
}

fn epochs(file: &RecordingFile, column: &recording_format::ColumnDir) -> Vec<recording_format::EpochEntry> {
    let mut entries: Vec<recording_format::EpochEntry> = column.years.iter().flatten().flat_map(|extent| file.year_page(extent).unwrap().epochs).collect();
    entries.extend(column.recent.iter().cloned());
    entries
}

fn where_files_differ(want: &[u8], got: &[u8]) -> String {
    let byte = want.iter().zip(got).position(|(a, b)| a != b).unwrap_or(want.len().min(got.len()));
    let open = |bytes: &[u8]| {
        let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(bytes.to_vec());
        RecordingFile::open(read)
    };
    let (Ok(a), Ok(b)) = (open(want), open(got)) else { return format!("first differing byte {byte}; a file does not open") };
    let at = format!("{} bytes against {}, first differing byte {byte}", want.len(), got.len());
    if a.runs().len() != b.runs().len() {
        return format!("{at}: {} runs against {}", a.runs().len(), b.runs().len());
    }
    for (ra, rb) in a.runs().iter().zip(b.runs()) {
        let (da, db) = (a.run_dir(ra.run).unwrap(), b.run_dir(rb.run).unwrap());
        let run = ra.run.0;
        if (&da.start, da.through, da.tables.len()) != (&db.start, db.through, db.tables.len()) {
            return format!("{at}: run {run}'s start, last hour or table count differ");
        }
        if a.lexicon(&da).unwrap() != b.lexicon(&db).unwrap() {
            return format!("{at}: run {run}'s lexicon differs");
        }
        for (ta, tb) in da.tables.iter().zip(&db.tables) {
            let title = table_title(&a, ta.spec.table);
            if ta.spec != tb.spec {
                return format!("{at}: run {run}, {title}: the declared table differs");
            }
            if ta.standings != tb.standings {
                return format!("{at}: run {run}, {title}: standings {:?} against {:?}", ta.standings, tb.standings);
            }
            if a.keys(ta).unwrap().keys() != b.keys(tb).unwrap().keys() {
                return format!("{at}: run {run}, {title}: the keys differ");
            }
            for (column, (ca, cb)) in ta.columns.iter().zip(&tb.columns).enumerate() {
                let (ea, eb) = (epochs(&a, ca), epochs(&b, cb));
                for (x, y) in ea.iter().zip(&eb) {
                    if (x.first, x.last, x.closed, x.keys, x.changes) != (y.first, y.last, y.closed, y.keys, y.changes) {
                        return format!("{at}: run {run}, {title}, column {column}: epoch {}..={} ({} keys, {} changes) against {}..={} ({} keys, {} changes)", x.first, x.last, x.keys, x.changes, y.first, y.last, y.keys, y.changes);
                    }
                    if a.epoch(x, recording_format::ALL_CHUNKS).unwrap() != b.epoch(y, recording_format::ALL_CHUNKS).unwrap() {
                        return format!("{at}: run {run}, {title}, column {column}: epoch {}..={} holds other values", x.first, x.last);
                    }
                }
                if ea.len() != eb.len() {
                    return format!("{at}: run {run}, {title}, column {column}: {} epochs against {}", ea.len(), eb.len());
                }
            }
            if ta.log_blocks.len() != tb.log_blocks.len() {
                return format!("{at}: run {run}, {title}: {} log blocks against {}", ta.log_blocks.len(), tb.log_blocks.len());
            }
            for (x, y) in ta.log_blocks.iter().zip(&tb.log_blocks) {
                if a.log_rows(x).unwrap() != b.log_rows(y).unwrap() {
                    return format!("{at}: run {run}, {title}: the log block of hours {}..={} differs", x.first, x.last);
                }
            }
            let amended = |entries: &[recording_format::AmendEntry]| entries.iter().map(|entry| (entry.first, entry.last, entry.low, entry.high, entry.count)).collect::<Vec<_>>();
            if amended(&ta.amendments) != amended(&tb.amendments) {
                return format!("{at}: run {run}, {title}: the amendments differ");
            }
        }
    }
    let (chunks_a, chunks_b) = (records::read(&a).unwrap(), records::read(&b).unwrap());
    if let Some(link) = chunks_a.iter().zip(&chunks_b).position(|(x, y)| x != y).or((chunks_a.len() != chunks_b.len()).then(|| chunks_a.len().min(chunks_b.len()))) {
        let decoded = |chunk: Option<&Vec<u8>>| {
            let mut held = Records::default();
            let Some(chunk) = chunk else { return (held, Vec::new()) };
            let mut reader = Reader::new(chunk);
            let length = reader.count().unwrap();
            held.decode_into(reader.raw(length).unwrap()).unwrap();
            let runs: Vec<(u32, BranchId, Hour)> = (0..reader.count().unwrap()).map(|_| (reader.varint_u32().unwrap(), reader.varint().unwrap(), { reader.u8().unwrap(); reader.varint_u32().unwrap() as Hour })).collect();
            (held, runs)
        };
        let ((x, xr), (y, yr)) = (decoded(chunks_a.get(link)), decoded(chunks_b.get(link)));
        let field = |name: &str, x: String, y: String| (x != y).then(|| format!("{name}: {x} against {y}"));
        let fields: Vec<String> = [
            field("sessions", format!("{:?}", x.sessions), format!("{:?}", y.sessions)),
            field("branches", format!("{:?}", x.branches), format!("{:?}", y.branches)),
            field("gaps", format!("{:?}", x.gaps), format!("{:?}", y.gaps)),
            field("controls", format!("{} {:?}", x.controls.len(), x.controls.iter().map(|control| format!("{control:?}")).filter(|held| !y.controls.iter().any(|other| format!("{other:?}") == *held)).collect::<Vec<_>>()), format!("{} {:?}", y.controls.len(), y.controls.iter().map(|control| format!("{control:?}")).filter(|held| !x.controls.iter().any(|other| format!("{other:?}") == *held)).collect::<Vec<_>>())),
            field("notes", format!("{:?}", x.notes), format!("{:?}", y.notes)),
            field("cursors", format!("{:?}", x.cursors), format!("{:?}", y.cursors)),
            field("stops", format!("{:?}", x.stops), format!("{:?}", y.stops)),
            field("runs", format!("{xr:?}"), format!("{yr:?}")),
        ]
        .into_iter()
        .flatten()
        .collect();
        return format!("{at}: the records' link {link} of {} against {} differs: {}", chunks_a.len(), chunks_b.len(), fields.join("; "));
    }
    for (name, _) in a.root().named.iter().filter(|(name, _)| name != records::RECORDS) {
        if a.named(name).unwrap() != b.named(name).unwrap() {
            return format!("{at}: the named section {name} differs");
        }
    }
    if a.revision().number != b.revision().number {
        return format!("{at}: every section reads alike, but the file was committed {} times against {}", a.revision().number, b.revision().number);
    }
    let revisions = |bytes: &[u8]| {
        let mut held = Vec::new();
        let mut length = bytes.len();
        while let Ok(file) = open(&bytes[..length]) {
            let end = file.revision().length as usize;
            held.push(file);
            let Some(shorter) = end.checked_sub(1) else { break };
            length = shorter;
        }
        held.reverse();
        held
    };
    for (x, y) in revisions(want).iter().zip(&revisions(got)) {
        let through = x.root().open.first().map(|run| run.through);
        if recording_writer::forms_state(x).unwrap() != recording_writer::forms_state(y).unwrap() {
            let (fx, fy) = (recording_writer::forms_state(x).unwrap().unwrap_or_default(), recording_writer::forms_state(y).unwrap().unwrap_or_default());
            let byte = fx.iter().zip(&fy).position(|(p, q)| p != q).unwrap_or(fx.len().min(fy.len()));
            return format!("{at}: revision {} against {} (a run under way through hour {through:?}) holds the forms' state of {} bytes against {}, first differing at its byte {byte}: {:?} against {:?}", x.revision().number, y.revision().number, fx.len(), fy.len(), &fx[..fx.len().min(byte + 24)], &fy[..fy.len().min(byte + 24)]);
        }
        if recording_writer::caller_state(x).unwrap() != recording_writer::caller_state(y).unwrap() {
            return format!("{at}: revision {} (a run under way through hour {through:?}) holds another live writer's state", x.revision().number);
        }
        if x.named(recording_writer::RESUME).unwrap() != y.named(recording_writer::RESUME).unwrap() {
            return format!("{at}: revision {} (a run under way through hour {through:?}) holds another resume entry", x.revision().number);
        }
    }
    let counted = |file: &RecordingFile| file.census().unwrap().parts.into_iter().map(|counted| ((counted.place, counted.part), counted.bytes)).fold(BTreeMap::new(), |mut held: BTreeMap<_, u64>, (at, bytes)| {
        *held.entry(at).or_default() += bytes;
        held
    });
    let (census_a, census_b) = (counted(&a), counted(&b));
    let parts: Vec<String> = census_a
        .keys()
        .chain(census_b.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|at| census_a.get(*at) != census_b.get(*at))
        .map(|(place, part)| format!("{place:?} {}: {:?} bytes against {:?}", part.name(), census_a.get(&(place.clone(), *part)), census_b.get(&(place.clone(), *part))))
        .collect();
    format!("{at}: every section reads alike; the bytes differ by part: {}", parts.join("; "))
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
    let file = opened(&folder.recording());
    assert_eq!(file.run_dir(RunId(0)).unwrap().start.join, None);
    assert_eq!(
        file.run_dir(RunId(1)).unwrap().start.join,
        Some(Join { parent: RunId(0), hour: 830, evidence: Evidence::Process, carried: true }),
        "a continuation joins its previous run at the first hour that run did not record"
    );
    let (again, ..) = folder.write(0, &mut Deciding::everything(true));
    assert!(again.finished());
}

#[test]
fn recorder_oracle_a_killed_writer_goes_on_from_its_newest_revision_to_the_unbroken_file() {
    let template = Folder::new("unbroken-template");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=219, 19));
    records.push(branch(2, 2_000));
    records.extend(hours(2, 2_000..=2_019, 23));
    records.push(detach(2_019));
    fixtures::write_journal_every(&template.journal(), 0, CAMPAIGN, &[records], true, 48).unwrap();

    let cadence = Cadence { hours: 12, bytes: u64::MAX };
    let open = |folder: &Folder| {
        LiveWriter::open_test(
            &folder.recording(),
            SOURCE,
            0,
            recorder_derive::writers(),
            Cycles::new(Codec::Packed).every(36).timed(Timing::Inline),
            super::Kept::Through(None),
            TestConfig { codec: Codec::Packed, with_forms: true, cadence },
        )
        .unwrap()
    };
    let run_until = |folder: &Folder, host: &mut Deciding, stop: &dyn Fn() -> bool| {
        let mut writer = open(folder);
        let mut journal = Journal::open(&folder.journal(), 0);
        journal.start(writer.segments()).unwrap();
        let progress = writer.advance(&mut journal, host, stop).unwrap();
        (writer, journal, progress)
    };

    let whole = Folder::new("unbroken");
    whole.copy_journal_from(&template);
    let (_, _, progress) = run_until(&whole, &mut Deciding::everything(true), &|| false);
    assert_eq!(progress, Progress::Finished);
    let expected = fs::read(whole.recording()).unwrap();
    assert_eq!(recorded(&newest(&whole.recording())), 120 + 20);
    let live = live_forms();
    assert!(!live.is_empty(), "the history datasets are written live");
    let written = forms_in_every_run(&whole.recording());
    assert_eq!(written, live, "every run holds the form of every history dataset written live; missing: {:?}", live.difference(&written).collect::<Vec<_>>());

    let taken = std::cell::Cell::new(0_u32);
    let taken = &taken;
    let after = |records: u32| {
        taken.set(0);
        move || {
            taken.set(taken.get() + 1);
            taken.get() >= records
        }
    };
    for (at, stops) in [vec![], vec![5], vec![30], vec![80, 12], vec![125], vec![130, 6, 4]].into_iter().enumerate() {
        let folder = Folder::new(&format!("killed-{at}"));
        folder.copy_journal_from(&template);
        for stop in stops {
            let (writer, _, progress) = run_until(&folder, &mut Deciding::everything(true), &after(stop));
            assert_eq!(progress, Progress::Paused, "killed at {at}: the writer stops after {stop} records");
            let committed_segment = writer.segments();
            drop(writer);
            assert!(
                folder.segments().iter().all(|&(_, segment)| segment + 1 >= committed_segment),
                "killed at {at}: only the segment the last commit stands in and the ones after it are kept: {:?}",
                folder.segments()
            );
            if folder.recording().exists() {
                reads_whole(&folder.recording());
                let mut torn = fs::OpenOptions::new().append(true).open(folder.recording()).unwrap();
                io::Write::write_all(&mut torn, &[0xa5; 4_000]).unwrap();
            }
        }
        let (writer, _, progress) = run_until(&folder, &mut Deciding::everything(true), &|| false);
        assert_eq!(progress, Progress::Finished);
        assert!(writer.finished() && folder.segments().is_empty());
        drop(writer);
        let resumed = fs::read(folder.recording()).unwrap();
        assert!(resumed == expected, "case {at}: each replay must produce the unbroken file, byte for byte: {}", where_files_differ(&expected, &resumed));
    }

    let folder = Folder::new("killed-letting-go");
    folder.copy_journal_from(&template);
    let mut host = Deciding::everything(true);
    let mut writer = open(&folder);
    let mut journal = Journal::open(&folder.journal(), 0);
    journal.start(writer.segments()).unwrap();
    let mut kept = Kept { journal: &mut journal, fail_at: 2, retired: 0 };
    assert!(writer.advance(&mut kept, &mut host, &|| false).is_err());
    drop(writer);
    assert!(!folder.segments().contains(&(0, 0)), "a segment a commit covers is let go of while its run goes on");
    let (writer, _, progress) = run_until(&folder, &mut Deciding::everything(true), &|| false);
    assert_eq!(progress, Progress::Finished);
    drop(writer);
    let resumed = fs::read(folder.recording()).unwrap();
    assert!(resumed == expected, "a writer killed while letting go of the journal resumes to the unbroken file: {}", where_files_differ(&expected, &resumed));
}

struct Unreadable;

impl Forms for Unreadable {
    fn begin_run(&mut self, _: &recording_writer::RunBegin<'_>, _: &mut recording_writer::FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn hour(&mut self, _: &recording_writer::HourIn<'_>, _: &mut recording_writer::FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn end_run(&mut self, _: Hour, _: &mut recording_writer::FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn save(&self) -> io::Result<Vec<u8>> {
        Ok(vec![u8::MAX])
    }

    fn load(&mut self, _: &[u8], _: &RecordingFile) -> io::Result<()> {
        Ok(())
    }
}

fn saved_by_another_build(path: &Path) {
    let file = opened(path);
    let sink = held().open(path).unwrap();
    sink.set_len(file.revision().length).unwrap();
    let (mut writer, caller) = HourWriter::resume(FileSink::new(sink).unwrap(), &file, hour_settings(CaptureMode::Full), Box::new(Unreadable)).unwrap();
    assert!(writer.open_run().is_some(), "the recording holds a run under way");
    writer.commit(None, &caller).unwrap();
}

#[test]
fn a_run_whose_forms_were_saved_in_a_state_this_build_does_not_take_up_goes_on_in_a_new_run_of_its_branch() {
    use replay_data::rows::RailEdgeRow;
    let folder = Folder::new("forms-renewed");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=1_100, 19));
    let edges = TableRows::RailEdges((1..=640).map(|from| RailEdgeRow { from, to: from + 1, level: 3 }).collect());
    for record in &mut records {
        if let Spooled::Frame(frame) = record {
            frame.tables[TableId::RailEdges.index()] = TableUpdate::Snapshot(edges.clone());
        }
    }
    definitions::include_leader(&mut records, 1_100);
    records.push(detach(1_100));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], true).unwrap();
    let taken = std::cell::Cell::new(0_u32);
    let (writer, _, progress) = folder.write_until(0, &mut definitions::offering(true), &|| {
        taken.set(taken.get() + 1);
        taken.get() >= 250
    });
    assert_eq!(progress, Progress::Paused);
    drop(writer);
    let through = newest(&folder.recording()).runs.last().map(|&(_, _, through)| through).expect("a run under way");
    assert!((100..1_100).contains(&through), "the stop leaves the run under way part way, through hour {through}");
    saved_by_another_build(&folder.recording());

    let (writer, _, progress) = folder.write(0, &mut Deciding::everything(true));
    assert_eq!(progress, Progress::Finished);
    assert!(writer.finished());
    drop(writer);
    let written = newest(&folder.recording());
    assert_eq!(written.runs, [(1, 100, through), (1, through + 1, 1_100)], "the run ends where it was committed and its branch goes on from the next hour");
    assert_eq!(witnessed(&written.records), (100..=1_100).collect::<Vec<_>>(), "no hour is lost");
    let next = format!("goes on in a new run from hour {}", through + 1);
    assert!(written.records.notes.iter().any(|note| note.reason.starts_with(NOT_CONTINUED) && note.reason.contains(&next)), "the new run is explained: {:?}", written.records.notes);
    let file = opened(&folder.recording());
    let start = file.run_dir(RunId(1)).unwrap().start;
    assert_eq!((start.reason, start.join), (StartReason::Continuation, Some(Join { parent: RunId(0), hour: through + 1, evidence: Evidence::Process, carried: true })));
    let recorded = crate::campaign::recorded::Recorded::open_newest(&folder.recording()).unwrap();
    let resumed = recorded.frame(recorded.span_at(1, through + 1).unwrap(), through + 1, &[TableId::RailEdges]).unwrap();
    assert!(*resumed.tables[TableId::RailEdges.index()] == TableView::Complete(edges), "the new run preserves the keys and levels of unchanged rail edges");
    assert_eq!(forms_in_every_run(&folder.recording()), live_forms(), "the new run holds this build's forms");
    let cells = definitions::form_cells(&folder.recording(), RunId(1), "land.leader-career", 1_100);
    assert!(cells.iter().any(|cell| cell.contains("the recording's game facts cannot be read")), "the new forms use the original session's facts: {cells:#?}");
    reads_whole(&folder.recording());
}

#[derive(Default)]
struct Writes {
    began: Vec<u8>,
    ops: Vec<Wrote<Vec<u8>>>,
}

type States = Arc<std::sync::Mutex<Writes>>;

fn keeping_every_state(writer: &LiveWriter) -> States {
    let began = if let Some(file) = &writer.file {
        let sink = file.sink();
        let mut bytes = vec![0; sink.len() as usize];
        sink.read_at(0, &mut bytes).unwrap();
        bytes
    } else {
        fs::read(writer.path()).unwrap_or_default()
    };
    let states = States::new(std::sync::Mutex::new(Writes { began, ops: Vec::new() }));
    let kept = Arc::clone(&states);
    writer.watched(Some(Box::new(move |wrote| {
        let op = match wrote {
            Wrote::Appended(bytes) => Wrote::Appended(bytes.to_vec()),
            Wrote::Synced => Wrote::Synced,
            Wrote::At(at, bytes) => Wrote::At(at, bytes.to_vec()),
            Wrote::Cut(length) => Wrote::Cut(length),
        };
        kept.lock().expect("the writes kept").ops.push(op);
    })));
    states
}

fn committed_prefix(bytes: &[u8]) -> Option<Vec<u8>> {
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(bytes.to_vec());
    let length = RecordingFile::open(read).ok()?.revision().length as usize;
    Some(bytes[..length].to_vec())
}

const STOPS: usize = 10;

fn spread(count: usize, wanted: usize) -> BTreeSet<usize> {
    if count <= wanted {
        return (0..count).collect();
    }
    (0..wanted).map(|at| at * (count - 1) / (wanted - 1)).collect()
}

fn stops_taken_up_finish(states: &States, unbroken: &[u8], what: &str, template: &Folder, taken_up: &dyn Fn(&Folder) -> LiveWriter, capture: u32) -> usize {
    let Writes { began, ops } = std::mem::take(&mut *states.lock().unwrap());
    assert!(!ops.is_empty(), "{what}: the stretch writes");
    let stops = spread(ops.len() + 1, STOPS);
    let mut bytes = began.clone();
    let mut synced = committed_prefix(&began).unwrap_or_default();
    let mut taken: BTreeSet<Option<Vec<u8>>> = BTreeSet::new();
    for applied in 0..=ops.len() {
        if let Some(op) = applied.checked_sub(1) {
            match &ops[op] {
                Wrote::Appended(written) => bytes.extend_from_slice(written),
                Wrote::Synced => synced.clone_from(&bytes),
                Wrote::At(at, written) => bytes[*at as usize..][..written.len()].copy_from_slice(written),
                Wrote::Cut(length) => bytes.truncate(*length as usize),
            }
        }
        if !stops.contains(&applied) && !matches!(ops.get(applied), Some(Wrote::Synced)) {
            continue;
        }
        for (lost, survived) in [(false, &bytes), (true, &synced)] {
            if !taken.insert(committed_prefix(survived)) {
                continue;
            }
            let folder = Folder::new(&format!("{what}-{lost}"));
            folder.copy_journal_from(template);
            fs::write(folder.recording(), survived).unwrap();
            let mut writer = taken_up(&folder);
            let mut journal = Journal::open(&folder.journal(), capture);
            journal.start(writer.segments()).unwrap();
            assert_eq!(writer.advance(&mut journal, &mut Deciding::everything(false), &|| false).unwrap(), Progress::Finished, "{what}: stopped after operation {applied} of {} (unsynced lost: {lost}), the session finishes", ops.len());
            drop(writer);
            let finished = fs::read(folder.recording()).unwrap();
            assert!(finished == unbroken, "{what}: stopped after operation {applied} of {} (unsynced lost: {lost}), taken up and finished, the file is the unbroken one: {}", ops.len(), where_files_differ(unbroken, &finished));
        }
    }
    assert!(bytes == unbroken, "{what}: replaying all observed writes must reproduce the complete file: {}", where_files_differ(unbroken, &bytes));
    taken.len()
}

fn records_before_its_finish(folder: &Folder, capture: u32, open: &dyn Fn(&Folder) -> LiveWriter) -> u32 {
    let counted = std::cell::Cell::new(0_u32);
    let mut writer = open(folder);
    let mut journal = Journal::open(&folder.journal(), capture);
    journal.start(writer.segments()).unwrap();
    let progress = writer
        .advance(&mut journal, &mut Deciding::everything(false), &|| {
            counted.set(counted.get() + 1);
            false
        })
        .unwrap();
    assert_eq!(progress, Progress::Finished);
    counted.get()
}

const TIMINGS: [Timing; 2] = [Timing::Inline, Timing::Background];

fn compacted_every(timing: Timing) -> Cycles {
    Cycles::new(CODEC).every(40).timed(timing)
}

#[test]
fn a_recorder_stopped_at_writes_spread_across_its_last_commit_and_its_end_takes_up_and_finishes_the_same_file() {
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=220, 19));
    records.push(detach(220));
    let template = Folder::new("ending-template");
    fixtures::write_journal(&template.journal(), 0, CAMPAIGN, &[records], true).unwrap();
    for timing in TIMINGS {
        let open = |folder: &Folder| LiveWriter::open_compacting(&folder.recording(), SOURCE, 0, recorder_derive::writers(), compacted_every(timing), super::Kept::Through(None)).unwrap();
        let whole = Folder::new(&format!("ending-unbroken-{timing:?}"));
        whole.copy_journal_from(&template);
        let before_finish = records_before_its_finish(&whole, 0, &open);
        let unbroken = fs::read(whole.recording()).unwrap();
        assert!(compacted_through_every_hour(&whole.recording()).unwrap(), "{timing:?}: the unbroken session's end compacts through every hour");

        let watched = Folder::new(&format!("ending-watched-{timing:?}"));
        watched.copy_journal_from(&template);
        let mut writer = open(&watched);
        let mut journal = Journal::open(&watched.journal(), 0);
        journal.start(writer.segments()).unwrap();
        let seen = std::cell::Cell::new(0_u32);
        let paused = writer
            .advance(&mut journal, &mut Deciding::everything(false), &|| {
                seen.set(seen.get() + 1);
                seen.get() >= before_finish
            })
            .unwrap();
        assert_eq!(paused, Progress::Paused, "{timing:?}: the writer stops with only the capture's finish left");
        let states = keeping_every_state(&writer);
        assert_eq!(writer.advance(&mut journal, &mut Deciding::everything(false), &|| false).unwrap(), Progress::Finished);
        drop(writer);
        assert!(fs::read(watched.recording()).unwrap() == unbroken, "{timing:?}: written again with a pause before its finish, the file is the same");
        let taken = stops_taken_up_finish(&states, &unbroken, &format!("ending-{timing:?}"), &template, &open, 0);
        assert!(taken > 2, "{timing:?}: the last commit and the end publish more than one revision ({taken} taken up)");
    }
}

#[test]
fn a_recorder_stopped_at_writes_spread_across_a_later_capture_takes_up_at_its_session_s_floor_and_finishes_the_same_file() {
    let mut first = vec![session(), branch(1, 100)];
    first.extend(hours(1, 100..=160, 19));
    first.push(detach(160));
    let mut later = vec![session(), branch(2, 2_000)];
    later.extend(hours(2, 2_000..=2_130, 23));
    later.push(detach(2_130));
    let start = Folder::new("floor-start");
    fixtures::write_journal(&start.journal(), 0, CAMPAIGN, &[first], true).unwrap();
    let template = Folder::new("floor-later");
    fixtures::write_journal(&template.journal(), 1, CAMPAIGN, &[later], true).unwrap();
    for timing in TIMINGS {
        let begun = Folder::new(&format!("floor-begun-{timing:?}"));
        begun.copy_journal_from(&start);
        let (writer, _, progress) = begun.write_cycled(0, &mut Deciding::everything(false), &|| false, compacted_every(timing));
        assert_eq!(progress, Progress::Finished);
        drop(writer);
        let before = fs::read(begun.recording()).unwrap();
        let floor = super::newest(&begun.recording()).unwrap().revision;
        let settled = recording_format::writer::cycle::Settled::of(&opened(&begun.recording())).unwrap();
        assert!(settled.from(false) < floor.length, "{timing:?}: the session's floor stands above the settled part, so it bounds the later capture's compactions");

        let open = |folder: &Folder| LiveWriter::open_compacting(&folder.recording(), SOURCE, 1, recorder_derive::writers(), compacted_every(timing), super::Kept::Through(Some(floor))).unwrap();
        let whole = Folder::new(&format!("floor-unbroken-{timing:?}"));
        whole.copy_journal_from(&template);
        fs::write(whole.recording(), &before).unwrap();
        let mut writer = open(&whole);
        let states = keeping_every_state(&writer);
        let mut journal = Journal::open(&whole.journal(), 1);
        journal.start(writer.segments()).unwrap();
        assert_eq!(writer.advance(&mut journal, &mut Deciding::everything(false), &|| false).unwrap(), Progress::Finished);
        let installed = writer.compactions().iter().filter(|outcome| matches!(outcome, Compaction::Installed { .. })).count();
        assert!(installed > 2, "{timing:?}: the later capture is compacted while it is written ({installed} installs)");
        drop(writer);
        let unbroken = fs::read(whole.recording()).unwrap();
        let taken = stops_taken_up_finish(&states, &unbroken, &format!("floor-{timing:?}"), &template, &open, 1);
        assert!(taken > 4, "{timing:?}: the later capture publishes many revisions ({taken} taken up)");
    }
}

fn reads_whole(path: &Path) {
    let Ok(file) = RecordingFile::open(Arc::new(File::open(path).unwrap())) else { return };
    for run in file.runs() {
        let dir = file.run_dir(run.run).unwrap();
        file.lexicon(&dir).unwrap();
        for table in &dir.tables {
            file.keys(table).unwrap();
            for column in &table.columns {
                for entry in epochs(&file, column) {
                    file.epoch(&entry, recording_format::ALL_CHUNKS).unwrap();
                }
            }
            for block in &table.log_blocks {
                file.log_rows(block).unwrap();
            }
        }
    }
    let census = file.census().unwrap();
    assert_eq!(census.total(), census.length, "a recording never ended cleanly counts every byte once");
}

fn epochs_of(file: &RecordingFile, dir: &recording_format::RunDir, table: usize, column: usize) -> Vec<(Hour, Hour, u32, u32)> {
    let held = &dir.tables[table].columns[column];
    let mut entries: Vec<recording_format::EpochEntry> = held.years.iter().flatten().flat_map(|extent| file.year_page(extent).unwrap().epochs).collect();
    entries.extend(held.recent.iter().cloned());
    entries.iter().map(|entry| (entry.first, entry.last, entry.keys, entry.changes)).collect()
}

fn column_hours(file: &RecordingFile, dir: &recording_format::RunDir, table: usize, column: usize) -> Vec<Vec<recording_format::OwnedCell>> {
    let mut out = Vec::new();
    let mut epoch: Option<recording_format::Epoch> = None;
    let mut values = recording_format::Column::default();
    for hour in dir.start.first..=dir.through {
        if !epoch.as_ref().is_some_and(|held| held.holds(hour)) {
            let Some(entry) = file.epoch_entry(dir, table, column, hour).unwrap() else {
                epoch = None;
                out.push(Vec::new());
                continue;
            };
            let held = file.epoch(&entry, recording_format::ALL_CHUNKS).unwrap();
            held.reset(&mut values, hour);
            epoch = Some(held);
        }
        let held = epoch.as_ref().expect("the epoch holding the hour");
        held.advance(&mut values, hour);
        out.push((0..values.len() as u32).map(|ordinal| values.get(ordinal, held).owned()).collect());
    }
    out
}

fn reads_the_same(before: &[u8], after: &[u8]) {
    let open = |bytes: &[u8]| RecordingFile::open(Arc::new(bytes.to_vec())).unwrap();
    let (old, new) = (open(before), open(after));
    let runs = |file: &RecordingFile| file.runs().iter().map(|run| (run.run, run.first, run.through)).collect::<Vec<_>>();
    assert_eq!(runs(&old), runs(&new), "the same runs over the same hours");
    assert_eq!(old.root().forms, new.root().forms, "the same forms");
    for fact in old.facts() {
        assert_eq!(old.fact(&fact.name).unwrap(), new.fact(&fact.name).unwrap(), "fact {}", fact.name);
    }
    assert_eq!(old.facts().len(), new.facts().len(), "the same facts");
    for (name, _) in &old.root().named {
        if name != records::RECORDS {
            assert_eq!(old.named(name).unwrap(), new.named(name).unwrap(), "named section {name}");
        }
    }
    assert_eq!(records::read(&old).unwrap(), records::read(&new).unwrap(), "the recorder's records, chunk by chunk");
    assert_eq!(saved_revision(&new).unwrap(), Some(new.revision()), "the compacted revision is the saved one, as the one it replaced was");
    for run in old.runs() {
        let (was, now) = (old.run_dir(run.run).unwrap(), new.run_dir(run.run).unwrap());
        assert_eq!((&was.start, was.through, was.finished), (&now.start, now.through, now.finished), "run {} starts and ends the same", run.run.0);
        assert_eq!(old.lexicon(&was).unwrap(), new.lexicon(&now).unwrap(), "run {}: the same lexicon", run.run.0);
        assert_eq!(was.tables.len(), now.tables.len(), "run {}: the same tables", run.run.0);
        for (table, (held, made)) in was.tables.iter().zip(&now.tables).enumerate() {
            let what = format!("run {} table {:?}", run.run.0, held.spec.table);
            assert_eq!(held.spec, made.spec, "{what}: its declaration");
            assert_eq!(held.standings, made.standings, "{what}: its standing at every hour");
            assert_eq!(old.keys(held).unwrap().keys(), new.keys(made).unwrap().keys(), "{what}: its keys");
            match held.spec.shape {
                recording_format::Shape::State => {
                    for column in 0..held.columns.len() {
                        assert_eq!(epochs_of(&old, &was, table, column), epochs_of(&new, &now, table, column), "{what} column {column}: its epochs");
                        assert!(column_hours(&old, &was, table, column) == column_hours(&new, &now, table, column), "{what} column {column}: its values at every hour");
                    }
                }
                recording_format::Shape::Log => {
                    struct LogCursor {
                        blocks: Vec<recording_format::LogRows>,
                        amends: Vec<recording_format::Amendments>,
                        rows: Vec<(u64, Hour, recording_format::Key, Vec<recording_format::OwnedCell>)>,
                        block_idx: usize,
                        row_at: usize,
                        amend_idx: usize,
                        amend_at: usize,
                    }
                    impl LogCursor {
                        fn open(file: &RecordingFile, dir: &recording_format::TableDir) -> Self {
                            let blocks = dir.log_blocks.iter().map(|entry| file.log_rows(entry).unwrap()).collect();
                            let kinds: Vec<_> = dir.spec.columns.iter().map(|column| column.kind).collect();
                            let amends = dir.amendments.iter().map(|entry| file.amendments(entry, &kinds).unwrap()).collect();
                            Self { blocks, amends, rows: Vec::new(), block_idx: 0, row_at: 0, amend_idx: 0, amend_at: 0 }
                        }
                        fn advance(&mut self, hour: Hour) {
                            while self.block_idx < self.blocks.len() {
                                let block = &self.blocks[self.block_idx];
                                let upto = block.born_through(hour);
                                while self.row_at < upto {
                                    let cells = (0..block.fields.len()).map(|field| block.cell(self.row_at, field).owned()).collect();
                                    self.rows.push((block.first_row + self.row_at as u64, block.born[self.row_at], block.keys[self.row_at], cells));
                                    self.row_at += 1;
                                }
                                if self.row_at < block.born.len() {
                                    break;
                                }
                                self.block_idx += 1;
                                self.row_at = 0;
                            }
                            while self.amend_idx < self.amends.len() {
                                let amendments = &self.amends[self.amend_idx];
                                let upto = amendments.through(hour);
                                while self.amend_at < upto {
                                    if let Some(row) = self.rows.get_mut(amendments.rows[self.amend_at] as usize)
                                        && let Some(cell) = row.3.get_mut(amendments.fields[self.amend_at] as usize)
                                    {
                                        *cell = amendments.cell(self.amend_at).owned();
                                    }
                                    self.amend_at += 1;
                                }
                                if self.amend_at < amendments.hours.len() {
                                    break;
                                }
                                self.amend_idx += 1;
                                self.amend_at = 0;
                            }
                        }
                    }
                    let (mut old_log, mut new_log) = (LogCursor::open(&old, held), LogCursor::open(&new, made));
                    for hour in was.start.first..=was.through {
                        old_log.advance(hour);
                        new_log.advance(hour);
                        assert!(old_log.rows == new_log.rows, "{what}: its rows at hour {hour}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_session_compacted_while_it_is_written_reads_as_the_same_session_written_without_compaction_at_every_hour() {
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=219, 19));
    records.push(branch(2, 2_000));
    records.extend(hours(2, 2_000..=2_019, 23));
    records.push(detach(2_019));
    let template = Folder::new("compaction-template");
    fixtures::write_journal_every(&template.journal(), 0, CAMPAIGN, &[records], true, 48).unwrap();
    let cadence = Cadence { hours: 12, bytes: u64::MAX };
    let write_session = |folder: &Folder, cycles: Cycles| {
        let mut writer = LiveWriter::open_test(
            &folder.recording(),
            SOURCE,
            0,
            recorder_derive::writers(),
            cycles,
            super::Kept::Through(None),
            TestConfig { codec: Codec::Packed, with_forms: false, cadence },
        )
        .unwrap();
        let mut journal = Journal::open(&folder.journal(), 0);
        journal.start(writer.segments()).unwrap();
        let progress = writer.advance(&mut journal, &mut Deciding::everything(true), &|| false).unwrap();
        (writer, progress)
    };
    let held = Folder::new("compaction-never");
    held.copy_journal_from(&template);
    let (mut writer, progress) = write_session(&held, Cycles::off(Codec::Packed));
    assert_eq!(progress, Progress::Finished);
    assert!(writer.compactions().is_empty(), "a writer told never to compact leaves its recording as it was written");
    drop(writer);
    for timing in [Timing::Inline, Timing::Background] {
        let compacted = Folder::new("compaction-made");
        compacted.copy_journal_from(&template);
        let (mut writer, progress) = write_session(&compacted, Cycles::new(Codec::Packed).every(24).timed(timing));
        assert_eq!(progress, Progress::Finished);
        let installed = writer.compactions().iter().filter(|outcome| matches!(outcome, Compaction::Installed { settled: true, .. })).count();
        assert!(installed > 2, "{timing:?}: the session was compacted while it was written ({installed} times)");
        assert_eq!(writer.saved(), Some(super::newest(&compacted.recording()).unwrap().revision), "{timing:?}: the writer names the newest revision saved");
        drop(writer);
        let (before, after) = (fs::read(held.recording()).unwrap(), fs::read(compacted.recording()).unwrap());
        assert!(after.len() * 10 < before.len() * 9, "{timing:?}: compaction wrote {} bytes for the {} of the daily layout", after.len(), before.len());
        reads_the_same(&before, &after);
    }
}
#[test]
fn a_recording_the_live_recorder_finished_holds_no_chart_summary_bytes() {
    let folder = Folder::new("census-finished");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=820, 19));
    records.push(detach(820));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], true).unwrap();
    let (mut writer, _, progress) = folder.write(0, &mut Deciding::everything(true));
    assert_eq!(progress, Progress::Finished);
    assert!(writer.compactions().iter().any(|outcome| matches!(outcome, Compaction::Installed { .. })), "a session is compacted while it is written");
    drop(writer);
    let file = opened(&folder.recording());
    let census = file.census().unwrap();
    let parts = census.by_part();
    assert_eq!(census.total(), census.length, "the census counts every byte once");
    assert!(parts.get(&recording_format::census::Part::Snapshots).is_some_and(|&bytes| bytes > 0), "the recording holds its columns: {parts:?}");
    assert!(parts.keys().all(|part| !part.name().contains("summar")), "no byte of the file is a chart summary: {parts:?}");
}

#[test]
fn a_revision_written_while_a_run_is_under_way_keeps_its_forms_and_the_run_goes_on() {
    let folder = Folder::new("revised-mid-run");
    let path = folder.recording();
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=199, 19));
    records.push(detach(199));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], true).unwrap();
    let taken = std::cell::Cell::new(0_u32);
    let stop = || {
        taken.set(taken.get() + 1);
        taken.get() >= 60
    };
    let (writer, _, progress) = folder.write_until(0, &mut Deciding::everything(false), &stop);
    assert_eq!(progress, Progress::Paused);
    drop(writer);
    let file = opened(&path);
    assert!(!file.root().open.is_empty(), "the revision holds a run under way");
    let forms = recording_writer::forms_state(&file).unwrap().expect("a resume entry");
    assert!(forms.is_empty(), "Format 2 writes raw tables live without embedded form state");
    drop(file);
    super::revise(&path, None, None, true).unwrap();
    assert_eq!(recording_writer::forms_state(&opened(&path)).unwrap(), Some(forms), "a revision that writes no hour keeps the resume state as it was");
    let (writer, _, progress) = folder.write(0, &mut Deciding::everything(false));
    assert_eq!(progress, Progress::Finished);
    drop(writer);
    assert_eq!(recorded(&newest(&path)), 100);
    assert_eq!(recording_writer::forms_state(&opened(&path)).unwrap(), Some(Vec::new()), "a finished run leaves no forms' state behind");
}

#[test]
fn a_note_added_mid_run_is_committed_once_and_survives_a_kill() {
    let whole = Folder::new("noted-unbroken");
    let folder = Folder::new("noted-killed");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=253, 19));
    records.push(detach(253));
    fixtures::write_journal_every(&whole.journal(), 0, CAMPAIGN, &[records], true, 48).unwrap();
    folder.copy_journal_from(&whole);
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
    let (mut writer, mut journal, progress) = whole.write_until(0, &mut host, &after(72));
    assert_eq!(progress, Progress::Paused);
    assert_eq!(writer.segments(), 2, "the note lands inside the second segment of hours");
    let noted = note(writer.segments());
    writer.note(noted.clone()).unwrap();
    assert_eq!(writer.advance(&mut journal, &mut host, &|| false).unwrap(), Progress::Finished);
    drop(writer);
    assert_eq!(newest(&whole.recording()).records.notes, std::slice::from_ref(&noted));
    let expected = fs::read(whole.recording()).unwrap();

    let mut host = Deciding::everything(true);
    let (mut writer, mut journal, progress) = folder.write_until(0, &mut host, &after(72));
    assert_eq!(progress, Progress::Paused);
    assert_eq!(note(writer.segments()), noted);
    writer.note(noted.clone()).unwrap();
    let committed = host.committed.len();
    let mut kept = Kept { journal: &mut journal, fail_at: 1, retired: 0 };
    assert!(writer.advance(&mut kept, &mut host, &|| false).is_err());
    assert_eq!(kept.retired, 1);
    assert!(!writer.finished(), "the interrupted writer still has hours to resume");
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

#[test]
fn a_session_facts_file_whose_identity_passes_a_mebibyte_reads_alike_from_memory_and_its_file() {
    use crate::campaign::{encode_session_facts, session_facts_for, session_facts_place};
    let folder = Folder::new("large-facts");
    let Spooled::SessionStart(start) = session() else { unreachable!("the session's start") };
    let mods = (0..25_000)
        .map(|at| replay_data::identity::Mod { id: format!("mod-{at:05}"), display_name: format!("A synthetic mod with a long display name, number {at}"), declared_version: "1.0".into(), hash: [4; 32] })
        .collect();
    let identity = Identity { mods, ..start.identity.clone() };
    let pack = b"a session's facts";
    let bytes = encode_session_facts(&identity, pack).unwrap();
    assert!(bytes.len() > 2 << 20, "{} bytes", bytes.len());
    let path = folder.0.join(crate::campaign::SESSION_FACTS_FILE);
    fs::write(&path, &bytes).unwrap();
    assert_eq!(session_facts_for(&bytes, &identity), Some(&pack[..]));
    let (offset, length) = session_facts_place(&mut File::open(&path).unwrap(), &identity).unwrap().expect("the file-backed reader admits what the writer wrote");
    assert_eq!(&bytes[offset as usize..][..length as usize], pack);
    assert_eq!(session_facts_for(&bytes, &start.identity), None);
    assert_eq!(session_facts_place(&mut File::open(&path).unwrap(), &start.identity).unwrap(), None);

    let headless = &bytes[..bytes.len() - pack.len()];
    fs::write(&path, headless).unwrap();
    assert_eq!(session_facts_for(headless, &identity), None, "a header with no pack after it");
    assert_eq!(session_facts_place(&mut File::open(&path).unwrap(), &identity).unwrap(), None);
    let mut overlong = bytes.clone();
    overlong[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(&path, &overlong).unwrap();
    assert_eq!(session_facts_for(&overlong, &identity), None, "a header naming more than the file holds");
    assert_eq!(session_facts_place(&mut File::open(&path).unwrap(), &identity).unwrap(), None);
    assert!(encode_session_facts(&identity, &[]).is_err(), "the writer admits only what its readers do");
}

#[test]
fn a_recording_written_with_its_session_facts_opens_on_the_reader_and_hands_the_pack_back() {
    let folder = Folder::new("facts-on-the-reader");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=130, 19));
    records.push(detach(130));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], true).unwrap();
    let pack = b"\x05\xffa session's facts, not a fact table".to_vec();
    let mut host = Deciding { facts: Some(pack.clone()), ..Deciding::everything(true) };
    let (_, _, progress) = folder.write(0, &mut host);
    assert_eq!(progress, Progress::Finished);
    assert_eq!(opened(&folder.recording()).fact(SESSION_FACTS).unwrap().map(|(format, _)| format), Some(SESSION_FACTS_FORMAT));
    let recorded = crate::campaign::recorded::Recorded::open_path(&folder.recording()).expect("the reader opens a recording holding its session's facts");
    assert_eq!(recorded.facts(), Some(&pack[..]), "the reader hands the pack back as it was written");
}

#[test]
fn a_capture_of_refused_loads_alone_leaves_no_recording() {
    let folder = Folder::new("refused");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=103, 19));
    records.push(detach(103));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], true).unwrap();
    let mut host = Deciding { refused: [19].into(), ..Deciding::default() };
    let (writer, _, progress) = folder.write(0, &mut host);
    assert_eq!(progress, Progress::Finished);
    assert!(writer.finished() && !writer.created());
    assert!(!folder.recording().exists() && folder.segments().is_empty());
    assert_eq!(host.skipped, [(Some(19), 4)]);
}

#[test]
fn an_hour_naming_another_campaign_is_refused_as_it_is_written() {
    let folder = Folder::new("campaign");
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=103, 19));
    let mut other = frame(1, 104, 19);
    other.tables[TableId::Campaign.index()] = TableUpdate::Snapshot(TableRows::Campaign(vec![CampaignRow { id: b"another campaign".to_vec(), start: Default::default() }]));
    records.push(Spooled::Frame(other));
    records.push(detach(104));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], true).unwrap();
    let mut writer = folder.open(0);
    let mut journal = Journal::open(&folder.journal(), 0);
    journal.start(writer.segments()).unwrap();
    let error = writer.advance(&mut journal, &mut Deciding::everything(true), &|| false).unwrap_err();
    assert!(error.to_string().contains("campaign identity differs"), "{error}");
}

fn compacting_session(folder: &Folder, timing: Timing) -> (LiveWriter, Journal) {
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=139, 19));
    records.push(detach(139));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], true).unwrap();
    let mut writer = folder.open_cycled(0, Cycles::new(CODEC).every(24).timed(timing));
    writer.set_cadence(2, u64::MAX);
    let mut journal = Journal::open(&folder.journal(), 0);
    journal.start(writer.segments()).unwrap();
    (writer, journal)
}

#[test]
fn recorder_oracle_turning_off_auto_save_while_compaction_runs_preserves_the_last_saved_revision() {
    let folder = Folder::new("recorder-oracle-saved-during-compaction");
    let path = folder.recording();
    let (mut writer, mut journal) = compacting_session(&folder, Timing::Background);
    let mut host = Deciding::everything(true);
    while !writer.compaction_running() {
        assert_eq!(writer.advance(&mut journal, &mut host, &|| true).unwrap(), Progress::Paused);
    }
    let saved = writer.saved().unwrap();
    let hours_saved = host.hours;
    host.saves = false;
    assert_eq!(writer.advance(&mut journal, &mut host, &|| false).unwrap(), Progress::Finished);
    drop(writer);
    assert!(host.hours > hours_saved);
    assert_eq!(super::newest(&path).unwrap().saved, Some(saved));
    super::cut_back(&path, saved).expect("discard can return to the last auto-save");
    assert_eq!(recorded(&newest(&path)), hours_saved);
}

fn interrupt_compaction(folder: &Folder, finalizing: bool) -> Revision {
    let (mut writer, mut journal) = compacting_session(folder, Timing::Inline);
    writer.set_finalizing(finalizing);
    let states = keeping_every_state(&writer);
    assert_eq!(writer.advance(&mut journal, &mut Deciding::everything(true), &|| false).unwrap(), Progress::Finished);
    drop(writer);

    let Writes { mut began, ops } = std::mem::take(&mut *states.lock().unwrap());
    for op in ops {
        match op {
            Wrote::Appended(bytes) => began.extend_from_slice(&bytes),
            Wrote::Synced => {}
            Wrote::At(..) | Wrote::Cut(_) => break,
        }
    }
    fs::write(folder.recording(), began).unwrap();
    let file = opened(&folder.recording());
    assert!(recording_format::writer::cycle::Settled::of(&file).unwrap().moving.is_some());
    file.revision()
}

#[test]
fn recorder_oracle_resuming_an_interrupted_compaction_preserves_the_last_saved_revision() {
    let folder = Folder::new("recorder-oracle-saved-before-settle");
    let path = folder.recording();
    let saved = interrupt_compaction(&folder, false);
    let hours_saved = recorded(&newest(&path));
    super::revise(&path, None, None, false).unwrap();
    drop(folder.open(0));
    super::cut_back(&path, saved).expect("discard can return to the saved revision after recovery");
    assert_eq!(recorded(&newest(&path)), hours_saved);
}

#[test]
fn recorder_oracle_a_refresh_after_interrupted_final_compaction_can_continue_the_recording() {
    let source = Folder::new("recorder-oracle-refresh-before-settle");
    interrupt_compaction(&source, true);
    let folder = Folder::new("recorder-oracle-continued-after-refresh");
    let path = folder.recording();
    let options = recorder_forms::rebuild::RebuildOptions { force_stale: ["land.leader-career".to_owned()].into(), ..Default::default() };
    let report = crate::campaign::recorded::rebuild_forms_file(&source.recording(), &path, &options).unwrap();
    assert_eq!(report.rebuilt_groups, recorder_forms::cache::expected_groups().len());

    let mut records = vec![session(), branch(2, 200)];
    records.extend(hours(2, 200..=202, 23));
    records.push(detach(202));
    fixtures::write_journal(&folder.journal(), 1, CAMPAIGN, &[records], true).unwrap();
    let (_, _, progress) = folder.write(1, &mut Deciding::everything(true));
    assert_eq!(progress, Progress::Finished);
    let written = newest(&path);
    assert_eq!(recorded_hours(&written, 1), (100..=139).collect::<Vec<_>>());
    assert_eq!(recorded_hours(&written, 2), [200, 201, 202]);
    assert!(compacted_through_every_hour(&path).unwrap());
}

fn recording_with_unsaved_hours(folder: &Folder) -> Revision {
    let path = folder.recording();
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=105, 19));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], true).unwrap();
    let (_, _, progress) = folder.write(0, &mut Deciding::everything(true));
    assert_eq!(progress, Progress::Finished);
    let first = super::newest(&path).unwrap();
    let saved_revision = first.saved.expect("a revision committed while the game saves is saved");
    assert_eq!(saved_revision, first.revision);

    let mut more = vec![session(), branch(1, 100)];
    more.extend(hours(1, 106..=109, 19));
    fixtures::write_journal(&folder.journal(), 1, CAMPAIGN, &[more], true).unwrap();
    let (_, _, progress) = folder.write(1, &mut Deciding::everything(false));
    assert_eq!(progress, Progress::Finished);
    let mut appending = fs::OpenOptions::new().append(true).open(&path).unwrap();
    io::Write::write_all(&mut appending, &[0x5a; 70_000]).unwrap();
    drop(appending);
    let held = super::newest(&path).unwrap();
    assert_eq!(held.saved, Some(saved_revision), "the unsaved hours keep the saved revision named");
    assert!(held.revision.number > saved_revision.number);
    assert_eq!(recorded(&newest(&path)), 10);
    assert_eq!(newest(&path).records.sessions.len(), 1);
    saved_revision
}

#[test]
fn unsaved_hours_are_appended_in_place_and_cut_back_to_the_saved_revision() {
    let folder = Folder::new("saved");
    let path = folder.recording();
    let saved_revision = recording_with_unsaved_hours(&folder);
    super::cut_back(&path, saved_revision).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len(), saved_revision.length);
    assert_eq!(recorded(&newest(&path)), 6);
    assert_eq!(super::newest(&path).unwrap().revision, saved_revision);
}

#[test]
fn recorder_oracle_a_damaged_save_reports_the_earlier_revision_and_prevents_truncation() {
    use crate::campaign::recorded::{Recorded, Threads};

    let folder = Folder::new("recorder-oracle-damaged-save");
    let path = folder.recording();
    let saved = recording_with_unsaved_hours(&folder);
    assert!(Recorded::open_path_immediate(&path, Threads::Global).unwrap().warnings.is_empty(), "an unfinished append is normal");
    assert!(super::save_recording(&path, CAMPAIGN).unwrap());
    assert_eq!(Recorded::open_path_immediate(&path, Threads::Global).unwrap().index.last().unwrap().last_hour, 109);
    let mut bytes = fs::read(&path).unwrap();
    let root = bytes.len() - recording_format::envelope::FOOTER_BYTES - 2;
    for field in [root + 2, root + 10] {
        bytes[field] ^= 1;
        fs::write(&path, &bytes).unwrap();
        let recovered = Recorded::open_path_immediate(&path, Threads::Global).unwrap();
        assert_eq!(recovered.revision(), saved);
        assert_eq!(recovered.damaged_parts, 1, "a damaged footer bound must be reported");
        drop(recovered);
        assert!(LiveWriter::open_with(&path, SOURCE, 2, recorder_derive::writers()).is_err());
        assert!(fs::read(&path).unwrap() == bytes);
        bytes[field] ^= 1;
    }
    bytes[root] ^= 0x5a;
    fs::write(&path, &bytes).unwrap();
    for opened in [Recorded::open_path_immediate(&path, Threads::Global), Recorded::open_path(&path)] {
        let recovered = opened.unwrap();
        assert_eq!(recovered.revision(), saved);
        assert_eq!(recovered.index.last().unwrap().last_hour, 105);
        assert_eq!(recovered.damaged_parts, 1, "a failed check on a completed revision must be reported");
        assert!(recovered.warnings[0].contains("earlier revision"));
        assert!(recovered.into_history().is_err());
    }
    assert_eq!(Recorded::open_newest(&path).unwrap().damaged_parts, 1);
    assert_eq!(Recorded::from_bytes(bytes.clone(), CAMPAIGN.to_vec()).unwrap().damaged_parts, 1);
    assert!(LiveWriter::open_with(&path, SOURCE, 2, recorder_derive::writers()).is_err());
    assert!(super::revise(&path, None, None, true).is_err());
    assert!(super::cut_back(&path, saved).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_capture_its_producer_left_unfinished_ends_where_its_journal_does() {
    let folder = Folder::new("stopped");
    let path = folder.recording();
    let mut records = vec![session(), branch(1, 100)];
    records.extend(hours(1, 100..=102, 19));
    records.push(branch(2, 200));
    records.extend(hours(2, 200..=201, 19));
    fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records], false).unwrap();
    let mut host = Deciding::everything(false);
    let (writer, _, progress) = folder.write(0, &mut host);
    assert_eq!(progress, Progress::Waiting);
    drop(writer);
    let held = newest(&path);
    assert_eq!(recorded(&held), 3);
    assert!(held.records.cursors.iter().all(|cursor| !cursor.finished), "the capture is under way");

    let cycles = Cycles::new(CODEC).every(1).timed(Timing::Inline);
    let mut writer = LiveWriter::open_for_session(&path, SOURCE, 0, recorder_derive::writers(), cycles, super::Kept::Through(None), true).unwrap();
    assert!(writer.compactions().is_empty(), "recovery should go straight to the final compaction");
    let mut journal = Journal::open(&folder.journal(), 0);
    journal.start(writer.segments()).unwrap();
    let progress = writer.advance(&mut journal, &mut host, &|| false).unwrap();
    assert_eq!(progress, Progress::Waiting);
    assert!(!journal.producing().unwrap());
    writer.finish_stopped(&mut journal, &mut host, "the collector ended before finishing this file").unwrap();
    assert!(writer.finished() && folder.segments().is_empty());
    let written = newest(&path);
    assert_eq!(recorded_hours(&written, 2), [200, 201]);
    let [stop] = written.records.stops.as_slice() else {
        panic!("{:?}", written.records.stops);
    };
    assert_eq!((stop.branch, stop.last_hour, stop.capture), (2, Some(201), 0));
    assert!(written.records.cursors.iter().rev().find(|cursor| cursor.capture == 0).is_some_and(|cursor| cursor.finished));
}

mod definitions {
    use super::*;

    const FIRST: Hour = 100;

    const SPAN: i32 = 36;

    const LEVEL: recorder_derive_framework::framework::definitions::Define =
        recorder_derive_framework::framework::definitions::Define { section: "NTest", name: "LEVEL", form: recorder_derive_framework::framework::definitions::Form::Int32 };

    const PACK: &[u8] = b"7";

    fn levels(facts: &recorder_derive_framework::framework::Facts, _: &Identity, _: &[recorder_derive_framework::framework::Definition]) -> recorder_derive_framework::framework::Definitions {
        let mut pack = vec![0; facts.length as usize];
        let level = facts.read_at(0, &mut pack).ok().and_then(|()| std::str::from_utf8(&pack).ok()?.parse::<i64>().ok()).ok_or_else(|| "not a level".to_owned());
        recorder_derive_framework::framework::Definitions::read_none().with_define(LEVEL, level)
    }

    fn level_table() -> (usize, usize) {
        let kinds = schema().unwrap();
        let derived = recorder_derive::writers().keyed();
        let logs = replay_data::rows::logs();
        let keeps = replay_recording::schema::keeps_last();
        (0..kinds.len())
            .rev()
            .filter(|&table| ![TableId::Campaign.index(), TableId::Clock.index()].contains(&table) && !derived.contains(&table) && !logs[table] && !keeps[table])
            .find_map(|table| kinds[table].iter().position(|&kind| kind == replay_columnar::state::Kind::U64).map(|column| (table, column)))
            .expect("a state table with a U64 column")
    }

    struct Leveled {
        table: &'static [recorder_derive_framework::framework::Output],
        column: usize,
        columns: usize,
    }

    impl recorder_derive_framework::framework::Writer for Leveled {
        fn name(&self) -> &'static str {
            "Leveled"
        }

        fn version(&self) -> u32 {
            1
        }

        fn tables(&self) -> &'static [recorder_derive_framework::framework::Output] {
            self.table
        }

        fn reads(&self) -> &'static [recorder_derive_framework::framework::Read] {
            &[]
        }

        fn hourly(&self) -> bool {
            true
        }

        fn definitions(&self) -> &'static [recorder_derive_framework::framework::Uses] {
            &[recorder_derive_framework::framework::Uses { definition: recorder_derive_framework::framework::Definition::Define(LEVEL), required: true }]
        }

        fn start(&mut self) {}

        fn hour(&mut self, hour: &recorder_derive_framework::framework::Hour<'_>, out: &mut recorder_derive_framework::framework::Rows) -> io::Result<()> {
            use recorder_derive_framework::framework::Value as Set;
            let level = hour.definitions().define(LEVEL.section, LEVEL.name).map_err(|why| invalid(why.to_owned()))?;
            let mut cells = vec![Set::Unrecorded; self.columns];
            cells[self.column] = Set::U64(level as u64 * 1_000_000 + hour.hour as u64);
            out.set(self.table[0].table(), 0, cells);
            Ok(())
        }

        fn save(&self, _: &mut Bytes) -> io::Result<()> {
            Ok(())
        }

        fn load(&mut self, _: &[u8]) -> io::Result<()> {
            Ok(())
        }
    }

    fn leveled(mut writers: recorder_derive_framework::framework::Writers) -> recorder_derive_framework::framework::Writers {
        let (table, column) = level_table();
        let columns = schema().unwrap()[table].len();
        writers.push(Box::new(Leveled { table: Box::leak(Box::new([recorder_derive_framework::framework::Output::State(TableId::ALL[table])])), column, columns }));
        writers.read_definitions_with(levels);
        writers
    }

    struct HeldUntilNeeded {
        held: std::sync::Mutex<()>,
        woken: std::sync::Condvar,
    }

    impl Pace for HeldUntilNeeded {
        fn wait(&self, urgent: &std::sync::atomic::AtomicBool) -> bool {
            let mut held = self.held.lock().unwrap();
            while !urgent.load(std::sync::atomic::Ordering::Acquire) {
                held = self.woken.wait(held).unwrap();
            }
            true
        }

        fn wake(&self) {
            let _held = self.held.lock().unwrap();
            self.woken.notify_all();
        }
    }

    fn opened_writer(folder: &Folder, held: bool) -> LiveWriter {
        let mut cycles = Cycles::new(Codec::Packed).every(SPAN as u64);
        if held {
            cycles.paced(Arc::new(HeldUntilNeeded { held: std::sync::Mutex::new(()), woken: std::sync::Condvar::new() }));
        }
        LiveWriter::open_test(
            &folder.recording(),
            SOURCE,
            0,
            leveled(recorder_derive_framework::framework::Writers::new(Vec::new())),
            cycles,
            crate::campaign::live::Kept::Through(None),
            TestConfig { codec: Codec::Packed, with_forms: false, cadence: Cadence { hours: 12, bytes: u64::MAX } },
        )
        .unwrap()
    }

    pub(super) fn offering(facts: bool) -> Deciding {
        Deciding { facts: facts.then(|| PACK.to_vec()), ..Deciding::everything(true) }
    }

    fn open(path: &Path) -> RecordingFile {
        let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(File::open(path).unwrap());
        RecordingFile::open(read).unwrap()
    }

    fn assert_leveled(path: &Path, spans: i32) {
        let file = open(path);
        let dir = file.run_dir(RunId(0)).unwrap();
        let (table, column) = level_table();
        let at = dir.tables.iter().position(|held| held.spec.table == recording_format::TableId::from(TableId::ALL[table])).expect("the leveled table");
        let column = dir.tables[at].spec.column(recording_format::Field::Value(column as u16)).expect("the leveled column");
        for span in 0..spans {
            let end = FIRST + (span + 1) * SPAN - 1;
            let cells = recording_format::scan::column_at(&file, &dir, at, column, end).unwrap().unwrap_or_default();
            let held: Vec<&recording_format::OwnedCell> = cells.iter().filter(|cell| !matches!(cell, recording_format::OwnedCell::Absent)).collect();
            assert_eq!(held, [&recording_format::OwnedCell::Number(7_000_000 + i64::from(end))], "the leveled row at hour {end}");
        }
    }

    fn write(folder: &Folder, host: &mut Deciding, stop: &dyn Fn() -> bool, held: bool) -> Progress {
        let mut writer = opened_writer(folder, held);
        let mut journal = Journal::open(&folder.journal(), 0);
        journal.start(writer.segments()).unwrap();
        writer.advance(&mut journal, host, stop).unwrap()
    }

    fn levels_by_proof(facts: &recorder_derive_framework::framework::Facts, identity: &Identity, wanted: &[recorder_derive_framework::framework::Definition]) -> recorder_derive_framework::framework::Definitions {
        if identity.verification.unproven().is_some() {
            return recorder_derive_framework::framework::Definitions::read_none().with_define(LEVEL, Ok(8));
        }
        levels(facts, identity, wanted)
    }

    #[test]
    fn a_later_session_the_game_proved_differently_derives_with_its_own_definitions() {
        let folder = Folder::new("defined-by-proof");
        let mut writer = opened_writer(&folder, false);
        let (table, column) = level_table();
        let columns = schema().unwrap()[table].len();
        let mut writers = recorder_derive_framework::framework::Writers::new(Vec::new());
        writers.push(Box::new(Leveled { table: Box::leak(Box::new([recorder_derive_framework::framework::Output::State(TableId::ALL[table])])), column, columns }));
        writers.read_definitions_with(levels_by_proof);
        writer.writers = writers;
        let Spooled::SessionStart(first) = session() else { unreachable!() };
        writer.writers.define_from(&recorder_derive_framework::framework::Facts::held(Arc::new(PACK.to_vec())), &first.identity);
        writer.defined_with = Some((recording_facts::FactSlice::Bytes(Arc::new(PACK.to_vec())), None));
        writer.defined = true;
        assert_eq!(writer.writers.definitions().define(LEVEL.section, LEVEL.name), Ok(7));
        let mut later = first.clone();
        later.id = SESSION + 1;
        later.identity.verification = Verification::Partial {
            reason: "a mod was mounted out of its expected priority order".into(),
            launcher: Default::default(),
            memory: Default::default(),
            loaded: Default::default(),
        };
        let mut content = Vec::new();
        later.identity.encode(&mut content).unwrap();
        let identity = envelope::Identity { schema: envelope::schema_digest(&schema().unwrap()), campaign: CAMPAIGN.to_vec(), content, capture_mode: later.capture_mode.byte() };
        writer.begin(identity, later).unwrap();
        assert_eq!(
            writer.writers.definitions().define(LEVEL.section, LEVEL.name),
            Ok(8),
            "a session whose content the game proved differently derives with definitions bound to it"
        );
        assert!(writer.stale_forms, "with no file open yet, its dashboard forms are renewed when its first run begins");
        writer.file().unwrap();
        writer.renew_stale_forms().unwrap();
        assert!(!writer.stale_forms, "the forms its runs write are bound to the session's own verdict");
    }

    #[test]
    fn a_killed_writer_reading_a_definition_takes_it_up_from_its_recording() {
        let template = Folder::new("defined-template");
        let whole = Folder::new("defined-unbroken");
        let folder = Folder::new("defined-killed");
        let last = FIRST + 3 * SPAN + 9;
        let mut records = vec![session(), branch(1, FIRST)];
        records.extend(hours(1, FIRST..=last, 19));
        records.push(detach(last));
        fixtures::write_journal_every(&template.journal(), 0, CAMPAIGN, &[records], true, SPAN as u32).unwrap();
        for target in [&whole, &folder] {
            target.copy_journal_from(&template);
        }
        assert_eq!(write(&whole, &mut offering(true), &|| false, true), Progress::Finished);
        let expected = fs::read(whole.recording()).unwrap();
        assert_leveled(&whole.recording(), 3);

        let taken = std::cell::Cell::new(0_u32);
        let stop = || {
            taken.set(taken.get() + 1);
            taken.get() >= 55
        };
        assert_eq!(write(&folder, &mut offering(true), &stop, false), Progress::Paused);
        let killed = recorded(&newest(&folder.recording()));
        assert!(killed > 0 && killed < (last - FIRST + 1) as u64, "killed part way: {killed} hours committed");
        assert_eq!(write(&folder, &mut offering(false), &|| false, false), Progress::Finished);
        let resumed = fs::read(folder.recording()).unwrap();
        let differs = resumed.iter().zip(&expected).position(|(a, b)| a != b);
        assert!(resumed == expected, "the resumed file is the unbroken one: {} bytes against {}, first differing at {differs:?}", resumed.len(), expected.len());
    }

    #[test]
    fn a_writer_reading_a_definition_waits_for_facts_still_packing_and_derives_its_first_hours_with_them() {
        let last = FIRST + SPAN + 9;
        let mut records = vec![session(), branch(1, FIRST)];
        records.extend(hours(1, FIRST..=last, 19));
        records.push(detach(last));
        let template = Folder::new("packed-template");
        let (whole, folder) = (Folder::new("packed-from-the-start"), Folder::new("packed-late"));
        fixtures::write_journal_every(&template.journal(), 0, CAMPAIGN, &[records], true, SPAN as u32).unwrap();
        for target in [&whole, &folder] {
            target.copy_journal_from(&template);
        }
        let write_all = |folder: &Folder, host: &mut Deciding, held: bool| {
            let mut writer = opened_writer(folder, held);
            let mut journal = Journal::open(&folder.journal(), 0);
            journal.start(writer.segments()).unwrap();
            let mut waits = 0;
            while writer.advance(&mut journal, host, &|| false).unwrap() != Progress::Finished {
                waits += 1;
                assert!(waits < 100, "the facts landed and the writer still waits");
            }
            waits
        };
        assert_eq!(write_all(&whole, &mut offering(true), true), 0);
        let expected = fs::read(whole.recording()).unwrap();
        let waits = write_all(&folder, &mut Deciding { packing: 5, ..offering(true) }, false);
        assert!(waits > 0, "the first hour waits while the session's facts are packed");
        let written = fs::read(folder.recording()).unwrap();
        let differs = written.iter().zip(&expected).position(|(a, b)| a != b);
        assert!(written == expected, "the first hours are derived with the facts packed after them: {} bytes against {}, first differing at {differs:?}", written.len(), expected.len());
        assert_leveled(&folder.recording(), 1);
    }

    pub(super) fn form_cells(path: &Path, run: RunId, name: &str, hour: Hour) -> Vec<String> {
        let recorded = crate::campaign::recorded::Recorded::open_path(path).unwrap();
        let reader = recorded.reader();
        let mut files: Vec<&RecordingFile> = Vec::new();
        if let Some(primary) = reader.file() {
            files.push(primary);
        }
        files.extend(reader.overlay_files().iter().map(|ov| ov.recording_file()));
        let (file, form) = files
            .into_iter()
            .find_map(|file| {
                file.root()
                    .forms
                    .iter()
                    .position(|decl| decl.name.split('?').next() == Some(name))
                    .map(|pos| (file, pos))
            })
            .expect("the form is declared");
        let dir = file.run_dir(run).unwrap();
        let table = recording_format::TableId::Form(recording_format::FormId(u16::try_from(form).unwrap()));
        let at = dir.tables.iter().position(|held| held.spec.table == table).expect("the form's cells");
        let column = dir.tables[at]
            .spec
            .column(recording_format::Field::Value(1))
            .expect("its bytes");
        let cells = recording_format::scan::column_at(file, &dir, at, column, hour).unwrap().unwrap_or_default();
        cells
            .iter()
            .filter_map(|cell| match cell {
                recording_format::OwnedCell::Bytes(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn refresh_respects_unverified_session_definitions_in_rebuilt_forms() {
        use replay_data::rows::UnitLeaderRow;
        let folder = Folder::new("unverified-rebuild");
        let path = folder.recording();
        let mut first = frame(1, FIRST, 19);
        let leader = UnitLeaderRow { id: 1, reference_type: 7, owner: 3000, kind: 1, skill_valid: 1, skill_level: 3, ..Default::default() };
        first.tables[TableId::UnitLeaders.index()] = TableUpdate::Snapshot(TableRows::UnitLeaders(vec![leader]));
        let records = vec![session(), branch(1, FIRST), Spooled::Frame(first), detach(FIRST)];
        fixtures::record(&path, recorder_derive::writers(), CAMPAIGN, &[records]).unwrap();
        let name = "land.leader-career";
        let written = form_cells(&path, RunId(0), name, FIRST);
        assert!(written.iter().any(|cell| cell.contains(recording_facts::WITHHELD)), "{written:?}");

        let output = folder.0.join("rebuilt.battleplan");
        let options = recorder_forms::rebuild::RebuildOptions { force_stale: [name.to_owned()].into(), ..Default::default() };
        let report = crate::campaign::recorded::rebuild_forms_file(&path, &output, &options).unwrap();
        assert_eq!(report.rebuilt_groups, recorder_forms::cache::expected_groups().len());
        assert_eq!(form_cells(&output, RunId(0), name, FIRST), written, "rebuilding must preserve the refusal from the unverified session");
    }

    pub(super) fn include_leader(records: &mut [Spooled], hour: Hour) {
        use replay_data::rows::UnitLeaderRow;
        for record in records {
            if let Spooled::SessionStart(start) = record {
                start.identity.verification = Verification::Verified { launcher: Default::default(), memory: Default::default() };
            }
            if let Spooled::Frame(frame) = record
                && frame.hour == hour
            {
                let leader = UnitLeaderRow { id: 1, reference_type: 7, owner: 3000, kind: 1, skill_valid: 1, skill_level: 3, ..Default::default() };
                frame.tables[TableId::UnitLeaders.index()] = TableUpdate::Snapshot(TableRows::UnitLeaders(vec![leader]));
            }
        }
    }

    #[test]
    fn the_forms_of_a_run_whose_facts_are_packed_after_its_first_hour_fold_that_hour_with_them() {
        let last = FIRST + 49;
        let mut records = vec![session(), branch(1, FIRST)];
        records.extend(hours(1, FIRST..=last, 19));
        records.push(detach(last));
        include_leader(&mut records, FIRST);
        let write_all = |folder: &Folder, host: &mut Deciding| {
            fixtures::write_journal(&folder.journal(), 0, CAMPAIGN, &[records.clone()], true).unwrap();
            let writers = recorder_derive_framework::framework::Writers::new(vec![Box::new(recorder_derive_world::identity::TagHolders::default())]);
            assert!(writers.wanted().is_empty(), "the writers read no definition");
            let mut writer = LiveWriter::open_with(&folder.recording(), SOURCE, 0, writers).unwrap();
            let mut journal = Journal::open(&folder.journal(), 0);
            journal.start(writer.segments()).unwrap();
            let mut waits = 0;
            while writer.advance(&mut journal, host, &|| false).unwrap() != Progress::Finished {
                waits += 1;
                assert!(waits < 100, "the facts landed and the writer still waits");
            }
            waits
        };
        let (early, late, never) = (Folder::new("forms-packed-from-the-start"), Folder::new("forms-packed-late"), Folder::new("forms-never-packed"));
        assert_eq!(write_all(&early, &mut offering(true)), 0);
        assert!(write_all(&late, &mut Deciding { packing: 5, ..offering(true) }) > 0, "the first hour waits while the session's facts are packed, though no derived writer reads a definition");
        assert_eq!(write_all(&never, &mut offering(false)), 0);
        let cells = |folder: &Folder| form_cells(&folder.recording(), RunId(0), "land.leader-career", FIRST);
        let (early, late, never) = (cells(&early), cells(&late), cells(&never));
        assert!(early.iter().any(|cell| cell.contains("the recording's game facts cannot be read")), "the commander held at the first hour has his skill ceiling answered from the session's own facts: {early:#?}");
        assert!(never.iter().any(|cell| cell.contains(recording_facts::session::NO_CONTENT)), "with no facts it is refused as the facts not held: {never:#?}");
        assert_eq!(late, early, "the facts packed after the first hour fold it as facts held from the start do");
    }

    fn facts_file(folder: &Folder, pack: &[u8]) -> PathBuf {
        let Spooled::SessionStart(start) = session() else { unreachable!("the session's start") };
        let path = folder.0.join(crate::campaign::SESSION_FACTS_FILE);
        fs::write(&path, crate::campaign::encode_session_facts(&start.identity, pack).unwrap()).unwrap();
        path
    }

    #[test]
    fn a_writer_reading_a_definition_taken_over_reads_the_recording_s_facts_or_the_repacked_file() {
        let last = FIRST + 3 * SPAN + 9;
        let mut records = vec![session(), branch(1, FIRST)];
        records.extend(hours(1, FIRST..=last, 19));
        records.push(detach(last));
        let template = Folder::new("taken-over-template");
        fixtures::write_journal_every(&template.journal(), 0, CAMPAIGN, &[records], true, SPAN as u32).unwrap();
        let taken = std::cell::Cell::new(0_u32);
        let stop = || {
            taken.set(taken.get() + 1);
            taken.get() >= 55
        };
        let late = FIRST + 2 * SPAN + 4;
        for arrives in [None, Some(late)] {
            let (whole, folder) = (Folder::new("taken-over-unbroken"), Folder::new("taken-over"));
            for target in [&whole, &folder] {
                target.copy_journal_from(&template);
            }
            let by_file = |folder: &Folder, pack: &[u8]| Deciding { facts_file: Some(facts_file(folder, pack)), facts_after: arrives, ..Deciding::everything(true) };
            assert_eq!(write(&whole, &mut by_file(&whole, PACK), &|| false, true), Progress::Finished);
            let expected = fs::read(whole.recording()).unwrap();

            taken.set(0);
            assert_eq!(write(&folder, &mut by_file(&folder, PACK), &stop, false), Progress::Paused);
            let killed = recorded(&newest(&folder.recording()));
            assert!(killed > 0 && killed < (last - FIRST + 1) as u64, "stopped part way: {killed} hours committed");
            assert_eq!(open(&folder.recording()).fact(SESSION_FACTS).unwrap().is_none(), arrives.is_some());
            let repacked = if arrives.is_some() { PACK } else { b"9".as_slice() };
            assert_eq!(write(&folder, &mut by_file(&folder, repacked), &|| false, false), Progress::Finished);
            let resumed = fs::read(folder.recording()).unwrap();
            let differs = resumed.iter().zip(&expected).position(|(a, b)| a != b);
            assert!(resumed == expected, "facts arriving {arrives:?}: the taken-over file is the unbroken one: {} bytes against {}, first differing at {differs:?}", resumed.len(), expected.len());
            if arrives.is_none() {
                assert_leveled(&folder.recording(), 3);
            }
        }
    }
}

