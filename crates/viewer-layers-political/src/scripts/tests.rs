use super::{Held, Scripts};
use viewer_layer_core::layers::{Layer, Settling, View};
use viewer_layer_core::playhead_host::{OrdersPolicy, open, units::Units, views::{Need, Recording, Views, apart::Apart}};
use dashboard_text::triggers::World;
use content_reader_sound::music::{Music, Song, Track};
use playhead::{
    Settings, Timeline,
    pages::{Pages, Run},
};
use replay_columnar::{
    manifest::Status,
    state::{Cell, Kind},
    store::{Store, Value},
    unit::{BLOCK, BlockPage, Encoder, PartSink, Settings as Writing, reader::Extents},
};
use replay_data::{
    Hour,
    rows::{Field, List, Opaque, RowCodec, RowsVisit, TableId, TableSchema, WarRelationRow, tables},
    scope::CaptureMode,
};
use replay_frame::frame::{DecodedFrame, TableView};
use std::{collections::BTreeMap, io, sync::Arc, time::Duration};
use viewer_foundation::{perspective, trigger_content::TriggerContent};
use viewer_raids::map::raids::{self, test_support};

const RECORDING: Recording = Recording { branch: 3 };
const HOURS: u32 = 120;

#[derive(Default)]
struct Memory {
    bytes: Vec<u8>,
    pages: Vec<BlockPage>,
}

impl PartSink for Memory {
    fn frame(&mut self, stored: &[u8]) -> io::Result<u64> {
        let offset = self.bytes.len() as u64;
        self.bytes.extend_from_slice(stored);
        Ok(offset)
    }

    fn block(&mut self, page: BlockPage) -> io::Result<()> {
        self.pages.push(page);
        Ok(())
    }

    fn read_back(&mut self, offset: u64, stored: u32, out: &mut Vec<u8>) -> io::Result<()> {
        out.clear();
        out.extend_from_slice(&self.bytes[offset as usize..offset as usize + stored as usize]);
        Ok(())
    }
}

struct Recorded {
    bytes: Vec<u8>,
    runs: Vec<Run>,
    kinds: Vec<Vec<Kind>>,
}

impl Pages for Recorded {
    fn extents(&self, _run: usize) -> &dyn Extents {
        &self.bytes
    }

    fn runs(&self) -> &[Run] {
        &self.runs
    }

    fn kinds(&self, table: usize) -> Option<&[Kind]> {
        self.kinds.get(table).map(Vec::as_slice)
    }
}

struct Strings<'a>(&'a mut BTreeMap<Vec<u8>, u32>);

impl RowsVisit for Strings<'_> {
    type Output = ();
    fn rows<R: RowCodec>(self, rows: &[R]) {
        for row in rows {
            row.visit_wire(&mut |_, field| {
                if let Field::Bytes(bytes) = field {
                    let next = self.0.len() as u32;
                    self.0.entry(bytes.to_vec()).or_insert(next);
                }
                Ok(())
            })
            .unwrap();
        }
    }
}

struct Put<'a> {
    store: &'a mut Store,
    table: TableId,
    strings: &'a BTreeMap<Vec<u8>, u32>,
}

impl RowsVisit for Put<'_> {
    type Output = ();
    fn rows<R: RowCodec>(self, rows: &[R]) {
        let mut changes = self.store.table(self.table.index()).unwrap();
        let mut opaque = Vec::new();
        for (slot, row) in rows.iter().enumerate() {
            let slot = slot as u32;
            changes.insert_at(slot, row.key()).unwrap();
            row.visit_wire(&mut |column, field| {
                match field {
                    Field::NotRecorded => changes.put_value(slot, column, Value::Unrecorded),
                    Field::Empty => changes.put_value(slot, column, Value::Missing),
                    Field::Opaque(Opaque::Encoded(bytes, _)) => changes.write(slot, column, Cell::Opaque(bytes)),
                    Field::Opaque(Opaque::Native(value)) => {
                        opaque.clear();
                        value.encode_value(&mut opaque)?;
                        changes.write(slot, column, Cell::Opaque(&opaque))
                    }
                    field => changes.write(slot, column, cell(field, self.strings)),
                }
            })
            .unwrap();
        }
    }
}

fn cell<'a>(field: Field<'a>, strings: &BTreeMap<Vec<u8>, u32>) -> Cell<'a> {
    match field {
        Field::U8(value) => Cell::U8(value),
        Field::I8(value) => Cell::I8(value),
        Field::U16(value) => Cell::U16(value),
        Field::I16(value) => Cell::I16(value),
        Field::U32(value) => Cell::U32(value),
        Field::I32(value) => Cell::I32(value),
        Field::U64(value) => Cell::U64(value),
        Field::I64(value) => Cell::I64(value),
        Field::Bool(value) => Cell::Bool(value),
        Field::OptionalI32(value) => Cell::OptionalI32(value),
        Field::OptionalU32(value) => Cell::OptionalU32(value),
        Field::OptionalI64(value) => Cell::OptionalI64(value),
        Field::OptionalU64(value) => Cell::OptionalU64(value),
        Field::Bytes(bytes) => Cell::Bytes(strings[bytes]),
        Field::U32List(List::Native(items)) => Cell::U32List(items),
        Field::U64List(List::Native(items)) => Cell::U64List(items),
        _ => panic!("the fixture holds a field the test cannot write"),
    }
}

