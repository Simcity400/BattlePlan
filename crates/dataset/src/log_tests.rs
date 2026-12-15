use std::sync::Arc;

use timeline::Span;
use widget_data::model::Cell;

use crate::chart_read::Source;
use crate::log::{self, Amendment, Birth, Child, Entry, Filter, IndexAdd, LogOut, LogReplay, Run};
use crate::log_read::{Ask, Page, page};
use crate::stream::Dark;
use crate::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};

static DIARY: Descriptor = Descriptor {
    name: "test.diary",
    version: 1,
    title: "Diary",
    shape: Shape::Log,
    key: "entry",
    columns: &[
        ColumnSpec::new("what", CellKind::Value, "What happened"),
        ColumnSpec::new("who", CellKind::Value, "Who it happened to").indexed(),
        ColumnSpec::new("kind", CellKind::Value, "Its kind").indexed(),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "",
};

struct Memory {
    chunks: Vec<Span>,
    hours: Vec<Vec<(i32, Vec<u8>)>>,
    levels: Vec<[Vec<(i32, Vec<u8>)>; 3]>,
}

fn within(entries: &[(i32, Vec<u8>)], from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
    let mut shows = from - 1;
    for (at, bytes) in entries.iter().filter(|(at, _)| (from..=through).contains(at)) {
        each(*at, bytes);
        shows = *at;
    }
    Ok(shows)
}

impl Source for Memory {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        within(&self.hours[chunk], from, through, each)
    }

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        within(&self.levels[chunk][level], from, through, each)
    }
}

fn value(n: i64) -> Cell {
    Cell::Int(n)
}

fn gap(why: &str) -> Dark {
    Dark::Gap(Arc::from(why))
}

fn blind(why: &str) -> Dark {
    Dark::Blind(Arc::from(why))
}

fn diary(hours: i32) -> Vec<(i32, Vec<u8>)> {
    let mut out = LogOut::new(&DIARY);
    let mut write = diary_writer();
    (0..hours)
        .map(|hour| {
            write(&mut out, hour);
            let mut bytes = Vec::new();
            out.take(&mut bytes);
            (hour, bytes)
        })
        .collect()
}

fn stored(chunks: &[Span]) -> Memory {
    let straight = diary(chunks.last().unwrap().last() + 1);
    let mut hours = Vec::new();
    let mut levels = Vec::new();
    for chunk in chunks {
        let mut written: Vec<(i32, Vec<u8>)> = straight.iter().filter(|(h, _)| chunk.contains(*h)).cloned().collect();
        written[0] = (chunk.first(), seed_at(chunk.first()));
        levels.push(log::build(*chunk, &written).unwrap());
        hours.push(written);
    }
    Memory { chunks: chunks.to_vec(), hours, levels }
}

fn seed_at(hour: i32) -> Vec<u8> {
    let mut out = LogOut::new(&DIARY);
    let mut write = diary_writer();
    for h in 0..=hour {
        write(&mut out, h);
        out.take(&mut Vec::new());
    }
    let mut bytes = Vec::new();
    out.seed(&mut bytes);
    bytes
}

fn diary_writer() -> impl FnMut(&mut LogOut, i32) {
    let mut open: Vec<(i32, u64, u64, Vec<u64>, i64)> = Vec::new();
    let mut next = 0u64;
    move |out: &mut LogOut, hour: i32| {
        if hour == 150 {
            out.joined(crate::fold::Seam { last: 150, first: 150, handed: 149 });
        }
        out.begin(hour);
        match hour {
            40..=47 => out.dark(gap("no session")),
            95..=104 | 148..=152 => out.dark(blind("the diary table was read in part")),
            _ => out.lit(),
        }
        if out.is_lit() {
            for n in 0..(hour % 3) {
                let id = next;
                next += 1;
                let who = u64::try_from((hour + n) % 4).unwrap();
                let (index, held) = if hour % 11 == 0 {
                    (vec![(2, 0)], Vec::new())
                } else if hour % 7 == 0 {
                    (vec![(1, who), (1, who + 10), (2, 1)], vec![who, who + 10])
                } else {
                    (vec![(1, who), (2, 0)], vec![who])
                };
                out.born(Birth { id, index, cells: vec![value(i64::from(hour)), value(who as i64), value(0)], children: Vec::new() });
                if id % 4 == 0 {
                    open.push((hour, id, who, held, 0));
                }
            }
            if hour % 5 == 0 {
                for (born, id, who, held, steps) in &mut open {
                    if *born < hour {
                        *steps += 1;
                        let extra: Vec<u64> = match *steps {
                            1 => vec![*who + 20],
                            2 => vec![*who + 30],
                            _ => Vec::new(),
                        };
                        let added = IndexAdd::of(1, held, &extra);
                        if let Some(gain) = &added {
                            held.extend(&gain.added);
                            held.sort_unstable();
                            held.dedup();
                        }
                        let children = vec![Child { hour: hour - 1, cells: vec![value(*steps), Cell::Empty, value(1)], named: None }];
                        out.amend(Amendment { born: *born, id: *id, index: added.into_iter().collect(), cells: vec![value(i64::from(*born)), value(-1), value(*steps)], children });
                    }
                }
                open.retain(|(_, _, _, _, steps)| *steps < 3);
            }
        }
    }
}

