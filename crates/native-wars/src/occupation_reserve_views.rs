use views::common::COUNTRY;

use views::series::{self, Fact, HOLDERS, LABELS, Lines, Look, MixForm, MixLook, Names, OPTIONS, Parts, mix};
use views::{Beside, Choose, Family, Gain, OptionSpec, Options, Program, Read, Slice, Stepping, View};

const BREAKDOWN_OPTIONS: &[OptionSpec] = &[COUNTRY, views::chart::FROM, views::chart::TO];
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::time_chart::{Form, TimeChartModel};

use crate::occupation_reserve::{ABSENT, NEGATIVE, OCCUPATION_RESERVE, TOTAL};

pub const NO_COUNTRY: &str = "Choose a country to see its occupation reserve manpower";

fn main_bars(options: &Options, state: &dataset::State, beside: &Beside<'_>, hour: i32) -> Result<Valid<widget_models::bars::BarsModel>, views::Blocked> {
    mix(&MAIN_LOOK, options, state, beside, hour)
}

pub const BREAKDOWN_LOOK: Look = Look { measure: "Reserve Manpower", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };

const BREAKDOWN_PARTS: Parts = Parts { names: Names::Labels(&dataset::holders::HOLDERS), form: Form::Stacked, area: true, drawn: &[] };

pub const HELD: &str = "Reserve Manpower Held";
pub const NEGATIVE_ENTRIES: &str = "Negative Entries";
const BREAKDOWN_FACTS: &[Fact] = &[Fact { part: TOTAL, label: HELD, format: Format::Integer, decimals: 0 }, Fact { part: NEGATIVE, label: NEGATIVE_ENTRIES, format: Format::Integer, decimals: 0 }];

fn breakdown(options: &Options, beside: &Beside<'_>) -> Lines {
    Lines::parts(options, beside, &BREAKDOWN_PARTS).with_facts(BREAKDOWN_FACTS)
}

fn project_breakdown(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&BREAKDOWN_LOOK, &breakdown(options, beside), slice, hour)
}

fn step_breakdown(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&BREAKDOWN_LOOK, &breakdown(options, beside), slice, model, gains, hour)
}

pub static BREAKDOWN: View = View {
    kind: "occupation-reserve-manpower",
    view: "breakdown",
    title: "Occupation Reserve Manpower",
    group: "Occupation",
    label: "Holder Breakdown",
    family: Family::TimeChart,
    reads: &[Read { dataset: &OCCUPATION_RESERVE, params: &[] }, HOLDERS],
    options: BREAKDOWN_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
    program: Program::TimeChart(Stepping { project: project_breakdown, step: step_breakdown, trailing: |_| None }),
};

const MAIN_LOOK: MixLook = MixLook {
    measure: "Reserve Manpower",
    format: Format::Integer,
    form: MixForm::Stacked,
    names: Names::Labels(&dataset::countries::COUNTRIES),
    absent: ABSENT,
    parts: &[],
    presence: &[TOTAL, NEGATIVE],
};