fn record(name: &str, frame: &DecodedFrame, status_at: impl Fn(TableId, u32, Status) -> Status) -> Units {
    let kinds = replay_recording::schema::schema().unwrap();
    let mut strings = BTreeMap::new();
    for view in &frame.tables {
        match &**view {
            TableView::Complete(rows) | TableView::Truncated { rows, .. } => rows.visit(Strings(&mut strings)),
            TableView::Unavailable { reason } => {
                let next = strings.len() as u32;
                strings.entry(reason.as_bytes().to_vec()).or_insert(next);
            }
            TableView::NotRecorded { .. } => {}
        }
    }
    let mut named: Vec<(&Vec<u8>, &u32)> = strings.iter().collect();
    named.sort_by_key(|(_, id)| **id);
    let named: Vec<&[u8]> = named.into_iter().map(|(bytes, _)| bytes.as_slice()).collect();
    let mut store = Store::new(kinds.clone(), vec![false; kinds.len()]);
    store.attach(Encoder::new(&kinds, Writing::at(3)).unwrap());
    let mut memory = Memory::default();
    store.begin_run(0);
    for at in 0..HOURS {
        store.begin_hour(at as i32, if at == 0 { &named } else { &[] }).unwrap();
        for table in TableId::ALL {
            let view = &*frame.tables[table.index()];
            let status = match view {
                TableView::Complete(_) => Status::Complete,
                TableView::Truncated { missing, .. } => Status::Truncated { missing: *missing },
                TableView::Unavailable { reason } => Status::Unavailable { reason: strings[reason.as_bytes()] },
                TableView::NotRecorded { .. } => Status::NotRecorded,
            };
            store.status(table.index(), status_at(table, at, status), true, Some(at as i32), true).unwrap();
            if at == 0
                && let TableView::Complete(rows) | TableView::Truncated { rows, .. } = view
            {
                rows.visit(Put { store: &mut store, table, strings: &strings });
            }
        }
        store.end_hour(&mut memory).unwrap();
        if at % BLOCK == BLOCK - 1 {
            store.end_block();
        }
    }
    if !HOURS.is_multiple_of(BLOCK) {
        store.end_run(&mut memory).unwrap();
    }
    let run = Run::new(0, memory.pages).unwrap();
    let kinds = Arc::new(kinds);
    let pages: Arc<dyn Pages> = Arc::new(Recorded { bytes: memory.bytes, runs: vec![run], kinds: (*kinds).clone() });
    let timeline = Timeline::whole(&*pages).unwrap();
    Units { name: format!("scripts test {name}"), pages, timeline, kinds }
}

fn hourly_steps() -> Settings {
    Settings { step_threads: 1, fetch_threads: 1, ahead: 2, ring: 3, speed: 1.0, rate: 1.0, ..Settings::default() }
}

fn music() -> Arc<viewer_audio::Content> {
    music_with(&["base=1", "base=7 modifier={has_war_with=ENG factor=2}"])
}

fn music_with(chances: &[&str]) -> Arc<viewer_audio::Content> {
    let mut music = Music::default();
    for (index, body) in chances.iter().enumerate() {
        music.tracks.push(Track { name: format!("t{index}"), path: format!("music/t{index}.ogg"), volume: 1.0, source: String::new() });
        music.songs.push(Song { track: index, station: "on".into(), chance: content_reader_parser::parser::parse(body.as_bytes()).unwrap().items, source: String::new() });
    }
    Arc::new(viewer_audio::Content::new(Default::default(), None).with_music(music, Some(vec!["on".into()]), 0))
}

fn fixture() -> DecodedFrame {
    let mut frame = test_support::frame();
    test_support::put::<tables::WarRelations>(&mut frame, vec![WarRelationRow { first_country: 10, second_country: 11, start_hour: 0, end_hour: i32::MAX, ..Default::default() }]);
    frame.branch = RECORDING.branch;
    frame
}

struct Fixture {
    fed: Apart,
    views: Views,
    raids: Arc<raids::RaidAssets>,
    triggers: Arc<TriggerContent>,
    audio: Arc<viewer_audio::Content>,
    tables: engine_executable::executable_tables::Tables,
    hour: Hour,
}

impl Fixture {
    fn new(name: &str) -> Self {
        Self::recorded(name, &fixture(), |_, _, status| status)
    }

    fn recorded(name: &str, frame: &DecodedFrame, status_at: impl Fn(TableId, u32, Status) -> Status) -> Self {
        let tables = content_reader_script::test_game::enter();
        let mut raids = test_support::unnamed_assets();
        test_support::set_counts(&mut raids);
        let raids = Arc::new(raids);
        let triggers = Arc::new(raids.trigger_content.clone());
        let entry = open(record(name, frame, status_at), hourly_steps()).unwrap();
        entry.set_capture(CaptureMode::Full);
        entry.playhead().seek(1);
        let mut fed = Apart::new(&entry, RECORDING.branch).unwrap();
        assert!(fed.drive(1), "the store never reached hour 1");
        let views = fed.store().handle();
        Self { fed, views, raids, triggers, audio: music(), tables, hour: 1 }
    }

