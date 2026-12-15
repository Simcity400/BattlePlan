use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use recording::{Clock, Line, Reader};
use replay_columnar::manifest::Status;
use replay_data::{Hour, rows::TableId};

use super::ReaderClock;
use crate::layers::{Carried, Inputs, Layer, Settling, View};
use crate::playhead_host::at_hour::HourTables;
use crate::playhead_host::mirror::Mirrors;
use crate::playhead_host::fixed_turn::{ExportAbsence, ExportAsk, ExportStamp, ExportWait, Exported, TurnFailureKind};
use crate::playhead_host::{MapSide, OrdersPolicy, Side, open_private};
use crate::test_support::dual::{Campaign, Rng, Ticking, loaded_runs, plain, plain_campaign, state_tables};
use crate::test_support::host_recording::{quick, units};

const HOURS: u32 = 240;

type Held = BTreeMap<(usize, u128), Vec<String>>;

struct Digest {
    tables: Vec<(TableId, usize)>,
    hourly: bool,
    held: Held,
    standing: Vec<String>,
    stale: bool,
    gate: Option<(std::sync::mpsc::Sender<()>, Arc<std::sync::Mutex<std::sync::mpsc::Receiver<()>>>)>,
}

impl Digest {
    fn new(tables: &[TableId]) -> Self {
        Self { tables: tables.iter().map(|&table| (table, table.schema().len())).collect(), hourly: false, held: Held::new(), standing: Vec::new(), stale: false, gate: None }
    }

    fn gated(tables: &[TableId]) -> (Self, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let mut digest = Self::new(tables);
        digest.gate = Some((entered_tx, Arc::new(std::sync::Mutex::new(release_rx))));
        (digest, entered_rx, release_tx)
    }

    fn gated_hourly(tables: &[TableId]) -> (Self, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (mut digest, entered, release) = Self::gated(tables);
        digest.hourly = true;
        (digest, entered, release)
    }

    fn read(&mut self, mirrors: &Mirrors) {
        self.held.clear();
        self.standing.clear();
        for &(table, width) in &self.tables {
            let Some(mirror) = mirrors.get(table) else {
                self.standing.push(format!("{table:?}: no mirror"));
                continue;
            };
            let status = match mirror.status() {
                Some(Status::Unavailable { .. }) => format!("unavailable: {:?}", mirror.reason()),
                other => format!("{other:?}"),
            };
            self.standing.push(format!("{table:?}: {status} at {:?}", mirror.head()));
            if !mirror.complete() {
                continue;
            }
            for slot in mirror.rows() {
                let cells = (0..width).map(|column| format!("{:?}", mirror.cell(column, slot))).collect();
                self.held.insert((table.index(), mirror.key(slot).unwrap_or_default()), cells);
            }
        }
    }
}

