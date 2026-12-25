use replay::campaign::recorded::Recorded;
use replay_capture_spool::spool::{FileBackend, Record, Recovered, Recovery, SealedRecord, SegmentedSpool, Tail, encode_record};
use replay_columnar::{envelope, manifest::Status};
use replay_data::{cadence, format::FormatVersion, scope::{CaptureMode, records}, rows::{DeltaRow, RailCooldownRow, Recorded as Cell, TABLE_COUNT, TableId, TableRows}, sliced::SliceUpdate};
use replay_frame::frame::{BaselineRetention, FrameDecoder, FrameEncoder, FrameInput, Metrics, TableInput, TableView};
use replay_journal::{capture::{Capture, Stop}, columnar_journal::{Journal, JournalWriter, Record as Written, Source, Witness, segments}, native_frame::{FrameWriter, OneThread, RowFrame}, schema::schema};
use replay_recording::{control::ControlRecord, identity::IdentityCodec};
use std::{collections::{BTreeMap, BTreeSet}, fs, io, path::Path, sync::Arc};

const ALWAYS: [TableId; 12] = [
    TableId::Clock, TableId::Campaign, TableId::Players, TableId::LocalPlayer, TableId::LexicalTokens, TableId::Countries, TableId::CountryLinks, TableId::CountryAppearance,
    TableId::Politics, TableId::PoliticalParties, TableId::Autonomy, TableId::ReservedCountryNaming,
];

fn spooled(table: TableId) -> bool {
    ALWAYS.contains(&table) || table.index() % 5 == 3
}

fn is_owned(table: TableId) -> bool {
    spooled(table) && table.index() % 2 == 1 && table != TableId::RailCooldowns
}

fn rail(r: &mut Random, cooldowns: &mut BTreeMap<u32, i32>, hour: i32) -> TableRows {
    for province in 1..60 {
        match r.below(20) {
            0 => { cooldowns.remove(&province); }
            1 | 2 => { cooldowns.insert(province, r.below(500) as i32); }
            _ => {}
        }
    }
    TableRows::RailCooldowns(cooldowns.iter().map(|(&province, &cooldown_ticks)| RailCooldownRow {
        province, cooldown_ticks, building: Cell::Value(None), selection: Cell::Value(None), selection_hour: Cell::Value((hour % 9 != 0).then_some(hour)), building_bound: Cell::Value(None),
    }).collect())
}

fn retention(table: TableId) -> BaselineRetention {
    match table.index() % 2 {
        _ if spooled(table) => BaselineRetention::Full,
        0 => BaselineRetention::Meta,
        _ => BaselineRetention::Drop,
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn GetThreadTimes(thread: isize, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

fn thread_ns() -> u64 {
    let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
    unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut exited, &mut kernel, &mut user) };
    (kernel + user) * 100
}

#[derive(Clone, Copy)]
struct Watch(u64, std::time::Instant);

impl Watch {
    fn start() -> Self {
        let thread = thread_ns();
        Self(thread, std::time::Instant::now())
    }
    fn stop(self, spent: &mut Spent) {
        let clock = self.1.elapsed().as_nanos() as u64;
        spent.0 += clock;
        spent.1 += thread_ns() - self.0;
    }
}

#[derive(Clone, Copy, Default)]
struct Spent(u64, u64);

impl std::fmt::Display for Spent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} us of the clock, {} of the thread", self.0 / 1000, self.1 / 1000)
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, most: u64) -> u64 {
        self.next() % most
    }
}