    fn content(&self) -> Held {
        Held { raids: Arc::clone(&self.raids), triggers: Arc::clone(&self.triggers), audio: Some(Arc::clone(&self.audio)), deferred_audio: None, tables: Some(self.tables) }
    }

    fn scripts(&self, needs: &[Need]) -> Scripts {
        let mut scripts = Scripts::with(self.content(), needs.to_vec());
        scripts.views = Some(self.views.clone());
        scripts.shown = (true, true);
        scripts.applied = Some(self.hour);
        scripts.clock = super::Clock::Stepped(Duration::ZERO);
        scripts.block_catch_up = true;
        scripts
    }

    fn posted(&mut self) {
        assert!(self.fed.drive(self.hour), "the store never posted hour {}", self.hour);
    }

    fn step(&mut self) {
        self.hour += 1;
        assert!(self.fed.drive(self.hour), "the store never reached hour {}", self.hour);
    }

    fn held(&self) -> Vec<TableId> {
        self.fed.store().held().iter().map(|(table, _)| *table).collect()
    }

}

fn today(fixture: &Fixture, hour: Hour, ours: u32) -> (String, String) {
    engine_executable::executable_tables::scope(Some(fixture.tables), || today_in(fixture, hour, ours))
}

fn read_by(fixture: &Fixture, ours: u32) -> Vec<TableId> {
    read_from(fixture, &self::fixture(), ours)
}

fn read_from(fixture: &Fixture, source: &DecodedFrame, ours: u32) -> Vec<TableId> {
    let mut found: Vec<TableId> = Vec::new();
    loop {
        let mut frame = source.clone();
        for table in TableId::ALL.into_iter().filter(|table| !found.contains(table)) {
            frame.tables[table.index()] = replay_frame::frame::not_declared(table);
        }
        let (_, missed) = engine_executable::executable_tables::scope(Some(fixture.tables), || {
            replay_frame::frame::discovering(|| {
                let _ = super::ours(&frame, &perspective::Choice::default());
                let paths = raids::paths::HourPaths::new(&fixture.raids, &frame);
                let _ = raids::icons(&fixture.raids, &frame, ours, &paths);
                let world = World::read(&frame, fixture.triggers.facts());
                let _ = map_products::music_inputs::Memo::new().chances(&frame, &fixture.audio, ours, &world);
            })
        });
        if missed.is_empty() {
            return found;
        }
        found.extend(missed);
    }
}

#[test]
fn consecutive_worker_products_name_the_missing_script_variables_at_their_own_hours() {
    use replay_data::rows::{ScriptVariableNameRow, ScriptVariableValueRow, ScriptVariablesRow};

    let mut frame = self::fixture();
    test_support::put::<tables::ScriptVariableValues>(&mut frame, vec![ScriptVariableValueRow { scope_kind: 1, scope_id: 10, var_id: 1, value_raw: 1 }]);
    test_support::put::<tables::ScriptVariableNames>(&mut frame, vec![ScriptVariableNameRow { id: 1, name: b"bp_fixture_var".to_vec() }]);
    test_support::put::<tables::ScriptVariables>(&mut frame, vec![ScriptVariablesRow { scope_kind: 1, scope_id: 10, ..Default::default() }]);
    test_support::put::<tables::RaidTargetStatuses>(&mut frame, vec![test_support::status(0, 4)]);
    let mut fixture = Fixture::recorded("missing script variables", &frame, |table, hour, status| {
        if table == TableId::ScriptVariableValues && hour >= 2 { Status::NotRecorded } else { status }
    });
    fixture.tables = content_reader_script::test_game::with(|game| {
        game.trigger("has_variable", 0, content_reader_script::trigger_keys::Reader::Assign, 0)
    });
    fixture.audio = music_with(&["base=7 modifier={has_variable=var:bp_fixture_var factor=2}"]);
    Arc::get_mut(&mut fixture.raids).unwrap().catalog.types[0].show_target = test_support::parse("has_variable = var:bp_fixture_var");
    let ours = super::ours(&frame, &perspective::Choice::default()).unwrap();
    let needs: Vec<_> = read_from(&fixture, &frame, ours).into_iter().filter(|&table| table != TableId::ScriptVariableValues).map(Need::every).collect();
    let mut scripts = fixture.scripts(&needs).for_first_picture(OrdersPolicy::MayLag);
    scripts.ensure_open();
    for hour in 1..=3 {
        fixture.hour = hour;
        scripts.applied = Some(hour);
        scripts.ask_rows();
        fixture.posted();
        if hour == 2 {
            scripts.offer(true);
            scripts.first_picture_shown(&View::default());
        }
        asked(&mut scripts, Settling::Whole).unwrap();
        assert!(scripts.made_at(hour), "the worker answered for hour {hour}");
        let (at, chances) = scripts.music_at().unwrap();
        let icons = scripts.raids(RECORDING.branch, ours).unwrap();
        assert_eq!(icons.built_for, Some((RECORDING.branch, hour, ours)));
        if hour == 1 {
            assert_eq!((at, chances.weights.as_slice()), (hour, &[Some(14.0)][..]));
        } else {
            assert_eq!((at, chances.weights.as_slice()), (hour, &[None][..]));
            assert!(chances.refusals.iter().any(|why| why.contains("ScriptVariableValues")), "{:?}", chances.refusals);
            assert!(icons.report.reasons.keys().any(|why| why.contains("ScriptVariableValues")), "{:?}", icons.report);
        }
    }
}