impl Layer for Digest {
    fn name(&self) -> &'static str {
        "digest"
    }

    fn inputs(&mut self, _view: &View, inputs: &mut Inputs<'_>) -> std::io::Result<()> {
        for &(table, width) in &self.tables {
            inputs.table(table, true)?;
            if self.hourly {
                inputs.hourly(table)?;
            }
            for column in 0..width {
                inputs.index(table, column)?;
            }
        }
        Ok(())
    }

    fn compose(&mut self, mirrors: &Mirrors) -> std::io::Result<()> {
        if let Some((entered, release)) = &self.gate {
            let _ = entered.send(());
            let _ = release.lock().unwrap_or_else(std::sync::PoisonError::into_inner).recv();
        }
        self.read(mirrors);
        self.stale = false;
        Ok(())
    }

    fn apply(&mut self, _step: &playhead::Step, _mirrors: &Mirrors) {
        self.stale = true;
    }

    fn settle(&mut self, mirrors: &Mirrors, _settling: Settling) -> std::io::Result<()> {
        if std::mem::take(&mut self.stale) {
            self.read(mirrors);
        }
        Ok(())
    }

    fn carried(&self) -> Carried {
        Carried { entities: 0 }
    }

    fn held(&self) -> usize {
        self.held.len()
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

fn some_plain(rng: &mut Rng, count: usize) -> Vec<TableId> {
    let mut tables: Vec<TableId> = state_tables().into_iter().filter(|&table| plain(table)).collect();
    let mut kept = Vec::with_capacity(count);
    while kept.len() < count && !tables.is_empty() {
        kept.push(tables.swap_remove(rng.below(tables.len() as u64) as usize));
    }
    kept
}

fn older(campaign: &Campaign, tables: &[TableId]) -> MapSide {
    let entry = open_private(units(Arc::clone(&campaign.old), "the older format's map"), quick(), Side::Map).unwrap();
    MapSide::new(entry, vec![Box::new(Digest::new(tables))], View::default()).unwrap()
}

fn over_reader(campaign: &Campaign, reader: Reader, line: Line, tables: &[TableId]) -> MapSide {
    let (first, last) = (line.stretches.first().unwrap().first, line.stretches.last().unwrap().last);
    let clock = Arc::new(ReaderClock::new(first, last, first));
    let source = HourTables::new(reader, line, Arc::clone(&campaign.kinds), None);
    MapSide::on_reader(clock, source, 0, None, vec![Box::new(Digest::new(tables))], View::default(), OrdersPolicy::Bounded).unwrap()
}

fn over_reader_with(campaign: &Campaign, tables: &[TableId], more: Vec<Box<dyn Layer>>) -> MapSide {
    let (first, last) = (campaign.line.stretches.first().unwrap().first, campaign.line.stretches.last().unwrap().last);
    let clock = Arc::new(ReaderClock::new(first, last, first));
    let source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let mut layers: Vec<Box<dyn Layer>> = vec![Box::new(Digest::new(tables))];
    layers.extend(more);
    MapSide::on_reader(clock, source, 0, None, layers, View::default(), OrdersPolicy::Bounded).unwrap()
}

fn digest(side: &MapSide) -> (Held, Vec<String>) {
    let (_, layers) = side.parts().expect("the side's layers are home");
    let digest = layers[0].any().downcast_ref::<Digest>().unwrap();
    (digest.held.clone(), digest.standing.clone())
}

fn same(campaign: &Campaign, ours: &MapSide, theirs: &MapSide, tables: &[TableId], hour: Hour, what: &str) -> usize {
    assert_eq!(ours.applied(), Some(hour), "{what}: the reader's map stands at the hour");
    assert_eq!(theirs.applied(), Some(hour), "{what}: the older map stands at the hour");
    let (ours_mirrors, theirs_mirrors) = (ours.parts().unwrap().0, theirs.parts().unwrap().0);
    for &table in tables {
        let (new, old) = (ours_mirrors.get(table).expect("the reader's mirror"), theirs_mirrors.get(table).expect("the older mirror"));
        assert_eq!(new.differs_by_key(old, &campaign.kinds[table.index()]), None, "{what}: {table:?} at hour {hour}");
    }
    let (ours, theirs) = (digest(ours), digest(theirs));
    assert_eq!(ours, theirs, "{what}: the layer's data at hour {hour}");
    ours.0.len()
}

fn seek(side: &mut MapSide, hour: Hour) {
    side.anchor(hour, false, 0.0, true);
    side.catch_up(hour).unwrap();
}

fn step(side: &mut MapSide, hour: Hour) {
    side.anchor(hour, false, 0.0, false);
    side.catch_up(hour).unwrap();
}

#[test]
fn a_map_side_over_the_reader_holds_the_older_maps_tables_and_layers_after_a_play_step_and_a_far_jump() {
    let mut rng = Rng::new(31);
    let tables = some_plain(&mut rng, 10);
    let campaign = plain_campaign(32, &tables, HOURS);
    let mut theirs = older(&campaign, &tables);
    let mut ours = over_reader(&campaign, campaign.reader.clone(), campaign.line.clone(), &tables);
    let mut rows = 0;
    for hour in [3, 40] {
        seek(&mut theirs, hour);
        seek(&mut ours, hour);
        rows += same(&campaign, &ours, &theirs, &tables, hour, "after a seek");
        let resets = ours.on_screen().unwrap().resets;
        for next in hour + 1..hour + 6 {
            step(&mut theirs, next);
            step(&mut ours, next);
            rows += same(&campaign, &ours, &theirs, &tables, next, "after a play step");
        }
        assert_eq!(ours.on_screen().unwrap().resets, resets, "a play step reads what changed and resets nothing");
    }
    for far in [HOURS as Hour - 2, 7, 150] {
        seek(&mut theirs, far);
        seek(&mut ours, far);
        rows += same(&campaign, &ours, &theirs, &tables, far, "after a far jump");
        assert!(ours.on_screen().unwrap().layers_show_at(far, false), "the jump's picture is shown as its hour");
    }
    assert!(rows > 500, "the layers compared real rows: {rows}");
}

#[test]
fn a_late_read_never_reaches_the_reader_map_as_current() {
    let mut rng = Rng::new(33);
    let tables = some_plain(&mut rng, 10);
    let campaign = plain_campaign(34, &tables, HOURS);
    let ticking = Arc::new(Ticking::past_every_deadline(Duration::from_secs(3600)));
    let (reader, line) = campaign.clocked(Arc::clone(&ticking) as Arc<dyn Clock>);
    let mut ours = over_reader(&campaign, reader, line, &tables);
    let mut theirs = older(&campaign, &tables);
    let first = 5;
    ours.anchor(first, false, 0.0, true);
    ours.frame_still(first).unwrap();
    assert_eq!(ours.applied(), Some(first), "the first hour has no picture to keep: it is read past every deadline and taken when it arrives");
    assert_eq!(ours.reader_feed().unwrap().late(), 0, "the first read is never dropped as late");
    ours.catch_up(first).unwrap();
    assert!(ours.on_screen().unwrap().layers_show_at(first, false), "the first hour is shown");
    seek(&mut theirs, first);
    same(&campaign, &ours, &theirs, &tables, first, "read in time");
    let shown = digest(&ours);
    let far = 200;
    let late = ours.reader_feed().unwrap().late();
    ours.anchor(far, false, 0.0, true);
    ours.frame_still(far).unwrap();
    assert!(ours.reader_feed().unwrap().late() > late, "the far read was late");
    assert_eq!(ours.applied(), Some(first), "the map still stands at the hour it read");
    assert_eq!(digest(&ours), shown, "the layers still hold the hour they read");
    assert!(ours.answers_waiting(), "the map waits for the far hour");
    assert!(!ours.exact_for_request(far), "the far hour is not answered");
    assert!(!ours.on_screen().unwrap().layers_show_at(far, false), "the earlier picture is never shown as the far hour");
    assert!(ours.unsettled(&View::default(), far), "the side keeps asking");
    ours.catch_up(far).unwrap();
    seek(&mut theirs, far);
    same(&campaign, &ours, &theirs, &tables, far, "the far hour once read in time");
    assert!(ours.on_screen().unwrap().layers_show_at(far, false));
}

fn digest_of(side: &MapSide, at: usize) -> (Held, Vec<String>) {
    let (_, layers) = side.parts().expect("the side's layers are home");
    let digest = layers[at].any().downcast_ref::<Digest>().unwrap();
    (digest.held.clone(), digest.standing.clone())
}

fn whole_reads(campaign: &Campaign, table: TableId) -> BTreeMap<usize, crate::layers::Read> {
    let columns = (0..campaign.kinds[table.index()].len()).collect();
    BTreeMap::from([(table.index(), crate::layers::Read { columns, keyed: true, ..crate::layers::Read::default() })])
}

#[test]
fn a_late_table_holds_only_the_layer_that_reads_it_and_the_other_layer_shows_the_asked_hour() {
    let mut rng = Rng::new(35);
    let tables = some_plain(&mut rng, 2);
    let (a, b) = (tables[0], tables[1]);
    let campaign = plain_campaign(36, &tables, HOURS);
    let ticking = Arc::new(Ticking::new(Duration::from_secs(3600)));
    let (reader, line) = campaign.clocked(Arc::clone(&ticking) as Arc<dyn Clock>);
    let (first, last) = (line.stretches.first().unwrap().first, line.stretches.last().unwrap().last);
    let clock = Arc::new(ReaderClock::new(first, last, first));
    let source = HourTables::new(reader.clone(), line.clone(), Arc::clone(&campaign.kinds), None);
    let layers: Vec<Box<dyn Layer>> = vec![Box::new(Digest::new(&[a])), Box::new(Digest::new(&[b]))];
    let mut ours = MapSide::on_reader(clock, source, 0, None, layers, View::default(), OrdersPolicy::Bounded).unwrap();
    let (near, far) = (5, 200);
    ours.anchor(near, false, 0.0, true);
    ours.catch_up(near).unwrap();
    let kept = digest_of(&ours, 1);
    let mut warm = HourTables::new(reader, line, Arc::clone(&campaign.kinds), None);
    warm.declare(&whole_reads(&campaign, a));
    assert!(warm.read(far, &recording::Generation::new(0), None).is_ok(), "a read with no deadline is never late");
    let _ = ticking.now();
    ours.anchor(far, false, 0.0, false);
    ours.frame_still(far).unwrap();
    assert_eq!(ours.applied(), Some(near), "the map as a whole still stands at the hour every part read");
    assert_eq!(ours.reader_feed().unwrap().tables().behind(), std::collections::BTreeSet::from([b.index()]), "only the late table is behind");
    let mut theirs = older(&campaign, &[a]);
    seek(&mut theirs, far);
    assert_eq!(digest_of(&ours, 0), digest(&theirs), "the layer whose table answered shows the far hour");
    assert_eq!(digest_of(&ours, 1), kept, "the layer whose table is late keeps the picture of the hour it read");
    let on = ours.on_screen().unwrap();
    assert_eq!(on.drawn, Some(near), "the map's picture is labelled with the hour of its oldest part");
    assert!(!on.layers_show_at(far, false), "the map is not shown as the far hour while a part is late");
    assert_eq!(on.late_frames, 1, "a frame with a late part counts as a late frame");
    ours.catch_up(far).unwrap();
    let mut theirs = older(&campaign, &[b]);
    seek(&mut theirs, far);
    assert_eq!(digest_of(&ours, 1), digest(&theirs), "once its table answers the held layer shows the far hour");
    let on = ours.on_screen().unwrap();
    assert!(on.layers_show_at(far, false), "every part shows the far hour");
    assert_eq!(on.late_frames, 0);
}

#[test]
fn a_seek_to_the_hour_the_map_already_reads_releases_the_clock_and_the_map_plays_on() {
    let mut rng = Rng::new(37);
    let tables = some_plain(&mut rng, 4);
    let campaign = plain_campaign(38, &tables, HOURS);
    let mut ours = over_reader(&campaign, campaign.reader.clone(), campaign.line.clone(), &tables);
    let mut theirs = older(&campaign, &tables);
    let hour = 40;
    seek(&mut ours, hour);
    ours.anchor(hour, false, 0.0, true);
    ours.frame_still(hour).unwrap();
    assert!(ours.exact_for_request(hour), "the seek's hour was already read, so the clock is released at once");
    step(&mut ours, hour + 3);
    seek(&mut theirs, hour + 3);
    same(&campaign, &ours, &theirs, &tables, hour + 3, "playing on after the seek");
}

#[test]
fn a_late_reader_map_keeps_its_picture_for_three_late_frames_and_shows_loading_from_the_fourth() {
    use crate::playhead_host::LATE_FRAMES_KEPT;
    let mut rng = Rng::new(35);
    let tables = some_plain(&mut rng, 10);
    let campaign = plain_campaign(36, &tables, HOURS);
    let (reader, line) = campaign.clocked(Arc::new(Ticking::past_every_deadline(Duration::from_secs(3600))) as Arc<dyn Clock>);
    let mut ours = over_reader(&campaign, reader, line, &tables);
    let first = 5;
    ours.anchor(first, false, 0.0, true);
    ours.catch_up(first).unwrap();
    let shown = digest(&ours);
    let late_frames = |ours: &MapSide, asked: i32, n: u32, read: i32, why: &str| {
        let on = ours.on_screen().unwrap();
        assert_eq!(on.late_frames, n, "{why}: late frames in a row");
        assert_eq!(on.loading(), n > LATE_FRAMES_KEPT, "{why}: the loading animation only past {LATE_FRAMES_KEPT} late frames");
        assert_eq!(ours.applied(), Some(read), "{why}: the map stands at the hour it read");
        assert_eq!(on.drawn, Some(read), "{why}: the picture is labelled with the hour it shows");
        assert!(!on.layers_show_at(asked, false), "{why}: the earlier picture is never shown as the asked hour");
    };
    let far = 200;
    ours.anchor(far, false, 0.0, true);
    ours.frame_still(far).unwrap();
    late_frames(&ours, far, 1, first, "one late frame");
    ours.frame_still(far).unwrap();
    ours.frame_still(far).unwrap();
    late_frames(&ours, far, LATE_FRAMES_KEPT, first, "three late frames");
    assert_eq!(digest(&ours), shown, "the layers still hold the hour they read");
    ours.frame_still(far).unwrap();
    late_frames(&ours, far, LATE_FRAMES_KEPT + 1, first, "the fourth late frame");
    assert_eq!(digest(&ours), shown, "the loading animation draws over the picture it kept, no partial picture");
    ours.catch_up(far).unwrap();
    let on = ours.on_screen().unwrap();
    assert_eq!((on.late_frames, on.loading()), (0, false), "an hour read ends the run of late frames");
    assert!(on.layers_show_at(far, false), "the far hour once read is shown");
    let near = 7;
    let total = ours.reader_feed().unwrap().late();
    ours.anchor(near, false, 0.0, true);
    ours.frame_still(near).unwrap();
    assert!(ours.reader_feed().unwrap().late() > LATE_FRAMES_KEPT.into() && total > 0, "the running total keeps every late read");
    late_frames(&ours, near, 1, far, "one late frame after an answer counts from one again");
    ours.catch_up(near).unwrap();
    assert_eq!(ours.on_screen().unwrap().late_frames, 0, "an answer after one late frame");
}

struct Gated(Arc<std::sync::atomic::AtomicBool>);

impl Gated {
    fn shut(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
}

impl Layer for Gated {
    fn name(&self) -> &'static str {
        "gated"
    }

    fn inputs(&mut self, _view: &View, _inputs: &mut Inputs<'_>) -> std::io::Result<()> {
        Ok(())
    }

    fn compose(&mut self, _mirrors: &Mirrors) -> std::io::Result<()> {
        Ok(())
    }

    fn apply(&mut self, _step: &playhead::Step, _mirrors: &Mirrors) {}

    fn settle(&mut self, _mirrors: &Mirrors, _settling: Settling) -> std::io::Result<()> {
        Ok(())
    }

    fn published(&self) -> crate::layers::Published {
        if self.shut() { crate::layers::Published::Nothing } else { crate::layers::Published::Current }
    }

    fn made_at(&self, _head: Hour) -> bool {
        !self.shut()
    }

    fn uploaded(&self) -> bool {
        !self.shut()
    }

    fn carried(&self) -> Carried {
        Carried { entities: 0 }
    }

    fn held(&self) -> usize {
        0
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

fn side_on(reader: Reader, line: Line, kinds: &Arc<Vec<Vec<replay_columnar::state::Kind>>>, layers: Vec<Box<dyn Layer>>) -> MapSide {
    let (first, last) = (line.stretches.first().unwrap().first, line.stretches.last().unwrap().last);
    let clock = Arc::new(ReaderClock::new(first, last, first));
    let source = HourTables::new(reader, line, Arc::clone(kinds), None);
    MapSide::on_reader(clock, source, 1, None, layers, View::default(), OrdersPolicy::Bounded).unwrap()
}

fn ask(generation: u64, hour: Hour, next: Option<Hour>, reset: bool) -> ExportAsk {
    ExportAsk { generation, hour, next, reset }
}

fn settled(side: &mut MapSide, asked: ExportAsk, accepted: &mut u32) -> ExportStamp {
    for _ in 0..8 {
        match side.export(asked) {
            Exported::Ready(stamp) => {
                *accepted += 1;
                return stamp;
            }
            Exported::Waiting(_) => {}
            other => panic!("{asked:?}: {other:?}"),
        }
    }
    panic!("{asked:?} did not settle: {}", side.shown_states())
}

fn hours(stamp: &ExportStamp) -> Vec<(String, Option<u64>, Option<Hour>, Option<i32>)> {
    stamp.stamps.iter().map(|held| (held.name.clone(), held.generation, held.drawn_hour, held.lag_hours)).collect()
}

#[test]
fn a_held_layer_accepts_no_export_frame_and_once_released_exactly_hours_10_and_10_5_are_accepted_with_their_stamps() {
    let mut rng = Rng::new(51);
    let tables = some_plain(&mut rng, 10);
    let campaign = plain_campaign(52, &tables, HOURS);
    let gate = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mut ours = over_reader_with(&campaign, &tables, vec![Box::new(Gated(Arc::clone(&gate)))]);
    let mut accepted = 0;
    for asked in [ask(1, 10, None, true), ask(1, 10, Some(11), false)] {
        for poll in 0..6 {
            match ours.export(asked) {
                Exported::Ready(_) => accepted += 1,
                Exported::Waiting(waits) => assert!(poll == 0 || waits.contains(&ExportWait::Layer { name: "gated", hour: 10 }), "{asked:?}: the held layer is named: {waits:?}"),
                other => panic!("{asked:?}: {other:?}"),
            }
        }
    }
    assert_eq!(accepted, 0, "no frame is accepted while a layer is held");
    gate.store(false, std::sync::atomic::Ordering::Release);
    let whole = settled(&mut ours, ask(1, 10, None, true), &mut accepted);
    assert_eq!((whole.generation, whole.hour, whole.next, whole.moved_units), (1, 10, None, None));
    assert!(hours(&whole).iter().all(|(_, generation, drawn, lag)| (*generation, *drawn, *lag) == (Some(1), Some(10), Some(0))), "every layer is painted at hour 10 for generation 1: {:?}", hours(&whole));
    assert_eq!(hours(&whole).iter().map(|(name, ..)| name.as_str()).collect::<Vec<_>>(), ["map", "digest", "gated"]);
    let half = settled(&mut ours, ask(1, 10, Some(11), false), &mut accepted);
    assert_eq!((half.generation, half.hour, half.next), (1, 10, Some(11)), "10.5 is hour 10 with its next pose 11");
    assert!(half.moved_units.is_some(), "the motion between 10 and 11 was read");
    assert_eq!(hours(&half), hours(&whole), "10.5 draws hour 10's layers");
    assert_eq!(accepted, 2, "exactly the frames at 10 and 10.5");
    let mut theirs = over_reader(&campaign, campaign.reader.clone(), campaign.line.clone(), &tables);
    seek(&mut theirs, 10);
    assert_eq!(digest(&ours), digest(&theirs), "the export's layers equal a settled screen draw of hour 10");
    assert!(digest(&ours).0.len() > 10, "the layers hold real rows");
    let mut again = over_reader_with(&campaign, &tables, vec![Box::new(Gated(Arc::new(std::sync::atomic::AtomicBool::new(false))))]);
    let mut repeated = 0;
    let first = settled(&mut again, ask(1, 10, None, true), &mut repeated);
    let second = settled(&mut again, ask(1, 10, Some(11), false), &mut repeated);
    assert_eq!((hours(&first), hours(&second), digest(&again)), (hours(&whole), hours(&half), digest(&ours)), "a repeated export is equal");
}

#[test]
fn a_painting_of_the_same_hour_from_the_previous_generation_is_rejected() {
    let mut rng = Rng::new(53);
    let tables = some_plain(&mut rng, 10);
    let campaign = plain_campaign(54, &tables, HOURS);
    let mut ours = over_reader(&campaign, campaign.reader.clone(), campaign.line.clone(), &tables);
    let mut accepted = 0;
    let before = settled(&mut ours, ask(1, 10, None, true), &mut accepted);
    let next = ask(2, 10, None, true);
    let Exported::Waiting(waits) = ours.export_check(next) else { panic!("the earlier generation's picture is not accepted for the next") };
    assert!(waits.iter().any(|wait| matches!(wait, ExportWait::Painted { kind: TurnFailureKind::StaleGeneration, .. })), "{waits:?}");
    let after = settled(&mut ours, next, &mut accepted);
    assert!(after.epoch > before.epoch, "the next generation reads the hour again: {} after {}", after.epoch, before.epoch);
    assert_eq!((after.generation, after.hour), (2, 10));
    assert!(matches!(ours.export_check(ask(1, 10, None, true)), Exported::Waiting(_)), "nor is the newer picture taken for the older generation");
}

#[test]
fn a_load_resets_the_map_a_chosen_parent_gives_its_line_and_a_gap_or_an_hour_outside_is_named_with_its_dates() {
    let mut rng = Rng::new(55);
    let tables = some_plain(&mut rng, 8);
    let runs = loaded_runs(56, &tables, 60, 30, Some(30));
    let mut accepted = 0;
    let mut loaded = side_on(runs.reader.clone(), runs.line.clone(), &runs.kinds, vec![Box::new(Digest::new(&tables))]);
    let parent = settled(&mut loaded, ask(1, 29, None, true), &mut accepted);
    let resets = loaded.on_screen().unwrap().resets;
    let child = settled(&mut loaded, ask(2, 30, None, true), &mut accepted);
    assert!(child.epoch > parent.epoch && loaded.on_screen().unwrap().resets > resets, "the load reads its first hour whole and resets the layers");
    let mut screen = side_on(runs.reader.clone(), runs.line.clone(), &runs.kinds, vec![Box::new(Digest::new(&tables))]);
    seek(&mut screen, 30);
    assert_eq!(digest(&loaded), digest(&screen), "the child's first hour equals the screen's");
    let choices = recording::Choices { parents: [(recording::RunId(1), Some(recording::Candidate { run: recording::RunId(0), hour: 27, evidence: recording::Evidence::Only }))].into() };
    let tips: Vec<u64> = runs.reader.branches().tips(&choices).iter().map(|branch| branch.id).collect();
    assert!(tips.contains(&0) && tips.contains(&1), "the parent left before its end is its own tip: {tips:?}");
    let chosen = runs.reader.line(1, &choices).unwrap();
    assert_ne!(chosen.id, runs.line.id, "the chosen parent gives another line");
    assert_eq!((chosen.stretches[0].last, chosen.stretches[1].first), (26, 30), "the chosen parent gives its own line: {:?}", chosen.stretches);
    let mut ours = side_on(runs.reader.clone(), chosen, &runs.kinds, vec![Box::new(Digest::new(&tables))]);
    settled(&mut ours, ask(1, 26, None, true), &mut accepted);
    assert_eq!(ours.export(ask(1, 28, None, false)), Exported::Absent(ExportAbsence::Gap { first: 27, last: 29 }), "the hours the chosen join leaves are a gap");
    assert_eq!(ours.applied(), Some(26), "a gap reads nothing");
    let after = settled(&mut ours, ask(2, 30, None, true), &mut accepted);
    assert_eq!(after.hour, 30);
    assert!(matches!(ours.export(ask(2, 200, None, false)), Exported::Absent(ExportAbsence::Outside { first: 0, .. })), "an hour past the line is outside it");
}

#[test]
fn re_anchoring_to_the_same_target_hour_keeps_partial_progress_without_rereading_completed_tables() {
    let mut rng = Rng::new(71);
    let tables = some_plain(&mut rng, 2);
    let (a, b) = (tables[0], tables[1]);
    let campaign = crate::test_support::dual::complete_campaign(72, &tables, HOURS);
    let ticking = Arc::new(Ticking::new(Duration::from_secs(3600)));
    let (reader, line) = campaign.clocked(Arc::clone(&ticking) as Arc<dyn Clock>);
    let mut ours = over_reader(&campaign, reader.clone(), line.clone(), &tables);
    let (near, far) = (5, 200);
    ours.anchor(near, false, 0.0, true);
    ours.catch_up(near).unwrap();
    let mut warm = HourTables::new(reader, line, Arc::clone(&campaign.kinds), None);
    warm.declare(&whole_reads(&campaign, a));
    assert!(warm.read(far, &recording::Generation::new(0), None).is_ok());
    let _ = ticking.now();
    ours.anchor(far, false, 0.0, true);
    ours.frame_still(far).unwrap();
    assert_eq!(ours.reader_feed().unwrap().tables().behind(), std::collections::BTreeSet::from([b.index()]), "a answered and only b stays behind");
    ours.anchor(far, false, 0.0, true);
    ours.anchor(far, false, 0.0, true);
    ours.frame_still(far).unwrap();
    assert_eq!(ours.reader_feed().unwrap().tables().behind(), std::collections::BTreeSet::from([b.index()]), "re-anchoring to the same target hour never forgets completed table a");
    ours.catch_up(far).unwrap();
    assert!(ours.exact_for_request(far), "the far hour answers the seek once b is read");
}

#[test]
fn non_due_pace_ready_views_reader_does_not_hold_applied_or_late_run_while_playing() {
    use crate::playhead_host::views::{Need, Pace};
    let mut rng = Rng::new(73);
    let tables = some_plain(&mut rng, 2);
    let (essential_table, views_table) = (tables[0], tables[1]);
    let campaign = plain_campaign(74, &tables, HOURS);
    let ticking = Arc::new(Ticking::new(Duration::from_secs(3600)));
    let (reader, line) = campaign.clocked(Arc::clone(&ticking) as Arc<dyn Clock>);
    let mut ours = over_reader(&campaign, reader.clone(), line.clone(), &[essential_table]);
    let _ready_reader = ours.views().handle().reader_at("slow scripts", &[Need::every(views_table)], Pace::Ready);
    ours.anchor(5, false, 0.0, true);
    ours.catch_up(5).unwrap();
    let target = 20;
    let mut warm = HourTables::new(reader, line, Arc::clone(&campaign.kinds), None);
    warm.declare(&whole_reads(&campaign, essential_table));
    assert!(warm.read(target, &recording::Generation::new(0), None).is_ok());
    let _ = ticking.now();
    ours.anchor(target, true, 1440.0, false);
    ours.frame(target).unwrap();
    assert_eq!(ours.applied(), Some(target), "essential layer advances even when Pace::Ready table is late");
    assert_eq!(ours.on_screen().unwrap().late_frames, 0, "deferred Pace::Ready table does not bump late_frames");
}

#[test]
fn manual_look_ahead_serves_playing_grid_steps_without_synchronous_reads() {
    let mut rng = Rng::new(75);
    let tables = some_plain(&mut rng, 4);
    let expected_stride = super::super::ahead::stride(1440.0, viewer_runtime::display_refresh::hz().unwrap_or(60.0).min(60.0));
    let hours = (expected_stride as u32 * 6 + 16).max(HOURS);
    let campaign = plain_campaign(76, &tables, hours);
    let mut theirs = older(&campaign, &tables);
    let mut ours = over_reader(&campaign, campaign.reader.clone(), campaign.line.clone(), &tables);
    ours.reader_feed_mut().unwrap().enable_manual_ahead();
    ours.anchor(0, true, 1440.0, false);
    let stride = ours.reader_feed().unwrap().clock().stride();
    let start = stride - 1;
    let first = start + stride;
    ours.anchor(start, false, 0.0, true);
    ours.catch_up(start).unwrap();
    ours.anchor(first, true, 1440.0, false);
    ours.frame(first).unwrap();
    let sync_before = ours.reader_feed().unwrap().sync_reads();
    let mut pumped = 0;
    while ours.reader_feed_mut().unwrap().pump_ahead() {
        pumped += 1;
    }
    assert!(pumped >= 3, "manual worker prepared steps ahead: {pumped}");
    let targets = [first + stride, first + stride * 2, first + stride * 3];
    for target in targets {
        ours.anchor(target, true, 1440.0, false);
        ours.frame(target).unwrap();
        seek(&mut theirs, target);
        same(&campaign, &ours, &theirs, &tables, target, "served from look-ahead");
    }
    assert_eq!(ours.reader_feed().unwrap().sync_reads(), sync_before, "grid steps pulled from look-ahead ran zero synchronous reads");
    assert_eq!(ours.reader_feed().unwrap().ahead_hits(), 3, "all three grid steps hit look-ahead");
    let pause_at = targets[2];
    ours.anchor(pause_at, false, 1440.0, false);
    ours.frame_still(pause_at).unwrap();
    assert!(!ours.reader_feed_mut().unwrap().pump_ahead(), "a paused map prepares no further steps");
    assert_eq!(campaign.reader.memory().followed_own, 0, "a still picture has no advancing cursors");
    let resumed = pause_at + stride;
    ours.anchor(resumed, true, 1440.0, false);
    ours.frame(resumed).unwrap();
    seek(&mut theirs, resumed);
    same(&campaign, &ours, &theirs, &tables, resumed, "resumed from pause");
}

#[test]
fn a_still_map_keeps_the_recorded_engagement_history_without_its_advancing_cursors() {
    use recording::{Choices, Limits};
    use recording_format::{Carry, Cell, Class, ColumnKind, FileWriter, FormDecl, FormKind, Refresh, RunId, RunStart, Seed, Standing, StartReason, TableSpec};
    use viewer_engagements::form;

    let mut writer = FileWriter::create(Vec::new()).unwrap();
    let id = writer.form(FormDecl::derived(form::NAME.to_owned(), FormKind::Points, Carry::Local, Seed::Run, false, form::VERSION));
    let run = RunId(0);
    let start = RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None };
    let started = writer.begin_run(run, start).unwrap();
    let table = started.declare(TableSpec::state(recording_format::TableId::Form(id), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)]));
    let state = started.state(table).unwrap();
    state.standing(Standing::Complete);
    let player = state.born(form::PLAYER_KEY);
    state.set(player, form::VALUE, Cell::number(7));
    writer.end_hour(run, 0).unwrap();
    writer.finish_run(run).unwrap();
    let reader = Reader::open(Arc::new(writer.into_sink()), Limits::ASSIGNED).unwrap();
    let line = reader.line(0, &Choices::default()).unwrap();
    let tables = HourTables::new(reader.clone(), line, Arc::default(), None);
    let engaged = super::EngagedForm::of(&reader).expect("the recorded engagement history");
    let history = Arc::clone(engaged.history());
    let mut feed = super::ReaderFeed::new(Arc::new(ReaderClock::new(0, 0, 0)), tables, 0, Some(engaged));
    let mut mirrors = Arc::default();
    feed.declare(&mut mirrors, &BTreeMap::new());
    let empty = Default::default();
    let scope = super::Scope { essential: &empty, deferred: &empty };
    let shown = feed.read(0, (None, 0), &mut mirrors, &mut (), None, Some(scope)).unwrap();
    let super::Fed::Took { epoch, .. } = shown else { panic!("the first frame is ready") };
    assert!(reader.memory().followed_own > 0, "the active map advances the recorded engagement form");
    feed.read(0, (Some(0), epoch), &mut mirrors, &mut (), None, None).unwrap();
    assert!(history.recording_player(0, 0, 7));
    assert_eq!(reader.memory().followed_own, 0, "the recorded engagement form releases its cursors on pause");
    let secondary = super::EngagedForm::of(&reader).unwrap();
    secondary.fill(&reader, feed.tables().line(), 0, 0, &recording::Generation::new(0), None).unwrap();
    assert!(secondary.history().recording_player(0, 0, 7));
    assert_eq!(reader.memory().followed_own, 0, "a separate history lookup does not restart the map's cursors");
}