fn field(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn put_rows(out: &mut Vec<u8>, rows: &TableRows) -> io::Result<()> {
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    let mut bytes = Vec::new();
    rows.encode_rows(&mut bytes)?;
    field(out, &bytes);
    Ok(())
}

fn tells_all(rows: &TableRows) -> bool {
    rows.iter().all(|row| row.not_recorded_fields() == 0) && rows.encode_rows(&mut Vec::new()).is_ok()
}

fn keys(rows: &TableRows) -> Vec<u128> {
    rows.capture(|held| (0..held.len()).map(|at| held.key(at)).collect())
}

fn only(rows: &TableRows, wanted: impl Fn(u128) -> bool) -> io::Result<TableRows> {
    let gone: Vec<u128> = keys(rows).into_iter().filter(|&key| !wanted(key)).collect();
    let none: &[DeltaRow] = &[];
    rows.try_clone()?.apply_delta_validated(none, &gone)
}

fn differing(rows: &TableRows, last: &TableRows) -> Vec<u128> {
    let (now, before) = (keys(rows), keys(last));
    let changed = rows.capture_pair(last, |held| {
        now.iter().enumerate().filter(|&(at, key)| before.binary_search(key).map_or(true, |old| held.differing(at, old) != 0)).map(|(_, &key)| key).collect::<Vec<_>>()
    }).expect("one table");
    let mut all: BTreeSet<u128> = changed.into_iter().collect();
    all.extend(before.iter().filter(|key| now.binary_search(key).is_err()));
    all.into_iter().collect()
}

fn slice(r: &mut Random, table: TableId, rows: &TableRows, last: &TableRows, may_keep: bool, may_range: bool) -> io::Result<SliceUpdate> {
    let mut named = differing(rows, last);
    for key in keys(rows) {
        if r.below(9) == 0 {
            named.push(key);
        }
    }
    named.sort_unstable();
    named.dedup();
    let shift = table.key_bits().saturating_sub(32);
    let owner = |key: u128| (key >> shift) as u32;
    match r.below(4) {
        0 => {
            let mut owners: Vec<u32> = named.iter().map(|&key| owner(key)).collect();
            owners.dedup();
            let fresh = only(rows, |key| owners.binary_search(&owner(key)).is_ok())?;
            Ok(SliceUpdate { ranges: Vec::new(), owners, keys: Vec::new(), kept_masks: Vec::new(), rows: fresh })
        }
        1 if may_range && !named.is_empty() && *named.last().unwrap() < u128::MAX => {
            let middle = named[named.len() / 2];
            let mut ranges = vec![named[0]..middle, middle..*named.last().unwrap() + 1];
            ranges.retain(|range| range.start < range.end);
            let fresh = only(rows, |key| ranges.iter().any(|range| range.contains(&key)))?;
            Ok(SliceUpdate::ranged(ranges, fresh))
        }
        2 if may_keep => {
            let fresh = only(rows, |key| named.binary_search(&key).is_ok())?;
            let before = keys(last);
            let kept = fresh.capture_pair(last, |held| (0..held.len()).map(|at| before.binary_search(&held.key(at)).map_or(0, |old| !held.differing(at, old) & table.full_mask())).collect()).expect("one table");
            Ok(SliceUpdate::keyed_masked(named, fresh, kept))
        }
        _ => {
            let fresh = only(rows, |key| named.binary_search(&key).is_ok())?;
            Ok(SliceUpdate::keyed(named, fresh))
        }
    }
}

fn put_changed(out: &mut Vec<u8>, told: &TableRows, kept: &[u64], rows: &TableRows, last: &TableRows) -> io::Result<()> {
    let count = |out: &mut Vec<u8>, count: usize| out.extend_from_slice(&(count as u32).to_le_bytes());
    let now = keys(rows);
    let gone: Vec<u128> = keys(last).into_iter().filter(|key| now.binary_search(key).is_err()).collect();
    count(out, gone.len());
    gone.iter().for_each(|key| out.extend_from_slice(&key.to_le_bytes()));
    count(out, kept.len());
    kept.iter().for_each(|mask| out.extend_from_slice(&mask.to_le_bytes()));
    put_rows(out, told)
}

#[derive(Default)]
struct Forms([u64; 12]);

fn hours(recording: &str, folder: &str, seed: u64, limit: usize, map: bool) -> io::Result<()> {
    let recorded = Recorded::open_newest(Path::new(recording))?;
    let folder = Path::new(folder);
    let rust = folder.join("rust");
    fs::create_dir_all(&rust)?;
    let r = &mut Random(seed);
    let (mut given, mut forms, mut refused) = (b"R6GIVEN1".to_vec(), Forms::default(), 0_u64);
    let mut session = recorded.sessions[0].clone();
    if map {
        session.capture_mode = CaptureMode::Map;
    }
    let mut content = Vec::new();
    session.identity.encode(&mut content)?;
    let identity = envelope::Identity { schema: envelope::schema_digest(&schema()?), campaign: recorded.campaign_id.clone(), content: content.clone(), capture_mode: session.capture_mode.byte() };
    let mut encoded = Vec::new();
    session.encode(&mut encoded)?;
    let capture = Capture {
        campaign_id: recorded.campaign_id.clone(), content, capture_mode: session.capture_mode.byte(), sessions: vec![encoded], run_sessions: Vec::new(), stop: None,
        format: FormatVersion::CURRENT.version(), journaled: 0, controls: Vec::new(),
    };
    field(&mut given, &identity.chain_bytes()?);
    field(&mut given, &capture.write_with(&[])?);
    field(&mut given, &encode_record(&Record::SessionStart(session.clone()))?);
    for table in TableId::ALL {
        given.push(u8::from(spooled(table)));
    }
    let mut journal = JournalWriter::create(&rust, 0, &identity.chain_bytes()?, &capture)?;
    let mut spool = SegmentedSpool::new(FileBackend::ordered(&rust)?);
    let mut encoder = FrameEncoder::new();
    encoder.set_unencoded_filter(Some(|table| !spooled(table)));
    let mut writer = FrameWriter::new()?;
    let mut last: Vec<Option<Arc<TableRows>>> = vec![None; TABLE_COUNT];
    let (mut done, mut ordinal, mut before, mut cooldowns) = (0, 0_u32, None, BTreeMap::new());
    // What was said of a table that is not there whole. As long as nobody reads it, that is said again.
    let mut left: Vec<Option<TableView>> = (0..TABLE_COUNT).map(|_| None).collect();
    let (mut spent, mut first_hour) = (Spent::default(), Spent::default());
    'all: for span in &recorded.index {
        let mut start = recorded.branches.iter().find(|branch| branch.id == span.branch).expect("a run's branch").clone();
        start.session = session.id;
        let told = encode_record(&Record::BranchStart(start.clone()))?;
        for hour in span.first_hour..=span.last_hour {
            if done == limit {
                break 'all;
            }
            done += 1;
            let frame = recorded.frame(span, hour, &TableId::ALL)?;
            let follows = before == Some((span.branch, hour - 1));
            let restarts = !follows || (seed != 0 && r.below(150) == 0);
            let witness = (r.below(8) != 0).then(|| Witness { qpc: r.next(), load_signal: (r.below(2) == 0).then(|| r.next() as i64) });
            given.push(1);
            given.push(u8::from(restarts));
            field(&mut given, &told);
            given.extend_from_slice(&hour.to_le_bytes());
            given.push(match witness { None => 0, Some(Witness { load_signal: None, .. }) => 1, _ => 2 });
            given.extend_from_slice(&witness.map_or(0, |witness| witness.qpc).to_le_bytes());
            given.extend_from_slice(&witness.and_then(|witness| witness.load_signal).unwrap_or(0).to_le_bytes());
            let mut metrics = Metrics { total_ns: r.below(1 << 40), pool_bytes: r.below(1 << 30), dropped_frames: r.below(3), ..Metrics::default() };
            [metrics.total_ns, metrics.pool_bytes, metrics.dropped_frames].iter().for_each(|number| given.extend_from_slice(&number.to_le_bytes()));
            let mut tables = Vec::with_capacity(TABLE_COUNT);
            for table in TableId::ALL {
                let at = table.index();
                if map && !table.retired() && !records(session.capture_mode, table) {
                    // The units say something all the same, and it is left out.
                    metrics.table_ns[at] = 1 + r.below(1 << 20);
                    given.extend_from_slice(&metrics.table_ns[at].to_le_bytes());
                    let whole = match &*frame.tables[at] { TableView::Complete(rows) if r.below(8) == 0 && tells_all(rows) => Some(rows.try_clone()?), _ => None };
                    forms.0[0] += 1;
                    if let Some(rows) = whole {
                        given.push(1);
                        put_rows(&mut given, &rows)?;
                        tables.push(TableView::Complete(rows).into());
                    } else {
                        given.push(5);
                        field(&mut given, b"nobody asked");
                        tables.push(TableView::Unavailable { reason: "nobody asked".to_owned() }.into());
                    }
                    continue;
                }
                if seed != 0 && cadence::is_staggered(table) && !table.retired() && records(session.capture_mode, table) && r.below(4) == 0
                    && let Some(view) = if restarts { None } else { left[at].as_ref() }
                {
                    // Nobody reads it this hour. The time is no word of the collector's, and it is dropped.
                    given.extend_from_slice(&r.below(3).to_le_bytes());
                    given.push(6);
                    forms.0[11] += 1;
                    tables.push(view.clone().into());
                    continue;
                }
                if seed != 0 && restarts && cadence::is_staggered(table) && !table.retired() && records(session.capture_mode, table) && r.below(40) == 0 {
                    given.extend_from_slice(&0_u64.to_le_bytes());
                    given.push(6);
                    forms.0[11] += 1;
                    let view = TableView::Unavailable { reason: "staggered cache empty on new branch; full refresh required".to_owned() };
                    left[at] = Some(view.clone());
                    tables.push(view.into());
                    continue;
                }
                let kept_time = !table.retired() && records(session.capture_mode, table) && r.below(4) != 0;
                metrics.table_ns[at] = if kept_time { 1 + r.below(1 << 20) } else { 0 };
                given.extend_from_slice(&metrics.table_ns[at].to_le_bytes());
                let made = (table == TableId::RailCooldowns && seed != 0).then(|| TableView::Complete(rail(r, &mut cooldowns, hour)));
                let input: TableInput = match made.as_ref().unwrap_or(&*frame.tables[at]) {
                    TableView::Complete(rows) => {
                        let mut rows = rows.try_clone()?;
                        rows.round_to_display();
                        let same = encoder.republish_token(table, span.branch, hour, restarts).map(|(token, _)| token);
                        let part = encoder.slice_meta(table, span.branch, hour, restarts).map(|(token, _)| token);
                        let holds = writer.tables()[at].status() == Status::Complete;
                        let untracked = encoder.untracked_slice_token(table, span.branch, hour, restarts).filter(|_| holds && !spooled(table) && part.is_none() && same.is_none());
                        let known = last[at].clone().filter(|_| holds);
                        let is_same = known.as_ref().is_some_and(|known| **known == rows);
                        let chance = if seed == 0 { 0 } else { r.below(10) };
                        if let (Some(token), true, 0..7) = (same, is_same, chance) {
                            given.push(2);
                            forms.0[2] += 1;
                            TableInput::ComparedEqual(token)
                        } else if known.is_some() && chance == 7 && cadence::is_staggered(table) && encoder.can_carry(table, span.branch, hour, restarts) {
                            // Its last telling stays the one that the next stands on, and the time is dropped.
                            metrics.table_ns[at] = 0;
                            given.push(6);
                            forms.0[11] += 1;
                            TableView::Unavailable { reason: cadence::SKIPPED_REASON.to_owned() }.into()
                        } else if chance == 9 && r.below(12) == 0 && rows.len() > 2 && tells_all(&rows) {
                            rows.truncate(rows.len() / 2);
                            given.push(4);
                            given.extend_from_slice(&7_u32.to_le_bytes());
                            put_rows(&mut given, &rows)?;
                            forms.0[4] += 1;
                            TableView::Truncated { rows, missing: 7 }.into()
                        } else if let (true, false, Some(token), Some(known)) = (is_owned(table) && chance < 8, is_same, same, &known)
                            && token.allows_row_updates() && encoder.shared_baseline(table).is_none() && keys(known) == keys(&rows) && tells_all(&rows)
                        {
                            let named = differing(&rows, known);
                            let indices = keys(&rows).iter().enumerate().filter(|(_, key)| named.binary_search(key).is_ok()).map(|(at, _)| at).collect();
                            let update = SliceUpdate::keyed(named.clone(), only(&rows, |key| named.binary_search(&key).is_ok())?);
                            given.push(3);
                            put_changed(&mut given, &update.rows, &[], &rows, known)?;
                            forms.0[9] += 1;
                            last[at] = Some(Arc::new(rows.try_clone()?));
                            TableInput::ComparedChanges { token, indices, rows: only(&rows, |key| named.binary_search(&key).is_ok())? }
                        } else if let (true, Some(token), Some(known)) = (table == TableId::RailCooldowns && seed != 0 && chance < 8, part, &known) {
                            let value = (hour % 9 != 0).then_some(hour);
                            let mut filled = known.try_clone()?;
                            filled.fill_optional_i32(3, value)?;
                            let named = differing(&rows, &filled);
                            let update = SliceUpdate::keyed(named.clone(), only(&rows, |key| named.binary_search(&key).is_ok())?);
                            given.push(3);
                            put_changed(&mut given, &rows, &[], &rows, known)?;
                            forms.0[10] += 1;
                            last[at] = Some(Arc::new(rows.try_clone()?));
                            TableInput::UniformOptionalI32 { token, column: 3, value, update: Arc::new(update) }
                        } else {
                            let update = match (part.or(untracked), &known) {
                                (Some(token), Some(known)) if chance < 8 && table.key_bits() > 0 && tells_all(&rows) => {
                                    let named = if seed == 0 { differing(&rows, known) } else { Vec::new() };
                                    let update = if seed == 0 { SliceUpdate::keyed(named.clone(), only(&rows, |key| named.binary_search(&key).is_ok())?) } else { slice(r, table, &rows, known, !spooled(table) && retention(table) != BaselineRetention::Full, !token.is_untracked())? };
                                    let fits = match encoder.shared_baseline(table) { Some(held) => update.fits(held), None => update.fits_meta(table) };
                                    (fits && (seed == 0 || !update.rows.is_empty())).then_some((token, update))
                                }
                                _ => None,
                            };
                            last[at] = Some(Arc::new(rows.try_clone()?));
                            if let Some((token, update)) = update {
                                given.push(3);
                                put_changed(&mut given, &update.rows, &update.kept_masks, &rows, known.as_ref().expect("it is told in part"))?;
                                forms.0[3] += 1;
                                if !update.kept_masks.is_empty() { forms.0[7] += 1 }
                                if token.is_untracked() { forms.0[8] += 1 }
                                TableInput::SliceUpdate { token, update: Arc::new(update) }
                            } else if tells_all(&rows) {
                                given.push(1);
                                put_rows(&mut given, &rows)?;
                                forms.0[1] += 1;
                                if is_owned(table) { TableView::Complete(rows).into() } else { TableInput::SharedComplete(Arc::new(rows)) }
                            } else {
                                given.push(5);
                                field(&mut given, b"some columns are not recorded");
                                forms.0[6] += 1;
                                TableView::Unavailable { reason: "some columns are not recorded".to_owned() }.into()
                            }
                        }
                    }
                    TableView::Truncated { .. } | TableView::NotRecorded { .. } if table.retired() || !records(session.capture_mode, table) => {
                        given.push(0);
                        forms.0[0] += 1;
                        TableView::NotRecorded { mode: session.capture_mode }.into()
                    }
                    TableView::NotRecorded { .. } | TableView::Truncated { .. } => {
                        given.push(5);
                        field(&mut given, b"not in this recording");
                        forms.0[5] += 1;
                        TableView::Unavailable { reason: "not in this recording".to_owned() }.into()
                    }
                    TableView::Unavailable { reason } => {
                        given.push(5);
                        field(&mut given, reason.as_bytes());
                        forms.0[5] += 1;
                        TableView::Unavailable { reason: reason.clone() }.into()
                    }
                };
                left[at] = match &input {
                    TableInput::Sampled(view @ TableView::Truncated { .. }) => Some(view.clone()),
                    TableInput::Sampled(view @ TableView::Unavailable { reason }) if reason != cadence::SKIPPED_REASON => Some(view.clone()),
                    _ => None,
                };
                tables.push(input);
            }
            let tables: Box<[TableInput; TABLE_COUNT]> = tables.into_boxed_slice().try_into().expect("every table");
            let mut input = FrameInput { branch: span.branch, hour, tables: *tables, metrics };
            input.scope_to(session.capture_mode);
            let took = if restarts { &mut first_hour } else { &mut spent };
            let watch = Watch::start();
            let mut prepared = encoder.prepare_contained_keeping(input, restarts, &mut std::array::from_fn(|_| None), spooled, |_, error| {
                refused += 1;
                Ok(format!("refused: {error}"))
            })?;
            if restarts {
                writer = FrameWriter::new()?;
            }
            let ready = writer.hour_on(prepared.input(), &[], Some(RowFrame { baselines: Some(&encoder), keyframe: prepared.frame().keyframe(), changed: prepared.changed_rows() }), &OneThread)?;
            let encoded = prepared.take_frame_keeping(spooled)?;
            watch.stop(took);
            let rotates = restarts || encoded.keyframe();
            let mut records = Vec::new();
            if rotates {
                records.push(SealedRecord::context(Record::SessionStart(session.clone()))?);
                records.push(SealedRecord::context(Record::BranchStart(start.clone()))?);
            }
            if let Some(witness) = witness {
                records.push(SealedRecord::context(Record::Control(ControlRecord::ClockWitness { session: session.id, qpc: witness.qpc, hour, load_signal: witness.load_signal }))?);
            }
            records.push(SealedRecord::frame(encoded)?);
            if rotates {
                spool.finish_segment()?;
                spool.start_sealed_segment(records)?;
            } else {
                records.into_iter().try_for_each(|record| spool.append_sealed(record))?;
            }
            let watch = Watch::start();
            encoder.commit_retiring_mode(prepared, retention)?;
            watch.stop(took);
            if restarts {
                let _ = journal.next_segment()?;
                journal.run(span.branch, if follows { envelope::epoch::WRITE_FAILURE } else { envelope::epoch::GAP }, hour)?;
                ordinal = 0;
            }
            let sections: Vec<u8> = ready.sections().flat_map(|(_, section)| section.iter().copied()).collect();
            journal.hour(witness, &ready.manifest, &[&sections])?;
            let watch = Watch::start();
            writer.commit(ready)?;
            watch.stop(took);
            ordinal += 1;
            if ordinal % envelope::UNIT_ORDINALS == 0 {
                let _ = journal.next_segment()?;
            }
            before = Some((span.branch, hour));
        }
    }
    let detach = Record::Control(ControlRecord::Detach { session: session.id, last_hour: before.map(|(_, hour)| hour) });
    given.push(0);
    field(&mut given, &encode_record(&detach)?);
    spool.append_sealed(SealedRecord::context(detach.clone())?)?;
    spool.finish_segment()?;
    journal.controls(&[encode_record(&detach)?])?;
    journal.finish(Some(&Stop { branch: 7, last_hour: Some(-4), reason: "the end".to_owned() }))?;
    fs::write(folder.join("given"), &given)?;
    let names = ["left out", "whole", "unchanged", "in part", "truncated", "unavailable", "without all columns", "in part with columns left out", "in part for the recording alone", "rows replaced", "one number for a whole column", "not read"];
    println!("{done} hours, {refused} tables refused");
    println!("time: first hours {first_hour}, later hours {spent}");
    names.iter().zip(forms.0).for_each(|(name, count)| println!("  {name}: {count}"));
    Ok(())
}