fn today_in(fixture: &Fixture, hour: Hour, ours: u32) -> (String, String) {
    let mut frame = self::fixture();
    frame.hour = hour;
    let paths = raids::paths::HourPaths::new(&fixture.raids, &frame);
    let icons = raids::icons(&fixture.raids, &frame, ours, &paths);
    let world = World::read(&frame, fixture.triggers.facts());
    let music = map_products::music_inputs::Memo::new().chances(&frame, &fixture.audio, ours, &world);
    (format!("{:?} {:?}", icons.icons, icons.report), format!("{:?} {:?}", music.weights, music.refusals))
}

fn asked(scripts: &mut Scripts, settling: Settling) -> io::Result<()> {
    let mirrors = viewer_layer_core::playhead_host::mirror::Mirrors::default();
    let upstream = viewer_layer_core::layers::Upstream::new(&[]);
    assert!(Layer::ask(scripts, &mirrors, &upstream)?, "the scripts join a maker of their own");
    Layer::join(scripts, &mirrors, &upstream, settling)
}

fn step(fixture: &mut Fixture, scripts: &mut Scripts, settling: Settling) -> io::Result<()> {
    scripts.ensure_open();
    fixture.step();
    scripts.applied = Some(fixture.hour);
    asked(scripts, settling)
}

fn published(scripts: &Scripts, ours: u32, hour: Hour) -> Option<(String, String)> {
    let icons = scripts.raids(RECORDING.branch, ours).filter(|icons| icons.built_for.is_some_and(|(_, at, _)| at == hour) && icons.report.cycle_complete())?;
    let (_, music) = scripts.music_at().filter(|(at, _)| *at == hour)?;
    Some((format!("{:?} {:?}", icons.icons, icons.report), format!("{:?} {:?}", music.weights, music.refusals)))
}

fn live_reply(fixture: &mut Fixture, scripts: &mut Scripts) {
    scripts.ensure_open();
    scripts.applied = Some(fixture.hour);
    scripts.ask_rows();
    fixture.posted();
    scripts.offer(false);
    let done = scripts.open.as_ref().unwrap().done.recv().unwrap();
    assert!(done.product.is_some(), "fixture must declare the worker's inputs");
    scripts.take(done);
}

#[test]
fn a_rate_limited_reply_never_certifies_a_stopped_scripts_picture() {
    let mut fixture = Fixture::new("rate-limited scripts");
    let ours = super::ours(&self::fixture(), &perspective::Choice::default()).unwrap();
    let needs: Vec<_> = read_by(&fixture, ours).into_iter().map(Need::every).collect();
    let mut scripts = fixture.scripts(&needs).for_first_picture(OrdersPolicy::MayLag);
    scripts.first_picture_shown(&View::default());
    scripts.asked_at = Some(Duration::ZERO);
    live_reply(&mut fixture, &mut scripts);
    assert!(scripts.product().unwrap().complete);
    assert!(scripts.music_at().is_none());
    assert!(!scripts.made_at(fixture.hour));
    asked(&mut scripts, Settling::Whole).unwrap();
    assert!(scripts.made_at(fixture.hour));
    assert_eq!(scripts.music_at().unwrap().0, fixture.hour);
}

#[test]
fn scripts_readiness_expires_on_view_schema_and_seek_but_keeps_camera_changes() {
    let mut fixture = Fixture::new("scripts identity");
    let ours = super::ours(&self::fixture(), &perspective::Choice::default()).unwrap();
    let needs: Vec<_> = read_by(&fixture, ours).into_iter().map(Need::every).collect();
    let mut scripts = fixture.scripts(&needs).for_first_picture(OrdersPolicy::MayLag);
    scripts.first_picture_shown(&View::default());
    live_reply(&mut fixture, &mut scripts);
    let hour = fixture.hour;
    assert!(scripts.made_at(hour));
    let view = View::default();
    let mut changed = View { camera_height: 7.0, ..view.clone() };
    assert!(Scripts::same_request(&view, &changed));
    assert!(scripts.made_at(hour));
    changed.sound = !view.sound;
    assert!(!Scripts::same_request(&view, &changed));
    let mut hidden = View { sound: false, ..view.clone() };
    hidden.graphics.raid_icons = true;
    hidden.graphics.counters = false;
    let mut other_country = hidden.clone();
    other_country.graphics.raid_icons = false;
    other_country.perspective.country = perspective::Country::Tag("ENG".into());
    assert!(Scripts::same_request(&hidden, &other_country));
    let stamp = scripts.schema().unwrap();
    let open = scripts.open.as_ref().unwrap();
    open.reader.declare_only_needs(&[Need::every(TableId::Countries)]);
    assert!(!stamp.current());
    assert!(!scripts.made_at(hour));
    let mut fixture = Fixture::new("scripts seek identity");
    let mut scripts = fixture.scripts(&needs).for_first_picture(OrdersPolicy::MayLag);
    scripts.first_picture_shown(&view);
    live_reply(&mut fixture, &mut scripts);
    assert!(scripts.made_at(hour));
    fixture.views.entry().expect("the playhead's views").playhead().seek(hour);
    assert!(!scripts.made_at(hour));
    assert!(scripts.raids(RECORDING.branch, ours).is_none());
}