#[test]
fn late_high_speed_reads_boost_stride_reconfigure_look_ahead_and_pausing_restores_it() {
    let mut rng = Rng::new(79);
    let tables = some_plain(&mut rng, 4);
    let expected_base = super::super::ahead::stride(1440.0, viewer_runtime::display_refresh::hz().unwrap_or(60.0).min(60.0));
    let expected_step1 = super::super::ahead::boosted_stride(expected_base, 1);
    let hours = (expected_step1 as u32 * 3 + 16).max(HOURS);
    let last_hour = hours as Hour - 1;
    let campaign = plain_campaign(80, &tables, hours);
    let ticking = Arc::new(Ticking::past_every_deadline(Duration::from_secs(3600)));
    let (reader, line) = campaign.clocked(Arc::clone(&ticking) as Arc<dyn Clock>);
    let mut ours = over_reader(&campaign, reader, line, &tables);
    ours.reader_feed_mut().unwrap().enable_manual_ahead();
    ours.anchor(5, false, 0.0, true);
    ours.catch_up(5).unwrap();
    ours.anchor(5, true, 1440.0, false);
    let base = ours.reader_feed().unwrap().clock().stride();
    let step1 = super::super::ahead::boosted_stride(base, 1);
    let step2 = super::super::ahead::boosted_stride(base, 2);
    let first_late = super::super::ahead::next_grid(5, base, last_hour).unwrap();
    assert_eq!(ours.reader_feed().unwrap().effective_stride(), base);
    ours.anchor(first_late, true, 1440.0, false);
    ours.frame_playing(first_late).unwrap();
    assert_eq!(ours.reader_feed().unwrap().effective_stride(), step1, "a late read at 1440 h/s steps stride up for weak hardware");
    assert!(ours.reader_feed_mut().unwrap().pump_ahead(), "look-ahead is reconfigured immediately on the boosted stride");
    let target = super::super::ahead::next_grid(5, step1, last_hour).unwrap();
    let sync_before = ours.reader_feed().unwrap().sync_reads();
    let hits_before = ours.reader_feed().unwrap().ahead_hits();
    ours.anchor(target, true, 1440.0, false);
    ours.frame_playing(target).unwrap();
    assert_eq!(ours.reader_feed().unwrap().sync_reads(), sync_before, "boosted look-ahead serves the recovered step without a synchronous read");
    assert_eq!(ours.reader_feed().unwrap().ahead_hits(), hits_before + 1, "the boosted look-ahead step hits");
    let missed = super::super::ahead::next_grid(target, step1, last_hour).unwrap();
    ours.anchor(missed, true, 1440.0, false);
    ours.frame_playing(missed).unwrap();
    assert_eq!(ours.reader_feed().unwrap().effective_stride(), step2, "another late read steps stride up again");
    ours.anchor(missed, false, 1440.0, false);
    ours.frame_still(missed).unwrap();
    assert_eq!(ours.reader_feed().unwrap().effective_stride(), base, "pausing restores the base stride");
}

