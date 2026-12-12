use views::common::COUNTRIES;
use views::series::{self, HOLDERS, Lines, Look};
use views::{Beside, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::time_chart::TimeChartModel;

use crate::autonomy_series::{ABSENT, AUTONOMY, PROGRESS};

pub const LOOK: Look = Look { measure: "Within Level", format: Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS), decimals: PROGRESS.decimals, step: true, absent: ABSENT };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&LOOK, &Lines::of(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&LOOK, &Lines::of(options, beside), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "autonomy",
    view: "lines",
    title: "Autonomy",
    group: "Diplomacy",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &AUTONOMY, params: &[] }, HOLDERS],
    options: &[COUNTRIES],
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::Registration;
    use dataset::level::Held;
    use dataset::stream::Dark;
    use dataset::testing::{holder, snapshot};
    use replay_data::rows::{AutonomyRow, SubjectRow, TableId, TagNameRow};
    use timeline::Span;
    use views::{OptionValue, Side};
    use widget_data::model::RowKey;
    use widget_data::{Fixed, TextValue};

    use super::*;
    use crate::autonomy_series::DATASET;

    struct Hours {
        chunks: Vec<Span>,
        hours: Vec<(i32, Vec<u8>)>,
        levels: [Vec<(i32, Vec<u8>)>; dataset::level::LEVELS.len()],
    }

    impl dataset::chart_read::Source for Hours {
        fn chunks(&self) -> &[Span] {
            &self.chunks
        }

        fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let shows = through.min(self.chunks[0].last());
            self.hours.iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
            Ok(shows)
        }

        fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
            let span = dataset::level::level_span(self.chunks[0], dataset::level::LEVELS[level]);
            let shows = through.min(span.last());
            self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
            Ok(shows)
        }
    }

    fn campaign() -> dataset::testing::Campaign {
        let mut campaign = crate::make_campaign!(dataset::Facts::default(), 9, vec![(0, 0, 5), (0, 7, 8)], |s, h| {
            let tags = ["KQA", "KQB", "KQC", "KQD"];
            snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
            snapshot(s, TableId::TagHolders, &tags.iter().zip(1u32..).map(|(t, slot)| holder(t, slot, slot, 40 + slot)).collect::<Vec<_>>());
            if h == 5 {
                return;
            }
            let mut relations = vec![
                SubjectRow { start_hour: 0, end_hour: 0, ..dataset::testing::subject_row(41, 42) },
                SubjectRow { start_hour: 0, end_hour: 3, ..dataset::testing::subject_row(41, 43) },
            ];
            if h >= 2 {
                relations.push(SubjectRow { start_hour: 2, end_hour: 0, ..dataset::testing::subject_row(41, 44) });
            }
            snapshot(s, TableId::Subjects, &relations);
            if h == 4 {
                return;
            }
            let mut scores = vec![
                AutonomyRow { subject: 42, score: if h >= 7 { 600_000 } else { 200_000 }, lower_score: 0, upper_score: 1_000_000, ..AutonomyRow::default() },
                AutonomyRow { subject: 43, score: 400_000, lower_score: 0, upper_score: 1_000_000, ..AutonomyRow::default() },
            ];
            if h == 3 {
                scores.push(AutonomyRow { subject: 44, score: 500_000, lower_score: 1_000_000, upper_score: 1_000_000, ..AutonomyRow::default() });
            }
            snapshot(s, TableId::Autonomy, &scores);
        });
        campaign.facts.tenures = Arc::new(dataset::tenures::Tenures::read(&campaign.recording, &campaign.stretches));
        campaign
    }

    fn milli(n: i64) -> Held {
        Held::Value(n)
    }

    fn missing(held: Option<&Held>) -> String {
        match held {
            Some(Held::Missing(why)) => why.to_string(),
            other => panic!("expected a value not recorded, got {other:?}"),
        }
    }

    #[test]
    fn autonomy_series_follows_each_subject_by_its_slot_while_it_is_a_subject_and_keeps_missing_named() {
        let campaign = campaign();
        let instance = AUTONOMY.instance(AUTONOMY.defaults());
        let read = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance);

        let first = read.keys(0);
        assert_eq!((first.get(&2), first.get(&3)), (Some(&milli(20_000)), Some(&milli(40_000))), "progress within the level in thousandths of a percent point, keyed by the subject's holder slot");
        assert!(!first.contains_key(&4) && !first.contains_key(&1), "an overlord, and a country not yet a subject, are absent");
        assert!(!read.keys(2).contains_key(&4), "a subject the complete Autonomy holds no row for has no autonomy in the game, so it draws no line, never zero");
        assert!(!read.keys(3).contains_key(&3), "a relation past its recorded end draws no more, with no edit to Subjects");
        assert_eq!(read.keys(3).get(&4), Some(&milli(0)), "no room between the bounds and a score below them is an empty bar, as the game reads it");
        assert!(missing(read.keys(4).get(&2)).starts_with("Autonomy is not recorded at this hour"), "Autonomy not recorded keeps the subjects, each not recorded");
        assert!(matches!(read.dark(5), Some(Dark::Blind(why)) if why.contains("Subjects")), "Subjects not recorded darkens the hour: {:?}", read.dark(5));
        assert!(matches!(read.dark(6), Some(Dark::Gap(_))), "an hour no session recorded is a gap");
        assert_eq!(read.keys(8).get(&2), Some(&milli(60_000)));
        assert!(!read.keys(8).contains_key(&4));

    }

    #[test]
    fn autonomy_series_reads_a_score_that_changed_while_subjects_were_not_recorded_as_a_fresh_seed_does() {
        let campaign = crate::make_campaign!(dataset::Facts::default(), 5, vec![(0, 0, 4)], |s, h| {
            let tags = ["KQA", "KQB"];
            snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
            snapshot(s, TableId::TagHolders, &tags.iter().zip(1u32..).map(|(t, slot)| holder(t, slot, slot, 40 + slot)).collect::<Vec<_>>());
            if h != 2 {
                snapshot(s, TableId::Subjects, &[SubjectRow { start_hour: 0, end_hour: 0, ..dataset::testing::subject_row(41, 42) }]);
            }
            let score = if h >= 2 { 600_000 } else { 200_000 };
            snapshot(s, TableId::Autonomy, &[AutonomyRow { subject: 42, score, lower_score: 0, upper_score: 1_000_000, ..AutonomyRow::default() }]);
        });
        let instance = AUTONOMY.instance(AUTONOMY.defaults());
        let read = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance);
        assert_eq!(read.keys(3).get(&2), Some(&milli(60_000)), "the score recorded while Subjects were not is the subject's score once they are");
    }

    #[test]
    fn autonomy_lines_name_each_subject_by_the_country_holding_its_slot_and_choose_by_country() {
        assert_eq!(LINES.hosted(), Ok(()));
        let campaign = campaign();
        let instance = AUTONOMY.instance(AUTONOMY.defaults());
        let hours = crate::test_support::capture_stream(&campaign, &DATASET, &instance);
        let chunk = Span::new(0, 8).unwrap();
        let levels = dataset::level::build(chunk, &hours).unwrap();
        let mut source = Hours { chunks: vec![chunk], hours, levels };
        let mut read = dataset::chart_read::read(&mut source, None, 0, 3, 0).unwrap();
        let gains = std::mem::take(&mut read.gains)
            .into_iter()
            .map(|gain| match gain {
                dataset::chart_read::Gain::Hour { hour, .. } => (hour, Gain::Series(gain)),
                dataset::chart_read::Gain::Closed { .. } => panic!("an hourly read closes no bucket"),
            })
            .collect();
        let slice = Slice { window: views::Window::new(views::Base::Series(Box::new(read)), 0, 3, gains), through: 3 };
        let holders = dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults());
        let named = dataset_fixtures::states(&campaign, Registration::Chain(&dataset::holders::DATASET), &holders);
        let sides = [Side::Read(Arc::new(named[&3].clone()))];
        let beside = Beside::new(LINES.beside(), &sides);

        let model = project(&LINES.options(Vec::new()).unwrap(), &slice, &beside, 3).unwrap();
        let keys: Vec<&str> = model.keys().map(RowKey::as_str).collect();
        assert_eq!(keys, ["KQB", "KQC", "KQD"], "every country that was a subject in the window, and no overlord");
        assert_eq!(model.name(&RowKey::from("KQB")).and_then(TextValue::text).map(|t| t.as_str()), Some("KQB"));
        let at = |key: &str| match model.answer(&RowKey::from(key), 3) {
            Some(widget_models::time_chart::Answer::At { value, .. } | widget_models::time_chart::Answer::Listed { value, .. }) => value,
            other => panic!("no reading for {key} at the playhead: {other:?}"),
        };
        assert_eq!(at("KQB").measured(), Some(Fixed::new(20_000, 3).unwrap()), "the stored progress is read at the dataset's scale");
        assert_eq!(at("KQD").measured(), Some(Fixed::new(0, 3).unwrap()), "no room between the bounds and a score below them is an empty bar, as the game reads it");

        let chosen = LINES.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KQD")]))]).unwrap();
        let model = project(&chosen, &slice, &beside, 3).unwrap();
        assert_eq!(model.keys().map(RowKey::as_str).collect::<Vec<_>>(), ["KQD"], "chosen countries replace the subjects shown");
    }
}