pub static MAIN: View = View {
    kind: "occupation-reserve-manpower",
    view: "main",
    title: "Occupation Reserve Manpower",
    group: "Occupation",
    label: "Holders",
    family: Family::Bars,
    reads: &[Read { dataset: &OCCUPATION_RESERVE, params: &[] }, LABELS],
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(|o, s, _, b, h| main_bars(o, s, b, h).map_err(|why| views::not_recorded(why.to_string())))),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::fold::Facts;
    use dataset::level::{Held, RECORDED};
    use dataset::stream::Dark;
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Instance, Registration};
    use replay_data::rows::{CountryCounterInputRow, CountryLinkRow, CountryOccupationReserveManpowerRow, OccupationSettingsRow, TableId, TagNameRow};
    use timeline::Span;
    use views::series::{label_state, part_key, state as series_state};
    use views::{Beside, OptionValue, Side};
    use widget_models::bars::col;
    use widget_data::model::{Cell, RowKey};
    use widget_data::{Fixed, TextValue, Value};

    use super::*;
    use crate::occupation_reserve::{DATASET, NEGATIVE, TOTAL, UNLINKED_SOURCE};

    #[derive(Clone, Copy)]
    struct Variant {
        ids: u32,
    }

    const ORDINARY: Variant = Variant { ids: 6000 };
    const COUNT: u32 = 6;
    const HOURS: u32 = 100;
    const UNLINKED: u32 = 9876;

    fn tag(n: u32) -> String {
        format!("R{n:02}")
    }

    fn tag_of(slot: u32, h: u32) -> u32 {
        if slot == 2 && h >= 60 { COUNT } else { slot }
    }

    fn id(v: Variant, slot: u32, h: u32) -> u32 {
        v.ids + if slot == 1 && h >= 50 { 100 } else { slot }
    }

    fn campaign(v: Variant) -> Campaign {
        let recording = recording(1, |s, h| {
            let holders: Vec<_> = (0..COUNT).map(|slot| holder(&tag(tag_of(slot, h)), tag_of(slot, h), slot, id(v, slot, h))).collect();
            snapshot(s, TableId::TagHolders, &holders);
            let tags: Vec<TagNameRow> = (0..=COUNT).map(|n| TagNameRow { number: n, tag: tag(n).into_bytes() }).collect();
            snapshot(s, TableId::TagNames, &tags);
            let links: Vec<CountryLinkRow> = (0..COUNT).map(|slot| CountryLinkRow { id: id(v, slot, h), canonical_slot: slot }).collect();
            snapshot(s, TableId::CountryLinks, &links);
            let counters: Vec<CountryCounterInputRow> = (0..COUNT)
                .map(|slot| CountryCounterInputRow {
                    country: id(v, slot, h),
                    owned_state_count: if slot == 5 { 0 } else { 3 },
                    ..Default::default()
                })
                .collect();
            snapshot(s, TableId::CountryCounterInputs, &counters);
            if !(80..84).contains(&h) {
                let settings: Vec<OccupationSettingsRow> = (0..COUNT).map(|slot| OccupationSettingsRow { country: id(v, slot, h), ..Default::default() }).collect();
                snapshot(s, TableId::OccupationSettings, &settings);
                let mut entries = vec![
                    CountryOccupationReserveManpowerRow { country: id(v, 0, h), ordinal: 0, source_country: id(v, 2, h), amount: 1200 + i32::try_from(h).unwrap() * 10 },
                    CountryOccupationReserveManpowerRow { country: id(v, 0, h), ordinal: 1, source_country: id(v, 3, h), amount: 800 },
                    CountryOccupationReserveManpowerRow { country: id(v, 0, h), ordinal: 2, source_country: id(v, 3, h), amount: 200 },
                    CountryOccupationReserveManpowerRow { country: id(v, 1, h), ordinal: 0, source_country: id(v, 4, h), amount: if h >= 70 { -50 } else { 500 } },
                    CountryOccupationReserveManpowerRow { country: id(v, 5, h), ordinal: 0, source_country: id(v, 2, h), amount: 900 },
                    CountryOccupationReserveManpowerRow { country: UNLINKED, ordinal: 0, source_country: id(v, 2, h), amount: 400 },
                ];
                if (20..25).contains(&h) {
                    entries.push(CountryOccupationReserveManpowerRow { country: id(v, 1, h), ordinal: 1, source_country: UNLINKED, amount: 300 });
                }
                snapshot(s, TableId::CountryOccupationReserveManpower, &entries);
            }
        });
        let last = i32::try_from(HOURS).unwrap() - 1;
        let stretches = vec![(0, 0, 39), (0, 45, last)];
        let facts = Facts { tenures: Arc::new(dataset::tenures::Tenures::read(&recording, &stretches)), ..Facts::default() };
        Campaign { facts, recording, stretches, span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
    }

    fn defaults() -> Instance {
        OCCUPATION_RESERVE.instance(OCCUPATION_RESERVE.defaults())
    }

    #[test]
    fn occupation_reserve_sums_by_holder_and_source_slot_hour_by_hour() {
        let registration = Registration::Stream(&DATASET);
        let read = dataset_fixtures::series(&campaign(ORDINARY), registration, &defaults());
        assert_eq!(read.at(10, part_key(0, 2)), Held::Value(1300));
        assert_eq!(read.at(10, part_key(0, 3)), Held::Value(1000), "duplicate source entries for the same source slot are summed");
        assert_eq!(read.at(10, part_key(1, 4)), Held::Value(500));
        assert_eq!(read.at(55, part_key(1, 4)), Held::Value(500), "a holder stays on its slot when its country id changes");
        assert_eq!(read.at(10, part_key(0, TOTAL)), Held::Value(2300), "the reserve held is the sum of the holder's positive entries");
        assert_eq!(read.at(10, part_key(0, NEGATIVE)), Held::Absent, "a holder with no negative entry has no negative part");
        assert_eq!(read.at(75, part_key(1, 4)), Held::Absent, "a source's part sums only its positive entries");
        assert_eq!(read.at(75, part_key(1, NEGATIVE)), Held::Value(-50), "negative recorded amounts are kept honestly, as their own sum");
        assert_eq!(read.at(75, part_key(1, TOTAL)), Held::Value(0), "a holder whose entries are all negative holds no reserve");
        assert!(matches!(read.at(22, part_key(1, TOTAL)), Held::Missing(ref why) if why.contains("A source country is not known")), "an unlinked source leaves the reserve held not recorded");
        assert_eq!(read.at(10, part_key(5, 2)), Held::Absent, "a country with zero owned states is excluded");
        assert_eq!((read.at(10, part_key(2, TOTAL)), read.at(10, part_key(5, TOTAL))), (Held::Value(0), Held::Absent), "a holder that owns states and holds no entry holds no reserve: zero, while a holder of no state is still left out");
        assert!(matches!(read.at(22, part_key(1, UNLINKED_SOURCE)), Held::Missing(ref why) if why.contains("A source country is not known")), "an unlinked source marks a missing reading on the holder");
        assert_eq!(read.at(30, part_key(1, UNLINKED_SOURCE)), Held::Absent, "the missing source clears once absent");
        assert!(matches!(read.dark(42), Some(Dark::Gap(_))), "gap hours are dark");
        assert!(matches!(read.dark(81), Some(Dark::Blind(why)) if why.ends_with("at this hour")), "blind hours carry the table refusal: {:?}", read.dark(81));
        assert_eq!(read.at(90, part_key(0, 2)), Held::Value(2100), "readings recover after blind hours");
    }

    #[test]
    fn occupation_reserve_is_keyed_by_slots_a_function_of_the_recording_and_pinned() {
        let registration = Registration::Stream(&DATASET);
        let instance = defaults();
        let ordinary = campaign(ORDINARY);
        assert_eq!(
            dataset_fixtures::folded(&campaign(Variant { ids: 7000 }), registration, &instance),
            dataset_fixtures::folded(&ordinary, registration, &instance),
            "other country ids on the same slots store the exact same bytes"
        );
    }

    #[test]
    fn occupation_reserve_views_draw_stacked_bars_and_stacked_history_across_holder_changes() {
        assert_eq!(MAIN.hosted(), Ok(()));
        assert_eq!(BREAKDOWN.hosted(), Ok(()));
        assert_eq!((MAIN.kind, MAIN.view, MAIN.title, MAIN.group, MAIN.label), ("occupation-reserve-manpower", "main", "Occupation Reserve Manpower", "Occupation", "Holders"));
        assert_eq!((BREAKDOWN.kind, BREAKDOWN.view, BREAKDOWN.title, BREAKDOWN.group, BREAKDOWN.label), ("occupation-reserve-manpower", "breakdown", "Occupation Reserve Manpower", "Occupation", "Holder Breakdown"));

        let camp = campaign(ORDINARY);
        let registration = Registration::Stream(&DATASET);
        let read = dataset_fixtures::series(&camp, registration, &defaults());
        let countries = dataset_fixtures::states(&camp, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));
        let holders = dataset_fixtures::states(&camp, Registration::Chain(&dataset::holders::DATASET), &dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults()));

        let Program::Stamped(views::Stamped::Bars(main_at)) = MAIN.program else { panic!("main is BarsAt") };
        let main_at_hour = |h: i32| {
            let mut held = BTreeMap::new();
            if let Some(dark) = read.dark(h) {
                held.insert(RECORDED, Held::Dark(dark.clone()));
            } else {
                for (hs, ss) in [(0, 2), (0, 3), (1, 4), (1, UNLINKED_SOURCE), (0, TOTAL), (1, TOTAL), (1, NEGATIVE)] {
                    let k = part_key(hs, ss);
                    let v = read.at(h, k);
                    if v != Held::Absent {
                        held.insert(k, v);
                    }
                }
            }
            let sides = [Side::Read(Arc::new(countries[&h].clone()))];
            let beside = Beside::new(MAIN.beside(), &sides);
            let raw = series_state(&OCCUPATION_RESERVE, &held);
            let labeled = label_state(&raw, &beside);
            let pop = dataset::rows::population(&labeled);
            main_at(&MAIN.options(Vec::new()).unwrap(), &labeled, &pop, &beside, h)
        };

        let m10 = main_at_hour(10).unwrap();
        let keys: Vec<&str> = m10.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["R00#0", "R01#1"], "holders ranked descending by reserve total");
        let whole_col = m10.rows.column(col::WHOLE).unwrap();
        assert_eq!(m10.rows.cell(0, whole_col).value(), Some(&Value::known(Fixed::from(2300))));
        assert_eq!(m10.rows.cell(1, whole_col).value(), Some(&Value::known(Fixed::from(500))));
        let action = m10.rows.column(col::ACTION).unwrap();
        assert!((0..2).all(|row| m10.rows.cell(row, action).text().is_none()), "the bar and hover already show the holder's reserve");

        let m22 = main_at_hour(22).unwrap();
        let r1 = m22.rows.position(&RowKey::from("R01#1")).unwrap();
        assert!(matches!(m22.rows.cell(r1, whole_col), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("A source country is not known")), "unlinked source makes holder total NotRecorded");

        assert!(m10.rows.columns().iter().all(|c| !c.key.starts_with(&format!("{}{}", col::PART, TOTAL)) && !c.key.starts_with(&format!("{}{}", col::PART, NEGATIVE))), "the reserve held and the negative entries are never stacked as a source");
        let m75 = main_at_hour(75).unwrap();
        assert_eq!(m75.rows.position(&RowKey::from("R01#1")), None, "a holder whose only entry is negative has no source to stack");
        let followed = {
            let mut held = BTreeMap::new();
            for k in [part_key(0, 2), part_key(0, 3), part_key(0, TOTAL), part_key(2, TOTAL)] {
                held.insert(k, read.at(10, k));
            }
            let sides = [Side::Read(Arc::new(countries[&10].clone()))];
            let beside = Beside::new(MAIN.beside(), &sides);
            let labeled = label_state(&series_state(&OCCUPATION_RESERVE, &held), &beside);
            let pop = dataset::rows::population(&labeled);
            main_at(&MAIN.options(vec![("follow".into(), OptionValue::Country(Some(Arc::from("R02"))))]).unwrap(), &labeled, &pop, &beside, 10).unwrap()
        };
        let r2 = followed.rows.position(&RowKey::from("R02#2")).expect("the followed holder of no reserve has its bar");
        assert_eq!(followed.rows.cell(r2, whole_col).value(), Some(&Value::known(Fixed::ZERO)), "a followed country that holds no reserve reads zero, never Not recorded");
        assert_eq!(followed.rows.len(), 2, "other holders of no reserve stay off the chart");
        let nobody = {
            let held = BTreeMap::from([(part_key(0, 2), Held::Value(0))]);
            let sides = [Side::Read(Arc::new(countries[&10].clone()))];
            let beside = Beside::new(MAIN.beside(), &sides);
            let labeled = label_state(&series_state(&OCCUPATION_RESERVE, &held), &beside);
            let pop = dataset::rows::population(&labeled);
            main_at(&MAIN.options(Vec::new()).unwrap(), &labeled, &pop, &beside, views::stamp::UNSTAMPED).unwrap()
        };
        let said = nobody.spec.0.empty.as_ref().map(|e| (e.label().to_owned(), e.why().map(ToString::to_string)));
        assert_eq!(said, Some(("No Reserve Manpower".to_owned(), Some("Every Country".to_owned()))), "a top no holder places in names its measure, with the scope on its quiet line; a stamped model is drawn at many hours, so it names no date");
        assert!(main_at_hour(81).is_err(), "blind hour refuses");

        let Program::TimeChart(stepping) = BREAKDOWN.program else { panic!("breakdown is TimeChart") };
        assert!(BREAKDOWN.unbound(&BREAKDOWN.options(Vec::new()).unwrap()).is_some(), "breakdown asks for a country first");
        let mut source = crate::tests::source(
            ABSENT,
            &[(part_key(0, 2), 1300), (part_key(0, 3), 1000), (part_key(1, 4), 500), (part_key(0, TOTAL), 2300), (part_key(0, NEGATIVE), -40)],
            70,
        );
        let slice = crate::tests::slice(&mut source, 70);
        let sides = [Side::Read(Arc::new(holders[&70].clone()))];
        let beside = Beside::new(BREAKDOWN.beside(), &sides);
        let opts = BREAKDOWN.options(vec![("country".into(), OptionValue::Country(Some(Arc::from("R00"))))]).unwrap();
        let chart = (stepping.project)(&opts, &slice, &beside, 70).unwrap();
        assert_eq!(chart.spec.0.form, Form::Stacked);
        let line_keys: Vec<&str> = chart.keys().map(RowKey::as_str).collect();
        assert!(line_keys.contains(&"part2@R02") && line_keys.contains(&"part2@R06"), "source slot 2 splits across R02 and R06 when its holder changes at hour 60: {line_keys:?}");
        assert!(line_keys.contains(&"part3@R03"), "source slot 3 appears as R03: {line_keys:?}");
        assert!(line_keys.iter().all(|k| !k.starts_with("part4")), "another holder's source is not drawn, nor the reserve held or the negative entries: {line_keys:?}");
        let facts: Vec<(String, Value)> = chart.fact_at("", 70).into_iter().map(|(spec, value)| (spec.label.to_string(), value)).collect();
        assert_eq!(facts, [(HELD.to_owned(), Value::known(Fixed::from(2300))), (NEGATIVE_ENTRIES.to_owned(), Value::known(Fixed::from(-40)))], "the hover gives the reserve held and the negative entries beside the sources");
        let name = chart.name(&RowKey::from("part3@R03")).and_then(TextValue::text).map(|t| t.as_str());
        assert_eq!(name, Some("R03"));
    }
}