fn replayed(memory: &Memory, through: i32) -> LogReplay {
    let mut replay = LogReplay::default();
    for (hour, bytes) in memory.hours.iter().flatten().filter(|(h, _)| *h <= through) {
        replay.hour(*hour, &log::decode(*hour, bytes).unwrap());
    }
    replay
}

fn merged(runs: &[Run]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for run in runs {
        match out.last_mut() {
            Some(held) if held.last + 1 == run.first && held.dark == run.dark && !run.load => held.last = run.last,
            _ => out.push(run.clone()),
        }
    }
    out
}

fn check(memory: &mut Memory, hour: i32, ask: Ask) {
    let read = page(memory, hour, ask.clone()).unwrap();
    let replay = replayed(memory, hour);
    assert!(replay.strays.is_empty(), "every amendment finds its occurrence: {:?}", replay.strays);
    assert!(replay.prior_mismatches.is_empty(), "every index-adding amendment states the occurrence's prior values: {:?}", replay.prior_mismatches);
    let matching: Vec<_> = replay.occurrences.iter().filter(|o| o.matches(ask.filter.as_ref())).collect();
    assert_eq!(read.total, matching.len() as u64, "hour {hour} {ask:?}: the count is every matching occurrence up to the hour");
    let count_only = page(memory, hour, Ask { offset: 0, limit: 0, filter: ask.filter.clone(), sift: Default::default() }).unwrap();
    assert_eq!(count_only.total, read.total, "hour {hour} {ask:?}: a count-only read gives the same total");
    assert!(count_only.cost.hour_entries < 48, "hour {hour} {ask:?}: the union count comes from the index, not from reading the log: {:?}", count_only.cost);
    let hi = matching.len().saturating_sub(usize::try_from(ask.offset).unwrap());
    let lo = hi.saturating_sub(ask.limit as usize);
    let want: Vec<_> = matching[lo..hi].iter().rev().map(|o| (*o).clone()).collect();
    let got: Vec<_> = read.rows.iter().map(|r| r.occurrence.clone()).collect();
    assert_eq!(got, want, "hour {hour} {ask:?}: the window is the newest matching occurrences, each as amended by the hour, children included");
    assert_eq!(read.rows.iter().map(|r| r.position).collect::<Vec<_>>(), (lo as u64..hi as u64).rev().collect::<Vec<_>>(), "positions count up from the branch's first occurrence");
    let from = if lo == 0 { 0 } else { want.last().unwrap().born };
    let gaps: Vec<Run> = merged(&replay.dark).into_iter().filter(|r| r.last >= from).collect();
    assert_eq!(read.gaps, gaps, "hour {hour} {ask:?}: every dark stretch from the window's oldest row to the hour is placed");
    assert_eq!(read.bounded, !replay.dark.is_empty(), "the count is a lower bound once any hour up to the playhead was dark");
    assert_eq!(read.light, replay.light, "the light at the hour");
}

