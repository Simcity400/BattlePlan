use std::sync::Arc;

use dataset::log::{self, Amendment, Birth, Filter, LogOut};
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
                        out.amend(Amendment { born: *born, id: *id, cells: vec![Cell::Int(-*steps), Cell::Empty], children: Vec::new() });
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

    let filter = Some(Filter { column: 1, value: 7 });
    let (found, filtered) = spent(&mut store, |s| ask(s, last, 4, scope(0, 50, filter)));
    let (one, ..) = page(&found);
    assert_eq!(one.total, (0..occurrences).filter(|id| id % COUNTRIES == 7).count() as u64, "the filter is counted from the index");
    assert!(one.rows.iter().all(|row| row.occurrence.index.contains(&(1, 7))));
    assert_eq!(one.rows.len(), 50);
    assert!(filtered.hour_entries < 1_000, "a filtered window reads only the hours whose buckets hold a match: {filtered:?}");

    let memory = match &found {
        Found::Reading { content: Content::Window(slice), .. } => slice.window.memory(),
        _ => 0,
    };
    eprintln!("log costs at {occurrences} occurrences, {bytes} bytes stored ({:.2} per occurrence)", bytes as f64 / occurrences as f64);
    eprintln!("window of 50 at the end: {end:?}");
    eprintln!("step one hour: {step:?}");
    eprintln!("seek to the middle: {seek:?}");
    eprintln!("one-country filter at the end: {filtered:?}");
    eprintln!("memory held by one window: {memory} bytes");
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