#[test]
fn partial_high_speed_read_recovers_through_boosted_look_ahead_with_exact_state() {
    let mut rng = Rng::new(81);
    let tables = some_plain(&mut rng, 2);
    let (a, b) = (tables[0], tables[1]);
    let expected_base = super::super::ahead::stride(1440.0, viewer_runtime::display_refresh::hz().unwrap_or(60.0).min(60.0));
    let expected_step1 = super::super::ahead::boosted_stride(expected_base, 1);
    let hours = (expected_step1 as u32 * 2 + 16).max(HOURS);
    let last_hour = hours as Hour - 1;
    let campaign = plain_campaign(82, &tables, hours);
    let ticking = Arc::new(Ticking::new(Duration::from_secs(3600)));
    let (reader, line) = campaign.clocked(Arc::clone(&ticking) as Arc<dyn Clock>);
    let mut theirs = older(&campaign, &tables);
    let mut ours = over_reader(&campaign, reader.clone(), line.clone(), &tables);
    ours.reader_feed_mut().unwrap().enable_manual_ahead();
    ours.anchor(5, false, 0.0, true);
    ours.catch_up(5).unwrap();
    ours.anchor(5, true, 1440.0, false);
    let base = ours.reader_feed().unwrap().clock().stride();
    let step1 = super::super::ahead::boosted_stride(base, 1);
    let partial_target = super::super::ahead::next_grid(5, base, last_hour).unwrap();
    let mut warm = HourTables::new(reader, line, Arc::clone(&campaign.kinds), None);
    warm.declare(&whole_reads(&campaign, a));
    assert!(warm.read(partial_target, &recording::Generation::new(0), None).is_ok());
    let _ = ticking.now();
    ours.anchor(partial_target, true, 1440.0, false);
    ours.frame_playing(partial_target).unwrap();
    assert_eq!(ours.applied(), Some(5), "partial read keeps applied at the oldest essential table");
    assert_eq!(ours.reader_feed().unwrap().tables().behind(), std::collections::BTreeSet::from([b.index()]), "only table b timed out");
    assert_eq!(ours.reader_feed().unwrap().effective_stride(), step1, "partial read steps stride up");
    assert!(ours.reader_feed_mut().unwrap().pump_ahead(), "boosted look-ahead builds a recovery snapshot from the consistent cursor");
    let recovered = super::super::ahead::next_grid(5, step1, last_hour).unwrap();
    let sync_before = ours.reader_feed().unwrap().sync_reads();
    let hits_before = ours.reader_feed().unwrap().ahead_hits();
    ours.anchor(recovered, true, 1440.0, false);
    ours.frame_playing(recovered).unwrap();
    assert_eq!(ours.reader_feed().unwrap().sync_reads(), sync_before, "boosted look-ahead recovers without a synchronous read");
    assert_eq!(ours.reader_feed().unwrap().ahead_hits(), hits_before + 1, "recovery consumes the snapshot look-ahead step");
    seek(&mut theirs, recovered);
    same(&campaign, &ours, &theirs, &tables, recovered, "partial-read recovery matches exact campaign state");
}