fn tell(recovery: &Recovery<Recovered>) -> io::Result<String> {
    let mut out = format!("good {} records {} damage {}\n", recovery.valid_bytes, recovery.records.len(), recovery.damage.as_deref().unwrap_or("-"));
    let mut clock = FrameDecoder::for_tables(&[TableId::Clock]);
    for record in &recovery.records {
        let line = match record {
            Recovered::Frame(frame) => {
                let signal = match &*clock.advance(&frame.frame()?)?.tables[0] {
                    TableView::Complete(TableRows::Clock(rows)) => rows.first().map(|row| row.play_session_started_at),
                    _ => None,
                };
                format!("frame {} {} {} {} {}", frame.branch, frame.hour, u8::from(frame.keyframe), frame.placement.offset, signal.map_or("-".to_owned(), |signal| signal.to_string()))
            }
            other => {
                if matches!(other, Recovered::SessionStart(_) | Recovered::BranchStart(_)) {
                    clock = FrameDecoder::for_tables(&[TableId::Clock]);
                }
                let again = match other {
                    Recovered::SessionStart(session) => Record::SessionStart(session.clone()),
                    Recovered::BranchStart(start) => Record::BranchStart(start.clone()),
                    Recovered::Gap(gap) => Record::Gap(gap.clone()),
                    Recovered::Control(control) => Record::Control(control.clone()),
                    Recovered::Frame(_) => unreachable!(),
                };
                format!("record {:08x}", crc32fast::hash(&encode_record(&again)?))
            }
        };
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

fn spool_told(bytes: &[u8]) -> io::Result<String> {
    let tail: Tail<Recovered> = Tail::default();
    let found = tail.finish(&mut io::Cursor::new(bytes), bytes.len(), Recovered::keep, |_| Ok(()))?.expect("nothing was held before");
    tell(&found)
}

fn journal_told(folder: &Path) -> String {
    let mut journal = Journal::open_read_only(folder, 0);
    let mut out = String::new();
    let mut read = || -> io::Result<()> {
        journal.start(0)?;
        while let Some(record) = journal.record()? {
            let line = match record {
                Written::Begin { identity, capture } => format!("begin {:08x} {:08x} {}", crc32fast::hash(identity), crc32fast::hash(capture), Capture::read(capture)?.sessions.len()),
                Written::Run { branch, epoch, first_hour } => format!("run {branch} {epoch} {first_hour}"),
                Written::Hour { witness, manifest, mut sections } => {
                    let mut all = Vec::new();
                    sections.read_all(&mut all)?;
                    format!("hour {} {:08x} {} {:08x}", witness.map_or("-".to_owned(), |seen| format!("{} {}", seen.qpc, seen.load_signal.map_or("-".to_owned(), |signal| signal.to_string()))), crc32fast::hash(manifest), all.len(), crc32fast::hash(&all))
                }
                Written::Controls(records) => format!("controls {}", records.iter().map(|record| format!("{:08x}", crc32fast::hash(record))).collect::<Vec<_>>().join(" ")),
                Written::Next => "next".to_owned(),
                Written::Finish { stop } => stop.map_or("finish".to_owned(), |stop| format!("finish {} {} {}", stop.branch, stop.last_hour.unwrap_or(0), stop.reason)),
            };
            out.push_str(&line);
            out.push('\n');
            journal.advance();
        }
        if let Some((segment, good)) = journal.damage()? {
            out.push_str(&format!("damage {segment} {good}\n"));
        }
        Ok(())
    };
    if let Err(error) = read() {
        out.push_str(&format!("refused: {error}\n"));
    }
    out
}

fn damaged(folder: &str, seed: u64, count: u64) -> io::Result<()> {
    let folder = Path::new(folder);
    let rust = folder.join("rust");
    let mut names: Vec<String> = fs::read_dir(&rust)?.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned())).collect::<io::Result<_>>()?;
    names.sort();
    let (spools, _): (Vec<_>, Vec<_>) = names.iter().partition(|name| name.starts_with("spool."));
    let r = &mut Random(seed);
    let (mut cases, mut told) = (String::new(), String::new());
    let work = folder.join("damaged-rust");
    for case in 0..count {
        let in_spool = r.below(2) == 0;
        let journals = segments(&rust)?;
        let name = if in_spool { spools[r.below(spools.len() as u64) as usize].clone() } else { journals[r.below(journals.len() as u64) as usize].2.file_name().unwrap().to_string_lossy().into_owned() };
        let mut bytes = fs::read(rust.join(&name))?;
        let near = if r.below(3) == 0 { r.below((bytes.len() as u64).min(64)) } else { r.below(bytes.len() as u64) };
        let flips = r.below(2) == 0;
        let by = 1 + r.below(255) as u8;
        if flips { bytes[near as usize] ^= by } else { bytes.truncate(near as usize) }
        cases.push_str(&format!("{name} {near} {}\n", if flips { by } else { 0 }));
        told.push_str(&format!("case {case} {name} {near}\n"));
        if in_spool {
            told.push_str(&spool_told(&bytes)?);
        } else {
            let _ = fs::remove_dir_all(&work);
            fs::create_dir_all(&work)?;
            for (_, _, path) in &journals { fs::hard_link(path, work.join(path.file_name().unwrap())).or_else(|_| fs::copy(path, work.join(path.file_name().unwrap())).map(drop))?; }
            fs::remove_file(work.join(&name))?;
            fs::write(work.join(&name), &bytes)?;
            told.push_str(&journal_told(&work));
        }
    }
    let _ = fs::remove_dir_all(&work);
    fs::write(folder.join("cases"), cases)?;
    fs::write(folder.join("damaged.rust"), &told)?;
    println!("{count} cases, {} lines", told.lines().count());
    Ok(())
}

