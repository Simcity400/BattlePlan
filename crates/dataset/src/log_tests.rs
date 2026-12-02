use std::sync::Arc;

use timeline::Span;
use widget_core::model::Cell;

use crate::chart_read::Source;
use crate::log::{self, Amendment, Birth, Child, Entry, Filter, LogOut, LogReplay, Run};
use crate::log_read::{Ask, page};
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
    let mut open: Vec<(i32, u64, i64)> = Vec::new();
    let mut next = 0u64;
    move |out: &mut LogOut, hour: i32| {
        out.begin(hour);
        match hour {
            40..=47 => out.dark(gap("no session")),
            95..=104 => out.dark(blind("the diary table was read in part")),
            _ => out.lit(),
        }
        if out.is_lit() {
            for n in 0..(hour % 3) {
                let id = next;
                next += 1;
                let who = u64::try_from((hour + n) % 4).unwrap();
                let index = if hour % 7 == 0 { vec![(1, who), (1, who + 10), (2, 1)] } else { vec![(1, who), (2, 0)] };
                out.born(Birth { id, index, cells: vec![value(i64::from(hour)), value(who as i64), value(0)], children: Vec::new() });
                if id % 4 == 0 {
                    open.push((hour, id, 0));
                }
            }
            if hour % 5 == 0 {
                for (born, id, steps) in &mut open {
                    if *born < hour {
                        *steps += 1;
                        let children = vec![Child { hour: hour - 1, cells: vec![value(*steps), Cell::Empty, value(1)] }];
                        out.amend(Amendment { born: *born, id: *id, cells: vec![value(i64::from(*born)), value(-1), value(*steps)], children });
                    }
                }
                open.retain(|(_, _, steps)| *steps < 3);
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
            Some(held) if held.last + 1 == run.first && held.dark == run.dark => held.last = run.last,
            _ => out.push(run.clone()),
        }
    }
    out
}

fn check(memory: &mut Memory, hour: i32, ask: Ask) {
    let read = page(memory, hour, ask).unwrap();
    let replay = replayed(memory, hour);
    assert!(replay.strays.is_empty(), "every amendment finds its occurrence: {:?}", replay.strays);
    let matching: Vec<_> = replay.occurrences.iter().filter(|o| ask.filter.is_none_or(|f| o.index.iter().any(|&(c, v)| c == f.column && v == f.value))).collect();
    assert_eq!(read.total, matching.len() as u64, "hour {hour} {ask:?}: the count is every matching occurrence up to the hour");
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
        Ask { offset: 0, limit: 5, filter: None },
        Ask { offset: 3, limit: 4, filter: None },
        Ask { offset: 0, limit: 50, filter: Some(Filter { column: 1, value: 2 }) },
        Ask { offset: 2, limit: 3, filter: Some(Filter { column: 1, value: 12 }) },
        Ask { offset: 1, limit: 2, filter: Some(Filter { column: 2, value: 1 }) },
        Ask { offset: 1000, limit: 5, filter: None },
    ];
    for hour in (0..=260).step_by(7).chain([99, 100, 104, 105, 199, 200, 260]) {
        for ask in asks {
            check(&mut memory, hour, ask);
        }
    }
}

#[test]
fn a_log_page_stepped_through_the_hours_after_it_equals_a_page_read_at_the_later_hour() {
    let chunks = [Span::new(0, 99).unwrap(), Span::new(100, 199).unwrap()];
    let mut memory = stored(&chunks);
    for (from, to) in [(10, 30), (38, 52), (90, 110), (120, 199)] {
        for filter in [None, Some(Filter { column: 1, value: 3 })] {
            let ask = Ask { offset: 0, limit: 4, filter };
            let base = page(&mut memory, from, ask).unwrap();
            let gains: Vec<(i32, Vec<Entry>)> = memory.hours.iter().flatten().filter(|(h, _)| *h > from && *h <= to).map(|(h, b)| (*h, log::decode(*h, b).unwrap())).filter(|(_, e)| !e.is_empty()).collect();
            let stepped = base.stepped(gains.iter().map(|(h, e)| (*h, e.as_slice())), to);
            let read = page(&mut memory, to, Ask { limit: u32::try_from(stepped.rows.len()).unwrap().max(1), ..ask }).unwrap();
            assert_eq!(stepped.total, read.total, "{from}..{to}: stepping counts what a read counts");
            assert_eq!(stepped.rows, read.rows, "{from}..{to}: stepping prepends births and applies amendments to held rows as a read would");
            assert_eq!(stepped.light, read.light, "{from}..{to}: the light");
            let tail = |gaps: &[Run]| gaps.iter().filter(|r| r.last >= base.rows.last().map_or(0, |r| r.occurrence.born)).cloned().collect::<Vec<_>>();
            assert_eq!(tail(&stepped.gaps), tail(&read.gaps), "{from}..{to}: gaps opened and closed by stepping");
            assert_eq!(stepped.bounded, read.bounded);
        }
    }
}

#[test]
fn a_log_hour_refuses_a_seed_with_no_light_an_amendment_of_a_later_birth_and_a_misplaced_seed() {
    let unlit = log::encoded(&[Entry::Seed]);
    assert!(log::decode(3, &unlit).is_err(), "a seed says whether the hour was recorded");
    let later = log::encoded(&[Entry::Amend(Amendment { born: 9, id: 1, cells: vec![Cell::Empty; 3], children: Vec::new() })]);
    assert!(log::decode(3, &later).is_err(), "an amendment names an occurrence born at or before its hour");
    let misplaced = log::encoded(&[Entry::Sight, Entry::Seed, Entry::Sight]);
    assert!(log::decode(3, &misplaced).is_err(), "a seed opens its hour");
    let mut builder = log::IndexBuilder::new(Span::new(0, 9).unwrap());
    assert!(builder.hour(0, &log::encoded(&[Entry::Sight])).is_err(), "a chunk's first hour holds a seed");
}