#[test]
fn partial_backward_scrub_uses_worker_and_forward_cancel_requeues_without_stranding() {
    let mut rng = Rng::new(83);
    let tables = some_plain(&mut rng, 2);
    let (a, b) = (tables[0], tables[1]);
    let campaign = plain_campaign(84, &tables, HOURS);
    let ticking = Arc::new(Ticking::new(Duration::from_secs(3600)));
    let (reader, line) = campaign.clocked(Arc::clone(&ticking) as Arc<dyn Clock>);
    let (first, last) = (line.stretches.first().unwrap().first, line.stretches.last().unwrap().last);
    let clock = Arc::new(ReaderClock::new(first, last, first));
    let source = HourTables::new(reader.clone(), line.clone(), Arc::clone(&campaign.kinds), None);
    let (layer_a, entered_a, release_a) = Digest::gated(&[a]);
    let layers: Vec<Box<dyn Layer>> = vec![Box::new(layer_a), Box::new(Digest::new(&[b]))];
    let mut partial: MapSide = MapSide::on_reader(clock, source, 0, None, layers, View::default(), OrdersPolicy::Bounded).unwrap();

    let start = 120;
    partial.anchor(start, false, 0.0, true);
    let start_frame = partial.frame_still(start).unwrap();
    if start_frame.composing {
        entered_a.recv_timeout(Duration::from_secs(5)).unwrap();
        release_a.send(()).unwrap();
    }
    partial.catch_up(start).unwrap();
    assert_eq!(partial.applied(), Some(start));

    let back = 60;
    let mut warm = HourTables::new(reader, line, Arc::clone(&campaign.kinds), None);
    warm.declare(&whole_reads(&campaign, a));
    assert!(warm.read(back, &recording::Generation::new(0), None).is_ok());
    let _ = ticking.now();
    partial.anchor(back, false, 0.0, false);
    let partial_back = partial.frame_still(back).unwrap();
    assert!(partial_back.composing, "partial backward scrub routes recomposition to the cancellable worker");
    entered_a.recv_timeout(Duration::from_secs(5)).unwrap();
    release_a.send(()).unwrap();
    drop(partial);

    let clock = Arc::new(ReaderClock::new(first, last, first));
    let source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let (gated_a, entered, release) = Digest::gated(&[a]);
    let layers: Vec<Box<dyn Layer>> = vec![Box::new(gated_a), Box::new(Digest::new(&[b]))];
    let mut ours = MapSide::on_reader(clock, source, 0, None, layers, View::default(), OrdersPolicy::Bounded).unwrap();
    let mut theirs_a = older(&campaign, &[a]);
    let mut theirs_b = older(&campaign, &[b]);

    ours.anchor(start, false, 0.0, true);
    let init = ours.frame_still(start).unwrap();
    if init.composing {
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        release.send(()).unwrap();
    }
    ours.catch_up(start).unwrap();
    assert_eq!(ours.applied(), Some(start));

    ours.anchor(back, false, 0.0, true);
    let back_frame = ours.frame_still(back).unwrap();
    assert!(back_frame.composing, "backward scrub launches worker compose");
    entered.recv_timeout(Duration::from_secs(5)).unwrap();

    let forward = 80;
    ours.anchor(forward, false, 0.0, true);
    let _ = ours.frame_still(forward).unwrap();
    release.send(()).unwrap();
    let mut superseded_seen = false;
    let mut requeued = false;
    for _ in 0..10_000 {
        let frame = ours.frame_still(forward).unwrap();
        superseded_seen |= frame.superseded;
        if superseded_seen && frame.resets > 0 {
            requeued = true;
            break;
        }
        std::thread::yield_now();
    }
    assert!(superseded_seen, "backward worker compose was cancelled when scrubbing forward");
    assert!(requeued, "cancelled backward compose requeued replacement compose");
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    release.send(()).unwrap();
    ours.catch_up(forward).unwrap();
    assert_eq!(ours.applied(), Some(forward), "forward replacement hour applied cleanly");
    assert!(ours.parts().is_some(), "cancelling backward compose does not leave the map stranded");
    seek(&mut theirs_a, forward);
    seek(&mut theirs_b, forward);
    assert_eq!(digest_of(&ours, 0), digest(&theirs_a), "cancelled layer recomposed against replacement forward mirrors");
    assert_eq!(digest_of(&ours, 1), digest(&theirs_b), "sibling layer matches replacement forward mirrors");
}