fn tables_told(bytes: &[u8]) -> io::Result<String> {
    let tail: Tail<Record> = Tail::default();
    let found = tail.finish(&mut io::Cursor::new(bytes), bytes.len(), |record, _| record, |_| Ok(()))?.expect("nothing was held before");
    let mut out = String::new();
    let mut decoder = FrameDecoder::new();
    for record in &found.records {
        let frame = match record {
            Record::Frame(frame) => frame,
            Record::SessionStart(_) | Record::BranchStart(_) => {
                decoder = FrameDecoder::new();
                continue;
            }
            _ => continue,
        };
        let decoded = decoder.advance(frame)?;
        let (mut words, mut reasons) = (Vec::new(), BTreeSet::new());
        for table in TableId::ALL {
            let mut rows_of = |tag: u8, rows: &TableRows| -> io::Result<()> {
                words.push(tag);
                if let Err(error) = rows.validate_keys() {
                    words.extend_from_slice(&(rows.len() as u32).to_le_bytes());
                    reasons.insert(format!("rows were read that cannot be written: {error}"));
                    return Ok(());
                }
                let mut held = Vec::new();
                rows.encode_rows(&mut held)?;
                words.extend_from_slice(&(rows.len() as u32).to_le_bytes());
                words.extend_from_slice(&crc32fast::hash(&held).to_le_bytes());
                Ok(())
            };
            match &*decoded.tables[table.index()] {
                TableView::Complete(rows) => rows_of(1, rows)?,
                TableView::Truncated { rows, missing } => {
                    rows_of(2, rows)?;
                    words.extend_from_slice(&missing.to_le_bytes());
                }
                TableView::Unavailable { reason } => {
                    words.push(3);
                    reasons.insert(reason.clone());
                }
                TableView::NotRecorded { .. } => words.push(4),
            }
        }
        out.push_str(&format!("tables {} {:08x} {}\n", decoded.hour, crc32fast::hash(&words), reasons.into_iter().collect::<Vec<_>>().join(" / ")));
        let metrics = &decoded.metrics;
        let times: Vec<u8> = metrics.table_ns.iter().flat_map(|time| time.to_le_bytes()).collect();
        out.push_str(&format!("metrics {} {} {} {:08x}\n", metrics.total_ns, metrics.pool_bytes, metrics.dropped_frames, crc32fast::hash(&times)));
        if let TableView::Complete(TableRows::CountryFuel(rows)) = &*decoded.tables[TableId::CountryFuel.index()] {
            let whole = TableRows::CountryFuel(replay_frame::rows::with_demand_parts(rows, &decoded.tables[TableId::FuelDemandParts.index()], FormatVersion::CURRENT)?);
            let mut held = Vec::new();
            whole.encode_rows(&mut held)?;
            out.push_str(&format!("demand {} {:08x}\n", whole.len(), crc32fast::hash(&held)));
        }
    }
    Ok(out)
}

