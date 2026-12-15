use std::collections::{BTreeMap, BTreeSet};

use dataset::stream_replay::Run;
use views::common::COUNTRIES;
use views::series::{HOLDERS, Holding, Labels};
use views::{Beside, Family, Gain, OptionKind, OptionSpec, Options, Program, Read, Side, Slice, Stepping, View, history};
use widget_data::model::{Paint, Valid};
use widget_data::value::Direction;
use widget_data::{Art, Text, TextValue};
use widget_models::timeline::{Since, TimelineBuilder, TimelineDelta, TimelineModel, Until};

use crate::subjects::{SUBJECTS, overlord, subject};

pub const ORDER: OptionSpec = OptionSpec {
    name: "order",
    label: "Overlords",
    kind: OptionKind::Choice { choices: &[("first", "First Subject"), ("subjects", "Most Subjects"), ("name", "Name")], default: "first" },
};
pub const ORDER_SUBJECTS: OptionSpec =
    OptionSpec { name: "subjects", label: "Subjects", kind: OptionKind::Choice { choices: &[("since", "Date Became Subject"), ("name", "Name")], default: "since" } };
pub const FORMER: OptionSpec = OptionSpec { name: "ended", label: "Former Subjects", kind: OptionKind::Toggle { default: true } };

const NO_HOLDERS: &str = "This timeline reads no holder history (world.holders), so it cannot filter by country.";
const UNREASONED: &str = "The recording gives no reason.";

struct Who {
    key: String,
    country: Option<usize>,
    name: TextValue,
    paint: Option<Paint>,
    art: Option<Art>,
}

fn who(labels: &Labels, slot: u64, hour: i32) -> Who {
    let data = |paint: Option<Paint>| paint.filter(|p| !matches!(p, Paint::Role(_)));
    match labels.tenancy().map(|t| (t, t.at(slot, hour))) {
        Some((t, Holding::One(country))) => {
            let (name, paint, art) = labels.country_who(country);
            Who { key: format!("c:{}", t.id(country)), country: Some(country), name, paint: data(paint), art }
        }
        Some(_) => {
            let (name, paint, art) = labels.who_at(slot, hour);
            Who { key: format!("s:{slot}"), country: None, name, paint: data(paint), art }
        }
        None => {
            let (name, paint, art) = labels.who(slot);
            Who { key: format!("s:{slot}"), country: None, name, paint: data(paint), art }
        }
    }
}

struct Subject {
    who: Who,
    since: i32,
    ongoing: bool,
    runs: Vec<Run>,
}

struct Overlord {
    who: Who,
    first: i32,
    subjects: Vec<Subject>,
    count: usize,
    former: usize,
}

fn chosen(options: &Options, beside: &Beside<'_>, labels: &Labels) -> Result<Option<BTreeSet<usize>>, widget_data::missing::Missing> {
    let selected = options.countries(COUNTRIES.name);
    if selected.is_empty() {
        return Ok(None);
    }
    match beside.of(HOLDERS.dataset) {
        None => return Err(NO_HOLDERS.into()),
        Some(Side::Without(why)) => return Err(why.clone()),
        Some(Side::Read(state)) if state.missing.is_some() => return Err(state.missing.clone().unwrap_or_else(|| UNREASONED.into())),
        Some(Side::Read(_)) => {}
    }
    let tenancy = labels.tenancy().ok_or(NO_HOLDERS)?;
    Ok(Some(selected.iter().flat_map(|tag| tenancy.countries(tag).iter().copied()).collect()))
}