#[test]
fn a_log_page_is_the_newest_window_of_every_occurrence_up_to_the_hour_with_amendments_children_gaps_and_filters() {
    let chunks = [Span::new(0, 99).unwrap(), Span::new(100, 199).unwrap(), Span::new(200, 260).unwrap()];
    let mut memory = stored(&chunks);
    let asks = [
        Ask { offset: 0, limit: 5, filter: None, sift: Default::default() },
        Ask { offset: 3, limit: 4, filter: None, sift: Default::default() },
        Ask { offset: 0, limit: 50, filter: Some(Filter::one(1, 2)), sift: Default::default() },
        Ask { offset: 2, limit: 3, filter: Some(Filter::one(1, 12)), sift: Default::default() },
        Ask { offset: 0, limit: 10, filter: Some(Filter::one(1, 22)), sift: Default::default() },
        Ask { offset: 1, limit: 4, filter: Some(Filter::one(1, 32)), sift: Default::default() },
        Ask { offset: 0, limit: 20, filter: Some(Filter::new(1, [0, 1])), sift: Default::default() },
        Ask { offset: 2, limit: 5, filter: Some(Filter::new(1, [2, 12])), sift: Default::default() },
        Ask { offset: 0, limit: 15, filter: Some(Filter::new(1, [2, 22])), sift: Default::default() },
        Ask { offset: 1, limit: 6, filter: Some(Filter::new(1, [22, 32])), sift: Default::default() },
        Ask { offset: 3, limit: 8, filter: Some(Filter::new(1, [0, 1, 2, 10, 11, 12, 20, 21, 22, 30, 31, 32, 40, 41, 42, 50, 51, 52, 60, 61])), sift: Default::default() },
        Ask { offset: 0, limit: 5, filter: Some(Filter::new(1, [])), sift: Default::default() },
        Ask { offset: 1, limit: 2, filter: Some(Filter::one(2, 1)), sift: Default::default() },
        Ask { offset: 2, limit: 4, filter: Some(Filter::new(2, [0, 1])), sift: Default::default() },
        Ask { offset: 1000, limit: 5, filter: None, sift: Default::default() },
    ];
    for hour in (0..=260).step_by(7).chain([99, 100, 104, 105, 149, 150, 152, 199, 200, 260]) {
        for ask in &asks {
            check(&mut memory, hour, ask.clone());
        }
    }
    let loaded = page(&mut memory, 160, Ask { offset: 0, limit: 1000, filter: None, sift: Default::default() }).unwrap();
    let late: Vec<(i32, i32, widget_data::model::Darkness)> = loaded.gaps.iter().filter(|run| run.first >= 148).map(|run| (run.first, run.last, run.darkness())).collect();
    assert_eq!(late, [(148, 149, widget_data::model::Darkness::Blind), (150, 152, widget_data::model::Darkness::Load)], "the dark run a save load starts is its own run and says the load");
}