fn resealed(folder: &str, seed: u64, count: u64) -> io::Result<()> {
    let folder = Path::new(folder);
    let mut spools: Vec<String> = fs::read_dir(folder.join("rust"))?.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned())).collect::<io::Result<_>>()?;
    spools.retain(|name| name.starts_with("spool."));
    spools.sort();
    let r = &mut Random(seed);
    let (mut cases, mut told) = (String::new(), String::new());
    for case in 0..=count {
        let name = &spools[r.below(spools.len() as u64) as usize];
        let mut bytes = fs::read(folder.join("rust").join(name))?;
        let (mut places, mut at) = (Vec::new(), 0_usize);
        while at < bytes.len() {
            let length = u32::from_le_bytes(bytes[at + 6..at + 10].try_into().unwrap()) as usize;
            places.push((at, length));
            at += 14 + length;
        }
        let (at, length) = places[r.below(places.len() as u64) as usize];
        let most = if r.below(2) == 0 { length as u64 } else { (length as u64).min(5000) };
        let within = at + 14 + r.below(most) as usize;
        let by = if case == 0 { 0 } else { 1 + r.below(255) as u8 };
        bytes[within] ^= by;
        let sum = crc32fast::hash(&bytes[at + 14..at + 14 + length]);
        bytes[at + 10..at + 14].copy_from_slice(&sum.to_le_bytes());
        cases.push_str(&format!("{name} {at} {length} {within} {by}\n"));
        told.push_str(&format!("case {case} {name} {within}\n{}{}", spool_told(&bytes)?, tables_told(&bytes)?));
    }
    fs::write(folder.join("sealed"), cases)?;
    fs::write(folder.join("sealed.rust"), &told)?;
    println!("{count} resealed, {} lines", told.lines().count());
    Ok(())
}

