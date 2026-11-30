use std::sync::Arc;

use crate::stream::{Dark, Decoder, Reading, Record};
use crate::stream_out::{HistoryOut, SeriesOut};
use crate::stream_replay::{HistoryReplay, Run, SeriesReplay};

const ABSENT: &str = "no row at this hour";

fn missing(text: &str) -> Reading {
    Reading::Missing(Arc::from(text))
}

#[test]
fn a_reason_is_written_once_per_segment_and_a_reader_may_start_at_any_segment() {
    let mut out = SeriesOut::new(ABSENT);
    let mut hours: Vec<(i32, Vec<u8>)> = Vec::new();
    for hour in 250..262 {
        out.begin(hour);
        if hour == 250 {
            out.lit();
        }
        out.set(1, missing("inputs were not complete"));
        out.set(2, if hour % 2 == 0 { missing("the count was not read") } else { Reading::Value(i64::from(hour)) });
        let mut bytes = Vec::new();
        if hour == 250 {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    let defined = |bytes: &[u8], text: &str| bytes.windows(text.len()).filter(|w| *w == text.as_bytes()).count();
    let count: usize = hours.iter().filter(|(h, _)| *h < 256).map(|(_, b)| defined(b, "the count was not read")).sum();
    assert_eq!(count, 1, "inside a segment a reason text is written once");
    assert_eq!(defined(&hours.iter().find(|(h, _)| *h == 256).unwrap().1, "the count was not read"), 1, "a new segment writes it again");
    let mut whole = Decoder::default();
    let mut from_segment = Decoder::default();
    for (hour, bytes) in &hours {
        let read = whole.hour(*hour, bytes).unwrap();
        if *hour >= 256 {
            assert_eq!(from_segment.hour(*hour, bytes).unwrap(), read, "hour {hour} reads the same without the hours before its segment");
        }
    }
}

#[test]
fn a_seed_starts_a_fresh_table_and_lists_what_is_held() {
    let mut out = SeriesOut::new(ABSENT);
    out.begin(10);
    out.lit();
    out.set(7, Reading::Value(3));
    out.set(8, missing("inputs were not complete"));
    out.take(&mut Vec::new());
    out.begin(11);
    let mut seed = Vec::new();
    out.seed(&mut seed);
    let records = Decoder::default().hour(11, &seed).unwrap();
    assert_eq!(records, vec![Record::Seed, Record::Sight { absent: Arc::from(ABSENT) }, Record::Set { key: 7, reading: Reading::Value(3) }, Record::Set { key: 8, reading: missing("inputs were not complete") }]);
    out.begin(12);
    out.dark(Dark::Blind(Arc::from("Scores read only in part")));
    let mut bytes = Vec::new();
    out.take(&mut bytes);
    let mut decoder = Decoder::default();
    decoder.hour(11, &seed).unwrap();
    assert_eq!(decoder.hour(12, &bytes).unwrap(), vec![Record::Dark(Dark::Blind(Arc::from("Scores read only in part")))]);
}

fn replayed(hours: &[(i32, Vec<u8>)]) -> HistoryReplay {
    let mut decoder = Decoder::default();
    let mut replay = HistoryReplay::default();
    for (hour, bytes) in hours {
        replay.hour(*hour, &decoder.hour(*hour, bytes).unwrap(), |_, _| {});
    }
    replay
}

#[test]
fn a_new_session_cannot_vouch_for_when_a_run_began() {
    let mut out = HistoryOut::new();
    let mut hours = Vec::new();
    for (hour, fresh, keys) in [(100, true, vec![1u64]), (101, false, vec![1, 2]), (102, true, vec![1, 2, 3])] {
        out.begin(hour, fresh);
        out.lit();
        for key in keys {
            out.present(key, 9);
        }
        let mut bytes = Vec::new();
        out.take(&mut bytes);
        hours.push((hour, bytes));
    }
    let runs = replayed(&hours).runs;
    let run = |key: u64| runs.iter().find(|r| r.key == key).cloned().unwrap();
    assert_eq!(run(1), Run { key: 1, lane: 9, start: 100, held_before: true, end: None, unseen: false }, "a run held at a session's first hour began then or earlier");
    assert!(!run(2).held_before, "a run first seen inside a session began when seen");
    assert!(run(3).held_before, "a run first seen at a new session's first hour began then or earlier");
}

#[test]
fn a_replay_forgets_lines_whose_row_was_gone_when_a_window_starts() {
    let mut out = SeriesOut::new(ABSENT);
    let mut replay = SeriesReplay::default();
    let mut decoder = Decoder::default();
    for hour in 0..3 {
        out.begin(hour);
        out.lit();
        match hour {
            0 => {
                out.set(1, Reading::Value(5));
                out.set(2, Reading::Value(6));
            }
            1 => out.gone(1),
            _ => out.set(2, missing("inputs were not complete")),
        }
        let mut bytes = Vec::new();
        out.take(&mut bytes);
        replay.hour(hour, &decoder.hour(hour, &bytes).unwrap(), |_| {});
    }
    replay.forget_absent();
    assert_eq!(replay.lines.keys().copied().collect::<Vec<_>>(), vec![2], "a row gone before the window is no line of it; a reading not recorded still is");
}