#[test]
fn an_amendment_that_adds_an_indexed_value_places_the_occurrence_by_birth_from_the_amendment_hour() {
    let chunks = [Span::new(0, 39).unwrap(), Span::new(40, 79).unwrap()];
    let mut out = LogOut::new(&DIARY);
    let straight: Vec<(i32, Vec<u8>)> = (0..=79)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            match hour {
                10 => out.born(Birth { id: 1, index: vec![(1, 100)], cells: vec![value(10), value(100), value(0)], children: Vec::new() }),
                20 => out.born(Birth { id: 2, index: vec![(1, 200)], cells: vec![value(20), value(200), value(0)], children: Vec::new() }),
                40 => out.born(Birth { id: 3, index: vec![(1, 200)], cells: vec![value(40), value(200), value(0)], children: Vec::new() }),
                50 => out.amend(Amendment {
                    born: 10,
                    id: 1,
                    index: IndexAdd::of(1, &[100], &[200]).into_iter().collect(),
                    cells: vec![value(10), value(200), value(1)],
                    children: vec![Child { hour: 50, cells: vec![value(50), value(200), value(1)], named: None }],
                }),
                _ => {}
            }
            let mut bytes = Vec::new();
            out.take(&mut bytes);
            (hour, bytes)
        })
        .collect();
    let mut hours = Vec::new();
    let mut levels = Vec::new();
    for chunk in chunks {
        let mut written: Vec<(i32, Vec<u8>)> = straight.iter().filter(|(h, _)| chunk.contains(*h)).cloned().collect();
        let mut seeded = vec![Entry::Seed, Entry::Sight];
        seeded.extend(log::decode(chunk.first(), &written[0].1).unwrap().into_iter().filter(|e| !matches!(e, Entry::Seed | Entry::Sight | Entry::Dark(_))));
        written[0] = (chunk.first(), log::encoded(&seeded));
        levels.push(log::build(chunk, &written).unwrap());
        hours.push(written);
    }
    let mut memory = Memory { chunks: chunks.to_vec(), hours, levels };

    let buyer = Filter::one(1, 200);
    let at_30 = page(&mut memory, 30, Ask { offset: 0, limit: 10, filter: Some(buyer.clone()), sift: Default::default() }).unwrap();
    assert_eq!(at_30.total, 1, "before hour 50, the occurrence born at 10 is not in the buyer=200 window");
    assert_eq!(at_30.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>(), vec![20]);

    let at_60 = page(&mut memory, 60, Ask { offset: 0, limit: 10, filter: Some(buyer), sift: Default::default() }).unwrap();
    assert_eq!(at_60.total, 3, "at hour 60, the occurrence born at 10 is counted once");
    assert_eq!(at_60.rows.iter().map(|r| (r.position, r.occurrence.born, r.occurrence.id)).collect::<Vec<_>>(), vec![(2, 40, 3), (1, 20, 2), (0, 10, 1)], "and appears at its own place by birth");
    assert_eq!(at_60.rows[2].occurrence.children.len(), 1, "with its amendment's children");

    let both = Filter::new(1, [200, 100, 200]);
    assert_eq!(both, Filter::new(1, [100, 200]), "a filter is a canonical set");
    let union = page(&mut memory, 60, Ask { offset: 0, limit: 10, filter: Some(both), sift: Default::default() }).unwrap();
    assert_eq!(union.total, 3, "an occurrence matching both a birth value and an added value is counted once");
    assert_eq!(union.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>(), vec![40, 20, 10]);
}

#[test]
fn a_log_page_stepped_through_the_hours_after_it_equals_a_page_read_at_the_later_hour() {
    let chunks = [Span::new(0, 99).unwrap(), Span::new(100, 199).unwrap()];
    let mut memory = stored(&chunks);
    for (from, to) in [(10, 30), (38, 52), (90, 110), (120, 199)] {
        for filter in [None, Some(Filter::one(1, 3)), Some(Filter::new(1, [0, 3])), Some(Filter::one(1, 22))] {
            let ask = Ask { offset: 0, limit: 4, filter, sift: Default::default() };
            let base = page(&mut memory, from, ask.clone()).unwrap();
            let gains: Vec<(i32, Vec<Entry>)> = memory.hours.iter().flatten().filter(|(h, _)| *h > from && *h <= to).map(|(h, b)| (*h, log::decode(*h, b).unwrap())).filter(|(_, e)| !e.is_empty()).collect();
            let promotes = gains.iter().any(|(_, entries)| entries.iter().any(|e| matches!(e, Entry::Amend(a) if a.promotes(ask.filter.as_ref()))));
            let stepped = base.stepped(gains.iter().map(|(h, e)| (*h, e.as_slice())), to);
            if promotes {
                assert!(stepped.is_none(), "{from}..{to}: stepping across a promoting amendment asks the store to re-read");
                continue;
            }
            let stepped = stepped.expect("without promotion, stepping succeeds");
            let read = page(&mut memory, to, Ask { limit: u32::try_from(stepped.rows.len()).unwrap().max(1), ..ask }).unwrap();
            assert_eq!(stepped.total, read.total, "{from}..{to}: stepping counts what a read counts");
            assert_eq!(stepped.rows, read.rows, "{from}..{to}: stepping prepends births and applies amendments to held rows as a read would");
            assert_eq!(stepped.light, read.light, "{from}..{to}: the light");
            let tail = |gaps: &[Run]| gaps.iter().filter(|r| r.last >= base.rows.last().map_or(0, |r| r.occurrence.born)).cloned().collect::<Vec<_>>();
            assert_eq!(tail(&stepped.gaps), tail(&read.gaps), "{from}..{to}: gaps opened and closed by stepping");
            assert_eq!(stepped.bounded, read.bounded);
        }
    }
    let mut seen = (false, false);
    for (from, to) in [(32, 33), (12, 13), (44, 46), (10, 30)] {
        for filter in [None, Some(Filter::one(1, 3))] {
            let ask = Ask { offset: 0, limit: 4, filter, sift: Default::default() };
            let base = page(&mut memory, from, ask).unwrap();
            let gains: Vec<(i32, Vec<Entry>)> = memory.hours.iter().flatten().filter(|(h, _)| *h > from && *h <= to).map(|(h, b)| (*h, log::decode(*h, b).unwrap())).collect();
            let still = base.still(gains.iter().map(|(h, e)| (*h, e.as_slice())), to);
            let stepped = base.stepped(gains.iter().map(|(h, e)| (*h, e.as_slice())), to);
            let moved = Page { hour: to, ..base };
            if still {
                assert_eq!(stepped.as_ref(), Some(&moved), "{from}..{to}: a page still across these hours is itself with only its hour moved");
            } else {
                assert_ne!(stepped.as_ref(), Some(&moved), "{from}..{to}: a page that is not still changes when stepped");
            }
            seen = (seen.0 || still, seen.1 || !still);
        }
    }
    assert_eq!(seen, (true, true), "the stretches hold both still and changing pages");
}