fn reordered(folder: &str, seed: u64, count: u64) -> io::Result<()> {
    let folder = Path::new(folder);
    let mut spools: Vec<String> = fs::read_dir(folder.join("rust"))?.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned())).collect::<io::Result<_>>()?;
    spools.retain(|name| name.starts_with("spool."));
    spools.sort();
    let mut all = Vec::new();
    for name in &spools {
        let bytes = fs::read(folder.join("rust").join(name))?;
        let mut at = 0_usize;
        while at < bytes.len() {
            let length = 14 + u32::from_le_bytes(bytes[at + 6..at + 10].try_into().unwrap()) as usize;
            all.push((name.clone(), at, bytes[at..at + length].to_vec()));
            at += length;
        }
    }
    let r = &mut Random(seed);
    let (mut cases, mut told) = (String::new(), String::new());
    for case in 0..count {
        let first = r.below(all.len() as u64) as usize;
        let mut chosen: Vec<usize> = (if r.below(3) == 0 { first } else { 0 }..all.len()).take(2 + r.below(14) as usize).collect();
        for _ in 0..r.below(4) {
            let at = r.below(chosen.len() as u64) as usize;
            match r.below(4) {
                0 if chosen.len() > 1 => { chosen.remove(at); }
                1 => { let again = chosen[at]; chosen.insert(r.below(chosen.len() as u64 + 1) as usize, again); }
                2 => { let other = r.below(chosen.len() as u64) as usize; chosen.swap(at, other); }
                // The last one of all says that the collector let go of the game.
                _ => { let other = if r.below(3) == 0 { all.len() - 1 } else { r.below(all.len() as u64) as usize }; chosen.insert(at, other); }
            }
        }
        let bytes: Vec<u8> = chosen.iter().flat_map(|&at| all[at].2.iter().copied()).collect();
        cases.push_str(&chosen.iter().map(|&at| format!("{}:{}:{}", all[at].0, all[at].1, all[at].2.len())).collect::<Vec<_>>().join(" "));
        cases.push('\n');
        told.push_str(&format!("case {case}\n{}{}", spool_told(&bytes)?, tables_told(&bytes)?));
    }
    fs::write(folder.join("order"), cases)?;
    fs::write(folder.join("order.rust"), &told)?;
    println!("{count} reordered, {} lines", told.lines().count());
    Ok(())
}

