use std::sync::Arc;

use crate::stream::{Dark, Decoder, Reading, Record};
use crate::stream_out::{HistoryOut, SeriesOut};
use crate::stream_replay::{HistoryReplay, Run};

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
    let mut before = Vec::new();
    out.take(&mut before);
    let mut through = Decoder::default();
    through.hour(10, &before).unwrap();
    out.begin(11);
    let mut seed = Vec::new();
    out.seed(&mut seed);
    let records = Decoder::default().hour(11, &seed).unwrap();
    assert_eq!(through.hour(11, &seed).unwrap(), records, "a reader that read the hours before reads the seed the same as one that starts there");
    assert_eq!(records, vec![Record::Seed { absent: Arc::from(ABSENT) }, Record::Sight { absent: Arc::from(ABSENT) }, Record::Set { key: 7, reading: Reading::Value(3) }, Record::Set { key: 8, reading: missing("inputs were not complete") }]);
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
            out.present(key, 9, 0);
        }
        let mut bytes = Vec::new();
        out.take(&mut bytes);
        hours.push((hour, bytes));
    }
    let runs = replayed(&hours).runs;
    let run = |key: u64| runs.iter().find(|r| r.key == key).cloned().unwrap();
    assert_eq!(run(1), Run { key: 1, lane: 9, start: 100, id: Some(0), held_before: true, end: None, unseen: false }, "a run held at a session's first hour began then or earlier");
    assert!(!run(2).held_before, "a run first seen inside a session began when seen");
    assert!(run(3).held_before, "a run first seen at a new session's first hour began then or earlier");
}

#[test]
fn a_key_without_a_row_and_every_key_in_the_dark_is_absent_as_a_function_of_the_hour() {
    let mut out = SeriesOut::new(ABSENT);
    let mut population = crate::level::Population::default();
    let mut decoder = Decoder::default();
    let mut seen = Vec::new();
    for hour in 0..4 {
        out.begin(hour);
        match hour {
            0 => {
                out.lit();
                out.set(1, Reading::Value(5));
                out.set(2, Reading::Value(6));
            }
            1 => out.gone(1),
            2 => out.set(2, missing("inputs were not complete")),
            _ => out.dark(Dark::Blind(Arc::from("Scores read only in part"))),
        }
        let mut bytes = Vec::new();
        out.take(&mut bytes);
        population.hour(hour, &decoder.hour(hour, &bytes).unwrap());
        seen.push(population.state.clone());
    }
    use crate::level::{Held, RECORDED};
    assert_eq!(seen[1].get(&1), Some(&Held::Absent), "a row that is gone is no line at that hour");
    assert_eq!(seen[2].get(&2), Some(&Held::Missing(Arc::from("inputs were not complete"))), "a row whose value is not recorded is missing, with its reason");
    assert_eq!(seen[3].get(&2), Some(&Held::Absent), "while the table is not complete nothing says who is there");
    assert_eq!(seen[3].get(&RECORDED), Some(&Held::Dark(Dark::Blind(Arc::from("Scores read only in part")))), "and the darkness keeps its kind and its reason for the chart's gap");
}

static LEVELLED: crate::Descriptor = crate::Descriptor {
    name: "test.levelled",
    version: 1,
    title: "A made-up series with a parameter named like a store field",
    shape: crate::Shape::Series,
    key: "A made-up key",
    columns: &[],
    cadence: crate::Cadence::Hourly,
    content: false,
    params: &[crate::ParamSpec { name: "level", choices: &["country", "state"], default: "country", meaning: "A made-up choice" }, crate::ParamSpec { name: "chunk", choices: &["a", "b"], default: "a", meaning: "A made-up choice" }],
    missing: "Made up",
};

#[test]
fn a_dataset_parameter_named_level_keeps_all_four_stream_keys_distinct() {
    let recording = crate::Recording { identity: vec![7; 8], branch: 1, segments: vec![(1, 0, 8_639)], content: None };
    let chunk = timeline::Span::new(0, 4_319).unwrap();
    let next = timeline::Span::new(4_320, 8_639).unwrap();
    let country = LEVELLED.instance(LEVELLED.defaults());
    let state = LEVELLED.instance(LEVELLED.params([("level", "state"), ("chunk", "b")]).unwrap());
    let mut files = std::collections::BTreeSet::new();
    for instance in [&country, &state] {
        for span in [chunk, next] {
            for level in crate::Level::all() {
                assert!(files.insert(crate::stream_key(&recording, instance, span, level).file_name()), "{instance} {}..{} {level:?} has a file of its own", span.first(), span.last());
            }
        }
    }
}