#[test]
fn cancelling_a_selective_forward_compose_preserves_sibling_deltas() {
    let mut rng = Rng::new(85);
    let tables = some_plain(&mut rng, 2);
    let (a, b) = (tables[0], tables[1]);
    let campaign = plain_campaign(86, &tables, HOURS);
    let (first, last) = (campaign.line.stretches.first().unwrap().first, campaign.line.stretches.last().unwrap().last);
    let clock = Arc::new(ReaderClock::new(first, last, first));
    let source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let (gated_a, entered, release) = Digest::gated_hourly(&[a]);
    let layers: Vec<Box<dyn Layer>> = vec![Box::new(gated_a), Box::new(Digest::new(&[b]))];
    let mut ours: MapSide = MapSide::on_reader(clock, source, 0, None, layers, View::default(), OrdersPolicy::Bounded).unwrap();
    let mut theirs_a = older(&campaign, &[a]);
    let mut theirs_b = older(&campaign, &[b]);

    ours.anchor(0, false, 0.0, true);
    let init = ours.frame_still(0).unwrap();
    if init.composing {
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        release.send(()).unwrap();
    }
    ours.catch_up(0).unwrap();
    assert_eq!(ours.applied(), Some(0));

    let mid = 60;
    ours.anchor(mid, false, 0.0, true);
    let mid_frame = ours.frame_still(mid).unwrap();
    assert!(mid_frame.composing, "a >48h forward seek resets the hourly layer selectively onto the compose worker");
    entered.recv_timeout(Duration::from_secs(5)).unwrap();

    let final_hour = 80;
    ours.anchor(final_hour, false, 0.0, true);
    let _ = ours.frame_still(final_hour).unwrap();
    release.send(()).unwrap();
    let mut superseded_seen = false;
    let mut requeued = false;
    for _ in 0..10_000 {
        let frame = ours.frame_still(final_hour).unwrap();
        superseded_seen |= frame.superseded;
        if superseded_seen && frame.resets > 0 {
            requeued = true;
            break;
        }
        std::thread::yield_now();
    }
    assert!(superseded_seen, "selective forward compose was cancelled by the second forward seek");
    assert!(requeued, "cancelled selective forward compose requeued replacement compose");
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    release.send(()).unwrap();
    ours.catch_up(final_hour).unwrap();
    assert_eq!(ours.applied(), Some(final_hour));
    seek(&mut theirs_a, final_hour);
    seek(&mut theirs_b, final_hour);
    assert_eq!(digest_of(&ours, 0), digest(&theirs_a), "hourly layer matches the final forward hour");
    assert_eq!(digest_of(&ours, 1), digest(&theirs_b), "independent sibling layer did not drop its replacement delta");
}