fn recovery(folder: &str, rounds: u64) -> io::Result<()> {
    let folder = Path::new(folder).join("rust");
    let mut names: Vec<_> = fs::read_dir(&folder)?.map(|entry| Ok(entry?.path())).collect::<io::Result<_>>()?;
    names.retain(|path| path.extension().is_some_and(|ending| ending == "h4s"));
    names.sort();
    let files: Vec<Vec<u8>> = names.iter().map(fs::read).collect::<io::Result<_>>()?;
    for _ in 0..rounds {
        let (mut spool, mut journal) = (Spent::default(), Spent::default());
        let watch = Watch::start();
        let mut found = 0;
        for bytes in &files {
            let tail: Tail<Recovered> = Tail::default();
            found += tail.finish(&mut io::Cursor::new(bytes), bytes.len(), Recovered::keep, |_| Ok(()))?.expect("nothing was held before").records.len();
        }
        watch.stop(&mut spool);
        let watch = Watch::start();
        let (records, bytes, sum) = journal_read(&folder)?;
        watch.stop(&mut journal);
        println!("time: spool of {found} records {spool}, journal of {records} records with {bytes} bytes and the sum {sum} {journal}");
    }
    Ok(())
}

fn journal_read(folder: &Path) -> io::Result<(u64, u64, u32)> {
    let mut journal = Journal::open_read_only(folder, 0);
    journal.start(0)?;
    let (mut records, mut bytes, mut sum) = (0, 0, crc32fast::Hasher::new());
    while let Some(record) = journal.record()? {
        if let Written::Hour { manifest, mut sections, .. } = record {
            sum.update(manifest);
            let piece = if sections.left() < 1 << 20 { 1_000 } else { 65_536 };
            while sections.left() > 0 {
                let section = sections.next(sections.left().min(piece))?;
                bytes += section.len() as u64;
                sum.update(section);
            }
        }
        records += 1;
        journal.advance();
    }
    Ok((records, bytes, sum.finalize()))
}