fn overlords(options: &Options, labels: &Labels, chosen: Option<&BTreeSet<usize>>, runs: Vec<Run>) -> Vec<Overlord> {
    let mut by_lord: BTreeMap<String, (Who, i32, BTreeMap<String, Subject>)> = BTreeMap::new();
    for run in runs {
        let lord = who(labels, overlord(run.key), run.start);
        let held = who(labels, subject(run.key), run.start);
        let entry = by_lord.entry(lord.key.clone()).or_insert_with(|| (lord, run.start, BTreeMap::new()));
        entry.1 = entry.1.min(run.start);
        let sub = entry.2.entry(held.key.clone()).or_insert_with(|| Subject { who: held, since: run.start, ongoing: false, runs: Vec::new() });
        sub.since = sub.since.min(run.start);
        sub.ongoing |= run.end.is_none();
        sub.runs.push(run);
    }
    let former = options.toggle(FORMER.name);
    let by_name = options.choice(ORDER_SUBJECTS.name) == "name";
    let mut shown: Vec<Overlord> = Vec::new();
    for (lord, first, subjects) in by_lord.into_values() {
        let involved = chosen.is_none_or(|c| lord.country.into_iter().chain(subjects.values().filter_map(|s| s.who.country)).any(|x| c.contains(&x)));
        let count = subjects.values().filter(|s| s.ongoing).count();
        let mut subjects: Vec<Subject> = subjects.into_values().filter(|s| former || s.ongoing).collect();
        let ended = subjects.iter().filter(|s| !s.ongoing).count();
        if !involved || subjects.is_empty() {
            continue;
        }
        let name = |a: &Subject, b: &Subject| a.who.name.compare(&b.who.name, Direction::Ascending);
        if by_name {
            subjects.sort_by(|a, b| name(a, b).then_with(|| a.who.key.cmp(&b.who.key)));
        } else {
            subjects.sort_by(|a, b| a.since.cmp(&b.since).then_with(|| name(a, b)).then_with(|| a.who.key.cmp(&b.who.key)));
        }
        shown.push(Overlord { who: lord, first, subjects, count, former: ended });
    }
    let first_subject = |a: &Overlord, b: &Overlord| a.first.cmp(&b.first).then_with(|| a.who.key.cmp(&b.who.key));
    match options.choice(ORDER.name) {
        "name" => shown.sort_by(|a, b| a.who.name.compare(&b.who.name, Direction::Ascending).then_with(|| a.who.key.cmp(&b.who.key))),
        "subjects" => shown.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| first_subject(a, b))),
        _ => shown.sort_by(first_subject),
    }
    shown
}

fn count_text(count: usize, former: usize) -> TextValue {
    let text = match (count, former > 0) {
        (0, false) => "No subjects".to_owned(),
        (0, true) => "No current subjects".to_owned(),
        (n, false) => widget_data::format::counted(n, "subject", "subjects"),
        (n, true) => widget_data::format::counted(n, "current subject", "current subjects"),
    };
    let text = if former > 0 { format!("{text} \u{b7} {former} former") } else { text };
    TextValue::Known(Text::new(text).expect("a fixed count"))
}

