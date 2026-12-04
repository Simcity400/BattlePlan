use std::sync::Arc;

use dataset::log::{self, Amendment, Birth, Filter, IndexAdd, LogOut};
use dataset::log_read::Cost;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, Kind, Level, Seed, Shape, StreamDataset, stream_key};
use timeline::{Quality, Span};
use views::{LogAsk, Scope};
use widget_core::model::Cell;

use crate::core::{Content, Found, Request};
use crate::store::{Read, Store};
use crate::stream_tests::Root;

pub(crate) static DIARY: Descriptor = Descriptor {
    name: "test.diary",
    version: 1,
    title: "Synthetic diary",
    shape: Shape::Log,
    key: "entry",
    columns: &[ColumnSpec::new("what", CellKind::Value, "The hour it was written"), ColumnSpec::new("country", CellKind::Value, "Its country").indexed()],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The synthetic diary is dark where it says so.",
};

pub(crate) static DIARY_SET: StreamDataset = StreamDataset { descriptor: &DIARY, inputs: &[], kind: Kind::Log, seed: Seed::HourBefore, open: |_, _| panic!("the synthetic diary is written by the tests, never folded") };

fn diary() -> Instance {
    DIARY.instance(DIARY.defaults())
}

const COUNTRIES: u64 = 1_500;
const AMENDED: u64 = 100;