#[test]
fn a_log_hour_refuses_a_seed_with_no_light_an_amendment_of_a_later_birth_and_a_misplaced_seed() {
    let unlit = log::encoded(&[Entry::Seed]);
    assert!(log::decode(3, &unlit).is_err(), "a seed says whether the hour was recorded");
    let later = log::encoded(&[Entry::Amend(Amendment { born: 9, id: 1, index: Vec::new(), cells: vec![Cell::Empty; 3], children: Vec::new() })]);
    assert!(log::decode(3, &later).is_err(), "an amendment names an occurrence born at or before its hour");
    let empty_added = log::encoded(&[Entry::Amend(Amendment { born: 1, id: 1, index: vec![IndexAdd { column: 1, prior: vec![1], added: Vec::new() }], cells: vec![Cell::Empty; 3], children: Vec::new() })]);
    assert!(log::decode(3, &empty_added).is_err(), "an index change adds at least one value");
    let overlap = log::encoded(&[Entry::Amend(Amendment { born: 1, id: 1, index: vec![IndexAdd { column: 1, prior: vec![1], added: vec![1, 2] }], cells: vec![Cell::Empty; 3], children: Vec::new() })]);
    assert!(log::decode(3, &overlap).is_err(), "an index change cannot re-add a prior value");
    let misplaced = log::encoded(&[Entry::Sight, Entry::Seed, Entry::Sight]);
    assert!(log::decode(3, &misplaced).is_err(), "a seed opens its hour");
    let mut builder = log::IndexBuilder::new(Span::new(0, 9).unwrap());
    assert!(builder.hour(0, &log::encoded(&[Entry::Sight])).is_err(), "a chunk's first hour holds a seed");
}

#[test]
fn a_blind_run_from_a_save_load_stands_apart_and_a_gap_there_stays_a_gap() {
    let mut runs: Vec<Run> = Vec::new();
    for (first, last, dark) in [(10, 12, blind("read in part")), (13, 14, blind("read in part")), (15, 15, blind("read in part")), (16, 16, gap("no session")), (20, 21, gap("no session"))] {
        log::dark_run(&mut runs, first, last, dark, &[13, 20]);
    }
    let said: Vec<(i32, i32, widget_data::model::Darkness)> = runs.iter().map(|run| (run.first, run.last, run.darkness())).collect();
    let (b, l, g) = (widget_data::model::Darkness::Blind, widget_data::model::Darkness::Load, widget_data::model::Darkness::Gap);
    assert_eq!(said, [(10, 12, b), (13, 15, l), (16, 16, g), (20, 21, g)], "a load starts its own run, which the blind hours after it join; hours not recorded at a load stay a recording gap");
}

static NOTES: Descriptor = Descriptor {
    name: "test.notes",
    version: 1,
    title: "Notes",
    shape: Shape::Log,
    key: "note",
    columns: &[ColumnSpec::new("title", CellKind::Text, "Its title"), ColumnSpec::new("status", CellKind::Text, "Its status"), ColumnSpec::new("rank", CellKind::Value, "Its rank"), ColumnSpec::new("who", CellKind::Value, "Who").indexed()],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "",
};