#[test]
fn deferred_audio_refreshes_music_at_the_paused_hour() {
    for available in [true, false] {
        let mut fixture = Fixture::new("deferred music");
        let ours = super::ours(&self::fixture(), &perspective::Choice::default()).unwrap();
        let needs: Vec<_> = read_by(&fixture, ours).into_iter().map(Need::every).collect();
        let mut scripts = fixture.scripts(&needs).for_first_picture(OrdersPolicy::MayLag);
        let slot = Arc::new(std::sync::OnceLock::new());
        scripts.content.audio = None;
        scripts.content.deferred_audio = Some(Arc::clone(&slot));
        let mut view = View::default();
        view.graphics.counters = false;
        scripts.shown = (false, true);
        scripts.ensure_open();
        scripts.ask_rows();
        fixture.posted();
        asked(&mut scripts, Settling::Whole).unwrap();
        assert!(scripts.music_at().is_none());
        assert!(scripts.made_at(fixture.hour));

        scripts.first_picture_shown(&view);
        assert!(slot.set(available.then(|| Arc::clone(&fixture.audio))).is_ok());
        assert!(scripts.inputs_changed());
        let mut inputs = viewer_layer_core::layers::Inputs::new(fixture.views.entry().unwrap().kinds(), super::NAME);
        scripts.inputs(&view, &mut inputs).unwrap();
        assert!(!scripts.inputs_changed());
        asked(&mut scripts, Settling::Whole).unwrap();
        assert!(scripts.made_at(fixture.hour));
        assert_eq!(scripts.music_at().map(|(at, _)| at), available.then_some(fixture.hour));
    }
}

#[test]
fn a_hidden_scripts_layer_and_an_empty_music_library_finish_an_exact_picture() {
    let mut fixture = Fixture::new("empty scripts");
    fixture.audio = music_with(&[]);
    let ours = super::ours(&self::fixture(), &perspective::Choice::default()).unwrap();
    let needs: Vec<_> = read_by(&fixture, ours).into_iter().map(Need::every).collect();
    let mut scripts = fixture.scripts(&needs).for_first_picture(OrdersPolicy::MayLag);
    scripts.first_picture_shown(&View::default());
    scripts.shown = (false, true);
    let hour = fixture.hour;
    scripts.ensure_open();
    scripts.ask_rows();
    fixture.posted();
    asked(&mut scripts, Settling::Whole).unwrap();
    assert!(scripts.music_at().is_none());
    assert!(scripts.made_at(hour));

    scripts.shown = (false, false);
    drop(scripts.close());
    assert!(scripts.made_at(hour));
    assert_eq!(scripts.published(), super::Published::Current);
}

#[test]
fn a_campaign_worker_raid_refusal_keeps_the_resolved_viewing_country() {
    let fixture = Fixture::new("scripts refusal");
    let mut frame = self::fixture();
    frame.tables[TableId::States.index()] = TableView::Unavailable { reason: "state rows withheld for this hour".into() }.into();
    let choice = perspective::Choice { country: perspective::Country::Tag("ENG".into()), ..Default::default() };
    let viewer = super::ours(&frame, &choice).unwrap();
    assert_ne!(viewer, 0);
    let job = super::Job {
        frame: Arc::new(frame), choice, content: fixture.content(), raids: true, music: false,
        whole: true, request: super::Request { revision: 0, seek: 0, schema: 0, shown: (true, false) },
        viewer: None, campaign: true, independent: false,
    };
    let mut worker = super::Evaluating::default();
    let product = worker.evaluate(&job, &mut Vec::new(), &mut Vec::new()).unwrap();
    let icons = product.raids.unwrap();
    assert!(icons.drawable_at(RECORDING.branch, job.frame.hour, viewer));
    assert!(icons.report.warnings().iter().any(|why| why.contains("state rows withheld")));
    assert!(product.complete);
}