fn written(branch: Span, per_hour: u64, dark: (i32, i32)) -> Vec<(i32, Vec<u8>)> {
    let chunks = dataset::chunks(branch);
    let mut out = LogOut::new(&DIARY);
    let mut next = 0u64;
    let mut open: Vec<(i32, u64, i64)> = Vec::new();
    branch_hours(branch)
        .map(|hour| {
            out.begin(hour);
            if (dark.0..=dark.1).contains(&hour) {
                out.dark(Dark::Gap(Arc::from("No session was recorded at these hours.")));
            } else {
                out.lit();
                for _ in 0..per_hour {
                    let id = next;
                    next += 1;
                    out.born(Birth { id, index: vec![(1, id % COUNTRIES)], cells: vec![Cell::Int(i64::from(hour)), Cell::Empty], children: Vec::new() });
                    if id % AMENDED == 0 {
                        open.push((hour, id, 0));
                    }
                }
                if hour % 100 == 0 {
                    for (born, id, steps) in &mut open {
                        *steps += 1;
                        out.amend(Amendment { born: *born, id: *id, index: Vec::new(), cells: vec![Cell::Int(-*steps), Cell::Empty], children: Vec::new() });
                    }
                    open.retain(|(_, _, steps)| *steps < 3);
                }
            }
            let mut bytes = Vec::new();
            if chunks.iter().any(|c| c.first() == hour) {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect()
}

fn branch_hours(branch: Span) -> std::ops::RangeInclusive<i32> {
    branch.first()..=branch.last()
}

fn store_log(root: &Root, hours: &[(i32, Vec<u8>)], through: i32) {
    let instance = diary();
    for chunk in dataset::chunks(root.branch) {
        let stored: Vec<(i32, Vec<u8>)> = hours.iter().filter(|(h, _)| chunk.contains(*h) && *h <= through).cloned().collect();
        let Some((first, rest)) = stored.split_first() else { continue };
        let mut writer = root.cache.stream_writer(&stream_key(&root.recording, &instance, chunk, Level::Hour), chunk, &first.1).unwrap();
        for (hour, bytes) in rest {
            writer.append_hour(*hour, bytes).unwrap();
        }
        writer.close().unwrap();
        let built = log::build(chunk, &stored).unwrap();
        for (l, &shift) in dataset::level::LEVELS.iter().enumerate() {
            let Some((first, rest)) = built[l].split_first() else { continue };
            let mut writer = root.cache.stream_writer(&stream_key(&root.recording, &instance, chunk, Level::Shift(shift)), Level::Shift(shift).span(chunk), &first.1).unwrap();
            for (bucket, bytes) in rest {
                writer.append_hour(*bucket, bytes).unwrap();
            }
            writer.close().unwrap();
        }
    }
}

fn scope(offset: u32, limit: u32, filter: Option<Filter>) -> Scope {
    Scope { trailing: None, px: 0, zoom: None, log: Some(LogAsk { offset, limit, filter }) }
}

fn ask(store: &mut Store, hour: i32, generation: u64, scope: Scope) -> Found {
    store.read(&diary(), &Request { source: 0, hour, generation, serial: 0, window: Some(scope) }).found
}

fn page(found: &Found) -> (dataset::log_read::Page, i32, Quality) {
    match found {
        Found::Reading { shows, quality, content: Content::Window(slice) } => (views::log::page(slice, slice.through).unwrap(), *shows, *quality),
        other => panic!("a log window is answered, not {other:?}"),
    }
}

fn spent(store: &mut Store, read: impl FnOnce(&mut Store) -> Found) -> (Found, Cost) {
    let before = store.log_cost();
    let found = read(store);
    let after = store.log_cost();
    (found, Cost { level_entries: after.level_entries - before.level_entries, level_bytes: after.level_bytes - before.level_bytes, hour_entries: after.hour_entries - before.hour_entries, hour_bytes: after.hour_bytes - before.hour_bytes, occurrences: after.occurrences - before.occurrences })
}

#[test]
fn a_log_of_a_million_occurrences_is_read_by_its_window_and_count_and_its_costs_are_counted() {
    let branch = Span::new(0, 43_799).unwrap();
    let dark = (20_000, 20_099);
    let hours = written(branch, 23, dark);
    let root = Root::new("diary-million", branch);
    store_log(&root, &hours, branch.last());
    let occurrences = 23 * (branch.last() + 1 - 100) as u64;
    let bytes: u64 = dataset::chunks(branch)
        .into_iter()
        .flat_map(|chunk| Level::all().map(move |level| (chunk, level)))
        .map(|(chunk, level)| std::fs::metadata(root.cache.stream_path(&stream_key(&root.recording, &diary(), chunk, level))).map_or(0, |m| m.len()))
        .sum();
    let mut store = root.store();
    let last = branch.last();

    let (found, end) = spent(&mut store, |s| ask(s, last, 1, scope(0, 50, None)));
    let (end_page, shows, quality) = page(&found);
    assert_eq!((shows, quality), (last, Quality::Exact));
    assert_eq!(end_page.total, occurrences, "the count is every occurrence up to the playhead");
    assert!(end_page.bounded, "a dark stretch makes the count a lower bound");
    assert_eq!(end_page.rows.len(), 50);
    assert_eq!(end_page.rows[0].position, occurrences - 1, "the newest first");
    assert!(end.occurrences < 2_000, "the window at the end reads hundreds of occurrences, not the log: {end:?}");

    let mut step = Cost::default();
    let (stepped, _) = spent(&mut store, |s| {
        let held = ask(s, last - 1, 2, scope(0, 50, None));
        let (found, cost) = spent(s, |s| ask(s, last, 2, scope(0, 50, None)));
        step = cost;
        let (before, after) = (Cost::default(), cost);
        assert_eq!((after.hour_entries - before.hour_entries, after.level_entries - before.level_entries), (1, 0), "stepping one hour reads that hour and nothing else");
        drop(held);
        found
    });
    let (stepped, ..) = page(&stepped);
    assert_eq!(stepped.total, end_page.total, "a step counts what a read counts");
    assert_eq!(stepped.rows[..50], end_page.rows[..], "a step prepends what a read shows");

    let middle = last / 2;
    let (found, seek) = spent(&mut store, |s| ask(s, middle, 3, scope(0, 50, None)));
    let (mid_page, ..) = page(&found);
    assert_eq!(mid_page.total, 23 * (middle + 1) as u64 - if middle >= dark.0 { 23 * u64::try_from((middle.min(dark.1) - dark.0) + 1).unwrap() } else { 0 });
    assert!(seek.occurrences < 2_000, "a seek re-reads only the window: {seek:?}");

    let filter = Some(Filter::one(1, 7));
    let (found, filtered) = spent(&mut store, |s| ask(s, last, 4, scope(0, 50, filter)));
    let (one, ..) = page(&found);
    assert_eq!(one.total, (0..occurrences).filter(|id| id % COUNTRIES == 7).count() as u64, "the filter is counted from the index");
    assert!(one.rows.iter().all(|row| row.occurrence.index.contains(&(1, 7))));
    assert_eq!(one.rows.len(), 50);
    assert!(filtered.hour_entries < 1_000, "a filtered window reads only the hours whose buckets hold a match: {filtered:?}");

    let wanted = [7u64, 42, 300, 777, 1_499];
    let many = Some(Filter::new(1, wanted));
    let (found_many, filtered_many) = spent(&mut store, |s| ask(s, last, 5, scope(0, 50, many)));
    let (several, ..) = page(&found_many);
    assert_eq!(several.total, (0..occurrences).filter(|id| wanted.contains(&(id % COUNTRIES))).count() as u64, "a several-value filter is counted from the index");
    assert!(several.rows.iter().all(|row| row.occurrence.index.iter().any(|&(c, v)| c == 1 && wanted.contains(&v))));
    assert_eq!(several.rows.len(), 50);
    assert!(filtered_many.hour_entries < 1_000, "a several-value filtered window reads only the hours whose buckets hold a match: {filtered_many:?}");

    let memory = match &found {
        Found::Reading { content: Content::Window(slice), .. } => slice.window.memory(),
        _ => 0,
    };
    eprintln!("log costs at {occurrences} occurrences, {bytes} bytes stored ({:.2} per occurrence)", bytes as f64 / occurrences as f64);
    eprintln!("window of 50 at the end: {end:?}");
    eprintln!("step one hour: {step:?}");
    eprintln!("seek to the middle: {seek:?}");
    eprintln!("one-country filter at the end: {filtered:?}");
    eprintln!("five-country filter at the end: {filtered_many:?}");
    eprintln!("memory held by one window: {memory} bytes");
}

#[test]
fn a_log_step_rereads_on_a_promoting_amendment_and_counts_multi_value_unions_once() {
    let branch = Span::new(0, 99).unwrap();
    let mut out = LogOut::new(&DIARY);
    let hours: Vec<(i32, Vec<u8>)> = branch_hours(branch)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            match hour {
                10 => out.born(Birth { id: 0, index: vec![(1, 10)], cells: vec![Cell::Int(10), Cell::Empty], children: Vec::new() }),
                20 => out.born(Birth { id: 1, index: vec![(1, 20)], cells: vec![Cell::Int(20), Cell::Empty], children: Vec::new() }),
                30 => out.born(Birth { id: 2, index: vec![(1, 10), (1, 20)], cells: vec![Cell::Int(30), Cell::Empty], children: Vec::new() }),
                50 => out.amend(Amendment {
                    born: 10,
                    id: 0,
                    index: IndexAdd::of(1, &[10], &[20]).into_iter().collect(),
                    cells: vec![Cell::Int(50), Cell::Empty],
                    children: Vec::new(),
                }),
                _ => {}
            }
            let mut bytes = Vec::new();
            if hour == branch.first() {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let root = Root::new("diary-promote", branch);
    store_log(&root, &hours, branch.last());
    let mut store = root.store();

    let (early, ..) = page(&ask(&mut store, 30, 1, scope(0, 10, Some(Filter::one(1, 20)))));
    assert_eq!((early.total, early.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>()), (2, vec![30, 20]));
    let (union, ..) = page(&ask(&mut store, 30, 2, scope(0, 10, Some(Filter::new(1, [10, 20])))));
    assert_eq!((union.total, union.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>()), (3, vec![30, 20, 10]));

    let held = ask(&mut store, 49, 3, scope(0, 10, Some(Filter::one(1, 20))));
    let (promoted, ..) = page(&ask(&mut store, 50, 3, scope(0, 10, Some(Filter::one(1, 20)))));
    drop(held);
    assert_eq!((promoted.total, promoted.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>()), (3, vec![30, 20, 10]));
    assert_eq!(promoted.rows[2].occurrence.cells[0], Cell::Int(50), "the promoted row carries its amendment");

    let held = ask(&mut store, 49, 4, scope(0, 10, Some(Filter::one(1, 10))));
    let (found, cost) = spent(&mut store, |s| ask(s, 50, 4, scope(0, 10, Some(Filter::one(1, 10)))));
    drop(held);
    let (still, ..) = page(&found);
    assert_eq!((still.total, still.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>()), (2, vec![30, 10]));
    assert_eq!((cost.hour_entries, cost.level_entries), (1, 0), "a step without promotion reads only the new hour");

    let held = ask(&mut store, 49, 5, scope(0, 10, Some(Filter::new(1, [10, 20]))));
    let (found, cost) = spent(&mut store, |s| ask(s, 50, 5, scope(0, 10, Some(Filter::new(1, [10, 20])))));
    drop(held);
    let (both, ..) = page(&found);
    assert_eq!((both.total, both.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>()), (3, vec![30, 20, 10]));
    assert_eq!((cost.hour_entries, cost.level_entries), (1, 0), "adding a second matching value to an already-matching row does not re-read");
}

#[test]
fn a_log_still_baking_shows_what_is_stored_damage_is_named_and_a_rebake_is_read_again() {
    let branch = Span::new(0, 9_999).unwrap();
    let hours = written(branch, 2, (6_000, 6_009));
    let root = Root::new("diary-promises", branch);
    let mut store = root.store();
    assert!(matches!(ask(&mut store, 5_000, 1, scope(0, 10, None)), Found::Nothing), "nothing stored: the view waits");

    store_log(&root, &hours, 5_000);
    let (shown, shows, quality) = page(&ask(&mut store, 7_000, 2, scope(0, 10, None)));
    assert_eq!((shows, quality), (4_319, Quality::Beyond), "a bake still running shows what is stored so far: the chunk being baked counts once every file of its unit reaches the hour, as for any stream");
    assert_eq!(shown.total, 2 * 4_320);

    drop(store);
    root.discard(&diary());
    store_log(&root, &hours, branch.last());
    let mut store = root.store();
    let (whole, shows, quality) = page(&ask(&mut store, 7_000, 3, scope(0, 3_000, None)));
    assert_eq!((shows, quality), (7_000, Quality::Exact), "the rebaked log is read again");
    assert_eq!(whole.gaps.len(), 1);
    assert_eq!((whole.gaps[0].first, whole.gaps[0].last), (6_000, 6_009));

    let chunk = dataset::chunks(branch)[1];
    let path = root.cache.stream_path(&stream_key(&root.recording, &diary(), chunk, Level::Shift(12)));
    drop(store);
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes.len() - 3;
    bytes[at] ^= 0x5a;
    std::fs::write(&path, bytes).unwrap();
    let mut store = root.store();
    match ask(&mut store, 9_000, 4, scope(0, 10, None)) {
        Found::Damaged { chunk: damaged, .. } => assert_eq!(damaged, chunk, "the damaged unit is named"),
        other => panic!("a damaged index is reported, not {other:?}"),
    }
}

fn listed(_: &views::Options, page: &dataset::log_read::Page, _: &views::Beside<'_>, hour: i32) -> Result<widget_core::model::Valid<widget_table::TableModel>, String> {
    let mut t = widget_table::TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    for row in &page.rows {
        t.row(&format!("{}-{}", row.occurrence.born, row.occurrence.id)).at(date, row.occurrence.born);
    }
    t.build().map_err(|e| e.to_string())
}

static CHOSEN_DIARY: views::View = views::View {
    kind: "test",
    view: "diary",
    title: "Synthetic diary",
    group: "Test",
    label: "Diary",
    family: views::Family::Table,
    reads: &[views::Read { dataset: &DIARY, params: &[] }],
    options: &[views::common::COUNTRY],
    program: views::Program::Log(views::log::LogProgram { project: listed, filter: |o| views::log::country(&DIARY, "country", o, views::common::COUNTRY.name) }),
    choose: None,
};

struct Holders {
    store: Store,
}

impl Read for Holders {
    fn read(&mut self, instance: &Instance, request: &Request) -> crate::core::Delivery {
        if instance.name() != dataset::holders::HOLDERS.name {
            return self.store.read(instance, request);
        }
        use widget_core::model::{Column, RowKey, Table};
        use widget_core::{Fixed, Reason, TextValue, Value};
        let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let n = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
        for (tag, slot, first, last) in [("KQA", 7, 0, Some(23)), ("KQD", 5, 0, None), ("KQA", 3, 24, None)] {
            let text = |t: &str| Cell::Text(TextValue::from_option(Some(t), Reason::new("no name").unwrap()));
            table.push(RowKey::new(format!("{tag}#{slot}@{first}")), vec![text(tag), Cell::Empty, Cell::Empty, text(tag), n(slot), n(first), last.map_or(Cell::Empty, n)]).unwrap();
        }
        let content = Content::Table(Arc::new(dataset::State::new(table)));
        crate::core::Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: Quality::Exact, content } }
    }

    fn progress(&mut self, instance: &Instance) -> crate::core::Progress {
        self.store.progress(instance)
    }
}

#[test]
fn a_page_with_a_country_chosen_in_the_chooser_filters_its_log_to_every_slot_the_country_held() {
    let branch = Span::new(0, 99).unwrap();
    let mut out = LogOut::new(&DIARY);
    let hours: Vec<(i32, Vec<u8>)> = branch_hours(branch)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let slot = match hour {
                10 => Some(7),
                20 => Some(5),
                30 => Some(3),
                _ => None,
            };
            if let Some(slot) = slot {
                out.born(Birth { id: u64::try_from(hour).unwrap(), index: vec![(1, slot)], cells: vec![Cell::Int(i64::from(hour)), Cell::Empty], children: Vec::new() });
            }
            let mut bytes = Vec::new();
            if hour == branch.first() {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let root = Root::new("diary-chooser", branch);
    store_log(&root, &hours, branch.last());
    let mut store = Holders { store: root.store() };
    let options = CHOSEN_DIARY.options([(views::common::COUNTRY.name.to_owned(), views::OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
    let placement = crate::page::Placement { key: 0, view: &CHOSEN_DIARY, options, rect: scene_marks::Rect::new(0.0, 0.0, 480.0, 300.0) };
    let mut page = crate::page::Page::new(vec![placement], branch).unwrap();
    let kit = crate::stream_tests::Kit::new();
    let clock = crate::cadence::Clock { position: 40.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    for _ in 0..6 {
        page.read(&mut store, &clock);
        page.update(&kit.cx(), &clock, 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {});
    }
    assert_eq!(page.hosted(0).body(), &widget_core::Body::Picture, "the chosen country's log is drawn");
    let (content, _) = page.hosted(0).shows().expect("the log is drawn from a window");
    let shown = views::log::page(content.slice().expect("a log window"), 40).unwrap();
    assert_eq!(shown.ask.filter, Some(Filter::new(1, [3, 7])), "the plain tag the chooser writes is read as the country in both slots it held");
    assert_eq!((shown.total, shown.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>()), (2, vec![30, 10]), "its rows before and after it changed slot, and no other country's");
}

#[test]
fn a_played_log_steps_by_the_hours_it_gained_not_by_every_hour_since_its_window_opened() {
    let branch = Span::new(0, 199).unwrap();
    let mut out = LogOut::new(&DIARY);
    let birth = |id: u64, slot: u64, hour: i32| Birth { id, index: vec![(1, slot)], cells: vec![Cell::Int(i64::from(hour)), Cell::Empty], children: Vec::new() };
    let hours: Vec<(i32, Vec<u8>)> = branch_hours(branch)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let id = u64::try_from(hour).unwrap() * 2;
            out.born(birth(id, 9, hour));
            if hour % 10 == 0 && hour > 0 {
                out.born(birth(id + 1, 7, hour));
            }
            let mut bytes = Vec::new();
            if hour == branch.first() {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let root = Root::new("diary-played", branch);
    store_log(&root, &hours, branch.last());
    let mut store = Holders { store: root.store() };
    let options = CHOSEN_DIARY.options([(views::common::COUNTRY.name.to_owned(), views::OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
    let placement = crate::page::Placement { key: 0, view: &CHOSEN_DIARY, options: options.clone(), rect: scene_marks::Rect::new(0.0, 0.0, 480.0, 300.0) };
    let mut page = crate::page::Page::new(vec![placement], branch).unwrap();
    let kit = crate::stream_tests::Kit::new();
    let at = |hour: i32, playing: bool| crate::cadence::Clock { position: f64::from(hour), speed: if playing { 60.0 } else { 0.0 }, frame_rate: 60.0, playing, generation: 0 };
    for _ in 0..6 {
        page.read(&mut store, &at(40, false));
        page.update(&kit.cx(), &at(40, false), 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {});
    }
    let mut stepped = Vec::new();
    for hour in 41..=120 {
        page.read(&mut store, &at(hour, true));
        stepped.push(page.update(&kit.cx(), &at(hour, true), 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {}).rows_stepped);
    }
    assert_eq!(page.hosted(0).body(), &widget_core::Body::Picture);
    let (content, shown) = page.hosted(0).shows().expect("the log is drawn from a window");
    let whole = views::log::page(content.slice().expect("a log window"), shown).unwrap();
    assert_eq!(shown, 120);
    assert_eq!(whole.rows.len(), 12, "KQA's births at every tenth hour through 120");
    assert_eq!(stepped.last(), Some(&(2 + 12)), "the last hour steps its own two entries and builds the twelve rows it shows, never every entry since the window opened");
    let model = page.panel_of::<widget_table::TableFamily>(0).and_then(|p| p.model()).expect("a drawn log");
    assert_eq!(model, &listed(&options, &whole, &views::Beside::NONE, shown).unwrap(), "the stepped log is the log projected from its whole window");
}

static DECLARED_DIARY: views::View = views::View {
    kind: "test",
    view: "declared-diary",
    title: "Synthetic diary",
    group: "Test",
    label: "Diary",
    family: views::Family::Table,
    reads: &[views::Read { dataset: &DIARY, params: &[] }],
    options: &[],
    program: views::Program::Stamped(views::Stamped::Log(views::log::LogProgram { project: listed, filter: |_| None })),
    choose: None,
};

static HOURLY_DIARY: views::View = views::View {
    kind: "test",
    view: "hourly-diary",
    title: "Synthetic diary",
    group: "Test",
    label: "Diary",
    family: views::Family::Table,
    reads: &[views::Read { dataset: &DIARY, params: &[] }],
    options: &[],
    program: views::Program::Log(views::log::LogProgram { project: listed, filter: |_| None }),
    choose: None,
};

#[test]
fn a_declared_log_on_an_hour_with_no_entry_moves_only_its_stamp_and_an_undeclared_log_projects_again() {
    let branch = Span::new(0, 199).unwrap();
    let mut out = LogOut::new(&DIARY);
    let hours: Vec<(i32, Vec<u8>)> = branch_hours(branch)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            if hour % 10 == 0 {
                out.born(Birth { id: u64::try_from(hour).unwrap(), index: vec![(1, 7)], cells: vec![Cell::Int(i64::from(hour)), Cell::Empty], children: Vec::new() });
            }
            let mut bytes = Vec::new();
            if hour == branch.first() {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let root = Root::new("diary-quiet", branch);
    store_log(&root, &hours, branch.last());
    let mut store = root.store();
    let rect = scene_marks::Rect::new(0.0, 0.0, 480.0, 300.0);
    let placements = [&DECLARED_DIARY, &HOURLY_DIARY].into_iter().enumerate().map(|(i, view)| crate::page::Placement { key: i as u64, view, options: view.options(Vec::new()).unwrap(), rect }).collect();
    let mut page = crate::page::Page::new(placements, branch).unwrap();
    let kit = crate::stream_tests::Kit::new();
    let at = |hour: i32, playing: bool| crate::cadence::Clock { position: f64::from(hour), speed: if playing { 60.0 } else { 0.0 }, frame_rate: 60.0, playing, generation: 0 };
    for _ in 0..6 {
        page.read(&mut store, &at(40, false));
        page.update(&kit.cx(), &at(40, false), 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {});
    }
    let mut frames = Vec::new();
    for hour in 41..=63 {
        page.read(&mut store, &at(hour, true));
        let before = [page.hosted(0).work(), page.hosted(1).work()];
        let mut patched = [0usize; 2];
        page.update(&kit.cx(), &at(hour, true), 1.0 / 60.0, scene_marks::Fades::NONE, |i, p| patched[i] += p.bytes());
        frames.push((hour, [page.hosted(0).work().delta(before[0]), page.hosted(1).work().delta(before[1])], patched));
    }
    let quiet: Vec<_> = frames.iter().filter(|(hour, ..)| hour % 10 != 0 && *hour != 41).collect();
    assert!(quiet.len() > 15);
    for (hour, [declared, hourly], [declared_bytes, _]) in quiet {
        assert_eq!((declared.rows_visited(), declared.rebuilt, declared.applied, *declared_bytes), (0, 0, 0, 0), "hour {hour}: a declared log with no entry visits no row, rebuilds nothing and patches nothing");
        assert_eq!(declared.retimed, 1, "hour {hour}: it moves only its stamp");
        assert!(hourly.rows_visited() > 0, "hour {hour}: an undeclared log projects its page again, the safe default");
    }
    for entry in [50, 60] {
        let (_, [declared, _], _) = frames.iter().find(|(hour, ..)| *hour == entry).expect("an hour with an entry");
        assert!(declared.rows_visited() > 0 && declared.rebuilt == 1, "hour {entry}: an hour with an entry steps the declared log and draws it again");
    }
    let model = |at: usize| page.panel_of::<widget_table::TableFamily>(at).and_then(|p| p.model()).cloned().expect("a drawn log");
    assert_eq!(model(0).hour(), 63, "the declared log is stamped with the hour it shows");
    assert_eq!(model(0), model(1), "three quiet hours after its last entry, the declared log is the log the undeclared one projects at that hour");
}

#[test]
fn same_hour_seek_reuses_log_window() {
    let branch = Span::new(0, 2_000).unwrap();
    let hours = written(branch, 2, (1_200, 1_205));
    let root = Root::new("diary-same-hour-seek", branch);
    store_log(&root, &hours, branch.last());
    let mut store = root.store();
    let sc = scope(0, 50, None);

    let (first, _) = spent(&mut store, |s| ask(s, 1_800, 1, sc.clone()));
    let Found::Reading { content: Content::Window(w1), .. } = &first else { panic!("expected log window") };
    let w1 = Arc::clone(&w1.window);

    let (second, cost) = spent(&mut store, |s| ask(s, 1_800, 2, sc.clone()));
    let Found::Reading { content: Content::Window(w2), .. } = &second else { panic!("expected log window") };
    let w2 = Arc::clone(&w2.window);
    assert!(Arc::ptr_eq(&w1, &w2), "same-hour seek reuses the log window");
    assert_eq!((cost.hour_entries, cost.level_entries, cost.occurrences), (0, 0, 0), "same-hour seek reads nothing: {cost:?}");

    let (third, step_cost) = spent(&mut store, |s| ask(s, 1_801, 2, sc));
    let Found::Reading { content: Content::Window(w3), .. } = &third else { panic!("expected log window") };
    assert!(Arc::ptr_eq(&w2, &w3.window), "playing forward after same-hour seek extends the reused log window");
    assert_eq!((step_cost.hour_entries, step_cost.level_entries), (1, 0), "extending reads only the new hour: {step_cost:?}");
}

#[test]
fn time_chart_reads_and_steps_companion_log_side() {
    use views::series::{self, Lines, Look, MarkerEntry, MarkerSet};
    use widget_core::{Format, TextValue};
    use widget_time_chart::{TimeChart, TimeChartModel};

    const LOOK: Look = Look { measure: "Score", format: Format::Integer, decimals: 0, step: true, absent: "absent" };

    fn extract(at: i32, birth: &Birth) -> Option<MarkerEntry> {
        let what = birth.cells.first().and_then(series::int_cell)?;
        let title = TextValue::Known(widget_core::value::Text::new(format!("Event {what}")).ok()?);
        Some(MarkerEntry { key: format!("d:{}", birth.id), hour: at, title, detail: None, art: None, paint: None })
    }

    fn project(options: &views::Options, slice: &views::Slice, beside: &views::Beside<'_>, hour: i32) -> Result<widget_core::model::Valid<TimeChartModel>, String> {
        let lines = Lines::of(options, beside);
        let markers = match series::log_window(beside, &DIARY, hour) {
            series::LogWindow::None => MarkerSet::default(),
            series::LogWindow::Without(why) => series::without_marker_gap(slice.window.first, hour, &why),
            series::LogWindow::Page(page) => MarkerSet {
                markers: page.rows.iter().filter_map(|r| {
                    let what = r.occurrence.cells.first().and_then(series::int_cell)?;
                    let title = TextValue::Known(widget_core::value::Text::new(format!("Event {what}")).ok()?);
                    Some(MarkerEntry { key: format!("d:{}", r.occurrence.id), hour: r.occurrence.born, title, detail: None, art: None, paint: None })
                }).collect(),
                gaps: series::log_marker_gaps(&page),
            },
        };
        series::chart_marked(&LOOK, &lines, slice, hour, &markers)
    }

    fn step(
        options: &views::Options,
        slice: &views::Slice,
        beside: &views::Beside<'_>,
        model: &mut widget_core::model::Valid<TimeChartModel>,
        gains: &[(i32, views::Gain)],
        hour: i32,
    ) -> Result<(), String> {
        let lines = Lines::of(options, beside);
        series::step_with_log_markers(&LOOK, &lines, slice, beside, &DIARY, true, model, gains, hour, extract)
    }

    static READS: &[views::Read] = &[
        views::Read { dataset: &crate::stream_tests::SCORES, params: &[] },
        views::Read { dataset: &DIARY, params: &[] },
        views::Read { dataset: &dataset::countries::COUNTRIES, params: &[] },
    ];
    static MARKED: views::View = views::View {
        kind: "test",
        view: "marked-chart",
        title: "Marked chart",
        group: "Test",
        label: "Marked",
        family: views::Family::TimeChart,
        reads: READS,
        options: &[],
        choose: None,
        program: views::Program::TimeChart(views::Stepping { project, step, trailing: |_| None }),
    };

    let branch = Span::new(0, 120).unwrap();
    let root = Root::new("chart-companion-log", branch);
    let series_hours = crate::stream_tests::series(branch, 2, &[]);
    root.write(&crate::stream_tests::scores(), &series_hours, branch.last(), true);
    let mut out = LogOut::new(&DIARY);
    let log_hours: Vec<(i32, Vec<u8>)> = branch_hours(branch)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            if hour == 20 || hour == 50 {
                out.born(Birth { id: u64::try_from(hour).unwrap(), index: vec![(1, 1)], cells: vec![Cell::Int(i64::from(hour)), Cell::Empty], children: Vec::new() });
            }
            let mut bytes = Vec::new();
            if hour == branch.first() {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    store_log(&root, &log_hours, branch.last());

    let mut store = root.store();
    let placement = || crate::page::Placement { key: 0, view: &MARKED, options: views::Options::defaults(&[]), rect: scene_marks::Rect::new(0.0, 0.0, 640.0, 300.0) };
    let kit = crate::stream_tests::Kit::new();
    let at = |hour: i32, playing: bool| crate::cadence::Clock { position: f64::from(hour), speed: if playing { 60.0 } else { 0.0 }, frame_rate: 60.0, playing, generation: 0 };
    let mut withheld = crate::page::Page::new(vec![placement()], branch).unwrap();
    for _ in 0..4 {
        withheld.read(&mut store, &at(30, false));
        withheld.update(&kit.cx(), &at(30, false), 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {});
    }
    assert_eq!(withheld.hosted(0).body(), &widget_core::Body::Picture, "a chart whose log beside it is not offered draws without it");
    assert_eq!(withheld.panel_of::<TimeChart>(0).and_then(|p| p.model()).expect("a chart").markers.len(), 0, "an older-format recording is never asked for the log beside a chart");
    let named = |page: &crate::page::Page| page.engine().live().find(|&s| page.engine().instance(s).name() == dataset::countries::COUNTRIES.name).expect("the table read after the log is a side");
    assert!(withheld.engine().is_quiet(named(&withheld)), "a table read after a chart's log beside it serves the markers, so an older-format recording is never asked for it either");
    let mut page = crate::page::Page::new(vec![placement()], branch).unwrap();
    page.offer_beside_windows(true);
    for _ in 0..4 {
        page.read(&mut store, &at(30, false));
        page.update(&kit.cx(), &at(30, false), 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {});
    }
    assert!(!page.engine().is_quiet(named(&page)), "on this format the table read after the log is asked with it");
    assert_eq!(page.hosted(0).body(), &widget_core::Body::Picture);
    let initial = page.panel_of::<TimeChart>(0).and_then(|p| p.model()).expect("initial chart");
    assert_eq!(initial.markers.len(), 1);
    let projected_before = page.hosted(0).work().projected;

    for hour in 31..=60 {
        page.read(&mut store, &at(hour, true));
        page.update(&kit.cx(), &at(hour, true), 1.0 / 60.0, scene_marks::Fades::NONE, |_, _| {});
    }
    let after = page.panel_of::<TimeChart>(0).and_then(|p| p.model()).expect("stepped chart");
    assert_eq!(after.markers.len(), 2, "companion log marker at hour 50 stepped into the chart");
    assert_eq!(page.hosted(0).work().projected, projected_before, "companion log steps incrementally without re-projecting the chart");
}