fn read(folder: &str, out: &str) -> io::Result<()> {
    let folder = Path::new(folder);
    let mut told = journal_told(folder);
    let mut names: Vec<_> = fs::read_dir(folder)?.map(|entry| Ok(entry?.path())).collect::<io::Result<_>>()?;
    names.sort();
    for path in names.iter().filter(|path| path.extension().is_some_and(|ending| ending == "h4s")) {
        told.push_str(&spool_told(&fs::read(path)?)?);
    }
    fs::write(out, told)
}

fn run() -> io::Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let number = |word: &str| word.parse::<u64>().map_err(io::Error::other);
    match words.as_slice() {
        ["hours", recording, folder, seed, limit] => hours(recording, folder, number(seed)?, number(limit)? as usize, false),
        ["hours", recording, folder, seed, limit, "map"] => hours(recording, folder, number(seed)?, number(limit)? as usize, true),
        ["damaged", folder, seed, count] => damaged(folder, number(seed)?, number(count)?),
        ["resealed", folder, seed, count] => resealed(folder, number(seed)?, number(count)?),
        ["reordered", folder, seed, count] => reordered(folder, number(seed)?, number(count)?),
        ["recovery", folder, rounds] => recovery(folder, number(rounds)?),
        ["read", folder, out] => read(folder, out),
        _ => Err(io::Error::other("hours RECORDING FOLDER SEED HOURS | damaged FOLDER SEED COUNT | read FOLDER OUT")),
    }
}

fn main() -> io::Result<()> {
    std::thread::Builder::new().stack_size(512 << 20).spawn(run)?.join().expect("the work ends")
}