#[test]
fn a_bounded_scripts_worker_can_hold_a_publication_until_the_first_campaign_picture() {
    use std::sync::mpsc;
    use viewer_layer_core::layers::Upstream;

    for policy in [OrdersPolicy::Bounded, OrdersPolicy::MayLag] {
        let mut frame = self::fixture();
        test_support::put::<tables::RaidTargetStatuses>(&mut frame, (0..101).map(|ordinal| test_support::status(ordinal, 3)).collect());
        let mut fixture = Fixture::recorded("held scripts", &frame, |_, _, status| status);
        let ours = super::ours(&frame, &perspective::Choice::default()).unwrap();
        let needs: Vec<_> = read_from(&fixture, &frame, ours).into_iter().map(Need::every).collect();
        let mut scripts = fixture.scripts(&needs).for_first_picture(policy);
        assert!(!scripts.lags_while_playing());
        scripts.ensure_open();
        scripts.ask_rows();
        fixture.posted();
        asked(&mut scripts, Settling::Whole).unwrap();
        let first = fixture.hour;
        assert!(scripts.made_at(first));
        assert_eq!(scripts.stats().evaluations.values().sum::<u64>(), 1, "with nothing to show, the first picture is one whole evaluation");

        let (send, done) = viewer_runtime::landed::channel();
        let (jobs, receive) = mpsc::channel();
        let open = scripts.open.as_mut().unwrap();
        (open.jobs, open.done) = (jobs, done);
        fixture.step();
        scripts.applied = Some(fixture.hour);
        scripts.ask_rows();
        fixture.posted();
        let mirrors = viewer_layer_core::playhead_host::mirror::Mirrors::default();
        let upstream = Upstream::new(&[]);
        scripts.clock.step(super::MUSIC_RATE.interval());
        scripts.offer(false);
        let job = loop {
            if let super::Work::Evaluate(job) = receive.recv().unwrap() {
                break job;
            }
        };
        assert!(!job.independent);
        assert!(scripts.open.as_ref().unwrap().busy);
        let bounded = Settling::step().behind_bound(u32::MAX, scripts.behind_bound());
        assert!(bounded.waits());

        let before = scripts.epoch;
        let waited = scripts.stats().waited;
        assert!(!scripts.first_picture_shown(&View::default()));
        assert_eq!(scripts.lags_while_playing(), policy.may_lag());
        assert_eq!(scripts.epoch, before);
        if policy.may_lag() {
            scripts.join(&mirrors, &upstream, Settling::step()).unwrap();
            assert!(scripts.open.as_ref().unwrap().busy);
            assert_eq!(scripts.stats().waited, waited);
        }

        let mut worker = super::Evaluating::default();
        let product = engine_executable::executable_tables::scope(Some(fixture.tables), || worker.evaluate(&job, &mut Vec::new(), &mut Vec::new())).expect("the bounded worker's rows cover its result");
        assert!(!product.complete && product.music_evaluated);
        assert_eq!(product.raids.as_ref().unwrap().report.cycle, (100, 101));
        send.send(super::Done { product: Some(product), missed_raids: Vec::new(), missed_music: Vec::new(), ns: 0, request: job.request, independent: job.independent }).ok().unwrap();
        scripts.join(&mirrors, &upstream, Settling::step()).unwrap();
        let icons = scripts.raids(RECORDING.branch, ours).unwrap();
        let at = if policy.may_lag() { first } else { fixture.hour };
        assert!(icons.drawable_at(RECORDING.branch, at, ours), "the late bounded batch may replace raids only on a bounded side");

        scripts.offer(true);
        let job = loop {
            if let super::Work::Evaluate(job) = receive.recv().unwrap() {
                break job;
            }
        };
        let product = engine_executable::executable_tables::scope(Some(fixture.tables), || worker.evaluate(&job, &mut Vec::new(), &mut Vec::new())).unwrap();
        send.send(super::Done { product: Some(product), missed_raids: Vec::new(), missed_music: Vec::new(), ns: 0, request: job.request, independent: job.independent }).ok().unwrap();
        scripts.join(&mirrors, &upstream, bounded).unwrap();
        assert_eq!(scripts.stats().waited, waited + 1);
        assert_eq!(scripts.product().unwrap().hour, fixture.hour);
        drop(send);
    }
}

#[test]
fn a_pre_handoff_scripts_reply_notifies_an_exact_request_and_keeps_its_product() {
    use std::sync::mpsc;

    let mut fixture = Fixture::new("pre-handoff Scripts reply");
    let ours = super::ours(&self::fixture(), &perspective::Choice::default()).unwrap();
    let needs: Vec<_> = read_by(&fixture, ours).into_iter().map(Need::every).collect();
    let mut scripts = fixture.scripts(&needs).for_first_picture(OrdersPolicy::MayLag);
    let hour = fixture.hour;
    scripts.ensure_open();
    scripts.ask_rows();
    fixture.posted();
    let (woke, progress) = mpsc::channel();
    fixture.views.set_on_publish(Arc::new(move || { let _ = woke.send(()); }));
    scripts.offer(true);
    scripts.first_picture_shown(&View::default());
    let done = scripts.open.as_ref().unwrap().done.recv().unwrap();
    progress.recv().unwrap();
    scripts.take(done);
    assert!(scripts.made_at(hour));
    let before = scripts.schema().unwrap();
    let count = scripts.stats().evaluations.values().sum::<u64>();
    asked(&mut scripts, Settling::Whole).unwrap();
    assert!(scripts.made_at(hour));
    assert_eq!(scripts.schema().unwrap(), before);
    assert_eq!(scripts.stats().evaluations.values().sum::<u64>(), count);
}