#[test]
fn export_preview_scrub_recomposes_zero_layers_on_forward_steps_and_only_affected_layers_on_large_jump() {
    use std::sync::atomic::{AtomicU64, Ordering};

    struct CountedDigest {
        inner: Digest,
        name: &'static str,
        composes: Arc<AtomicU64>,
    }

    impl Layer for CountedDigest {
        fn name(&self) -> &'static str {
            self.name
        }
        fn inputs(&mut self, view: &View, inputs: &mut Inputs<'_>) -> std::io::Result<()> {
            self.inner.inputs(view, inputs)
        }
        fn compose(&mut self, mirrors: &Mirrors) -> std::io::Result<()> {
            self.composes.fetch_add(1, Ordering::Relaxed);
            self.inner.compose(mirrors)
        }
        fn apply(&mut self, step: &playhead::Step, mirrors: &Mirrors) {
            self.inner.apply(step, mirrors)
        }
        fn settle(&mut self, mirrors: &Mirrors, settling: Settling) -> std::io::Result<()> {
            self.inner.settle(mirrors, settling)
        }
        fn carried(&self) -> Carried {
            self.inner.carried()
        }
        fn held(&self) -> usize {
            self.inner.held()
        }
        fn any(&self) -> &dyn std::any::Any {
            self
        }
    }

    let mut rng = Rng::new(1446);
    let tables = some_plain(&mut rng, 3);
    let (a, b, c) = (tables[0], tables[1], tables[2]);
    let campaign = crate::test_support::dual::complete_campaign(1447, &tables, HOURS);
    let (first, last) = (campaign.line.stretches.first().unwrap().first, campaign.line.stretches.last().unwrap().last);
    let clock = Arc::new(ReaderClock::new(first, last, first));
    let source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let mut hourly_a = Digest::new(&[a]);
    hourly_a.hourly = true;
    let count_a = Arc::new(AtomicU64::new(0));
    let count_b = Arc::new(AtomicU64::new(0));
    let count_c = Arc::new(AtomicU64::new(0));
    let layers: Vec<Box<dyn Layer>> = vec![
        Box::new(CountedDigest { inner: hourly_a, name: "hourly_a", composes: Arc::clone(&count_a) }),
        Box::new(CountedDigest { inner: Digest::new(&[b]), name: "plain_b", composes: Arc::clone(&count_b) }),
        Box::new(CountedDigest { inner: Digest::new(&[c]), name: "plain_c", composes: Arc::clone(&count_c) }),
    ];
    let mut side: MapSide = MapSide::on_reader(clock, source, 0, None, layers, View::default(), OrdersPolicy::Bounded).unwrap();

    let mut accepted = 0u32;

    settled(&mut side, ask(1, 10, None, false), &mut accepted);
    assert_eq!(
        (count_a.load(Ordering::Relaxed), count_b.load(Ordering::Relaxed), count_c.load(Ordering::Relaxed)),
        (1, 1, 1),
        "initial export preview composes each layer once"
    );

    settled(&mut side, ask(1, 10, None, false), &mut accepted);
    assert_eq!(
        (count_a.load(Ordering::Relaxed), count_b.load(Ordering::Relaxed), count_c.load(Ordering::Relaxed)),
        (1, 1, 1),
        "repeat export preview hour recomposes zero layers"
    );

    for hour in [20, 35, 50] {
        settled(&mut side, ask(1, hour, None, false), &mut accepted);
        assert_eq!(
            (count_a.load(Ordering::Relaxed), count_b.load(Ordering::Relaxed), count_c.load(Ordering::Relaxed)),
            (1, 1, 1),
            "forward export-preview scrub to hour {hour} recomposes zero layers"
        );
    }

    settled(&mut side, ask(1, 120, None, false), &mut accepted);
    assert_eq!(count_a.load(Ordering::Relaxed), 2, "hourly layer recomposes on >48h jump");
    assert_eq!(count_b.load(Ordering::Relaxed), 1, "unaffected sibling layer b must not recompose");
    assert_eq!(count_c.load(Ordering::Relaxed), 1, "unaffected sibling layer c must not recompose");
}