const TITLES: [&str; 10] = ["Harbor Works", "Arsenal", "Rail Line", "Naval Base", "Fort", "Radar", "Airfield", "Harbour Dredge", "Supply Hub", "Dockyard"];

fn written(text: &str) -> Cell {
    Cell::Text(widget_data::TextValue::Known(widget_data::Text::new(text).unwrap()))
}

fn note(hour: i32, status: &str) -> Vec<Cell> {
    vec![written(TITLES[hour as usize]), written(status), value(i64::from((hour * 7) % 10)), value(i64::from(hour % 2))]
}

fn notes() -> (Memory, Vec<(i32, Vec<Entry>)>) {
    let chunk = Span::new(0, 9).unwrap();
    let mut out = LogOut::new(&NOTES);
    let mut hours = Vec::new();
    let mut entries = Vec::new();
    for hour in 0..10 {
        out.begin(hour);
        out.lit();
        out.born(Birth { id: hour as u64, index: vec![(3, (hour % 2) as u64)], cells: note(hour, "Active"), children: Vec::new() });
        if hour == 6 {
            out.amend(Amendment { born: 1, id: 1, index: Vec::new(), cells: note(1, "Done"), children: Vec::new() });
        }
        let mut bytes = Vec::new();
        if hour == 0 {
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        entries.push((hour, log::decode(hour, &bytes).unwrap()));
        hours.push((hour, bytes));
    }
    let levels = log::build(chunk, &hours).unwrap();
    (Memory { chunks: vec![chunk], hours: vec![hours], levels: vec![levels] }, entries)
}

fn titles(page: &Page) -> Vec<String> {
    page.rows.iter().map(|row| match &row.occurrence.cells[0] {
        Cell::Text(text) => text.text().unwrap().as_str().to_owned(),
        other => panic!("a title is text: {other:?}"),
    }).collect()
}

#[test]
fn a_sifted_page_searches_text_keeps_chosen_words_as_amended_and_orders_the_whole_log() {
    use crate::log_sift::{Keep, Order, Search, Sift, Word};
    let (mut memory, entries) = notes();
    let sifted = |sift: Sift, offset: u64, limit: u32| Ask { offset, limit, filter: None, sift };
    let search = |text: &str| Sift { search: Search::new(text), ..Sift::default() };

    let found = page(&mut memory, 9, sifted(search("  hARb "), 0, 10)).unwrap();
    assert_eq!((found.total, titles(&found)), (2, vec!["Harbour Dredge".to_owned(), "Harbor Works".to_owned()]), "search is case-insensitive, trimmed and reads newest first");
    assert_eq!(found.rows.iter().map(|row| row.position).collect::<Vec<_>>(), [1, 0]);
    assert_eq!(Search::new("   "), None, "blank text searches nothing");

    let filtered = Ask { filter: Some(Filter::one(3, 1)), ..sifted(search("a"), 0, 10) };
    assert!(page(&mut memory, 9, filtered).unwrap().rows.iter().all(|row| row.occurrence.index == [(3, 1)]), "search narrows the indexed filter, never widens it");

    let done = Sift { keep: vec![Keep::new(1, [Word::Text(Arc::from("Done"))])], ..Sift::default() };
    assert_eq!(page(&mut memory, 5, sifted(done.clone(), 0, 10)).unwrap().total, 0, "before the amendment nothing is done");
    assert_eq!(titles(&page(&mut memory, 9, sifted(done, 0, 10)).unwrap()), ["Arsenal"], "a kept word is read as amended by the hour");

    let ranked = Sift { order: Some(Order::new(2, false)), ..Sift::default() };
    let all = page(&mut memory, 9, sifted(ranked.clone(), 0, 10)).unwrap();
    let ranks: Vec<i64> = all.rows.iter().map(|row| row.occurrence.cells[2].int().unwrap()).collect();
    assert_eq!(ranks, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9], "the whole log is ordered by the chosen column, not one page of it");
    let second = page(&mut memory, 9, sifted(ranked.clone(), 4, 3)).unwrap();
    assert_eq!(second.rows.iter().map(|row| (row.position, row.occurrence.cells[2].int().unwrap())).collect::<Vec<_>>(), [(5, 4), (4, 5), (3, 6)], "a later window continues the order with positions counting down from the top");
    let reversed = page(&mut memory, 9, sifted(Sift { order: Some(Order::new(2, true)), ..Sift::default() }, 0, 2)).unwrap();
    assert_eq!(reversed.rows.iter().map(|row| row.occurrence.cells[2].int().unwrap()).collect::<Vec<_>>(), [9, 8]);

    for sift in [search("a"), ranked] {
        let base = page(&mut memory, 4, sifted(sift.clone(), 0, 10)).unwrap();
        let gains: Vec<(i32, &[Entry])> = entries.iter().filter(|(hour, _)| (5..=5).contains(hour)).map(|(hour, e)| (*hour, e.as_slice())).collect();
        let stepped = base.stepped(gains, 5).expect("a birth steps into a sifted page");
        let read = page(&mut memory, 5, sifted(sift.clone(), 0, 10)).unwrap();
        assert_eq!((stepped.total, titles(&stepped)), (read.total, titles(&read)), "{sift:?}: stepping a birth equals reading the later hour");
        assert_eq!(stepped.rows.iter().map(|row| row.position).collect::<Vec<_>>(), read.rows.iter().map(|row| row.position).collect::<Vec<_>>());
        let amended: Vec<(i32, &[Entry])> = entries.iter().filter(|(hour, _)| *hour == 6).map(|(hour, e)| (*hour, e.as_slice())).collect();
        assert!(read.stepped(amended.clone(), 6).is_none(), "{sift:?}: an amendment may change what a sifted page keeps, so the store reads it again");
        assert!(!read.still(amended, 6), "{sift:?}: and the page is not still");
    }
}