#[test]
fn losing_the_resolved_viewer_withholds_music_until_the_current_refusal_finishes() {
    use viewer_layer_core::{layers::Upstream, vision};

    let mut fixture = Fixture::new("Scripts without a resolved viewer");
    let ours = super::ours(&self::fixture(), &perspective::Choice::default()).unwrap();
    let needs: Vec<_> = read_by(&fixture, ours).into_iter().map(Need::every).collect();
    let mut scripts = fixture.scripts(&needs).for_first_picture(OrdersPolicy::MayLag);
    scripts.first_picture_shown(&View::default());
    scripts.set_viewer(Some(Some(ours)));
    live_reply(&mut fixture, &mut scripts);
    let hour = fixture.hour;
    assert!(scripts.made_at(hour));
    assert!(scripts.landed_music().is_some());

    let vision = vision::Vision::new(Arc::new(vision::Content::new(Err("no fog in the fixture".to_owned()))));
    let layers: Vec<Box<dyn Layer>> = vec![Box::new(vision)];
    let upstream = Upstream::new(&layers);
    scripts.resolve_viewer(&upstream);
    assert!(!scripts.made_at(hour));
    assert!(scripts.landed_music().is_none());
    scripts.settle_with(&Default::default(), &upstream, Settling::Whole).unwrap();
    assert!(scripts.made_at(hour));
    assert!(scripts.landed_music().is_none());
    let report = &scripts.product().unwrap().raids.as_ref().unwrap().report;
    assert!(report.warnings().iter().any(|warning| warning.contains("did not resolve a viewing country")));
}

#[test]
fn the_bounded_campaign_worker_replies_again_when_the_requested_music_changes() {
    use viewer_layer_core::layers::Inputs;

    let mut fixture = Fixture::new("Scripts settings before first presentation");
    let ours = super::ours(&self::fixture(), &perspective::Choice::default()).unwrap();
    let needs: Vec<_> = read_by(&fixture, ours).into_iter().map(Need::every).collect();
    let mut scripts = fixture.scripts(&needs).for_first_picture(OrdersPolicy::MayLag);
    scripts.ensure_open();
    scripts.ask_rows();
    fixture.posted();
    scripts.offer(true);
    asked(&mut scripts, Settling::Whole).unwrap();
    let hour = fixture.hour;
    assert!(scripts.made_at(hour));
    assert!(scripts.open.as_ref().unwrap().handed_whole);

    let mut view = View { sound: false, ..View::default() };
    (view.graphics.counters, view.graphics.raid_icons) = (true, true);
    let mut inputs = Inputs::new(fixture.views.entry().expect("the playhead's views").kinds(), super::NAME);
    scripts.inputs(&view, &mut inputs).unwrap();
    assert!(!scripts.made_at(hour));
    assert!(!scripts.lags_while_playing());
    asked(&mut scripts, Settling::Whole).unwrap();
    assert!(scripts.made_at(hour));
    assert!(scripts.raids(RECORDING.branch, ours).is_some());
    assert!(scripts.music_at().is_none());
}

#[test]
fn a_failed_campaign_worker_keeps_naming_its_refusal_before_first_presentation() {
    let fixture = Fixture::new("Scripts worker failed on this seek");
    let mut frame = self::fixture();
    let choice = perspective::Choice { country: perspective::Country::Tag("ENG".into()), ..Default::default() };
    let viewer = super::ours(&frame, &choice).unwrap();
    frame.hour = 1;
    let mut job = super::Job {
        frame: Arc::new(frame), choice, content: fixture.content(), raids: true, music: false,
        whole: true, request: super::Request { revision: 0, seek: 4, schema: 0, shown: (true, false) },
        viewer: Some(Some(viewer)), campaign: true, independent: false,
    };
    let mut worker = super::Evaluating::default();
    worker.failed(&job);
    Arc::get_mut(&mut job.frame).unwrap().hour = 2;
    let product = worker.evaluate(&job, &mut Vec::new(), &mut Vec::new()).unwrap();
    let icons = product.raids.unwrap();
    assert!(icons.drawable_at(RECORDING.branch, 2, viewer));
    assert!(icons.report.warnings().iter().any(|why| why.contains("worker failed during this seek")));
    assert!(product.complete);
}

