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
use crate::playhead_host::{MapSide, OrdersPolicy, Side, open_private};
use crate::test_support::dual::{Campaign, Rng, Ticking, plain, plain_campaign, state_tables};
use crate::test_support::host_recording::{quick, units};

const HOURS: u32 = 240;

type Held = BTreeMap<(usize, u128), Vec<String>>;

struct Digest {
    tables: Vec<(TableId, usize)>,
    held: Held,
    standing: Vec<String>,
    stale: bool,
}

impl Digest {
    fn new(tables: &[TableId]) -> Self {
        Self { tables: tables.iter().map(|&table| (table, table.schema().len())).collect(), held: Held::new(), standing: Vec::new(), stale: false }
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
            for column in 0..width {
                inputs.index(table, column)?;
            }
        }
        Ok(())
    }

    fn compose(&mut self, mirrors: &Mirrors) -> std::io::Result<()> {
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
    let ticking = Arc::new(Ticking::new(Duration::from_secs(3600)));
    let (reader, line) = campaign.clocked(Arc::clone(&ticking) as Arc<dyn Clock>);
    let mut ours = over_reader(&campaign, reader, line, &tables);
    let mut theirs = older(&campaign, &tables);
    let first = 5;
    ours.anchor(first, false, 0.0, true);
    ours.frame_still(first).unwrap();
    assert_eq!(ours.applied(), None, "a late first read applies nothing");
    assert!(!ours.on_screen().unwrap().layers_show_at(first, false), "nothing is shown as the first hour");
    assert!(ours.reader_feed().unwrap().late() > 0, "the first read was late");
    ours.catch_up(first).unwrap();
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

#[test]
fn a_late_reader_map_keeps_its_picture_for_three_late_frames_and_shows_loading_from_the_fourth() {
    use crate::playhead_host::LATE_FRAMES_KEPT;
    let mut rng = Rng::new(35);
    let tables = some_plain(&mut rng, 10);
    let campaign = plain_campaign(36, &tables, HOURS);
    let (reader, line) = campaign.clocked(Arc::new(Ticking::new(Duration::from_secs(3600))) as Arc<dyn Clock>);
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