#[test]
fn a_present_missing_row_survives_a_reason_equal_to_the_absence_text() {
    use crate::level::{Held, Population};
    let mut out = SeriesOut::new("no row");
    let mut population = Population::default();
    let mut decoder = Decoder::default();
    let mut stream = Vec::new();
    let mut seen = Vec::new();
    for hour in 0..16 {
        out.begin(hour);
        out.lit();
        match hour {
            0 => {
                out.set(7, Reading::Value(3));
                out.set(8, Reading::Value(4));
            }
            1 => {
                out.set(7, missing("no row"));
                out.gone(8);
            }
            _ => {}
        }
        let mut bytes = Vec::new();
        if hour == 0 {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        population.hour(hour, &decoder.hour(hour, &bytes).unwrap());
        seen.push(population.state.clone());
        stream.push((hour, bytes));
    }
    assert_eq!(seen[1].get(&7), Some(&Held::Missing(Arc::from("no row"))), "the writer holds key 7: its reading is missing, whatever its reason says");
    assert_eq!(seen[1].get(&8), Some(&Held::Absent), "a row that is gone is absent");
    let mut seed = Vec::new();
    out.seed(&mut seed);
    let mut fresh = Population::default();
    fresh.hour(15, &Decoder::default().hour(15, &seed).unwrap());
    assert_eq!(fresh.state.get(&7), Some(&Held::Missing(Arc::from("no row"))), "a reader starting at a seed agrees");
    let levels = crate::level::build(timeline::Span::new(0, 15).unwrap(), &stream).unwrap();
    let mut reader = crate::level::LevelReader::default();
    let mut buckets = Vec::new();
    for (bucket, bytes) in &levels[0] {
        reader.entry(i64::from(*bucket), bytes, |_, b| buckets.push(b)).unwrap();
    }
    reader.finish(|_, b| buckets.push(b));
    assert_eq!(buckets[0].get(&7).map(|b| &b.end), Some(&Held::Missing(Arc::from("no row"))), "and so do the levels");
}

#[test]
fn reopening_a_key_at_a_checkpoint_preserves_both_runs() {
    let mut out = HistoryOut::new();
    let mut hours = Vec::new();
    for hour in 250..259 {
        out.begin(hour, false);
        out.lit();
        if hour == 250 {
            out.present(7, 1, 0);
        }
        if hour == 256 {
            out.absent(7);
            out.present(7, 2, 0);
        }
        let mut bytes = Vec::new();
        if hour == 250 {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    let continuous = replayed(&hours);
    assert_eq!(
        continuous.runs,
        vec![Run { key: 7, lane: 1, start: 250, id: Some(0), held_before: true, end: Some(255), unseen: false }, Run { key: 7, lane: 2, start: 256, id: Some(0), held_before: false, end: None, unseen: false }],
        "a key closed and reopened at a checkpoint is two runs to a reader that reads through the seed"
    );
    let fresh = replayed(&hours[6..]);
    assert_eq!(fresh.open().cloned().collect::<Vec<_>>(), continuous.open().cloned().collect::<Vec<_>>(), "and a reader starting at the seed agrees on what is open");
}

#[test]
fn a_dataset_parameter_named_chunk_keeps_every_chain_key_distinct() {
    let recording = crate::Recording { identity: vec![7; 8], branch: 1, segments: vec![(1, 0, 8_639)], content: None };
    let spans = [timeline::Span::new(0, 4_319).unwrap(), timeline::Span::new(4_320, 8_639).unwrap()];
    let country = LEVELLED.instance(LEVELLED.defaults());
    let state = LEVELLED.instance(LEVELLED.params([("level", "state"), ("chunk", "b")]).unwrap());
    let mut files = std::collections::BTreeSet::new();
    for instance in [&country, &state] {
        for span in spans {
            assert!(files.insert(crate::cache_key(&recording, instance, span).file_name()), "{instance} {}..{} has a chain file of its own", span.first(), span.last());
        }
    }
}

#[test]
fn a_blind_checkpoint_with_the_same_reason_as_a_gap_changes_the_replayed_kind() {
    const WHY: &str = "input unavailable";
    let mut out = HistoryOut::new();
    let mut hours = Vec::new();
    for hour in 250..260 {
        out.begin(hour, false);
        match hour {
            255 => out.dark(Dark::Gap(Arc::from(WHY))),
            256.. => out.dark(Dark::Blind(Arc::from(WHY))),
            _ => {
                out.lit();
            }
        }
        let mut bytes = Vec::new();
        if hour == 250 {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    let blind = Some(Dark::Blind(Arc::from(WHY)));
    assert_eq!(replayed(&hours).dark().cloned(), blind, "a replay reading through the gap sees the blindness the checkpoint records");
    assert_eq!(replayed(&hours[6..]).dark().cloned(), blind, "and so does one starting at the checkpoint");
    let mut out = SeriesOut::new(ABSENT);
    let stream: Vec<(i32, Vec<u8>)> = (256..272)
        .map(|hour| {
            out.begin(hour);
            if hour < 264 {
                out.dark(Dark::Gap(Arc::from(WHY)));
            } else {
                out.dark(Dark::Blind(Arc::from(WHY)));
            }
            let mut bytes = Vec::new();
            if hour == 256 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let levels = crate::level::build(timeline::Span::new(256, 271).unwrap(), &stream).unwrap();
    let buckets = crate::testing::stored_buckets(&levels[0]).unwrap();
    assert!(buckets[&16][&crate::level::RECORDED].sum.varied(), "a gap then a blindness with the same text are two explanations in one bucket: {:?}", buckets[&16]);
}

#[test]
fn a_definition_before_a_failed_seed_cannot_shift_retry_reason_ids() {
    let mut out = SeriesOut::new(ABSENT);
    out.begin(0);
    out.lit();
    let mut seed = Vec::new();
    out.seed(&mut seed);
    let mut decoder = Decoder::default();
    decoder.hour(0, &seed).unwrap();
    let mut failed = widget_core::model::Writer::default();
    failed.u8(9);
    failed.str("spurious");
    failed.u8(0);
    failed.str("a seed the hour does not hold");
    failed.u8(200);
    assert!(decoder.hour(10, &failed.bytes).is_err(), "a payload with a bad tag fails");
    let mut valid = widget_core::model::Writer::default();
    valid.u8(9);
    valid.str("table incomplete");
    valid.u8(5);
    valid.u64(1);
    valid.u64(1);
    assert_eq!(decoder.hour(10, &valid.bytes).unwrap(), vec![Record::Set { key: 1, reading: missing("table incomplete") }], "the retry resolves the reason a clean decode would");
}

fn history_hour(out: &mut HistoryOut, hour: i32, seed: bool) -> (i32, Vec<u8>) {
    let mut bytes = Vec::new();
    if seed {
        out.take(&mut Vec::new());
        out.seed(&mut bytes);
    } else {
        out.take(&mut bytes);
    }
    (hour, bytes)
}

#[test]
fn resuming_before_a_cold_subject_seed_preserves_a_backdated_renewal() {
    let mut cold = HistoryOut::new();
    cold.begin(4_320, true);
    cold.lit();
    cold.present(7, 1, 4_310);
    let (hour, seed) = history_hour(&mut cold, 4_320, true);
    let carried = Run { key: 7, lane: 1, start: 4_000, id: None, held_before: true, end: None, unseen: false };
    let mut replay = HistoryReplay::resume(vec![carried], None);
    replay.hour(hour, &Decoder::default().hour(hour, &seed).unwrap(), |_, _| {});
    assert_eq!(replay.runs.iter().map(|r| (r.start, r.end)).collect::<Vec<_>>(), vec![(4_000, Some(4_319)), (4_320, None)], "a resumed run meeting a seed whose run is another closes at the hour before");
}

#[test]
fn a_witnessed_same_id_reopen_survives_a_cold_chunk_start() {
    let mut warm = HistoryOut::new();
    let mut hours = Vec::new();
    for hour in 4_314..=4_320 {
        warm.begin(hour, hour == 4_314);
        warm.lit();
        if hour == 4_314 {
            warm.present(7, 1, 0);
        }
        if hour == 4_320 {
            warm.absent(7);
            warm.present(7, 2, 0);
        }
        hours.push(history_hour(&mut warm, hour, hour == 4_314));
    }
    let continuous = replayed(&hours);
    let mut cold = HistoryOut::new();
    cold.begin(4_320, false);
    cold.lit();
    cold.absent(7);
    cold.present(7, 2, 0);
    let mut through = hours[..6].to_vec();
    through.push(history_hour(&mut cold, 4_320, true));
    let read = replayed(&through);
    let runs = |replay: &HistoryReplay| replay.runs.iter().map(|r| (r.lane, r.start, r.end)).collect::<Vec<_>>();
    assert_eq!(runs(&continuous), vec![(1, 4_314, Some(4_319)), (2, 4_320, None)], "the continuous fold ends the witnessed run and starts its successor on the new lane");
    assert_eq!(runs(&read), runs(&continuous), "a writer starting cold at the reopen says the same");
}