#[test]
fn the_script_readers_read_rows_at_the_head_learning_their_tables_and_close_with_the_view() {
    let mut fixture = Fixture::new("readers");
    let ours = super::ours(&self::fixture(), &perspective::Choice::default()).unwrap();
    let read = read_by(&fixture, ours);
    assert!(read.contains(&tables::WarRelations::ID), "{read:?}");
    let primed: Vec<TableId> = read.iter().copied().filter(|&table| table != tables::WarRelations::ID).collect();
    let mut scripts = fixture.scripts(&primed.iter().map(|&table| Need::keys(table)).collect::<Vec<Need>>());
    assert!(scripts.raids(RECORDING.branch, ours).is_none() && scripts.music_at().is_none(), "nothing while the tables load: the window shows today's");
    let reached = loop {
        let tables: Vec<TableId> = scripts.needs().iter().map(|need| need.table).collect();
        assert!(fixture.hour + 2 < HOURS as Hour, "the recording ran out of hours before the scripts evaluated: {tables:?}");
        step(&mut fixture, &mut scripts, Settling::Whole).unwrap();
        assert_eq!(scripts.stats().ran_out, 0, "deterministic catch-up must never run out");
        if let Some(reached) = published(&scripts, ours, fixture.hour) {
            break reached;
        }
    };
    let learned: Vec<TableId> = scripts.needs().iter().map(|need| need.table).collect();
    assert!(learned.contains(&tables::WarRelations::ID) && learned.contains(&tables::RaidTargetStatuses::ID), "learned by reading: {learned:?}");
    assert_eq!(reached, today(&fixture, fixture.hour, ours), "the same as today's evaluation over today's frame of the hour");
    assert!(fixture.held().contains(&tables::WarRelations::ID), "the store keeps the views the scripts read");
    scripts.shown = (false, false);
    if let Some(closing) = scripts.close() {
        closing.join().expect("the scripts' closing thread");
    }
    assert!(!fixture.held().contains(&tables::WarRelations::ID), "closed, the scripts' reader lets its tables go");
    assert!(scripts.raids(RECORDING.branch, ours).is_none() && scripts.music_at().is_none(), "closed, it holds nothing");
    fixture.step();
    assert!(fixture.held().is_empty(), "no reader is left, so the store keeps no view: {:?}", fixture.held());
    let mut stopped = fixture.scripts(&primed.iter().map(|&table| Need::every(table)).collect::<Vec<Need>>());
    stopped.ensure_open();
    let (dead_send, dead_done) = viewer_runtime::landed::channel();
    drop(dead_send);
    if let Some(open) = stopped.open.as_mut() {
        open.done = dead_done;
        open.busy = true;
    }
    let err = asked(&mut stopped, Settling::Whole).unwrap_err().to_string();
    assert!(err.contains("worker stopped"), "{err}");
}

#[test]
fn a_stopped_picture_shows_the_scripts_product_of_its_own_hour() {
    let mut fixture = Fixture::new("stopped");
    let ours = super::ours(&self::fixture(), &perspective::Choice::default()).unwrap();
    let primed: Vec<Need> = read_by(&fixture, ours).iter().map(|&table| Need::every(table)).collect();
    let mut scripts = fixture.scripts(&primed);
    let mut stopped = 0;
    while stopped < 3 {
        assert!(fixture.hour + 2 < HOURS as Hour, "the recording ran out of hours");
        step(&mut fixture, &mut scripts, Settling::Whole).unwrap();
        assert_eq!(scripts.stats().ran_out, 0, "deterministic catch-up must never run out");
        let Some(reached) = published(&scripts, ours, fixture.hour) else { continue };
        assert_eq!(reached, today(&fixture, fixture.hour, ours), "hour {}: the stopped picture is today's evaluation of its own hour", fixture.hour);
        assert_eq!(viewer_layer_core::layers::Layer::published(&scripts), viewer_layer_core::layers::Published::Current, "its product stands at the rows it has seen");
        stopped += 1;
    }
    let evaluations: u64 = scripts.stats().evaluations.values().sum();
    for _ in 0..8 {
        let behind = (fixture.hour + 1 - scripts.product().expect("published above").hour) as u32;
        step(&mut fixture, &mut scripts, Settling::step().behind_bound(behind, viewer_layer_core::layers::BOUND)).unwrap();
        let behind = fixture.hour - scripts.product().expect("published above").hour;
        assert!((0..viewer_layer_core::layers::BOUND as Hour).contains(&behind), "{behind} hours behind at hour {}", fixture.hour);
    }
    assert!(scripts.stats().evaluations.values().sum::<u64>() > evaluations, "the cycle is evaluated at the publication's rate");
    assert!(scripts.stats().rated > 0, "the music chances' rate withheld reads of them while the hours ran");
    let withheld = scripts.stats().rated;
    assert!(!scripts.music_due(false), "inside its interval the rate withholds the chances");
    assert_eq!(scripts.stats().rated, withheld + 1);
    scripts.clock.step(super::MUSIC_RATE.interval());
    assert!(scripts.music_due(false), "its interval elapsed, the chances are read again");
    assert_eq!(scripts.stats().rated, withheld + 1, "and nothing more is withheld");
    step(&mut fixture, &mut scripts, Settling::Whole).unwrap();
    let stopped_at = fixture.hour;
    scripts.applied = Some(stopped_at);
    fixture.posted();
    asked(&mut scripts, Settling::Whole).unwrap();
    assert_eq!(scripts.stats().ran_out, 0);
    assert_eq!(published(&scripts, ours, stopped_at), Some(today(&fixture, stopped_at, ours)), "the picture the hours stopped on is its own hour's");
}