#[test]
fn a_signed_order_ranks_a_chosen_buyers_payments_below_its_sales_as_the_table_shows_them() {
    use crate::log_sift::{Order, Sift};
    let paid = |amount: i64, buyer: i64, seller: i64| (vec![Cell::Value(widget_data::Value::known(widget_data::Fixed::from(amount))), value(buyer), value(seller)], amount);
    let rows = [paid(100, 7, 3), paid(10, 7, 3), paid(50, 3, 7), paid(30, 7, 7)];
    let sift = Sift { order: Some(Order::new(0, true).signed(1, 2, [7])), ..Sift::default() };
    let admitted: Vec<(u64, Option<crate::log_sift::Key>)> = rows.iter().enumerate().map(|(at, (cells, _))| (at as u64, sift.key(cells))).collect();
    let shown: Vec<i64> = sift.window(&admitted, 0, 4).into_iter().map(|(_, at)| rows[at as usize].1).collect();
    assert_eq!(shown, [50, 30, 10, 100], "a sale, then a deal between the chosen country and itself, then purchases from the smallest outlay down");
}

#[test]
fn a_vacant_order_cell_sorts_by_the_figure_the_table_shows_in_its_place() {
    use crate::log_sift::{Order, Sift, Vacant};
    let amount = |n: i64| Cell::Value(widget_data::Value::known(widget_data::Fixed::from(n)));
    let open = || Cell::Value(widget_data::Value::NotApplicable(widget_data::Reason::new("none yet").expect("a reason")));
    let rows = [vec![open(), amount(40)], vec![amount(25), open()]];
    let by = |order: Order| {
        let sift = Sift { order: Some(order), ..Sift::default() };
        let admitted: Vec<(u64, Option<crate::log_sift::Key>)> = rows.iter().enumerate().map(|(at, cells)| (at as u64, sift.key(cells))).collect();
        sift.window(&admitted, 0, 2).into_iter().map(|(_, at)| at).collect::<Vec<u64>>()
    };
    assert_eq!(by(Order::new(0, true)), [1, 0], "with no fallback the vacant cell sorts last");
    assert_eq!(by(Order::new(0, true).vacant(Vacant::Column(1))), [0, 1], "an untaken decision sorts by the price the table shows for it");
    assert_eq!(by(Order::new(0, false).vacant(Vacant::Zero)), [0, 1], "nothing paid yet sorts as the zero the table shows");
}