pub fn timeline(options: &Options, beside: &Beside<'_>, slice: &Slice, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    let (runs, gaps, hour) = history::runs(slice, hour).map_err(views::not_recorded)?;
    let labels = Labels::of(beside);
    let chosen = chosen(options, beside, &labels).map_err(views::not_recorded)?;
    let mut b = TimelineBuilder::new(hour, slice.window.first);
    for g in gaps {
        b.gap(g.first, g.last, g.kind, g.reason);
    }
    for lord in overlords(options, &labels, chosen.as_ref(), runs) {
        let group = format!("o:{}", lord.who.key);
        let mut g = b.group(&group, lord.who.name).sub(count_text(lord.count, lord.former)).opens(true);
        if let Some(paint) = lord.who.paint {
            g = g.swatch(paint);
        }
        if let Some(art) = lord.who.art {
            g.flag(art);
        }
        for held in lord.subjects {
            let lane = format!("{group}:{}", held.who.key);
            let mut l = b.lane(&lane, held.who.name.clone()).within(&group);
            if let Some(paint) = held.who.paint {
                l = l.swatch(paint);
            }
            if let Some(art) = held.who.art {
                l.flag(art);
            }
            for run in held.runs {
                let end = run.end.map(|e| e.max(run.start));
                let id = format!("{}@{}#{}", run.key, run.start, run.id);
                let r = if end == Some(run.start) { b.event(&lane, &id, run.start) } else { b.run(&lane, &id, run.start, end) };
                let r = r
                    .label(held.who.name.clone())
                    .since(if run.held_before { Since::HeldBefore } else { Since::Seen })
                    .until(if run.unseen { Until::Unseen } else { Until::Seen });
                if let Some(paint) = held.who.paint {
                    r.paint(paint);
                }
            }
        }
    }
    b.build().map_err(views::not_built)
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, views::Blocked> {
    timeline(options, beside, slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    let target = hour.min(slice.through).max(slice.window.first);
    let base = model.hour;
    let quiet = target >= base
        && !model.spec.0.gaps.last().is_some_and(|g| g.last.is_none())
        && !Labels::of(beside).tenancy().is_some_and(|t| t.changes_in(base, target))
        && gains.iter().filter(|(h, _)| *h > base && *h <= target).all(|(_, gain)| matches!(gain, Gain::History { records, .. } if records.is_empty()));
    if quiet {
        return (model.apply(&TimelineDelta { hour: (target != base).then_some(target), ..TimelineDelta::default() }).map_err(|e| e.to_string())).map_err(views::not_recorded);
    }
    *model = timeline(options, beside, slice, target)?;
    Ok(())
}

pub static DEFAULT: View = View {
    kind: "subjects",
    view: "default",
    title: "Subjects",
    group: "Diplomacy",
    label: "Timeline",
    family: Family::Timeline,
    reads: &[Read { dataset: &SUBJECTS, params: &[] }, HOLDERS],
    options: &[COUNTRIES, ORDER, ORDER_SUBJECTS, FORMER],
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
    use views::{Beside, Gain, OptionValue, Side, Slice, Window};
    use widget_data::model::{Cell, Column, Paint, RowKey, Table};
    use widget_data::{Art, Reason, TextValue};
    use widget_models::timeline::{L, R, Shape, pick, run_key};

    use super::*;

    fn pair(overlord: u64, subject: u64) -> u64 {
        (overlord << 32) | subject
    }

    #[test]
    fn subjects_view_groups_subjects_under_their_overlords_orders_filters_counts_and_keeps_missing_named() {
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
        let n = |v: i64| Cell::Value(widget_data::Value::known(widget_data::Fixed::from(v)));
        table.push(RowKey::from("KQA#1@0"), vec![known("Zedland"), Cell::Paint(Paint::Series(1)), Cell::Art(Art::new("flag-chain/1/KQA", "KQA")), known("KQA"), n(1), n(0), Cell::Empty]).unwrap();
        table.push(RowKey::from("KQB#2@0"), vec![known("Bexmark"), Cell::Paint(Paint::Series(2)), Cell::Art(Art::new("flag-chain/1/KQB", "KQB")), known("KQB"), n(2), n(0), Cell::Empty]).unwrap();
        let sides = [Side::Read(Arc::new(State::new(table)))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let options = DEFAULT.options(Vec::new()).unwrap();

        let model = project(&options, &Slice { window: Arc::clone(&window), through: 8 }, &beside, 8).unwrap();
        let l1 = model.lanes.position(&RowKey::from("o:c:KQA")).expect("the group of the country holding overlord slot 1");
        let l8 = model.lanes.position(&RowKey::from("o:s:8")).expect("overlord 8 group");
        assert!(l1 < l8, "overlords in the order of their first subject");
        let sub = |m: &TimelineModel, at: usize| m.lanes.cell(at, L::Sub.at()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
        assert_eq!((sub(&model, l1).as_deref(), sub(&model, l8).as_deref()), (Some("No current subjects \u{b7} 2 former"), Some("1 subject")), "each overlord says how many subjects it has at the hour, and how many former ones it lists below");
        let with = |name: &str, value: OptionValue| DEFAULT.options(vec![(name.into(), value)]).unwrap();
        let at = |o: &views::Options| project(o, &Slice { window: Arc::clone(&window), through: 8 }, &beside, 8).unwrap();
        let pos = |m: &TimelineModel, key: &str| m.lanes.position(&RowKey::from(key));
        let most = at(&with("order", OptionValue::Choice("subjects".into())));
        assert!(pos(&most, "o:s:8") < pos(&most, "o:c:KQA"), "most subjects first");
        let named = at(&with("order", OptionValue::Choice("name".into())));
        assert!(pos(&named, "o:c:KQA") < pos(&named, "o:s:8"), "by name, an unnamed overlord last");
        let current = at(&with("ended", OptionValue::Toggle(false)));
        assert_eq!((pos(&current, "o:c:KQA"), pos(&current, "o:s:8").is_some()), (None, true), "former subjects hidden, and an overlord with none left with them");
        let chosen = at(&with("countries", OptionValue::Countries(vec![Arc::from("KQA")])));
        assert_eq!((pos(&chosen, "o:c:KQA").is_some(), pos(&chosen, "o:s:8")), (true, None), "only overlords whose relations involve a chosen country");
        let by_since = [pos(&model, "o:c:KQA:c:KQB"), pos(&model, "o:c:KQA:s:9")];
        assert!(by_since[0] < by_since[1], "subjects in the order they became subjects");
        assert_eq!(model.lanes.cell(l1, L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Zedland"));
        assert_eq!(model.lanes.cell(l1, L::Swatch.at()), &Cell::Paint(Paint::Series(1)));
        assert_eq!(model.lanes.cell(l1, L::Flag.at()).art().map(|a| a.handle.as_ref()), Some("flag-chain/1/KQA"));
        assert!(matches!(model.lanes.cell(l8, L::Name.at()), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("No country held this")), "missing overlord stays NotRecorded with reason");

        let r12 = model.runs.row(&run_key("o:c:KQA:c:KQB", &format!("{}@1#1", pair(1, 2)))).expect("subject 2 run");
        let r19 = model.runs.row(&run_key("o:c:KQA:s:9", &format!("{}@4#4", pair(1, 9)))).expect("one-hour subject 9 run");
        assert_eq!(r12.cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Bexmark"));
        assert_eq!(r12.cells[R::Paint.at()], Cell::Paint(Paint::Series(2)));
        assert_eq!(pick(widget_models::timeline::SHAPES, &r12.cells[R::Shape.at()]), Some(Shape::Bar));
        assert_eq!(pick(widget_models::timeline::SHAPES, &r19.cells[R::Shape.at()]), Some(Shape::Event), "one-hour subject relation draws as an event");
        assert!(matches!(&r19.cells[R::Label.at()], Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("No country held this")), "missing subject stays NotRecorded with reason");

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
        let labels = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&dataset::holders::DATASET), &countries);
        let sides = [Side::Read(Arc::new(labels[&5].clone()))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let model = project(&options, &Slice { window, through: 5 }, &beside, 5).unwrap();
        let named = |cell: &Cell| cell.text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
        let lane = model.lanes.position(&RowKey::from("o:c:KQA")).expect("the overlord's group is the country holding its slot, not its country id");
        assert_eq!(named(model.lanes.cell(lane, L::Name.at())).as_deref(), Some("KQA"), "an overlord whose id differs from its slot is named");
        let held = model.runs.row(&run_key("o:c:KQA:c:KQB", &format!("{}@0#0", pair(1, 2)))).expect("the subject's run is keyed by holder slots");
        let began = model.runs.row(&run_key("o:c:KQA:c:KQC", &format!("{}@2#2", pair(1, 3)))).expect("a subject listed later is keyed by holder slots");
        assert_eq!(named(&held.cells[R::Label.at()]).as_deref(), Some("KQB"), "a subject whose id differs from its slot is named");
        assert_eq!(named(&began.cells[R::Label.at()]).as_deref(), Some("KQC"));
    }
}
