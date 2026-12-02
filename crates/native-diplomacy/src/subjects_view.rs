use views::history::{self, Look};
use views::series::HOLDERS;
use views::{Beside, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::model::Valid;
use widget_timeline::TimelineModel;

use crate::subjects::{SUBJECTS, subject};

pub const LOOK: Look = Look::of(&dataset::holders::HOLDERS, &dataset::holders::HOLDERS, |run| subject(run.key));

fn project(_: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, String> {
    history::timeline(&LOOK, beside, slice, hour)
}

fn step(_: &Options, _: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    history::step(&LOOK, beside, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "subjects",
    view: "default",
    title: "Subjects",
    group: "Diplomacy",
    label: "Timeline",
    family: Family::Timeline,
    reads: &[Read { dataset: &SUBJECTS, params: &[] }, HOLDERS],
    options: &[],
    choose: None,
    program: Program::Timeline(Stepping { project, step, trailing: |_| None }),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::State;
    use dataset::stream::Decoder;
    use dataset::testing::{holder, snapshot};
    use replay_data::rows::{SubjectRow, TableId, TagNameRow};
    use dataset::stream_out::HistoryOut;
    use views::{Beside, Gain, Side, Slice, Window};
    use widget_core::model::{Cell, Column, Paint, RowKey, Table};
    use widget_core::{Art, Reason, TextValue};
    use widget_timeline::{L, R, Shape, pick, run_key};

    use super::*;

    fn pair(overlord: u64, subject: u64) -> u64 {
        (overlord << 32) | subject
    }

    #[test]
    fn subjects_view_names_overlord_lanes_and_subject_runs_from_countries_labels_and_keeps_missing_named() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        assert_eq!(DEFAULT.beside().len(), 1);
        assert_eq!(DEFAULT.beside()[0].dataset.name, "world.holders");

        let mut out = HistoryOut::new();
        let mut decoder = Decoder::default();
        let gains: Vec<(i32, Gain)> = (0..=10)
            .map(|hour| {
                out.begin(hour);
                out.lit();
                if (1..=6).contains(&hour) {
                    out.present(pair(1, 2), 1, 1, hour == 1);
                } else {
                    out.absent(pair(1, 2));
                }
                if hour == 4 {
                    out.present(pair(1, 9), 1, 4, true);
                } else {
                    out.absent(pair(1, 9));
                }
                if hour >= 2 {
                    out.present(pair(8, 2), 8, 2, hour == 2);
                } else {
                    out.absent(pair(8, 2));
                }
                let mut bytes = Vec::new();
                if hour == 0 {
                    out.take(&mut Vec::new());
                    out.seed(&mut bytes);
                } else {
                    out.take(&mut bytes);
                }
                (hour, Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
            })
            .collect();
        let window = Window::new(views::Base::History { from: 0 }, 0, 10, gains.clone());

        let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let known = |s: &str| Cell::Text(TextValue::from_option(Some(s), Reason::new("no name").unwrap()));
        let n = |v: i64| Cell::Value(widget_core::Value::known(widget_core::Fixed::from(v)));
        table.push(RowKey::from("KQA#1@0"), vec![known("Zedland"), Cell::Paint(Paint::Series(1)), Cell::Art(Art::new("flag-chain/1/KQA", "KQA")), known("KQA"), n(1), n(0), Cell::Empty]).unwrap();
        table.push(RowKey::from("KQB#2@0"), vec![known("Bexmark"), Cell::Paint(Paint::Series(2)), Cell::Art(Art::new("flag-chain/1/KQB", "KQB")), known("KQB"), n(2), n(0), Cell::Empty]).unwrap();
        let sides = [Side::Read(Arc::new(State::new(table)))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let options = DEFAULT.options(Vec::new()).unwrap();

        let model = project(&options, &Slice { window: Arc::clone(&window), through: 8 }, &beside, 8).unwrap();
        let l1 = model.lanes.position(&RowKey::from("lane@KQA")).expect("the lane of the country holding overlord slot 1");
        let l8 = model.lanes.position(&RowKey::from("lane8")).expect("overlord 8 lane");
        assert_eq!(model.lanes.cell(l1, L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Zedland"));
        assert_eq!(model.lanes.cell(l1, L::Swatch.at()), &Cell::Paint(Paint::Series(1)));
        assert_eq!(model.lanes.cell(l1, L::Flag.at()).art().map(|a| a.handle.as_ref()), Some("flag-chain/1/KQA"));
        assert!(matches!(model.lanes.cell(l8, L::Name.at()), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("No country held slot 8")), "missing overlord stays NotRecorded with reason");

        let r12 = model.runs.row(&run_key("lane@KQA", &format!("{}@1#1~1", pair(1, 2)))).expect("subject 2 run");
        let r19 = model.runs.row(&run_key("lane@KQA", &format!("{}@4#4~1", pair(1, 9)))).expect("one-hour subject 9 run");
        assert_eq!(r12.cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Bexmark"));
        assert_eq!(r12.cells[R::Paint.at()], Cell::Paint(Paint::Series(2)));
        assert_eq!(pick(widget_timeline::SHAPES, &r12.cells[R::Shape.at()]), Some(Shape::Bar));
        assert_eq!(pick(widget_timeline::SHAPES, &r19.cells[R::Shape.at()]), Some(Shape::Event), "one-hour subject relation draws as an event");
        assert!(matches!(&r19.cells[R::Label.at()], Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("No country held slot 9")), "missing subject stays NotRecorded with reason");

        let mut stepped = project(&options, &Slice { window: Arc::clone(&window), through: 4 }, &beside, 4).unwrap();
        step(&options, &Slice { window: Arc::clone(&window), through: 8 }, &beside, &mut stepped, &gains, 8).unwrap();
        assert_eq!(*stepped, *model, "stepping matches projection");

        let mut campaign = crate::make_campaign!(dataset::Facts::default(), 6, vec![(0, 0, 5)], |s, h| {
            let tags = [TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }, TagNameRow { number: 3, tag: b"KQC".to_vec() }];
            snapshot(s, TableId::TagNames, &tags);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 1, 41), holder("KQB", 2, 2, 42), holder("KQC", 3, 3, 43)]);
            let mut rows = vec![SubjectRow { start_hour: 0, ..dataset::testing::subject_row(41, 42) }];
            if h >= 2 {
                rows.push(SubjectRow { start_hour: 2, ..dataset::testing::subject_row(41, 43) });
            }
            snapshot(s, TableId::Subjects, &rows);
        });
        campaign.facts.tenures = Arc::new(dataset::tenures::Tenures::read(&campaign.recording, &campaign.stretches));
        let instance = SUBJECTS.instance(SUBJECTS.defaults());
        let hours = crate::test_support::capture_stream(&campaign, &crate::subjects::DATASET, &instance);
        let mut decoder = Decoder::default();
        let gains: Vec<(i32, Gain)> = hours.iter().map(|(hour, bytes)| (*hour, Gain::History { hour: *hour, records: decoder.hour(*hour, bytes).unwrap() })).collect();
        let window = Window::new(views::Base::History { from: 0 }, 0, 5, gains);
        let countries = dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults());
        let labels = bake::testing::states(&campaign, dataset::Registration::Chain(&dataset::holders::DATASET), &countries);
        let sides = [Side::Read(Arc::new(labels[&5].clone()))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let model = project(&options, &Slice { window, through: 5 }, &beside, 5).unwrap();
        let named = |cell: &Cell| cell.text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
        let lane = model.lanes.position(&RowKey::from("lane@KQA")).expect("the overlord's lane is the country holding its slot, not its country id");
        assert_eq!(named(model.lanes.cell(lane, L::Name.at())).as_deref(), Some("KQA"), "an overlord whose id differs from its slot is named");
        let held = model.runs.row(&run_key("lane@KQA", &format!("{}@0#0~1", pair(1, 2)))).expect("the subject's run is keyed by holder slots");
        let began = model.runs.row(&run_key("lane@KQA", &format!("{}@2#2~1", pair(1, 3)))).expect("a subject listed later is keyed by holder slots");
        assert_eq!(named(&held.cells[R::Label.at()]).as_deref(), Some("KQB"), "a subject whose id differs from its slot is named");
        assert_eq!(named(&began.cells[R::Label.at()]).as_deref(), Some("KQC"));
    }
}
