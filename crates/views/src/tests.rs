use std::sync::Arc;

use dataset::State;
use dataset::stream::Reading as Stored;
use widget_data::model::Valid;
use widget_data::model::series::flag;
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Fixed, Reason, TextValue, Value};

use crate::{OptionValue, Program, VIEWS, View, ViewError};

fn all() -> impl Iterator<Item = &'static View> {
    VIEWS.iter().copied()
}

fn find(kind: &str, view: &str) -> Option<&'static View> {
    all().find(|v| v.kind == kind && v.view == view)
}

#[test]
fn registration_enumerates_every_declared_view_and_each_reads_a_registered_dataset() {
    let ids: Vec<String> = all().map(|v| v.id()).collect();
    assert_eq!(ids, ["army-size/race", "army-size/mix", "army-size/table", "army-size/lines", "factories/race", "factories/mix", "factories/country", "factories/sources", "factories/lines"]);
    for view in all() {
        let options = view.options(Vec::new()).unwrap();
        let sources = view.sources(&options).unwrap();
        assert_eq!((sources.len(), view.hosted()), (1 + view.sides().len(), Ok(())), "{}: its first read and the tables beside it are hosted", view.id());
        assert!(std::ptr::eq(find(view.kind, view.view).unwrap(), view));
    }
}

#[test]
fn an_option_feeds_the_dataset_key_and_bad_values_are_refused_by_name() {
    let race = find("army-size", "race").unwrap();
    let owner = race.options([("countFor".to_owned(), OptionValue::Choice(Arc::from("owner")))]).unwrap();
    assert_eq!(race.sources(&owner).unwrap()[0].to_string(), "land.army?count=owner&parts=none");
    let host = race.options(Vec::new()).unwrap();
    assert_eq!(race.sources(&host).unwrap()[0].to_string(), "land.army?count=host&parts=none", "by default an army counts under the country commanding it");
    for (measure, parts) in [("battalions", "line"), ("support", "support"), ("equipment", "equipment"), ("divisions", "none"), ("strength", "none")] {
        let chosen = race.options([("measure".to_owned(), OptionValue::Choice(Arc::from(measure)))]).unwrap();
        assert_eq!(race.sources(&chosen).unwrap()[0].params.get("parts"), Some(parts), "{measure} reads the parts it splits into, and measures without parts share one instance");
    }
    let Program::Bars(bind) = race.program else { panic!("the army race is a plain binding") };
    assert_eq!(bind(&owner).label.as_deref(), Some("Fielded Manpower"), "an unset measure is the recorded fielded manpower, as the old view chose it");
    let lines = find("army-size", "lines").unwrap();
    assert_eq!(lines.options(Vec::new()).unwrap().choice("measure"), "manpower", "the army lines start on fielded manpower too");
    assert!(matches!(race.options([("countFor".to_owned(), OptionValue::Choice(Arc::from("both")))]), Err(ViewError::Option(_))));
    assert!(matches!(race.options([("top".to_owned(), OptionValue::Count(Some(0)))]), Err(ViewError::Option(_))));
    assert!(matches!(race.options([("colour".to_owned(), OptionValue::Toggle(true))]), Err(ViewError::Option(_))));
}

const RENAMED: [(&str, &str); 4] = [("military", "Foundry \u{b7} Works"), ("naval", widget_data::missing::DASH), ("civilian", "Mill"), ("all", "Factories")];

fn part_labels(model: &widget_models::bars::BarsModel) -> Vec<String> {
    model.rows.columns().iter().filter(|c| c.key.starts_with(widget_models::bars::col::PART)).map(|c| c.label.to_string()).collect()
}

fn factories() -> State {
    let mut columns = vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art")];
    let sets = ["military", "naval", "civilian", "all", "military+naval", "military+civilian", "naval+civilian"];
    for (g, label) in RENAMED.into_iter().chain([("military+naval", "Factories"), ("military+civilian", "Factories"), ("naval+civilian", "Factories")]) {
        for m in ["built", "available"] {
            columns.push(Column::new(format!("{g}.{m}"), label));
        }
    }
    for g in sets {
        columns.push(Column::new(format!("{g}.damaged"), format!("Damaged {g}")));
        columns.push(Column::new(format!("{g}.intact"), g));
    }
    for g in sets {
        columns.push(Column::new(format!("{g}.received"), "Received"));
    }
    for (g, label) in RENAMED.into_iter().take(3) {
        columns.push(Column::new(format!("{g}.own-available"), label));
    }
    for (g, _) in RENAMED.into_iter().take(3) {
        for flow in dataset::factories::FACTORY_FLOWS {
            columns.push(Column::new(format!("{g}.{flow}"), flow));
        }
    }
    for used in dataset::factories::CIVILIAN_USES {
        columns.push(Column::new(format!("civilian.{used}"), used));
    }
    for (g, _) in RENAMED.into_iter().take(3) {
        columns.push(Column::new(format!("{g}.own-built"), "Own"));
    }
    let mut t = Table::new(columns);
    let n = |v: i64| Cell::Value(Value::known(Fixed::integer(i128::from(v))));
    for (tag, base) in [("AAA", 10), ("BBB", 30), ("CCC", 20)] {
        let mut cells = vec![Cell::Text(TextValue::from_option(Some(tag), Reason::new("no name").unwrap())), Cell::Paint(Paint::Series(0)), Cell::Empty];
        for g in 1..=4 {
            for m in 1..=2 {
                cells.push(n(base * g + m));
            }
        }
        for (a, b) in [(1, 2), (1, 3), (2, 3)] {
            for m in 1..=2 {
                cells.push(n(base * a + m + base * b + m));
            }
        }
        let built = [base + 1, base * 2 + 1, base * 3 + 1, base * 4 + 1, base * 3 + 2, base * 4 + 2, base * 5 + 2];
        for (built, damaged) in built.into_iter().zip([1, 1, 1, 3, 2, 2, 2]) {
            cells.push(n(damaged));
            cells.push(n(built - damaged));
        }
        for received in [1, 0, 2, 3, 1, 3, 2] {
            cells.push(n(received));
        }
        for (g, received) in [(1, 1), (2, 0), (3, 2)] {
            cells.push(n(base * g + 2 - received));
        }
        for _ in 0..3 {
            cells.extend([1, 0, 0, 2].map(n));
        }
        cells.extend([3, 1, 0, 2, 1].map(n));
        cells.extend([1, 2, 3].map(|g| n(base * g)));
        t.push(RowKey::from(tag), cells).unwrap();
    }
    State::new(t)
}

#[test]
fn the_factories_race_ranks_its_dataset_by_the_chosen_options_and_a_bar_breaks_down_into_sources_and_uses() {
    let race = find("factories", "race").unwrap();
    let Program::BarsAt(program) = race.program else { panic!("the race is projected at its hour") };
    let options = race.options([("top".to_owned(), OptionValue::Count(Some(2))), ("mode".to_owned(), OptionValue::Choice(Arc::from("built")))]).unwrap();
    let project = |options: &crate::Options| program(options, &factories(), &crate::Population::default(), &crate::Beside::NONE, 5).unwrap();
    let drill = project(&options).spec.0.drill.clone().expect("each bar breaks down");
    assert_eq!(drill.part("BBB").map(|into| (&*into.ids[0], &*into.name)), Some(("t:BBB", "BBB")), "a bar drills into its own country");
    let broken = project(&options.drilled(Some(crate::Drilled { path: vec![Arc::from("t:AAA")], root: 0, label: None })));
    let keys: Vec<&str> = broken.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["From", "From/civilian", "From/naval", "From/military", "Used", "Used/civilian", "Used/naval", "Used/military"], "sources then uses, each type largest first");
    let part = |row: &str, part: &str| cell_of(&broken, row, &format!("{}{part}", widget_models::bars::col::PART)).measured();
    assert_eq!((part("From/military", "own-built"), part("From/military", "from-subjects"), part("From/military", "available")), (Some(Fixed::integer(10)), Some(Fixed::integer(1)), Some(Fixed::ZERO)), "a source row holds what the country built less what it received, and what it received");
    assert_eq!((part("Used/civilian", "available"), part("Used/civilian", "consumer-goods"), part("Used/civilian", "to-others"), part("Used/military", "consumer-goods")), (Some(Fixed::integer(32)), Some(Fixed::integer(3)), Some(Fixed::integer(2)), Some(Fixed::ZERO)), "a use row holds where the built factories go, civilian uses on the civilian row only");
    let below = broken.spec.0.drill.as_ref().expect("the breakdown drills on");
    assert_eq!(below.trail.last().map(|into| &*into.title), Some("AAA"), "the breakdown names its country for the way back");
    assert!(broken.spec.0.caption_right.as_deref().is_some_and(|said| said.starts_with("Built ")), "and carries the measure the race ranked, so its figure can be found in the parts: {:?}", broken.spec.0.caption_right);
    assert_eq!(below.part("Used/civilian").and_then(|into| into.view.clone()), Some(widget_data::drill::Sibling::new("sources", &[("country", "AAA"), ("group", "civilian"), ("side", "Used")])), "a breakdown bar opens its parts over time for that country, type and side");
    assert!(!part_labels(&broken).iter().any(|label| label == "to-overlord"), "a part no row holds is left out: {:?}", part_labels(&broken));
    let model = project(&options);
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!((keys, model.spec.0.top), (vec!["BBB", "CCC", "AAA"], Some(2)), "the race ranks every country and keeps its Top, which a widget with room draws more of");
    let value = model.rows.column(widget_models::bars::col::VALUE).unwrap();
    assert_eq!(model.rows.cell(0, value).value().and_then(Value::measured), Some(Fixed::integer(121)));
}

#[test]
fn the_one_country_view_breaks_the_chosen_country_down_and_names_what_is_missing() {
    let view = find("factories", "country").unwrap();
    let Program::Stamped(crate::Stamped::Bars(program)) = view.program else { panic!("the one-country view is per hour") };
    let none = view.options(Vec::new()).unwrap();
    assert!(program(&none, &factories(), &crate::Population::default(), &crate::Beside::NONE, 0).unwrap_err() == crate::common::choose_country());
    let ccc = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("CCC"))))]).unwrap();
    let model = program(&ccc, &factories(), &crate::Population::default(), &crate::Beside::NONE, 7).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["From", "From/civilian", "From/naval", "From/military", "Used", "Used/civilian", "Used/naval", "Used/military"], "the same breakdown a race bar drills into");
    let name = model.rows.column(widget_models::bars::col::NAME).unwrap();
    let names: Vec<&Cell> = (1..=3).map(|r| model.rows.cell(r, name)).collect();
    assert!(matches!(names[0], Cell::Text(TextValue::Known(t)) if t.as_str() == "Mill"), "a renamed group is named by the recording: {:?}", names[0]);
    assert!(matches!(names[1], Cell::Text(TextValue::NotRecorded(_))), "a group label the recording does not hold is not recorded, never a word: {:?}", names[1]);
    assert!(matches!(names[2], Cell::Text(TextValue::Known(t)) if t.as_str() == "Foundry \u{b7} Works"), "{:?}", names[2]);
    let drill = model.spec.0.drill.as_ref().expect("its bars open over time");
    assert!(drill.trail.is_empty() && drill.held.is_empty(), "chosen by its own option, it has no way back and holds no option");
    assert_eq!(drill.part("From/naval").and_then(|into| into.view.as_ref()).map(|sibling| &*sibling.view), Some("sources"));
    let gone = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("ZZZ"))))]).unwrap();
    assert!(program(&gone, &factories(), &crate::Population::default(), &crate::Beside::NONE, 0).unwrap_err().to_string().contains("No factories recorded"));
}

fn bound(kind: &str, view: &str, options: Vec<(String, OptionValue)>, state: &State) -> widget_data::model::Valid<widget_models::bars::BarsModel> {
    let view = find(kind, view).unwrap();
    let options = view.options(options).unwrap();
    match view.program {
        Program::Bars(program) => widget_models::bars::project(&program(&options), &state.table, 5).unwrap(),
        Program::BarsAt(program) => program(&options, state, &crate::Population::default(), &crate::Beside::NONE, 5).unwrap(),
        _ => panic!("a bars view"),
    }
}

fn cell_of<'a>(model: &'a widget_models::bars::BarsModel, row: &str, column: &str) -> &'a Value {
    let r = model.rows.position(&RowKey::from(row)).unwrap();
    model.rows.cell(r, model.rows.column(column).unwrap()).value().unwrap()
}

fn parts_of(model: &widget_models::bars::BarsModel) -> Vec<String> {
    model.rows.columns().iter().filter(|c| c.key.starts_with(widget_models::bars::col::PART)).map(|c| c.key.to_string()).collect()
}

#[test]
fn split_bars_by_type_keep_the_factory_count_as_bar_length_and_keep_ranks() {
    let split = bound("factories", "race", vec![("split".to_owned(), OptionValue::Toggle(true))], &factories());
    assert_eq!(split.spec.0.form, widget_models::bars::Form::Race, "split bars are a race with parts, not a percentage chart");
    assert_eq!(cell_of(&split, "BBB", widget_models::bars::col::VALUE).measured(), Some(Fixed::integer(122)), "the bar is the country's factory count");
    let rank = split.rows.column(widget_models::bars::col::RANK).unwrap();
    let ranks: Vec<_> = (0..split.rows.len()).map(|i| split.rows.cell(i, rank).int()).collect();
    assert_eq!(ranks, [Some(1), Some(2), Some(3)]);
    let parts = parts_of(&split);
    assert_eq!(parts.len(), 4);
    assert_eq!(part_labels(&split), ["Foundry \u{b7} Works", widget_data::missing::DASH, "Mill", "Received"], "split bars name each part by the recorded label, with the factories received as a part of their own");
    assert_eq!(cell_of(&split, "BBB", &parts[0]).measured(), Some(Fixed::integer(31)), "each part is sized by its own amount: a type less what it received");
    assert_eq!(cell_of(&split, "BBB", &parts[3]).measured(), Some(Fixed::integer(3)), "the Received part is every type's received factories");
}

#[test]
fn the_factory_types_filter_counts_and_splits_only_the_chosen_types() {
    let types = |types: &str, more: Vec<(String, OptionValue)>| [vec![("types".to_owned(), OptionValue::Choice(Arc::from(types)))], more].concat();
    let race = bound("factories", "race", types("military+civilian", vec![("mode".to_owned(), OptionValue::Choice(Arc::from("built")))]), &factories());
    assert_eq!(cell_of(&race, "BBB", widget_models::bars::col::VALUE).measured(), Some(Fixed::integer(31 + 91)), "the bar is military and civilian built, not every type");
    let keys: Vec<&str> = race.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["BBB", "CCC", "AAA"]);
    let split = bound("factories", "race", types("naval+civilian", vec![("split".to_owned(), OptionValue::Toggle(true))]), &factories());
    let parts = parts_of(&split);
    assert_eq!(parts, ["part:naval.own-available", "part:civilian.own-available", "part:naval+civilian.received"], "split bars split into the chosen types only, and what those types received");
    assert_eq!(parts.iter().map(|part| cell_of(&split, "AAA", part).measured()).collect::<Vec<_>>(), [Some(Fixed::integer(22)), Some(Fixed::integer(30)), Some(Fixed::integer(2))]);
    assert_eq!(cell_of(&split, "AAA", widget_models::bars::col::VALUE).measured(), Some(Fixed::integer(54)));
    let mix = bound("factories", "mix", types("naval", Vec::new()), &factories());
    assert_eq!(parts_of(&mix).len(), 2);
    assert_eq!(cell_of(&mix, "CCC", widget_models::bars::col::WHOLE).measured(), Some(Fixed::integer(42)), "the mix's whole is the chosen type's count");
    let every = bound("factories", "mix", Vec::new(), &factories());
    assert_eq!((parts_of(&every).len(), cell_of(&every, "CCC", widget_models::bars::col::WHOLE).measured()), (4, Some(Fixed::integer(82))), "all types stay the default");
    assert!(every.spec.0.hatched.is_empty(), "only built factories have damaged parts");
    let built = |view: &str, more: Vec<(String, OptionValue)>| bound("factories", view, types("military+civilian", [vec![("mode".to_owned(), OptionValue::Choice(Arc::from("built")))], more].concat()), &factories());
    assert_eq!(parts_of(&race), ["part:military+civilian.intact", "part:military+civilian.damaged"], "built bars split into undamaged and damaged factories");
    assert_eq!(&*race.spec.0.hatched, [Arc::from("part:military+civilian.damaged")], "the damaged part is hatched");
    assert_eq!((cell_of(&race, "BBB", "part:military+civilian.intact").measured(), cell_of(&race, "BBB", "part:military+civilian.damaged").measured()), (Some(Fixed::integer(120)), Some(Fixed::integer(2))));
    let split = built("race", vec![("split".to_owned(), OptionValue::Toggle(true))]);
    assert_eq!(parts_of(&split), ["part:military.intact", "part:military.damaged", "part:civilian.intact", "part:civilian.damaged"], "each chosen type splits into its undamaged and damaged factories");
    assert_eq!(split.spec.0.hatched.len(), 2);
    let colour = |model: &widget_models::bars::BarsModel, part: &str| model.rows.columns().iter().find(|c| *c.key == *part).and_then(|c| c.paint);
    assert_eq!(colour(&split, "part:civilian.damaged"), colour(&split, "part:civilian.intact"), "a type's damaged factories are hatched in the type's own colour");
    assert_eq!(colour(&split, "part:civilian.intact"), Some(Paint::Series(1)), "and the types keep the colours they have without damage");
    let mix = built("mix", Vec::new());
    assert_eq!(parts_of(&mix).len(), 4);
    assert_eq!(cell_of(&mix, "BBB", "part:military.damaged").measured(), Some(Fixed::integer(1)), "the mix shows each type's damaged factories");
    assert_eq!(mix.spec.0.hatched.len(), 2);
}

#[test]
fn one_negative_factory_count_withholds_only_that_countrys_breakdown() {
    let mut state = factories();
    let naval = state.table.column("naval.own-available").unwrap();
    let bbb = state.table.position(&RowKey::from("BBB")).unwrap();
    state.table.set(bbb, naval, Cell::Value(Value::known(Fixed::integer(-2))));
    let mix = bound("factories", "mix", Vec::new(), &state);
    let parts = parts_of(&mix);
    assert_eq!(part_labels(&mix), ["Foundry \u{b7} Works", widget_data::missing::DASH, "Mill", "Received"], "the mix names each part by the recorded label");
    assert_eq!(cell_of(&mix, "AAA", &parts[1]).measured(), Some(Fixed::integer(22)), "other countries keep their breakdown");
    assert_eq!(cell_of(&mix, "CCC", &parts[0]).measured(), Some(Fixed::integer(21)));
    assert_eq!(cell_of(&mix, "BBB", widget_models::bars::col::WHOLE).measured(), Some(Fixed::integer(122)), "the country's own total stays as recorded");
    for p in &parts {
        let v = cell_of(&mix, "BBB", p);
        assert!(v.is_absent() && v.measured().is_none(), "{p}: {v:?}");
    }
    let split = bound("factories", "race", vec![("split".to_owned(), OptionValue::Toggle(true))], &state);
    let parts = parts_of(&split);
    assert_eq!(cell_of(&split, "BBB", widget_models::bars::col::VALUE).measured(), Some(Fixed::integer(122)));
    assert!(parts.iter().all(|p| cell_of(&split, "BBB", p).measured().is_none()), "the split race withholds the same breakdown");
}

#[test]
fn item_r3_17_an_unbound_country_is_its_own_outcome_not_a_missing_reading() {
    let view = find("factories", "country").unwrap();
    let none = view.options(Vec::new()).unwrap();
    assert_eq!(view.unbound(&none), Some(crate::Choose { option: "country", prompt: "Choose a country to see its factories" }), "no country chosen is a choice to make");
    let ccc = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("CCC"))))]).unwrap();
    assert_eq!(view.unbound(&ccc), None);
    let gone = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("ZZZ"))))]).unwrap();
    assert_eq!(view.unbound(&gone), None, "a chosen country with no reading is not unbound");
    for other in all().filter(|v| v.choose.is_none()) {
        assert_eq!(other.unbound(&other.options(Vec::new()).unwrap()), None, "{}", other.id());
    }
}

#[test]
fn item_r3_13_the_one_country_view_refuses_a_tag_with_two_holders_by_name() {
    let view = find("factories", "country").unwrap();
    let Program::Stamped(crate::Stamped::Bars(program)) = view.program else { panic!("the one-country view is per hour") };
    let mut state = factories();
    let width = state.table.columns().len();
    for key in ["DDD#3", "DDD#7"] {
        let mut cells = vec![Cell::Value(Value::known(Fixed::integer(4))); width];
        cells[0] = Cell::Text(TextValue::from_option(Some(key), Reason::new("no name").unwrap()));
        cells[1] = Cell::Paint(Paint::Series(0));
        cells[2] = Cell::Empty;
        state.table.push(RowKey::from(key), cells).unwrap();
    }
    let ddd = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("DDD"))))]).unwrap();
    let refused = program(&ddd, &state, &crate::Population::default(), &crate::Beside::NONE, 0).unwrap_err();
    assert_eq!(refused, crate::common::shared_tag(), "a tag two countries hold asks for one with the country chooser, which names each holder");
    let chosen = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("DDD#7"))))]).unwrap();
    assert!(program(&chosen, &state, &crate::Population::default(), &crate::Beside::NONE, 0).is_ok());
    let labels = crate::labels::Labels::read(&holders_state(&[("DDD", 3, 0, None, "One", 1), ("DDD", 7, 0, None, "Two", 2)]));
    assert_eq!(labels.slots("DDD#7"), [7]);
    assert_eq!(labels.tag_name("DDD#7").as_deref(), Some("Two"));
    let scope = crate::CountryScope::One("DDD#7");
    assert!(scope.holds("DDD#7"));
    assert!(!scope.holds("DDD#3"));

    let mut source = series_hours(40, 57, |hour, out| {
        out.lit();
        out.set(crate::series::part_key(7, 0), Stored::Value(i64::from(hour)));
        out.set(crate::series::part_key(3, 0), Stored::Value(900));
    });
    let projection = |hour, picked: &str, source: &mut Hours| {
        let mut holders = vec![("ZZB", 7, 40, None, "Selected", 7)];
        if hour >= 55 {
            holders.push(("ZZB", 3, 55, (hour > 56).then_some(56), "Temporary", 3));
        }
        let sides = [crate::Side::Read(holders_state(&holders))];
        let reads = [crate::series::HOLDERS];
        let beside = crate::Beside::new(&reads, &sides);
        let options = crate::Options::of(crate::series::PART_OPTIONS, [("country".to_owned(), OptionValue::Country(Some(Arc::from(picked))))]).unwrap();
        let lines = crate::series::Lines::parts(&options, &beside, &WITH_CEILING);
        let played = Played::open(source, 40, hour, 0);
        crate::series::chart(&score_look(), &lines, &played.slice(hour), hour)
    };
    let pinned = projection(55, "ZZB#7", &mut source).unwrap();
    assert_eq!(score_at(&pinned, "part0", 55), Some(Some(Fixed::from(55))));
    let earlier = projection(54, "ZZB#7", &mut source).unwrap();
    assert_eq!(score_at(&earlier, "part0", 54), Some(Some(Fixed::from(54))));
    assert!(projection(54, "ZZB#3", &mut source).is_err(), "a pin cannot borrow a different holder's history");
    let after = projection(57, "ZZB", &mut source).unwrap();
    for hour in 54..=57 {
        assert_eq!(score_at(&after, "part0", hour), Some(Some(Fixed::from(i64::from(hour)))), "the sole remaining holder keeps only its own readings at {hour}");
    }
    assert_eq!(projection(55, "ZZB", &mut source).unwrap_err(), crate::common::shared_tag());
}

fn army() -> State {
    let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("part:infantry", "Infantry"), Column::new("part:armour", "Armour")]);
    let n = |v: i64| Cell::Value(Value::known(Fixed::integer(i128::from(v))));
    for (tag, (infantry, armour)) in [("AAA", (10, 2)), ("BBB", (30, 5)), ("CCC#2", (20, 1))] {
        let name = Cell::Text(TextValue::from_option(Some(tag), Reason::new("no name").unwrap()));
        let armour = if tag == "AAA" { Cell::Empty } else { n(armour) };
        t.push(RowKey::from(tag), vec![name, Cell::Paint(Paint::Series(0)), Cell::Empty, n(infantry + 3), n(infantry), armour]).unwrap();
    }
    State::new(t)
}

#[test]
fn the_army_table_is_one_row_per_country_with_its_total_and_parts_sorted_by_the_total() {
    let view = find("army-size", "table").unwrap();
    assert_eq!(view.family, crate::Family::Table);
    let Program::Stamped(crate::Stamped::Table(program)) = view.program else { panic!("the army table is a table program") };
    let battalions = view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("battalions")))]).unwrap();
    let model = program(&battalions, &army(), &crate::Population::default(), &crate::Beside::NONE, 9).unwrap();
    assert_eq!(model.hour(), 9);
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["country", "battalions", "part:infantry", "part:armour"]);
    let (total, armour) = (model.column("battalions").unwrap(), model.column("part:armour").unwrap());
    assert_eq!(model.spec().sort, Some((u16::try_from(total).unwrap(), widget_data::Direction::Descending)), "sorted by the total, and sortable by any column");
    assert!(model.look(total).bars && model.look(armour).bars, "every figure column offers the thin share bar, which the table draws under the sorted column");
    let row = |tag: &str| model.rows().position(&RowKey::from(tag)).unwrap();
    assert_eq!(model.rows().cell(row("BBB"), total).value().and_then(Value::measured), Some(Fixed::integer(33)));
    assert!(model.rows().cell(row("AAA"), armour).value().is_some_and(|v| v.measured().is_none()), "a part the recording lacks is not recorded, never zero");
    assert_eq!(model.len(), 3);
    let only = view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("battalions"))), ("countries".to_owned(), OptionValue::Countries(vec![Arc::from("CCC")]))]).unwrap();
    let model = program(&only, &army(), &crate::Population::default(), &crate::Beside::NONE, 9).unwrap();
    assert_eq!(model.rows().key(0).as_str(), "CCC#2", "a chosen country keeps its holder rows");
    assert_eq!(model.len(), 1);
    let following = |tag: &str| view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("battalions"))), ("top".to_owned(), OptionValue::Count(Some(1))), ("follow".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
    let model = program(&following("CCC"), &army(), &crate::Population::default(), &crate::Beside::NONE, 9).unwrap();
    assert_eq!(model.spec().followed, Some(RowKey::from("CCC#2")), "Always Show follows the row that holds the country, so a Top N keeps it");
    let model = program(&following("ZZZ"), &army(), &crate::Population::default(), &crate::Beside::NONE, 9).unwrap();
    assert_eq!(model.spec().followed, Some(RowKey::from("ZZZ")), "a country with no row follows its not-recorded row");
    let (who, total) = (model.column("country").unwrap(), model.column("battalions").unwrap());
    let pinned = model.rows().position(&RowKey::from("ZZZ")).unwrap();
    let name_of = |model: &Valid<widget_models::table::TableModel>, row: usize| match model.rows().cell(row, who) {
        widget_models::table::TableCell::Who(w) => Some(w.name.clone()),
        _ => None,
    };
    assert!(matches!(name_of(&model, pinned), Some(TextValue::NotRecorded(_))), "with no names read, the row's name is not recorded, never its tag: {:?}", name_of(&model, pinned));
    let named = [crate::Side::Read(labels(&[("AAA#1", Some("Aldenmark"), 1), ("ZZZ#7", Some("Zedland"), 4)]))];
    let beside = crate::Beside::new(view.beside(), &named);
    let model = program(&following("ZZZ"), &army(), &crate::Population::default(), &beside, 9).unwrap();
    let pinned = model.rows().position(&RowKey::from("ZZZ")).unwrap();
    assert_eq!(name_of(&model, pinned).as_ref().and_then(TextValue::text).map(widget_data::Text::as_str), Some("Zedland"), "a followed country with no row in the dataset keeps its recorded name");
    assert!(model.rows().cell(pinned, total).value().is_some_and(|v| matches!(v, Value::NotRecorded(_))), "and its figures are not recorded, never zero");
    let mut bare = army();
    bare.table = Table::new(vec![Column::new("name", "name")]);
    assert!(program(&battalions, &bare, &crate::Population::default(), &crate::Beside::NONE, 9).unwrap_err().to_string().contains("Line battalion counts were not recorded"));
    assert!(program(&view.options(Vec::new()).unwrap(), &army(), &crate::Population::default(), &crate::Beside::NONE, 9).unwrap_err().to_string().contains("Fielded manpower was not recorded"), "the table shows the chosen measure, never battalions in its place");
}

struct Hours {
    chunks: Vec<timeline::Span>,
    hours: Vec<(i32, Vec<u8>)>,
    levels: [Vec<(i32, Vec<u8>)>; dataset::level::LEVELS.len()],
}

impl dataset::chart_read::Source for Hours {
    fn chunks(&self) -> &[timeline::Span] {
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

#[test]
fn a_gone_row_has_no_line_from_that_hour_and_a_missing_one_with_the_absence_text_stays_missing() {
    use dataset::stream::Reading as Stored;
    use widget_models::time_chart::Answer;
    const ABSENT: &str = "no row for this country at this hour";
    let mut out = dataset::stream_out::SeriesOut::new(ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..48)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            match hour {
                0 => {
                    out.set(7, Stored::Value(3));
                    out.set(8, Stored::Value(4));
                }
                20 | 36 => {
                    out.gone(7);
                    out.set(8, Stored::Missing(Arc::from(ABSENT)));
                }
                30 => {
                    out.set(7, Stored::Value(5));
                    out.set(8, Stored::Value(6));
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
            (hour, bytes)
        })
        .collect();
    let chunk = timeline::Span::new(0, 47).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    let mut source = Hours { chunks: vec![chunk], hours, levels };
    let look = crate::series::Look { measure: "made-up count", format: widget_data::Format::default(), decimals: 0, step: true, absent: ABSENT };
    let chart = |source: &mut Hours, last: i32| {
        let read = dataset::chart_read::read(source, None, 0, last, 4).unwrap();
        let gains: Vec<(i32, crate::window::Gain)> = read.gains.iter().map(|g| (0, crate::window::Gain::Series(g.clone()))).collect();
        let edge = read.edge.clone();
        let window = crate::window::Window::new(crate::window::Base::Series(Box::new(read)), 0, last, gains);
        let slice = crate::window::Slice { window, through: last };
        (crate::series::chart(&look, &crate::series::Lines::default(), &slice, last).unwrap(), edge, slice)
    };
    let (read_whole, _, _) = chart(&mut source, 40);
    let (mut stepped, mut edge, slice) = chart(&mut source, 33);
    let appended = edge.append(&mut source, 40);
    assert_eq!(appended.failed, None);
    let gains: Vec<(i32, crate::window::Gain)> = appended.gains.into_iter().map(|g| (0, crate::window::Gain::Series(g))).collect();
    crate::series::step(&look, &crate::series::Lines::default(), &slice, &mut stepped, &gains, 40).unwrap();
    for (how, model) in [("read", &read_whole), ("stepped", &stepped)] {
        let at = |key: &str, hour: i32| model.answer(&RowKey::new(key), hour);
        assert!(matches!(at("7", 33), Some(Answer::At { .. })), "{how}: key 7 has its value at 33: {:?}", at("7", 33));
        for hour in [36, 40] {
            assert!(matches!(at("7", hour), Some(Answer::Absent { .. })), "{how}: a gone row draws no line from hour 36: {:?}", at("7", hour));
            assert!(matches!(at("8", hour), Some(Answer::Listed { value: Value::NotRecorded(_), .. })), "{how}: a present row whose reason reads like the absence text is not recorded, not absent: {:?}", at("8", hour));
        }
    }
}

const NO_ROW: &str = "no row for this country at this hour";

fn series_hours(first: i32, last: i32, mut each: impl FnMut(i32, &mut dataset::stream_out::SeriesOut)) -> Hours {
    let mut out = dataset::stream_out::SeriesOut::new(NO_ROW);
    let hours: Vec<(i32, Vec<u8>)> = (first..=last)
        .map(|hour| {
            out.begin(hour);
            each(hour, &mut out);
            let mut bytes = Vec::new();
            if hour == first {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let chunk = timeline::Span::new(first, last).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    Hours { chunks: vec![chunk], hours, levels }
}

fn tagged(gains: Vec<dataset::chart_read::Gain>, shift: u32) -> Vec<(i32, crate::window::Gain)> {
    gains
        .into_iter()
        .map(|g| {
            let hour = match &g {
                dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                dataset::chart_read::Gain::Closed { bucket } => i32::try_from((bucket + 1) << shift).unwrap(),
            };
            (hour, crate::window::Gain::Series(g))
        })
        .collect()
}

struct Played {
    window: Arc<crate::window::Window>,
    edge: dataset::chart_read::Edge,
    shift: u32,
}

impl Played {
    fn open(source: &mut Hours, first: i32, last: i32, shift: u32) -> Played {
        let mut read = dataset::chart_read::read(source, None, first, last, shift).unwrap();
        let gains = tagged(std::mem::take(&mut read.gains), shift);
        let edge = read.edge.clone();
        let from = i32::try_from(dataset::level::bucket_start(read.first, shift)).unwrap().max(source.chunks[0].first());
        Played { window: crate::window::Window::new(crate::window::Base::Series(Box::new(read)), from, last, gains), edge, shift }
    }

    fn slice(&self, through: i32) -> crate::window::Slice {
        crate::window::Slice { window: Arc::clone(&self.window), through }
    }

    fn extend(&mut self, source: &mut Hours, through: i32) -> Vec<(i32, crate::window::Gain)> {
        let appended = self.edge.append(source, through);
        assert_eq!(appended.failed, None);
        let gains = tagged(appended.gains, self.shift);
        assert!(self.window.extend(through, gains.clone()));
        gains
    }
}

#[test]
fn an_extend_finishes_and_the_window_reads_from_inside_a_gains_closure() {
    let mut source = series_hours(0, 47, |hour, out| {
        out.lit();
        out.set(7, Stored::Value(i64::from(hour)));
    });
    let mut played = Played::open(&mut source, 0, 35, 4);
    let appended = played.edge.append(&mut source, 40);
    assert_eq!(appended.failed, None);
    let gains = tagged(appended.gains, played.shift);
    let window = Arc::clone(&played.window);
    window.gains(None, 35, |held| {
        assert!(
            window.idle(),
            "Window::gains holds the window's lock while its closure runs: a read inside the closure (series::step's values_at) queues behind an extend waiting to write, and that extend waits for the closure"
        );
        let extended = std::thread::scope(|s| s.spawn(|| window.extend(40, gains)).join().unwrap());
        assert!(extended, "an extend on another thread finishes while the closure runs");
        assert_eq!(window.through(), 40);
        assert_eq!(window.values_at(40).and_then(|values| values.get(&7).copied()), Some(40), "a read inside the closure sees the extension");
        assert!(held.last().is_some_and(|(hour, _)| *hour == 35), "the closure keeps the gains it was given: {:?}", held.last().map(|(hour, _)| hour));
    });
    assert_eq!(window.gains(Some(35), 40, |later| later.iter().map(|(hour, _)| *hour).collect::<Vec<_>>()), [36, 37, 38, 39, 40]);
}

fn score_look() -> crate::series::Look {
    crate::series::Look { measure: "Score", format: widget_data::Format::Integer, decimals: 0, step: true, absent: NO_ROW }
}

fn stepped_and_projected(source: &mut Hours, first: i32, from: i32, to: i32, shift: u32) -> (Valid<widget_models::time_chart::TimeChartModel>, Valid<widget_models::time_chart::TimeChartModel>) {
    let look = score_look();
    let mut played = Played::open(source, first, from, shift);
    let mut stepped = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(from), from).unwrap();
    let gains = played.extend(source, to);
    crate::series::step(&look, &crate::series::Lines::default(), &played.slice(to), &mut stepped, &gains, to).unwrap();
    let projected = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(to), to).unwrap();
    (stepped, projected)
}

fn gaps_of(model: &widget_models::time_chart::TimeChartModel) -> Vec<(i32, Option<i32>, String)> {
    model.gap_spans().into_iter().map(|g| (g.first, g.last, g.reason)).collect()
}

fn partly_held(model: &widget_models::time_chart::TimeChartModel, key: &str, hour: i32) -> bool {
    matches!(model.answer(&RowKey::new(key), hour), Some(widget_models::time_chart::Answer::Held { partly: true, .. }))
}

fn score_at(model: &widget_models::time_chart::TimeChartModel, key: &str, hour: i32) -> Option<Option<Fixed>> {
    match model.answer(&RowKey::new(key), hour)? {
        widget_models::time_chart::Answer::At { value, .. } => Some(value.measured()),
        _ => Some(None),
    }
}

fn held_flags(model: &widget_models::time_chart::TimeChartModel, key: &str, hour: i32) -> u8 {
    match model.answer(&RowKey::new(key), hour) {
        Some(widget_models::time_chart::Answer::Held { sum, .. }) => sum.flags,
        other => panic!("{key} at {hour} is not held: {other:?}"),
    }
}

#[test]
fn a_lower_country_id_appearing_during_play_has_the_same_colour_and_order_after_projection() {
    let mut source = series_hours(0, 63, |hour, out| {
        out.lit();
        out.set(20, Stored::Value(5));
        if hour >= 40 {
            out.set(10, Stored::Value(7));
        }
    });
    let (stepped, projected) = stepped_and_projected(&mut source, 0, 35, 45, 4);
    let legend = |m: &widget_models::time_chart::TimeChartModel| m.looks.rows().iter().map(|r| (r.key.as_str().to_owned(), m.paint(&r.key))).collect::<Vec<_>>();
    assert_eq!(legend(&stepped), [("10".to_owned(), Paint::Series(10)), ("20".to_owned(), Paint::Series(0))], "lines are in key order and each colour is its key's");
    assert_eq!(legend(&projected), legend(&stepped), "projecting the same slice gives each country the colour and place stepping gave it");
    assert_eq!(*stepped, *projected, "the stepped model is the projected one");
    assert_eq!(projected.spec().interpolation, widget_models::time_chart::Interpolation::Step, "a lines chart whose look holds its readings as steps draws them as steps");
}

#[test]
fn adding_1500_countries_through_the_chart_view_uses_linear_key_lookups() {
    let mut source = series_hours(0, 47, |hour, out| {
        out.lit();
        out.set(0, Stored::Value(1));
        if hour >= 40 {
            for key in 1..=1_500 {
                out.set(key, Stored::Value(i64::try_from(key).unwrap()));
            }
        }
    });
    let look = score_look();
    let mut played = Played::open(&mut source, 0, 35, 4);
    let mut model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(35), 35).unwrap();
    let gains = played.extend(&mut source, 40);
    crate::series::KEY_PROBES.with(|p| p.set(0));
    crate::series::step(&look, &crate::series::Lines::default(), &played.slice(40), &mut model, &gains, 40).unwrap();
    let probes = crate::series::KEY_PROBES.with(std::cell::Cell::get);
    assert!(probes <= 2 * 1_500, "1,500 new countries in one step cost {probes} key comparisons in the view");
    assert_eq!(model.keys().len(), 1_501);
}

#[test]
fn a_change_of_darkness_reason_survives_projection_and_stepping() {
    use dataset::stream::Dark;
    let mut source = series_hours(0, 111, |hour, out| match hour {
        40..=42 | 80..=95 => out.dark(Dark::Blind(Arc::from("the score input was not read"))),
        43..=49 | 64..=79 => out.dark(Dark::Gap(Arc::from("the recorder was not attached"))),
        _ => {
            out.lit();
            out.set(7, Stored::Value(3));
        }
    });
    let (stepped, projected) = stepped_and_projected(&mut source, 0, 41, 55, 4);
    let want = vec![(40, Some(42), "the score input was not read".to_owned()), (43, Some(49), "the recorder was not attached".to_owned())];
    assert_eq!(gaps_of(&stepped), want, "stepping keeps the second reason from its first hour");
    assert_eq!(gaps_of(&projected), want, "projecting keeps the second reason from its first hour");
    assert!(*stepped == *projected);
    let look = score_look();
    let played = Played::open(&mut source, 0, 100, 4);
    let held = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(100), 100).unwrap();
    let dark: Vec<_> = gaps_of(&held).into_iter().filter(|g| g.0 >= 64).collect();
    assert_eq!(dark, [(64, Some(79), "the recorder was not attached".to_owned()), (80, Some(95), "the score input was not read".to_owned())], "closed wholly dark buckets with different reasons stay two bands");
}

#[test]
fn a_mixed_bucket_ending_dark_can_resume_at_the_first_edge_hour() {
    let mut source = series_hours(0, 47, |hour, out| {
        if (28..=31).contains(&hour) {
            out.dark(dataset::stream::Dark::Gap(Arc::from("the recorder was not attached")));
        } else {
            out.lit();
            out.set(7, Stored::Value(if hour < 32 { 3 } else { 9 }));
        }
    });
    let look = score_look();
    let played = Played::open(&mut source, 0, 32, 4);
    let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(32), 32).unwrap();
    assert_eq!(gaps_of(&model), [], "no hour the chart holds singly is dark, and the partly dark bucket is a summary");
    assert_eq!(score_at(&model, "7", 32), Some(Some(Fixed::integer(9))), "the score at 32 is shown");
    assert!(partly_held(&model, "7", 20), "the bucket 16..31 is partly not recorded");
    let (stepped, projected) = stepped_and_projected(&mut source, 0, 32, 40, 4);
    assert!(*stepped == *projected);
}

#[test]
fn a_partly_blind_score_bucket_reports_unknown_coverage_for_a_present_country() {
    let mut source = series_hours(0, 47, |hour, out| {
        if (20..=22).contains(&hour) {
            out.dark(dataset::stream::Dark::Blind(Arc::from("the score input was not read")));
        } else {
            out.lit();
            out.set(7, Stored::Value(3));
        }
    });
    let look = score_look();
    let played = Played::open(&mut source, 0, 40, 4);
    let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(40), 40).unwrap();
    assert!(partly_held(&model, "7", 21), "the blind hours are not recorded for the country: {:?}", model.answer(&RowKey::new("7"), 21));
    assert_ne!(held_flags(&model, "7", 16) & flag::VALUE, 0, "and its score is held");
}

#[test]
fn a_country_absent_for_a_whole_bucket_keeps_that_absence_when_drawn_coarser() {
    let mut source = series_hours(0, 47, |hour, out| {
        out.lit();
        out.set(8, Stored::Value(2));
        if hour >= 16 {
            out.set(7, Stored::Value(3));
        }
    });
    let look = score_look();
    let played = Played::open(&mut source, 0, 40, 4);
    let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(40), 40).unwrap();
    let flags = held_flags(&model, "7", 0);
    assert_ne!(flags & flag::ABSENT, 0, "the country is recorded absent in 0..15: {flags:#b}");
    let coarser = model.trace(&RowKey::new("7")).unwrap().bucket(5, 0);
    assert!(!coarser.whole() && coarser.is_absent() && coarser.breaks_before(), "drawn as one 32-hour bucket it starts with its absence: {coarser:?}");
}

#[test]
fn gaps_ending_before_a_trailing_timeline_do_not_reappear_at_its_start() {
    use dataset::stream::Dark;
    let mut out = dataset::stream_out::HistoryOut::new();
    let mut decoder = dataset::stream::Decoder::default();
    let dark = |hour: i32| matches!(hour, 10..=11 | 20..=21 | 95..=104);
    let gains: Vec<(i32, crate::window::Gain)> = (0..=120)
        .map(|hour| {
            out.begin(hour);
            if dark(hour) {
                out.dark(Dark::Gap(Arc::from("the recorder was not attached")));
            } else {
                out.lit();
                out.present(1, 1, 0, false);
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, crate::window::Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
        })
        .collect();
    let window = crate::window::Window::new(crate::window::Base::History { from: 0 }, 100, 120, gains);
    let look = crate::history::Look::of(&dataset::countries::COUNTRIES, &dataset::countries::COUNTRIES, |run| run.key);
    let model = crate::history::timeline(&look, &crate::Beside::NONE, &crate::window::Slice { window, through: 120 }, 120).unwrap();
    let gaps: Vec<(i32, Option<i32>)> = model.spec.0.gaps.iter().map(|g| (g.first, g.last)).collect();
    assert_eq!(gaps, [(100, Some(104))], "only the gap reaching into the window is drawn, from the window's first hour");
}

#[test]
fn recovery_at_the_open_bucket_boundary_projects_a_valid_score_chart() {
    let mut source = series_hours(0, 31, |hour, out| {
        if (8..=15).contains(&hour) {
            out.dark(dataset::stream::Dark::Blind(Arc::from("the score input was not read")));
        } else {
            out.lit();
            out.set(7, Stored::Value(3));
        }
    });
    let look = score_look();
    let played = Played::open(&mut source, 0, 16, 4);
    let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(16), 16).unwrap();
    assert_eq!(score_at(&model, "7", 16), Some(Some(Fixed::integer(3))), "the recovered score at 16 is shown");
    assert!(partly_held(&model, "7", 9), "the bucket 0..15 keeps its uncertainty");
    assert_eq!(gaps_of(&model), []);
}

#[test]
fn a_wholly_dark_bucket_whose_reason_changes_inside_names_no_single_reason() {
    use dataset::stream::Dark;
    let mut source = series_hours(0, 63, |hour, out| match hour {
        16..=19 => out.dark(Dark::Gap(Arc::from("the recorder was not attached"))),
        20..=31 => out.dark(Dark::Blind(Arc::from("the score input was not read"))),
        _ => {
            out.lit();
            out.set(7, Stored::Value(3));
        }
    });
    let look = score_look();
    let played = Played::open(&mut source, 0, 40, 4);
    let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(40), 40).unwrap();
    assert_eq!(gaps_of(&model), [(16, Some(31), crate::series::VARIES.to_owned())], "the bucket's first reason is not given to the hours after its change");
}

#[test]
fn the_dashboard_projects_the_first_score_at_the_minimum_representable_hour() {
    let first = i32::MIN;
    let mut source = series_hours(first, first + 47, |_, out| {
        out.lit();
        out.set(7, Stored::Value(3));
    });
    let look = score_look();
    for shift in [0, 4] {
        let played = Played::open(&mut source, first, first, shift);
        let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(first), first).unwrap();
        assert_eq!(score_at(&model, "7", first), Some(Some(Fixed::integer(3))), "shift {shift}: the score at the first representable hour is shown");
        assert_eq!(model.change_hour(&RowKey::new("7"), first, true), None, "shift {shift}: it reaches the chart once");
    }
    let mut out = dataset::stream_out::HistoryOut::new();
    out.begin(first);
    out.lit();
    out.present(1, 1, 0, false);
    let mut bytes = Vec::new();
    out.take(&mut Vec::new());
    out.seed(&mut bytes);
    let records = dataset::stream::Decoder::default().hour(first, &bytes).unwrap();
    let window = crate::window::Window::new(crate::window::Base::History { from: first }, first, first, vec![(first, crate::window::Gain::History { hour: first, records })]);
    let look = crate::history::Look::of(&dataset::countries::COUNTRIES, &dataset::countries::COUNTRIES, |run| run.key);
    let model = crate::history::timeline(&look, &crate::Beside::NONE, &crate::window::Slice { window, through: first }, first).unwrap();
    assert_eq!(model.runs.len(), 1, "the subject seen at the first representable hour is drawn");
}

#[test]
fn an_unaligned_branch_start_never_exposes_a_score_before_the_first_recorded_hour() {
    let mut source = series_hours(101, 159, |hour, out| {
        if hour < 112 {
            out.dark(dataset::stream::Dark::Gap(Arc::from("the recorder was not attached")));
        } else {
            out.lit();
            out.set(7, Stored::Value(3));
        }
    });
    let look = score_look();
    let played = Played::open(&mut source, 101, 140, 4);
    let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(140), 140).unwrap();
    assert_eq!(model.origin(), 96, "the held buckets keep their stored alignment");
    assert_eq!(model.first(), 101, "the chart starts at the branch's first hour");
    assert_eq!(gaps_of(&model), [(101, Some(111), "the recorder was not attached".to_owned())], "a wholly dark first bucket is banded from the first recorded hour");
}

#[test]
fn the_score_view_hands_the_chart_its_stored_extremes() {
    let mut source = series_hours(0, 47, |hour, out| {
        out.lit();
        out.set(7, Stored::Value(if hour % 2 == 0 { 102_400_001 } else { 10_000 }));
    });
    let look = crate::series::Look { decimals: 5, ..score_look() };
    let played = Played::open(&mut source, 0, 40, 4);
    let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(40), 40).unwrap();
    let want = (Fixed::new(10_000, 5).unwrap(), Fixed::new(102_400_001, 5).unwrap());
    let exact = match model.answer(&RowKey::new("7"), 0) {
        Some(widget_models::time_chart::Answer::Held { exact, .. }) => exact,
        other => panic!("hour 0 is held: {other:?}"),
    };
    assert_eq!(exact, Some(want), "a held bucket carries the stored integers at the column's scale");
}

#[test]
fn a_dark_hour_reads_not_known_for_every_line_in_projection_and_stepping() {
    use dataset::stream::Dark;
    let mut source = series_hours(0, 63, |hour, out| match hour {
        16..=31 => out.dark(Dark::Gap(Arc::from("the recorder was not attached"))),
        34..=35 => out.dark(Dark::Blind(Arc::from("the score input was not read"))),
        _ => {
            out.lit();
            out.set(7, Stored::Value(3));
            if hour >= 40 {
                out.set(9, Stored::Value(4));
            }
        }
    });
    let unknown = |m: &widget_models::time_chart::TimeChartModel, key: &str, hour: i32| is_unknown(m.answer(&RowKey::new(key), hour));
    for shift in [0, 4] {
        let (stepped, projected) = stepped_and_projected(&mut source, 0, 33, 45, shift);
        assert_eq!(*stepped, *projected, "shift {shift}");
        for (how, m) in [("stepped", &stepped), ("projected", &projected)] {
            for (key, hour) in [("7", 20), ("7", 34), ("9", 20), ("9", 35)] {
                assert!(unknown(m, key, hour), "shift {shift}, {how}: country {key} is not known at dark hour {hour}: {:?}", m.answer(&RowKey::new(key), hour));
            }
            assert!(!unknown(m, "9", 38), "shift {shift}, {how}: a lit hour before its first score is not called unknown");
            assert_eq!(score_at(m, "7", 37), Some(Some(Fixed::integer(3))), "shift {shift}, {how}: lit again it reads its score");
        }
    }
}

#[test]
fn a_varied_dark_bucket_names_no_single_reason_at_every_level_and_when_combined() {
    use dataset::stream::Dark;
    let gap = || Dark::Gap(Arc::from("the recorder was not attached"));
    let blind = || Dark::Blind(Arc::from("the score input was not read"));
    let mut source = series_hours(0, 639, |hour, out| match hour {
        32..=35 | 44..=63 | 256..=299 | 400..=511 => out.dark(gap()),
        36..=43 | 300..=399 => out.dark(blind()),
        _ => {
            out.lit();
            out.set(7, Stored::Value(3));
        }
    });
    let look = score_look();
    let varies = crate::series::VARIES.to_owned();
    let gap_text = "the recorder was not attached".to_owned();
    for (shift, last, want) in [
        (4, 100, vec![(32, Some(47), varies.clone()), (48, Some(63), gap_text)]),
        (5, 100, vec![(32, Some(63), varies.clone())]),
        (8, 600, vec![(256, Some(511), varies)]),
    ] {
        let played = Played::open(&mut source, 0, last, shift);
        let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(last), last).unwrap();
        let bands: Vec<_> = gaps_of(&model).into_iter().filter(|g| shift != 8 || g.0 >= 256).collect();
        assert_eq!(bands, want, "shift {shift}");
    }
}

#[test]
fn a_gap_then_a_blindness_with_the_same_text_are_two_bands() {
    use dataset::stream::Dark;
    use widget_models::time_chart::Darkness;
    const WHY: &str = "the score input was unavailable";
    let mut source = series_hours(0, 111, |hour, out| match hour {
        40..=42 | 64..=79 => out.dark(Dark::Gap(Arc::from(WHY))),
        43..=49 | 80..=95 => out.dark(Dark::Blind(Arc::from(WHY))),
        _ => {
            out.lit();
            out.set(7, Stored::Value(3));
        }
    });
    let kinds = |model: &widget_models::time_chart::TimeChartModel| model.gap_spans().into_iter().map(|g| (g.first, g.last, g.kind)).collect::<Vec<_>>();
    for shift in [0, 4] {
        let (stepped, projected) = stepped_and_projected(&mut source, 0, 41, 55, shift);
        let want = vec![(40, Some(42), Darkness::Gap), (43, Some(49), Darkness::Blind)];
        assert_eq!(kinds(&stepped), want, "shift {shift}: stepping keeps a gap and a blindness with one text apart");
        assert_eq!(kinds(&projected), want, "shift {shift}: and so does projecting");
        assert!(gaps_of(&projected).iter().all(|g| g.2 == WHY), "shift {shift}: both bands keep their text");
    }
    let look = score_look();
    let played = Played::open(&mut source, 0, 100, 4);
    let held = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(100), 100).unwrap();
    let dark: Vec<_> = kinds(&held).into_iter().filter(|g| g.0 >= 64).collect();
    assert_eq!(dark, [(64, Some(79), Darkness::Gap), (80, Some(95), Darkness::Blind)], "closed wholly dark buckets with one text and two kinds stay two bands");
    assert_eq!(held.gap_at(85).map(|(_, _, kind, _)| kind), Some(Darkness::Blind), "the model says which kind explains an hour");
}

fn is_absent(v: Option<widget_models::time_chart::Answer>) -> bool {
    matches!(v, Some(widget_models::time_chart::Answer::Absent { .. }))
}

fn is_unknown(v: Option<widget_models::time_chart::Answer>) -> bool {
    matches!(v, Some(widget_models::time_chart::Answer::Dark { .. }))
}

#[test]
fn a_country_gone_before_darkness_is_absent_again_at_the_first_lit_hour() {
    use dataset::stream::Dark;
    let mut source = series_hours(0, 31, |hour, out| {
        if (10..=11).contains(&hour) {
            out.dark(Dark::Gap(Arc::from("the recorder was not attached")));
            return;
        }
        out.lit();
        out.set(5, Stored::Value(2));
        if hour < 8 {
            out.set(7, Stored::Value(3));
        } else {
            out.gone(7);
        }
    });
    let (stepped, projected) = stepped_and_projected(&mut source, 0, 9, 14, 0);
    for (how, m) in [("stepped", &stepped), ("projected", &projected)] {
        let key = RowKey::new("7");
        assert!(is_unknown(m.answer(&key, 10)) && is_unknown(m.answer(&key, 11)), "{how}: the dark hours are not known");
        assert!(is_absent(m.answer(&key, 12)), "{how}: lit again with a listing that omits it, country 7 is absent: {:?}", m.answer(&key, 12));
        assert!(is_absent(m.answer(&key, 14)), "{how}: and stays absent: {:?}", m.answer(&key, 14));
    }
}

#[test]
fn a_country_first_seen_in_the_edge_preserves_absence_and_blindness_in_earlier_buckets() {
    use dataset::stream::Dark;
    let mut source = series_hours(0, 63, |hour, out| {
        if (20..=22).contains(&hour) {
            out.dark(Dark::Blind(Arc::from("the score input was not read")));
            return;
        }
        out.lit();
        out.set(7, Stored::Value(3));
        if hour >= 40 {
            out.set(9, Stored::Value(4));
        }
    });
    let (stepped, projected) = stepped_and_projected(&mut source, 0, 35, 45, 4);
    for (how, m) in [("stepped", &stepped), ("projected", &projected)] {
        let key = RowKey::new("9");
        assert!(is_absent(m.answer(&key, 5)), "{how}: country 9 is absent where the recording listed the countries without it: {:?}", m.answer(&key, 5));
        assert!(partly_held(m, "9", 25), "{how}: in the partly blind bucket it is absent where recorded and not recorded at some hours: {:?}", m.answer(&key, 25));
    }
}

#[test]
fn reopening_after_two_first_appearances_in_one_bucket_preserves_country_colours() {
    let mut source = series_hours(0, 2_200, |hour, out| {
        out.lit();
        out.set(1, Stored::Value(1));
        if hour >= 2_082 {
            out.set(20, Stored::Value(5));
        }
        if hour >= 2_087 {
            out.set(10, Stored::Value(7));
        }
    });
    let look = score_look();
    let mut played = Played::open(&mut source, 0, 2_080, 4);
    let mut stepped = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(2_080), 2_080).unwrap();
    let gains = played.extend(&mut source, 2_100);
    crate::series::step(&look, &crate::series::Lines::default(), &played.slice(2_100), &mut stepped, &gains, 2_100).unwrap();
    let reopened = Played::open(&mut source, 0, 2_100, 4);
    let fresh = crate::series::chart(&look, &crate::series::Lines::default(), &reopened.slice(2_100), 2_100).unwrap();
    let legend = |m: &widget_models::time_chart::TimeChartModel| m.looks.rows().iter().map(|r| (r.key.as_str().to_owned(), m.paint(&r.key))).collect::<Vec<_>>();
    assert_eq!(legend(&fresh), legend(&stepped), "a fresh read of the same hour gives each country the colour and place playback gave it");
    let lines = |m: &widget_models::time_chart::TimeChartModel| m.keys().map(|k| k.as_str().to_owned()).collect::<Vec<_>>();
    assert_eq!(lines(&stepped), ["1", "10", "20"], "two new keys above the old maximum take key order in the lines that layout, the hour tooltip and the keyboard follow");
    assert_eq!(lines(&fresh), lines(&stepped), "and a fresh read has the same order");
}

#[test]
fn a_history_resumed_inside_a_blindness_draws_one_band_of_its_kind() {
    use dataset::stream::Dark;
    let mut out = dataset::stream_out::HistoryOut::new();
    let mut decoder = dataset::stream::Decoder::default();
    let gains: Vec<(i32, crate::window::Gain)> = (0..=300)
        .map(|hour| {
            out.begin(hour);
            if (240..=270).contains(&hour) {
                out.dark(Dark::Blind(Arc::from("the subjects table was not read")));
            } else {
                out.lit();
                out.present(1, 1, 0, false);
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, crate::window::Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
        })
        .collect();
    let window = crate::window::Window::new(crate::window::Base::History { from: 0 }, 0, 300, gains.clone());
    let look = crate::history::Look::of(&dataset::countries::COUNTRIES, &dataset::countries::COUNTRIES, |run| run.key);
    let mut model = crate::history::timeline(&look, &crate::Beside::NONE, &crate::window::Slice { window: std::sync::Arc::clone(&window), through: 250 }, 250).unwrap();
    crate::history::step(&look, &crate::Beside::NONE, &mut model, &gains, 290).unwrap();
    let projected = crate::history::timeline(&look, &crate::Beside::NONE, &crate::window::Slice { window, through: 290 }, 290).unwrap();
    for (how, m) in [("stepped", &model), ("projected", &projected)] {
        let gaps: Vec<(i32, Option<i32>)> = m.spec.0.gaps.iter().map(|g| (g.first, g.last)).collect();
        assert_eq!(gaps, [(240, Some(270))], "{how}: a blindness crossing the seed at 256 is one band");
        assert!(m.spec.0.gaps.iter().all(|g| g.kind == widget_data::model::Darkness::Blind), "{how}: of its kind: {:?}", m.spec.0.gaps);
    }
}

fn slots_of(model: &widget_models::time_chart::TimeChartModel) -> Vec<(String, Paint)> {
    model.looks.rows().iter().map(|r| (r.key.as_str().to_owned(), model.paint(&r.key))).collect()
}

#[test]
fn a_lines_colour_is_its_keys_own_slot_and_a_step_gives_what_a_projection_gives() {
    let keys: [u64; 10] = [3, 23, 43, 7, 27, 100, 120, 5, 65, 85];
    let mut source = series_hours(0, 63, |_, out| {
        out.lit();
        for key in keys {
            out.set(key, Stored::Value(1));
        }
    });
    let look = score_look();
    let played = Played::open(&mut source, 0, 40, 4);
    let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(40), 40).unwrap();
    for (key, paint) in slots_of(&model) {
        assert_eq!(paint, widget_data::series::slot_of(key.parse().unwrap()), "line {key} carries its key's own slot; the chart deals any two alike apart");
    }
    let many: Vec<u64> = (0..25).map(|i| 1_000 + 7 * i).collect();
    let mut source = series_hours(0, 63, |hour, out| {
        out.lit();
        for (i, &key) in many.iter().enumerate() {
            if i < 12 || hour >= 40 {
                out.set(key, Stored::Value(1));
            }
        }
    });
    let (stepped, projected) = stepped_and_projected(&mut source, 0, 35, 45, 4);
    assert_eq!(slots_of(&stepped), slots_of(&projected), "a step gives each series the colour a projection gives");
}

#[test]
fn a_run_held_before_the_window_stepped_across_a_seed_is_one_run() {
    let mut out = dataset::stream_out::HistoryOut::new();
    let mut decoder = dataset::stream::Decoder::default();
    let gains: Vec<(i32, crate::window::Gain)> = (0..=300)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            out.present(1, 1, -500, false);
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, crate::window::Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
        })
        .collect();
    let window = crate::window::Window::new(crate::window::Base::History { from: 0 }, 100, 300, gains.clone());
    let look = crate::history::Look::of(&dataset::countries::COUNTRIES, &dataset::countries::COUNTRIES, |run| run.key);
    let mut stepped = crate::history::timeline(&look, &crate::Beside::NONE, &crate::window::Slice { window: Arc::clone(&window), through: 250 }, 250).unwrap();
    crate::history::step(&look, &crate::Beside::NONE, &mut stepped, &gains, 290).unwrap();
    let projected = crate::history::timeline(&look, &crate::Beside::NONE, &crate::window::Slice { window, through: 290 }, 290).unwrap();
    for (how, m) in [("stepped", &stepped), ("projected", &projected)] {
        assert_eq!(m.runs.len(), 1, "{how}: the run held before the window is one run across the seed at 256");
    }
    assert_eq!(*stepped, *projected);
}

#[test]
fn relighting_without_a_country_dates_its_absence_to_the_first_lit_listing() {
    use dataset::stream::Dark;
    use widget_models::time_chart::Answer;
    let mut source = series_hours(0, 31, |hour, out| {
        if (10..=11).contains(&hour) {
            out.dark(Dark::Blind(Arc::from("the score input was not read")));
            return;
        }
        out.lit();
        out.set(5, Stored::Value(2));
        if hour < 10 {
            out.set(7, Stored::Value(3));
        }
    });
    let key = RowKey::new("7");
    for shift in [0, 4] {
        let (stepped, projected) = stepped_and_projected(&mut source, 0, 9, 14, shift);
        for (how, m) in [("stepped", &stepped), ("projected", &projected)] {
            assert!(matches!(m.answer(&key, 12), Some(Answer::Absent { onset: (12, 12), .. })), "shift {shift}, {how}: absent since the listing at 12 that omits it: {:?}", m.answer(&key, 12));
            assert_eq!(m.answer(&key, m.hour()), m.answer(&key, 12), "shift {shift}, {how}: the legend's last reading is the same fact with the same date");
            assert!(matches!(m.answer(&key, 10), Some(Answer::Dark { .. })), "shift {shift}, {how}: the blind hours are dark");
        }
    }
}

struct Counting;

thread_local! {
    static ALLOCATED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn counted(bytes: usize) {
    let _ = ALLOCATED.try_with(|a| a.set(a.get() + bytes as u64));
}

// SAFETY: every call is forwarded unchanged to the system allocator; the only addition is a byte count kept in a thread-local cell with no destructor.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        counted(layout.size());
        // SAFETY: the caller upholds `alloc`'s contract, which is passed on as it is.
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: `ptr` came from this allocator, which is the system allocator, with this layout.
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
        counted(size);
        // SAFETY: the caller upholds `realloc`'s contract, which is passed on as it is.
        unsafe { std::alloc::System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocated_by(f: impl FnOnce()) -> u64 {
    let before = ALLOCATED.with(std::cell::Cell::get);
    f();
    ALLOCATED.with(std::cell::Cell::get) - before
}

fn dark_then_lit(bands: i32) -> i32 {
    6 * bands + 10
}

fn chart_step_costs(bands: i32) -> (u64, u64) {
    use dataset::stream::Dark;
    let open = dark_then_lit(bands);
    let mut source = series_hours(0, open + 4, |hour, out| {
        if (hour < 6 * bands && hour % 6 < 2) || (open - 1..=open).contains(&hour) {
            out.dark(Dark::Blind(Arc::from("the score input was not read")));
            return;
        }
        out.lit();
        out.set(7, Stored::Value(i64::from(hour % 3)));
    });
    let look = score_look();
    let mut played = Played::open(&mut source, 0, open, 0);
    let mut model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(open), open).unwrap();
    let lines = crate::series::Lines::default();
    let closing = played.extend(&mut source, open + 1);
    let at = played.slice(open + 1);
    let closes = allocated_by(|| crate::series::step(&look, &lines, &at, &mut model, &closing, open + 1).unwrap());
    let lit = played.extend(&mut source, open + 2);
    let at = played.slice(open + 2);
    let plain = allocated_by(|| crate::series::step(&look, &lines, &at, &mut model, &lit, open + 2).unwrap());
    assert_eq!(model.gap_spans().len(), usize::try_from(bands).unwrap() + 1, "the chart holds every band");
    (closes, plain)
}

fn timeline_step_costs(bands: i32) -> (u64, u64) {
    use dataset::stream::Dark;
    let open = dark_then_lit(bands);
    let mut out = dataset::stream_out::HistoryOut::new();
    let mut decoder = dataset::stream::Decoder::default();
    let gains: Vec<(i32, crate::window::Gain)> = (0..=open + 4)
        .map(|hour| {
            out.begin(hour);
            if (hour < 6 * bands && hour % 6 < 2) || (open - 1..=open).contains(&hour) {
                out.dark(Dark::Blind(Arc::from("the subjects table was not read")));
            } else {
                out.lit();
                out.present(1, 1, 0, false);
                if hour > open {
                    out.present(2, 2, 0, false);
                }
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, crate::window::Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
        })
        .collect();
    let window = crate::window::Window::new(crate::window::Base::History { from: 0 }, 0, open + 4, gains.clone());
    let look = crate::history::Look::of(&dataset::countries::COUNTRIES, &dataset::countries::COUNTRIES, |run| run.key);
    let mut model = crate::history::timeline(&look, &crate::Beside::NONE, &crate::window::Slice { window, through: open }, open).unwrap();
    let closes = allocated_by(|| crate::history::step(&look, &crate::Beside::NONE, &mut model, &gains, open + 1).unwrap());
    let plain = allocated_by(|| crate::history::step(&look, &crate::Beside::NONE, &mut model, &gains, open + 2).unwrap());
    assert_eq!(model.spec.0.gaps.len(), usize::try_from(bands).unwrap() + 1, "the timeline holds every band");
    assert_eq!(model.lanes.len(), 2, "the closing step introduced a lane");
    (closes, plain)
}

#[test]
fn production_steps_after_a_hundred_closed_bands_visit_only_the_changed_tail() {
    const SLACK: u64 = 512;
    let (few, many) = (chart_step_costs(1), chart_step_costs(100));
    assert!(many.0 <= few.0 + SLACK, "a chart step closing a gap costs {} bytes after 100 bands against {} after one", many.0, few.0);
    assert!(many.1 <= few.1 + SLACK, "a lit chart step costs {} bytes after 100 bands against {} after one", many.1, few.1);
    let (few, many) = (timeline_step_costs(1), timeline_step_costs(100));
    assert!(many.0 <= few.0 + SLACK, "a timeline step closing a gap and introducing a lane costs {} bytes after 100 bands against {} after one", many.0, few.0);
    assert!(many.1 <= few.1 + SLACK, "an unchanged timeline step costs {} bytes after 100 bands against {} after one", many.1, few.1);
}

#[test]
fn a_timeline_from_a_seed_draws_the_lanes_and_runs_of_one_read_from_earlier() {
    let mut out = dataset::stream_out::HistoryOut::new();
    let mut decoder = dataset::stream::Decoder::default();
    let mut seed = Vec::new();
    let gains: Vec<(i32, crate::window::Gain)> = (254..=257)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            match hour {
                254 => out.present(9, 2, 0, true),
                255 => out.present(2, 1, 0, true),
                257 => {
                    out.absent(9);
                    out.present(5, 0, 0, true);
                }
                _ => {}
            }
            let mut bytes = Vec::new();
            out.take(&mut bytes);
            if hour == 256 {
                let mut seeding = out.clone();
                seeding.seed(&mut seed);
            }
            (hour, crate::window::Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
        })
        .collect();
    let mut cold = vec![(256, crate::window::Gain::History { hour: 256, records: dataset::stream::Decoder::default().hour(256, &seed).unwrap() })];
    cold.extend(gains[3..].iter().cloned());
    let look = crate::history::Look::of(&dataset::countries::COUNTRIES, &dataset::countries::COUNTRIES, |run| run.key);
    let drawn = |gains: Vec<(i32, crate::window::Gain)>| {
        let window = crate::window::Window::new(crate::window::Base::History { from: 256 }, 256, 257, gains);
        let model = crate::history::timeline(&look, &crate::Beside::NONE, &crate::window::Slice { window, through: 257 }, 257).unwrap();
        let lanes: Vec<String> = model.lanes.rows().iter().map(|row| row.key.as_str().to_owned()).collect();
        let runs: Vec<widget_data::model::Row> = model.runs.rows().cloned().collect();
        (lanes, runs)
    };
    let window = crate::window::Window::new(crate::window::Base::History { from: 256 }, 256, 257, gains.clone());
    let mut stepped = crate::history::timeline(&look, &crate::Beside::NONE, &crate::window::Slice { window, through: 256 }, 256).unwrap();
    crate::history::step(&look, &crate::Beside::NONE, &mut stepped, &gains, 257).unwrap();
    let (lanes, runs) = drawn(gains);
    assert_eq!(lanes, ["lane0", "lane1", "lane2"], "lanes in key order");
    assert_eq!(drawn(cold), (lanes.clone(), runs.clone()), "a timeline from 256 read from the seed at 256 draws what one read from 254 draws");
    let stepped = (stepped.lanes.rows().iter().map(|row| row.key.as_str().to_owned()).collect::<Vec<_>>(), stepped.runs.rows().cloned().collect::<Vec<_>>());
    assert_eq!(stepped, (lanes, runs), "and a timeline stepped from 256 draws the same, its new lane in key order");
}

#[test]
fn absence_at_the_hourly_edge_cannot_predate_a_value_in_the_closed_bucket() {
    use widget_models::time_chart::Answer;
    let mut source = series_hours(0, 20, |hour, out| {
        out.lit();
        out.set(5, Stored::Value(1));
        if hour < 12 {
            out.set(7, Stored::Value(3));
        } else {
            out.gone(7);
        }
    });
    let look = score_look();
    let played = Played::open(&mut source, 0, 16, 4);
    let model = crate::series::chart(&look, &crate::series::Lines::default(), &played.slice(16), 16).unwrap();
    let answer = model.answer(&RowKey::new("7"), 16);
    assert!(matches!(answer, Some(Answer::Absent { onset: (a, z), .. }) if a > 0 && a <= 12 && z >= 12), "country 7 had a score at 0 to 11, so its absence is never dated before them: {answer:?}");
}

mod oracle;

fn labels(rows: &[(&str, Option<&str>, u8)]) -> Arc<State> {
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (key, name, paint) in rows {
        let tag = key.split_once('#').map_or(*key, |(tag, _)| tag);
        let name = match name {
            Some(name) => TextValue::from_option(Some(*name), Reason::new("no name").unwrap()),
            None => TextValue::Partial { text: widget_data::Text::new(tag).unwrap(), reason: Reason::new("The recording holds no identity for this country").unwrap(), bound: widget_data::Bound::Partial },
        };
        let art = Cell::Art(widget_data::Art::new(format!("flag-chain/1/{tag}"), tag));
        t.push(RowKey::from(*key), vec![Cell::Text(name), Cell::Paint(Paint::Series(*paint)), art, Cell::Text(TextValue::from_option(Some(tag), Reason::new("no tag").unwrap()))]).unwrap();
    }
    Arc::new(State::new(t))
}

fn lines_with(side: crate::Side, given: Vec<(String, OptionValue)>) -> crate::series::Lines {
    let options = crate::Options::of(crate::series::OPTIONS, given).unwrap();
    let reads = [crate::series::HOLDERS];
    let sides = [side];
    crate::series::Lines::of(&options, &crate::Beside::new(&reads, &sides))
}

fn countries_lines(side: crate::Side, given: Vec<(String, OptionValue)>) -> crate::series::Lines {
    let options = crate::Options::of(crate::series::OPTIONS, given).unwrap();
    let reads = [crate::series::LABELS];
    let sides = [side];
    crate::series::Lines::of(&options, &crate::Beside::new(&reads, &sides))
}

fn unnamed_holder(rows: &[(&str, u32, i32, Option<i32>)]) -> Arc<State> {
    let state = holders_state(&rows.iter().map(|&(tag, slot, first, last)| (tag, slot, first, last, tag, 0)).collect::<Vec<_>>());
    let mut state = (*state).clone();
    let name = state.table.column(dataset::NAME.key).unwrap();
    let paint = state.table.column(dataset::PAINT.key).unwrap();
    let mut table = Table::new(state.table.columns().to_vec());
    for row in state.table.rows() {
        let mut cells = row.cells.clone();
        let tag = row.key.as_str().split('#').next().unwrap().to_owned();
        cells[name] = Cell::Text(TextValue::Partial { text: widget_data::Text::new(tag.as_str()).unwrap(), reason: Reason::new("The recording holds no identity for this country").unwrap(), bound: widget_data::Bound::Partial });
        cells[paint] = Cell::Paint(Paint::Series(6));
        table.push(row.key.clone(), cells).unwrap();
    }
    state.table = table;
    Arc::new(state)
}

fn three_countries() -> Hours {
    series_hours(0, 30, |hour, out| {
        out.lit();
        out.set(3, Stored::Value(if hour < 20 { 30 } else { 5 }));
        out.set(5, Stored::Value(20));
        out.set(9, Stored::Value(if hour < 20 { 10 } else { 40 }));
    })
}

fn names(model: &widget_models::time_chart::TimeChartModel) -> Vec<(String, Option<String>)> {
    model.looks.rows().iter().map(|r| (r.key.as_str().to_owned(), model.name(&r.key).and_then(TextValue::text).map(|t| t.as_str().to_owned()))).collect()
}

#[test]
fn a_slot_no_single_country_held_is_one_unattributed_line_or_none_and_never_takes_a_top_place() {
    use crate::series::{HOLDERS, label_every_row, label_state, part_key, state};
    use dataset::level::Held;

    let mut source = series_hours(0, 30, |_, out| {
        out.lit();
        out.set(3, Stored::Value(30));
        out.set(5, Stored::Value(0));
        out.set(9, Stored::Value(50));
    });
    let played = Played::open(&mut source, 0, 10, 0);
    let held = holders_state(&[("AAA", 3, 0, None, "Alpha", 4), ("CCC", 9, 0, None, "Gamma", 2), ("DDD", 9, 0, None, "Delta", 3), ("EEE", 5, 0, None, "Epsilon", 1), ("FFF", 5, 0, None, "Phi", 5)]);
    let unattributed = ("unattributed".to_owned(), Some("Not attributed to a country".to_owned()));
    for top in [None, Some(1)] {
        let lines = lines_with(crate::Side::Read(Arc::clone(&held)), vec![("top".to_owned(), OptionValue::Count(top))]);
        let model = crate::series::chart(&score_look(), &lines, &played.slice(10), 10).unwrap();
        assert_eq!(
            names(&model),
            [("AAA".to_owned(), Some("Alpha".to_owned())), unattributed.clone()],
            "two countries holding slot 9 draw one unattributed line outside the top {top:?}; slot 5, held by two countries but all zero, draws nothing"
        );
        assert!(matches!(model.name(&RowKey::from("unattributed")), Some(TextValue::Partial { reason, .. }) if reason.as_str().contains("More than one country")), "the reason is in the line's name");
    }

    let readings = [
        (part_key(5, 0), Held::Value(10)),
        (part_key(9, 0), Held::Value(20)),
        (part_key(5, 1), Held::Value(0)),
        (part_key(9, 1), Held::Missing(Arc::from("Ore was not recorded"))),
    ].into();
    let raw = state(&COMPOSITE_SERIES, &readings);
    let history = [HOLDERS];
    let sides = [crate::Side::Read(held)];
    let beside = crate::Beside::new(&history, &sides);
    let chart = label_state(&raw, &beside);
    assert_eq!(chart.table.len(), 1);
    let sum = chart.table.position(&RowKey::from("unattributed:0")).unwrap();
    assert_eq!(chart.table.cell(sum, chart.table.column("grain").unwrap()).value(), Some(&Value::known(Fixed::integer(30))));

    let exported = label_every_row(&raw, &beside);
    assert_eq!(exported.table.len(), 4, "a raw export keeps both slots, including a zero and a missing reading");
    for row in raw.table.rows() {
        let at = exported.table.position(&row.key).unwrap();
        let cells = &exported.table.rows()[at].cells;
        assert!(matches!(&cells[0], Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("share this place")));
        assert_eq!(cells[1..], row.cells[1..], "the slot, part, packed key and reading stay together");
    }
}

#[test]
fn a_line_is_named_painted_and_flagged_by_the_labels_and_falls_back_with_the_reason() {
    let mut source = three_countries();
    let played = Played::open(&mut source, 0, 10, 0);
    let all = vec![("top".to_owned(), OptionValue::Count(None))];
    let mut held = (*holders_state(&[("AAA", 3, 0, None, "Alpha", 4)])).clone();
    let unnamed = unnamed_holder(&[("BBB", 5, 0, None)]);
    held.table.push(unnamed.table.rows()[0].key.clone(), unnamed.table.rows()[0].cells.clone()).unwrap();
    let lines = lines_with(crate::Side::Read(Arc::new(held)), all.clone());
    let model = crate::series::chart(&score_look(), &lines, &played.slice(10), 10).unwrap();
    assert_eq!(names(&model), [("AAA".to_owned(), Some("Alpha".to_owned())), ("BBB".to_owned(), Some("BBB".to_owned()))], "a line is a country named as itself; an unnamed country shows its tag; a slot no country held is not listed");
    let alpha = RowKey::from("AAA");
    assert_eq!((model.paint(&alpha), model.art(&alpha).map(|a| a.handle.to_string())), (Paint::Series(4), Some("flag-chain/1/AAA".to_owned())), "the recorded colour and the flag");
    let colours = Arc::new([("AAA#3".to_owned(), [30, 90, 160])].into());
    let options = crate::Options::of(crate::series::OPTIONS, all.clone()).unwrap().with_country_colours(Some(colours));
    let sides = [crate::Side::Read(holders_state(&[("AAA", 3, 0, None, "Alpha", 4), ("AAA", 5, 0, None, "Other", 2)]))];
    let beside = crate::Beside::new(&[crate::series::HOLDERS], &sides).for_options(&options);
    let customised = crate::series::chart(&score_look(), &crate::series::Lines::of(&options, &beside), &played.slice(10), 10).unwrap();
    assert_eq!(customised.paint(&RowKey::from("AAA#3")), Paint::rgb([30, 90, 160]));
    assert_eq!(customised.paint(&RowKey::from("AAA#5")), Paint::Series(2), "a second holder of a mod tag keeps its own colour");
    let names = [crate::Side::Read(labels(&[("AAA#3", Some("Alpha"), 4)]))];
    let plain = crate::Beside::new(&[crate::series::LABELS], &names);
    assert_eq!(crate::series::Labels::of(&plain.for_options(&options)).who(3).1, Some(Paint::rgb([30, 90, 160])));
    assert_eq!(crate::series::Labels::of(&plain).who(3).1, Some(Paint::Series(4)), "display choices leave the source data intact");
    let reason = |key: &str| match model.name(&RowKey::from(key)) {
        Some(TextValue::NotRecorded(why)) | Some(TextValue::Partial { reason: why, .. }) => why.as_str().to_owned(),
        other => panic!("{key} is named {other:?}"),
    };
    assert!(reason("BBB").contains("no identity"), "{}", reason("BBB"));
    let three = RowKey::from("3");
    let playhead = crate::series::chart(&score_look(), &countries_lines(crate::Side::Read(labels(&[("AAA#3", Some("Alpha"), 4)])), all.clone()), &played.slice(10), 10).unwrap();
    assert!(matches!(playhead.name(&three), Some(TextValue::NotRecorded(why)) if why.as_str().contains("names a slot's holder only at the playhead")), "a chart that reads only world.countries never names a slot's history after its holder at the playhead: {:?}", playhead.name(&three));
    let refused = Arc::new(State::refused(&holders_state(&[]).table, "Countries are not recorded at this hour"));
    let model = crate::series::chart(&score_look(), &lines_with(crate::Side::Read(refused), all.clone()), &played.slice(10), 10).unwrap();
    assert!(matches!(model.name(&three), Some(TextValue::NotRecorded(why)) if why.as_str().contains("Countries are")), "a refused labels hour names every line missing with its reason");
    let model = crate::series::chart(&score_look(), &lines_with(crate::Side::Without(widget_data::missing::Missing::whole("The labels failed to read")), all), &played.slice(10), 10).unwrap();
    assert!(matches!(model.name(&three), Some(TextValue::NotRecorded(why)) if why.as_str() == "The labels failed to read"));
}

#[test]
fn the_top_lines_hold_no_zero_while_nothing_is_below_zero_and_no_slot_that_no_country_holds() {
    let mut source = series_hours(0, 10, |_, out| {
        out.lit();
        out.set(3, Stored::Value(0));
        out.set(5, Stored::Value(0));
        out.set(9, Stored::Value(7));
        out.set(11, Stored::Value(12));
    });
    let played = Played::open(&mut source, 0, 10, 0);
    let side = || crate::Side::Read(holders_state(&[("AAA", 3, 0, None, "Alpha", 1), ("BBB", 5, 0, None, "Beta", 2), ("CCC", 9, 0, None, "Gamma", 3)]));
    let keys = |m: &widget_models::time_chart::TimeChartModel| m.keys().map(|k| k.as_str().to_owned()).collect::<Vec<_>>();
    let top = |n: u32| vec![("top".to_owned(), OptionValue::Count(Some(n)))];
    let chart = |given| crate::series::chart(&score_look(), &lines_with(side(), given), &played.slice(10), 10).unwrap();
    assert_eq!(keys(&chart(top(1))), ["CCC"], "slot 11 holds no country, so it takes no place in the top and draws no line");
    assert_eq!(keys(&chart(top(3))), ["CCC"], "with nothing below zero, the zeros are none and hold no place in the top");
    let followed = vec![("top".to_owned(), OptionValue::Count(Some(3))), ("follow".to_owned(), OptionValue::Country(Some(Arc::from("BBB"))))];
    assert_eq!(keys(&chart(followed)), ["BBB", "CCC"], "a followed country at zero is still drawn");
    assert_eq!(keys(&chart(vec![("top".to_owned(), OptionValue::Count(None))])), ["AAA", "BBB", "CCC"], "every country is drawn without a top, zeros included; the slot no country holds is not");
}

#[test]
fn the_top_lines_follow_the_playhead_and_a_change_of_membership_projects_again() {
    let mut source = three_countries();
    let mut played = Played::open(&mut source, 0, 10, 0);
    let side = || crate::Side::Read(holders_state(&[("AAA", 3, 0, None, "Alpha", 1), ("BBB", 5, 0, None, "Beta", 2), ("CCC", 9, 0, None, "Gamma", 3)]));
    let top = |n: u32| vec![("top".to_owned(), OptionValue::Count(Some(n)))];
    let keys = |m: &widget_models::time_chart::TimeChartModel| m.keys().map(|k| k.as_str().to_owned()).collect::<Vec<_>>();
    let lines = lines_with(side(), top(2));
    let mut model = crate::series::chart(&score_look(), &lines, &played.slice(10), 10).unwrap();
    assert_eq!(keys(&model), ["AAA", "BBB"], "the two highest at hour 10");
    let gains = played.extend(&mut source, 15);
    crate::series::step(&score_look(), &lines, &played.slice(15), &mut model, &gains, 15).unwrap();
    assert_eq!(*model, *crate::series::chart(&score_look(), &lines, &played.slice(15), 15).unwrap(), "a step that keeps the same lines equals a projection");
    let gains = played.extend(&mut source, 25);
    let refused = crate::series::step(&score_look(), &lines, &played.slice(25), &mut model, &gains, 25);
    assert!(refused.is_err_and(|why| why.to_string().contains("projected again")), "a country entering the top lines cannot be stepped in without its history");
    assert_eq!(keys(&crate::series::chart(&score_look(), &lines, &played.slice(25), 25).unwrap()), ["BBB", "CCC"], "the two highest at hour 25");
    let followed = lines_with(side(), vec![("top".to_owned(), OptionValue::Count(Some(1))), ("follow".to_owned(), OptionValue::Country(Some(Arc::from("BBB"))))]);
    let model = crate::series::chart(&score_look(), &followed, &played.slice(10), 10).unwrap();
    assert_eq!((keys(&model), model.spec().followed.clone()), (vec!["AAA".to_owned(), "BBB".to_owned()], Some(RowKey::from("BBB"))), "the followed country is always shown");
    let chosen = lines_with(side(), vec![("countries".to_owned(), OptionValue::Countries(vec![Arc::from("CCC")]))]);
    assert_eq!(keys(&crate::series::chart(&score_look(), &chosen, &played.slice(10), 10).unwrap()), ["CCC"], "chosen countries replace the top lines");
    let overlap = || crate::Side::Read(holders_state(&[("AAA", 3, 0, Some(4), "Earlier", 1), ("AAA", 5, 3, None, "Later", 2)]));
    let pinned = lines_with(overlap(), vec![("countries".to_owned(), OptionValue::Countries(vec![Arc::from("AAA#3")]))]);
    let model = crate::series::chart(&score_look(), &pinned, &played.slice(10), 10).unwrap();
    assert_eq!(names(&model), [("AAA#3".to_owned(), Some("Earlier".to_owned()))]);
    assert_eq!(score_at(&model, "AAA#3", 3), Some(Some(Fixed::from(30))));
    assert!(is_absent(model.answer(&RowKey::from("AAA#3"), 8)));
    let current = lines_with(overlap(), vec![("countries".to_owned(), OptionValue::Countries(vec![Arc::from("AAA")]))]);
    let model = crate::series::chart(&score_look(), &current, &played.slice(10), 10).unwrap();
    assert_eq!(names(&model), [("AAA#5".to_owned(), Some("Later".to_owned()))]);
    assert_eq!(score_at(&model, "AAA#5", 3), Some(Some(Fixed::from(20))));
}

const SPENDING: crate::breakdown::Look = crate::breakdown::Look::country("Spending", "Used", "Choose a country to see its spending", "The recording holds no spending for").unit("IC");

fn spending_ring(o: &crate::Options, s: &State, _: &crate::Population, _: &crate::Beside<'_>, h: i32) -> Result<widget_data::model::Valid<widget_models::breakdown::BreakdownModel>, crate::Blocked> {
    let parts = crate::breakdown::read(&SPENDING, o, s)?;
    crate::breakdown::build(&SPENDING, &crate::breakdown::Setup { form: widget_models::breakdown::Form::Ring, basis: "", hierarchy: "" }, o, parts, h)
}

static RING_VIEW: View = View {
    kind: "test",
    view: "ring",
    title: "Spending",
    group: "Test",
    label: "Ring",
    family: crate::Family::Breakdown,
    reads: &[],
    options: &[crate::common::COUNTRY, crate::breakdown::LABELS_ON_RING],
    program: Program::Breakdown(spending_ring),
    choose: Some(crate::Choose { option: "country", prompt: "Choose a country to see its spending" }),
};

fn parts_state() -> State {
    use dataset::parts::{Row, columns};
    let specs = columns(dataset::ColumnSpec::new(dataset::parts::VALUE, dataset::CellKind::Value, "spent"));
    let mut t = Table::new(specs.iter().map(|c| Column::new(c.key, c.label)).collect());
    let name = |n: &str| TextValue::from_option(Some(n), Reason::new("no name").unwrap());
    let n = |v: i64| Value::known(Fixed::from(v));
    let split = TextValue::from_option(Some("The split of land spending was not recorded at this hour"), Reason::new("no reason").unwrap());
    let rows = vec![
        Row { owner: "AAA#3", parent: None, part: None, name: name("Alpha"), paint: None, art: None, value: n(10), composition: None },
        Row { owner: "AAA#3", parent: None, part: Some("air"), name: name("Air"), paint: Some(Paint::Series(1)), art: None, value: n(6), composition: None },
        Row { owner: "AAA#3", parent: Some("air"), part: Some("fighter"), name: name("Fighters"), paint: None, art: None, value: n(4), composition: None },
        Row { owner: "AAA#3", parent: None, part: Some("land"), name: name("Land"), paint: Some(Paint::Series(2)), art: None, value: n(4), composition: Some(split) },
        Row { owner: "BBB#5", parent: None, part: None, name: name("Beta"), paint: None, art: None, value: Value::NotRecorded(Reason::new("not read").unwrap()), composition: Some(TextValue::from_option(Some("Beta's spending is not split at this hour"), Reason::new("no reason").unwrap())) },
        Row { owner: "CCC#6", parent: None, part: None, name: name("Gamma"), paint: None, art: None, value: n(7), composition: Some(TextValue::from_option(Some("Gamma's split was not read"), Reason::new("no reason").unwrap())) },
        Row { owner: "DDD#7", parent: None, part: None, name: name("Delta"), paint: None, art: None, value: Value::Zero, composition: None },
        Row { owner: "EEE#8", parent: None, part: None, name: name("Epsilon"), paint: None, art: None, value: Value::partial(Fixed::ZERO, Reason::new("Spending in hours the recording missed is not counted").unwrap(), widget_data::Bound::AtLeast), composition: None },
    ];
    for row in rows {
        let key = row.key();
        t.push(key, row.cells()).unwrap();
    }
    State::new(t)
}

#[test]
fn a_breakdown_shows_the_chosen_countrys_parts_and_children_and_names_a_split_not_recorded() {
    let Program::Breakdown(program) = RING_VIEW.program else { panic!("a ring is a breakdown") };
    let state = parts_state();
    let with = |tag: Option<&str>| RING_VIEW.options(tag.map(|t| ("country".to_owned(), OptionValue::Country(Some(Arc::from(t)))))).unwrap();
    assert!(program(&with(None), &state, &crate::Population::default(), &crate::Beside::NONE, 9).unwrap_err() == crate::common::choose_country());
    assert!(program(&with(Some("ZZZ")), &state, &crate::Population::default(), &crate::Beside::NONE, 9).unwrap_err().to_string().contains("no spending for ZZZ"));
    let model = program(&with(Some("AAA")), &state, &crate::Population::default(), &crate::Beside::NONE, 9).unwrap();
    let t = &model.rows;
    let keys: Vec<&str> = t.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys.len(), 3, "two parts and one child of the chosen country only: {keys:?}");
    assert_eq!((model.spec.0.whole.clone(), model.spec.0.title.as_ref(), model.spec.0.label.as_ref(), model.spec.0.unit.as_deref()), (Value::known(Fixed::from(10)), "Spending", "Used", Some("IC")), "the whole is the owner's own row");
    assert!(model.spec.0.labels, "labels on by default");
    let land = t.position(&RowKey::from("land")).expect("the land part");
    let note = t.cell(land, t.column(widget_models::breakdown::col::NOTE).unwrap());
    assert!(matches!(note, Cell::Text(text) if text.text().is_some_and(|t| t.as_str().contains("not recorded"))), "a part whose split is not recorded says so: {note:?}");
    let beta = program(&with(Some("BBB")), &state, &crate::Population::default(), &crate::Beside::NONE, 9).unwrap();
    assert!(matches!(beta.spec.0.whole, Value::NotRecorded(_)) && beta.rows.is_empty(), "a whole not recorded stays missing, never zero");
    let gamma = program(&with(Some("CCC")), &state, &crate::Population::default(), &crate::Beside::NONE, 9).unwrap();
    let unsplit = gamma.rows.position(&RowKey::from("~unsplit")).expect("a known whole with no parts holds one part that is not recorded");
    assert!(matches!(gamma.rows.cell(unsplit, gamma.rows.column(widget_models::breakdown::col::VALUE).unwrap()).value(), Some(Value::NotRecorded(why)) if why.as_str() == "Gamma's split was not read"));
    let off = program(&RING_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("AAA")))), ("labels".to_owned(), OptionValue::Toggle(false))]).unwrap(), &state, &crate::Population::default(), &crate::Beside::NONE, 9).unwrap();
    assert!(!off.spec.0.labels);
    let empty = |tag: &str| program(&with(Some(tag)), &state, &crate::Population::default(), &crate::Beside::NONE, 9).unwrap().spec.0.empty.clone().map(|e| (e.label().to_owned(), e.why().map(ToString::to_string)));
    assert_eq!(empty("DDD"), Some((crate::breakdown::NOTHING.to_owned(), None)), "a whole recorded as zero says the view's own words for nothing");
    assert_eq!(empty("EEE"), Some(("Nothing Seen".to_owned(), Some("Spending in hours the recording missed is not counted".to_owned()))), "a lower bound of zero says what is known, with its reason, never that nothing happened");
}

#[test]
fn breakdown_keeps_every_level_titles_and_world_parts() {
    use crate::Options;
    use crate::breakdown::{Look, Setup, build, read};
    use dataset::parts::{Row, columns};
    use widget_models::breakdown::{Form, child_key, col};

    let specs = columns(dataset::ColumnSpec::new(dataset::parts::VALUE, dataset::CellKind::Value, "used"));
    let name = |n: &str| TextValue::from_option(Some(n), Reason::new("no name").unwrap());
    let val = |v: i64| Value::known(Fixed::from(v));
    let note = |s: &str| Some(TextValue::from_option(Some(s), Reason::new("no reason").unwrap()));
    let make = |rows: Vec<Row<'_>>| {
        let mut t = Table::new(specs.iter().map(|c| Column::new(c.key, c.label)).collect());
        for row in rows {
            let key = row.key();
            t.push(key, row.cells()).unwrap();
        }
        State::new(t)
    };
    let four_level = make(vec![
        Row { owner: "KAA#1", parent: None, part: None, name: name("Kandor"), paint: None, art: None, value: val(15), composition: None },
        Row { owner: "KAA#1", parent: None, part: Some("land"), name: name("Land"), paint: Some(Paint::Series(0)), art: None, value: val(15), composition: None },
        Row { owner: "KAA#1", parent: Some("land"), part: Some("tank"), name: name("Tanks"), paint: None, art: None, value: val(15), composition: note("frame note") },
        Row { owner: "KAA#1", parent: Some("land/tank"), part: Some("new"), name: name("New"), paint: None, art: None, value: val(10), composition: None },
        Row { owner: "KAA#1", parent: Some("land/tank/new"), part: Some("mark1"), name: name("Mark One"), paint: None, art: None, value: val(10), composition: note("leaf note") },
        Row { owner: "KAA#1", parent: Some("land/tank"), part: Some("conv"), name: name("Conversions"), paint: None, art: None, value: val(5), composition: None },
    ]);
    let look = Look::country("Spending", "Used", "Choose a country", "The recording holds no spending for").unit("IC");
    let opts = Options::of(&[crate::common::COUNTRY], [("country".to_owned(), OptionValue::Country(Some(Arc::from("KAA"))))]).unwrap();
    for form in [Form::Parts, Form::Ring, Form::Mosaic] {
        let mut parts = read(&look, &opts, &four_level).unwrap();
        parts.walk_mut(|p, depth| p.title = Some(format!("{depth}:{}", p.key)));
        let model = build(&look, &Setup { form, basis: "b", hierarchy: "h" }, &opts, parts, 12).unwrap();
        assert_eq!((model.spec.0.form, &*model.spec.0.basis, &*model.spec.0.hierarchy), (form, "b", "h"));
        assert_eq!(model.rows.len(), 5, "every level is kept: the widget drills, nothing is cut");
        let leaf = child_key(&child_key(&child_key("land", "tank"), "new"), "mark1");
        let at = model.rows.position(&RowKey::from(leaf.as_str())).expect("the fourth level");
        assert!(matches!(model.rows.cell(at, model.rows.column(col::NOTE).unwrap()), Cell::Text(t) if t.text().is_some_and(|s| s.as_str() == "leaf note")));
        assert!(matches!(model.rows.cell(at, model.rows.column(col::TITLE).unwrap()), Cell::Text(t) if t.text().is_some_and(|s| s.as_str() == "3:mark1")), "titles reach every level");
    }
    let world = make(vec![
        Row { owner: "world", parent: None, part: None, name: name("World"), paint: None, art: None, value: val(20), composition: None },
        Row { owner: "world", parent: None, part: Some("KAA#1"), name: name("Kandor"), paint: Some(Paint::Series(0)), art: None, value: val(12), composition: None },
        Row { owner: "world", parent: Some("KAA#1"), part: Some("r1"), name: name("North Reach"), paint: None, art: None, value: val(7), composition: None },
        Row { owner: "world", parent: None, part: Some("KBB#2"), name: name("Brelen"), paint: Some(Paint::Series(1)), art: None, value: val(8), composition: None },
    ]);
    let world_look = Look::world("Territory", "Controlled", "No whole-world row at this hour").unit("States");
    let no_opts = Options::defaults(&[]);
    let model = build(&world_look, &Setup { form: Form::Parts, basis: "", hierarchy: "" }, &no_opts, read(&world_look, &no_opts, &world).unwrap(), 12).unwrap();
    assert_eq!(model.spec.0.whole, val(20));
    let kaa = model.rows.position(&RowKey::from("KAA#1")).unwrap();
    assert!(matches!(model.rows.cell(kaa, model.rows.column(col::COUNTRY).unwrap()), Cell::Text(t) if t.text().is_some_and(|s| s.as_str() == "KAA")), "a country part carries its tag, so it ranks by size and shows its flag");
    let worldless = make(vec![Row { owner: "world", parent: None, part: Some("KAA#1"), name: name("Kandor"), paint: Some(Paint::Series(0)), art: None, value: val(12), composition: None }]);
    let missing_whole = build(&world_look, &Setup { form: Form::Parts, basis: "", hierarchy: "" }, &no_opts, read(&world_look, &no_opts, &worldless).unwrap(), 12).unwrap();
    assert!(matches!(&missing_whole.spec.0.whole, Value::NotRecorded(why) if why.as_str() == "No whole-world row at this hour"), "world breakdown without a whole row keeps the missing reason");
}

static BY_SOURCE: crate::series::Parts = crate::series::Parts { names: crate::series::Names::Labels(&dataset::countries::COUNTRIES), form: widget_models::time_chart::Form::Stacked, area: true, drawn: &[] };
static SHARE_WITH_CEILING: crate::series::Parts = crate::series::Parts { form: widget_models::time_chart::Form::Share, area: false, drawn: &[(5, widget_models::time_chart::Role::Primary), (9, widget_models::time_chart::Role::Ceiling)], ..BY_SOURCE };

#[test]
fn a_countrys_parts_are_drawn_in_the_parts_form_named_by_a_labels_table_and_a_part_with_a_role_projects_again() {
    use crate::series::{Lines, chart, part_key, step};
    use widget_models::time_chart::{Form, Role};
    let mut source = series_hours(0, 20, |hour, out| {
        out.lit();
        out.set(part_key(3, 5), Stored::Value(10));
        out.set(part_key(4, 5), Stored::Value(99));
        if hour >= 15 {
            out.set(part_key(3, 9), Stored::Value(30));
            out.set(part_key(3, 7), Stored::Value(1));
        }
    });
    let mut played = Played::open(&mut source, 0, 10, 0);
    let side = crate::Side::Read(holders_state(&[("AAA", 3, 0, None, "Alpha", 1), ("BBB", 5, 0, None, "Beta", 2), ("CCC", 9, 0, None, "Gamma", 3), ("DDD", 4, 0, None, "Delta", 4)]));
    let reads = [crate::series::HOLDERS];
    let sides = [side];
    let beside = crate::Beside::new(&reads, &sides);
    let options = crate::Options::of(crate::series::PART_OPTIONS, [("country".to_owned(), OptionValue::Country(Some(Arc::from("AAA"))))]).unwrap();
    let stacked = Lines::parts(&options, &beside, &BY_SOURCE);
    let mut model = chart(&score_look(), &stacked, &played.slice(10), 10).unwrap();
    assert_eq!((model.spec().form, model.spec().area), (Form::Stacked, true), "the parts' form and area reach the chart");
    assert_eq!(names(&model), [("part5@BBB".to_owned(), Some("Beta".to_owned()))], "only the chosen country's parts, each named by the country holding its part's slot");
    let gains = played.extend(&mut source, 20);
    step(&score_look(), &stacked, &played.slice(20), &mut model, &gains, 20).unwrap();
    assert_eq!(*model, *chart(&score_look(), &stacked, &played.slice(20), 20).unwrap(), "a part entering during play steps in as a projection draws it");
    let unnamed = model.name(&RowKey::new("part7"));
    assert!(matches!(unnamed, Some(TextValue::NotRecorded(why)) if why.as_str().contains("No single country held this line")), "a part no country holds is named missing with the reason: {unnamed:?}");
    let share = Lines::parts(&options, &beside, &SHARE_WITH_CEILING);
    let model = chart(&score_look(), &share, &played.slice(20), 20).unwrap();
    let roles: Vec<(String, Role)> = model.keys().map(|k| (k.as_str().to_owned(), model.role(k))).collect();
    assert_eq!((model.spec().form, roles), (Form::Share, vec![("part5@BBB".to_owned(), Role::Primary), ("part9@CCC".to_owned(), Role::Ceiling)]), "only the drawn parts, each in its role");
    let mut played = Played::open(&mut source, 0, 10, 0);
    let mut model = chart(&score_look(), &share, &played.slice(10), 10).unwrap();
    let gains = played.extend(&mut source, 20);
    assert!(step(&score_look(), &share, &played.slice(20), &mut model, &gains, 20).is_err_and(|why| why.to_string().contains("projected again")), "a part with its own role is never stepped in as a primary line");
}

static REGIONS: dataset::Descriptor = dataset::Descriptor {
    name: "test.regions",
    version: 1,
    title: "Invented regions",
    shape: dataset::Shape::Table,
    key: "#region",
    columns: &[dataset::NAME, dataset::PAINT, dataset::ART],
    cadence: dataset::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "none",
};

fn share_scale() -> widget_models::heat::Scale {
    widget_models::heat::Scale::sequential(widget_data::Format::Integer).fixed(Fixed::ZERO, Fixed::integer(100))
}

const SHARE_LANES: crate::lanes::LanesLook = crate::lanes::LanesLook { tiles: crate::lanes::Tiles::Level(share_scale), decimals: 0, names: &REGIONS };
const WEATHER_LANES: crate::lanes::LanesLook = crate::lanes::LanesLook {
    tiles: crate::lanes::Tiles::Category(&[crate::lanes::Code { value: 10, key: "calm", label: "Calm", swatch: crate::lanes::Swatch::Plain }, crate::lanes::Code { value: 30, key: "storm", label: "Storm", swatch: crate::lanes::Swatch::Plain }]),
    decimals: 0,
    names: &REGIONS,
};

fn regions() -> Hours {
    series_hours(0, 95, |hour, out| {
        if (48..64).contains(&hour) {
            out.dark(dataset::stream::Dark::Gap(Arc::from("No session was recorded in these hours")));
            return;
        }
        out.lit();
        out.set(11, Stored::Value(match hour {
            ..40 => 30,
            80.. => 90,
            _ => 70,
        }));
        if hour <= 20 {
            out.set(12, Stored::Missing(Arc::from("Control of this region was not recorded")));
        } else {
            out.set(12, Stored::Value(50));
        }
        if hour >= 50 {
            out.set(13, Stored::Value(10));
        }
    })
}

fn runs_of(model: &widget_models::heat::LanesModel) -> Vec<(String, i32, Option<i32>, widget_models::heat::Tile)> {
    model.runs.rows().filter_map(|r| r.cells.first()).map(|run| (run.lane.as_str().to_owned(), run.start, run.end, run.tile.clone())).collect()
}

#[test]
fn heat_lanes_tile_each_key_from_its_buckets_show_a_gap_as_a_gap_and_step_as_they_project() {
    use crate::lanes::{lanes, step};
    use widget_models::heat::Tile;
    let mut source = regions();
    let mut played = Played::open(&mut source, 0, 70, 4);
    let reads = [crate::Read { dataset: &REGIONS, params: &[] }];
    let sides = [crate::Side::Read(labels(&[("#11", Some("Northern Reach"), 1), ("#12", Some("Saltmere"), 2)]))];
    let beside = crate::Beside::new(&reads, &sides);
    let level = |v: i64| Tile::Level(Value::known(Fixed::from(v)));
    let model = lanes(&SHARE_LANES, &beside, &played.slice(70), 70, None, widget_data::legend_at::LegendAt::Top, &[]).unwrap();
    let heads: Vec<(String, Option<String>)> = model.lanes.rows().iter().map(|r| (r.key.as_str().to_owned(), match &r.cells[0] {
        Cell::Text(t) => t.text().map(|t| t.as_str().to_owned()),
        _ => None,
    })).collect();
    assert_eq!(heads, [("11".to_owned(), Some("Northern Reach".to_owned())), ("12".to_owned(), Some("Saltmere".to_owned())), ("13".to_owned(), None)], "one lane per key, named by the labels table read beside; a key it does not hold is unnamed");
    assert!(matches!(&model.lanes.rows()[2].cells[0], Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("test.regions holds no name")), "an unnamed lane says why");
    let gaps: Vec<(i32, i32, String)> = model.spec.0.gaps.iter().map(|g| (g.first, g.last, g.reason.as_str().to_owned())).collect();
    assert_eq!(gaps, [(48, 63, "No session was recorded in these hours".to_owned())], "the hours no session recorded are the lanes' gap");
    let runs = runs_of(&model);
    assert!(runs.iter().all(|(_, start, end, _)| *start > 63 || end.is_some_and(|e| e < 48)), "no run fills the gap: {runs:?}");
    let lane = |runs: &[(String, i32, Option<i32>, Tile)], key: &str| runs.iter().filter(|r| r.0 == key).map(|r| (r.1, r.2, r.3.clone())).collect::<Vec<_>>();
    assert_eq!(lane(&runs, "11"), [(0, Some(31), level(30)), (32, Some(47), level(70)), (64, None, level(70))], "a bucket's tile is its last value; the gap splits the run");
    let twelve = lane(&runs, "12");
    assert!(matches!(&twelve[0], (0, Some(15), Tile::Level(Value::NotRecorded(why))) if why.as_str() == "Control of this region was not recorded"), "a value not recorded is a missing tile with its reason, never zero: {twelve:?}");
    assert!(matches!(&twelve[1], (16, Some(31), Tile::Level(Value::Partial { value, reason, .. })) if *value == Fixed::from(50) && reason.as_str().contains("not recorded at its start") && reason.as_str().contains("Control of this region was")), "a bucket holding missing hours and then a value is drawn as mixed, never as the value alone: {twelve:?}");
    assert_eq!(twelve[2..], [(32, Some(47), level(50)), (64, None, level(50))]);
    assert_eq!(lane(&runs, "13"), [(64, None, level(10))], "a key with no row before the gap has no run there");
    let mut stepped = lanes(&SHARE_LANES, &beside, &played.slice(70), 70, None, widget_data::legend_at::LegendAt::Top, &[]).unwrap();
    let gains = played.extend(&mut source, 90);
    step(&SHARE_LANES, &played.slice(90), &mut stepped, &gains, 90, None).unwrap();
    let projected = lanes(&SHARE_LANES, &beside, &played.slice(90), 90, None, widget_data::legend_at::LegendAt::Top, &[]).unwrap();
    assert_eq!(*stepped, *projected, "stepping the lanes forward equals projecting them");
    let mut dark = Played::open(&mut source, 0, 55, 4);
    let mut inside = lanes(&SHARE_LANES, &beside, &dark.slice(55), 55, None, widget_data::legend_at::LegendAt::Top, &[]).unwrap();
    let gains = dark.extend(&mut source, 60);
    step(&SHARE_LANES, &dark.slice(60), &mut inside, &gains, 60, None).unwrap();
    assert_eq!(*inside, *lanes(&SHARE_LANES, &beside, &dark.slice(60), 60, None, widget_data::legend_at::LegendAt::Top, &[]).unwrap(), "inside a gap a step carries the gap forward, still unfilled");
    let gains = dark.extend(&mut source, 70);
    assert!(step(&SHARE_LANES, &dark.slice(70), &mut inside, &gains, 70, None).is_err_and(|why| why.to_string().contains("projected again")), "the end of a gap is projected, not stepped");
    assert_eq!(lane(&runs_of(&projected), "11")[2..], [(64, Some(79), level(70)), (80, None, level(90))]);
    let weather = lanes(&WEATHER_LANES, &beside, &played.slice(90), 90, None, widget_data::legend_at::LegendAt::Top, &[]).unwrap();
    let weather = runs_of(&weather);
    assert_eq!(lane(&weather, "11")[0], (0, Some(31), Tile::Category(Arc::from("storm"))), "a code is its category");
    assert!(matches!(&lane(&weather, "11")[1].2, Tile::Level(Value::NotRecorded(why)) if why.as_str().contains("do not name")), "a code the lanes do not name is missing, never another category");
}

#[test]
fn a_lanes_bucket_holding_a_value_and_hours_not_recorded_is_drawn_as_mixed_and_its_gap_is_kept_at_hourly_zoom() {
    use crate::lanes::lanes;
    use widget_models::heat::Tile;
    const UNREAD: &str = "The share of this region was not read";
    let mut source = series_hours(0, 47, |hour, out| {
        out.lit();
        match hour {
            ..6 => out.set(11, Stored::Value(75)),
            6..16 => out.set(11, Stored::Missing(Arc::from(UNREAD))),
            _ => out.set(11, Stored::Value(40)),
        }
    });
    let reads = [crate::Read { dataset: &REGIONS, params: &[] }];
    let sides = [crate::Side::Read(labels(&[("#11", Some("Northern Reach"), 1)]))];
    let beside = crate::Beside::new(&reads, &sides);
    let level = |v: i64| Tile::Level(Value::known(Fixed::from(v)));
    let hourly = Played::open(&mut source, 0, 40, 0);
    let runs = runs_of(&lanes(&SHARE_LANES, &beside, &hourly.slice(40), 40, None, widget_data::legend_at::LegendAt::Top, &[]).unwrap());
    assert_eq!(runs[0], ("11".to_owned(), 0, Some(5), level(75)), "{runs:?}");
    assert!(matches!(&runs[1], (_, 6, Some(15), Tile::Level(Value::NotRecorded(why))) if why.as_str() == UNREAD), "at hourly zoom the unread hours are their own missing run: {runs:?}");
    assert_eq!(runs[2], ("11".to_owned(), 16, None, level(40)));
    let coarse = Played::open(&mut source, 0, 40, 4);
    let runs = runs_of(&lanes(&SHARE_LANES, &beside, &coarse.slice(40), 40, None, widget_data::legend_at::LegendAt::Top, &[]).unwrap());
    let first = &runs[0];
    assert_eq!((first.1, first.2), (0, Some(15)), "{runs:?}");
    match &first.3 {
        Tile::Level(Value::Partial { value, reason, .. }) => {
            assert_eq!(*value, Fixed::from(75), "the value shown is the last recorded in the span");
            assert!(reason.as_str().contains("Recorded for only part of these hours") && reason.as_str().contains("not recorded at its end") && reason.as_str().contains(UNREAD), "the tile says which hours are recorded and which are not, and why: {}", reason.as_str());
        }
        other => panic!("a bucket with a value and then unread hours is drawn as mixed, never as 75 alone: {other:?}"),
    }
    assert_eq!(runs[1], ("11".to_owned(), 16, None, level(40)));
}

pub(crate) fn holders_state(rows: &[(&str, u32, i32, Option<i32>, &str, u8)]) -> Arc<State> {
    let mut t = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let n = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
    for &(tag, slot, first, last, name, paint) in rows {
        let cells = vec![
            Cell::Text(TextValue::from_option(Some(name), Reason::new("no name").unwrap())),
            Cell::Paint(Paint::Series(paint)),
            Cell::Art(widget_data::Art::new(format!("flag-chain/1/{tag}"), tag)),
            Cell::Text(TextValue::from_option(Some(tag), Reason::new("no tag").unwrap())),
            n(i64::from(slot)),
            n(i64::from(first)),
            last.map_or(Cell::Empty, |l| n(i64::from(l))),
        ];
        t.push(RowKey::new(format!("{tag}#{slot}@{first}")), cells).unwrap();
    }
    Arc::new(State::new(t))
}

#[test]
fn heat_lanes_over_countries_give_each_country_its_own_hours_of_a_slot() {
    use crate::lanes::{LanesLook, Tiles, lanes};
    use widget_models::heat::Tile;
    const COUNTRY_LANES: LanesLook = LanesLook { tiles: Tiles::Level(share_scale), decimals: 0, names: &dataset::holders::HOLDERS };
    let mut source = series_hours(0, 47, |hour, out| {
        out.lit();
        out.set(3, Stored::Value(if hour < 24 { 20 } else { 60 }));
        out.set(7, Stored::Value(if hour < 24 { 75 } else { 10 }));
    });
    let holders = holders_state(&[("KQB", 3, 0, Some(23), "Bexmark", 2), ("KQA", 7, 0, Some(23), "Zedland", 1), ("KQA", 3, 24, None, "Zedland", 1), ("KQC", 7, 24, None, "Corvane", 3)]);
    let reads = [crate::series::HOLDERS];
    let sides = [crate::Side::Read(holders)];
    let beside = crate::Beside::new(&reads, &sides);
    let played = Played::open(&mut source, 0, 40, 0);
    let model = lanes(&COUNTRY_LANES, &beside, &played.slice(40), 40, None, widget_data::legend_at::LegendAt::Top, &[]).unwrap();
    let heads: Vec<(String, Option<String>)> = model.lanes.rows().iter().map(|r| (r.key.as_str().to_owned(), r.cells[0].text().and_then(TextValue::text).map(|t| t.as_str().to_owned()))).collect();
    assert_eq!(heads, [("KQB".to_owned(), Some("Bexmark".to_owned())), ("KQA".to_owned(), Some("Zedland".to_owned())), ("KQC".to_owned(), Some("Corvane".to_owned()))], "one lane per country, named as itself");
    let runs = runs_of(&model);
    let lane = |key: &str| runs.iter().filter(|r| r.0 == key).map(|r| (r.1, r.2, r.3.clone())).collect::<Vec<_>>();
    let level = |v: i64| Tile::Level(Value::known(Fixed::from(v)));
    assert_eq!(lane("KQA"), [(0, Some(23), level(75)), (24, None, level(60))], "KQA's lane holds its slot-7 share and then its slot-3 share");
    assert_eq!(lane("KQB"), [(0, Some(23), level(20))], "KQB's lane ends when it left slot 3; KQA's later share is not KQB's");
    assert_eq!(lane("KQC"), [(24, None, level(10))], "KQC's lane starts when it took slot 7");
}

fn pairs_state() -> State {
    let mut t = Table::new(vec![Column::new("from", "From"), Column::new("to", "To"), Column::new("shipped", "Shipped"), Column::new("part:grain", "Grain"), Column::new("part:ore", "Ore")]);
    let n = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
    let unread = Cell::Value(Value::NotRecorded(Reason::new("This route was not read at this hour").unwrap()));
    t.push(RowKey::from("3"), vec![n(3), Cell::Empty, Cell::Value(Value::Zero), Cell::Empty, Cell::Empty]).unwrap();
    t.push(RowKey::from("3>5"), vec![n(3), n(5), n(12), n(10), n(2)]).unwrap();
    t.push(RowKey::from("3>9"), vec![n(3), n(9), unread.clone(), unread, n(1)]).unwrap();
    t.push(RowKey::from("5>9"), vec![n(5), n(9), n(-4), n(0), n(0)]).unwrap();
    State::new(t)
}

const ROUTES: crate::flow::FlowLook = crate::flow::FlowLook {
    none: "No route carries anything at this date",
    names: &dataset::countries::COUNTRIES,
    heads: crate::flow::Heads { left: "Exporter", right: "Importer", out: "Exported", into: "Imported" },
    unread: "The recording holds no figure for this route",
    tint: widget_models::flow::Tint::Own,
    drill: None,
    legend: true,
};

fn routes(state: &State, beside: &crate::Beside<'_>) -> Result<widget_data::model::Valid<widget_models::flow::FlowModel>, crate::Blocked> {
    let flows = crate::flow::rates(state, "shipped", Some("part:"), ROUTES.unread).map_err(crate::not_recorded)?;
    crate::flow::project(&ROUTES, &crate::flow::Chosen::default(), flows, beside, 9, "Tonnes")
}

#[test]
fn a_pairs_table_flows_from_each_from_end_to_each_to_end_with_its_parts_and_never_draws_a_negative_or_missing_figure() {
    use widget_models::flow::col;
    let reads = [crate::series::LABELS];
    let sides = [crate::Side::Read(labels(&[("AAA#3", Some("Alpha"), 1), ("BBB#5", Some("Beta"), 2)]))];
    let model = routes(&pairs_state(), &crate::Beside::new(&reads, &sides)).unwrap();
    let nodes: Vec<(String, Option<String>)> = model.nodes.rows().iter().map(|r| (r.key.as_str().to_owned(), r.cells[model.nodes.column(col::NAME).unwrap()].text().and_then(TextValue::text).map(|t| t.as_str().to_owned()))).collect();
    assert_eq!(nodes, [("l:3".to_owned(), Some("Alpha".to_owned())), ("l:5".to_owned(), Some("Beta".to_owned())), ("r:5".to_owned(), Some("Beta".to_owned())), ("r:9".to_owned(), None)], "each from end on the left and each to end on the right, named by the labels; an owner row draws nothing");
    let edge = |from: &str, to: &str, column: &str| {
        let e = &model.edges;
        let at = e.position(&widget_models::flow::edge_key(from, to)).unwrap_or_else(|| panic!("no edge {from} to {to}"));
        e.cell(at, e.column(column).unwrap()).value().cloned().unwrap()
    };
    assert_eq!((edge("l:3", "r:5", col::AMOUNT), edge("l:3", "r:5", &col::part("part:grain"))), (Value::known(Fixed::from(12)), Value::known(Fixed::from(10))), "the pair's value and its parts");
    assert!(matches!(edge("l:3", "r:9", col::AMOUNT), Value::NotRecorded(why) if why.as_str() == "This route was not read at this hour"), "a figure not recorded stays missing with its reason, never zero");
    assert!(matches!(edge("l:5", "r:9", col::AMOUNT), Value::NotApplicable(why) if why.as_str().contains("below zero")), "a negative figure is withheld by name, never drawn as a flow");
    let mut flows = crate::flow::rates(&pairs_state(), "shipped", Some("part:"), ROUTES.unread).unwrap();
    crate::flow::hide(&mut flows, &[Arc::from("part:ore")]);
    let grain = |to| &flows.pairs.iter().find(|p| p.from == 3 && p.to == to).unwrap().amount;
    assert_eq!(grain(5), &Value::known(Fixed::from(10)));
    assert_eq!(grain(9), &edge("l:3", "r:9", col::AMOUNT), "hiding the only recorded part keeps the visible amount missing with its reason");
    let refused = State::with_missing(Table::default(), "Trade routes are not known at this hour");
    assert!(routes(&refused, &crate::Beside::new(&reads, &sides)).is_err_and(|why| why.to_string().contains("Trade routes are")));
}

static COMPOSITE_SERIES: dataset::Descriptor = dataset::Descriptor {
    name: "test.stockpile",
    version: 1,
    title: "Invented stockpile",
    shape: dataset::Shape::Series,
    key: "slot|part",
    columns: &[
        dataset::ColumnSpec::new("grain", dataset::CellKind::Value, "Grain").label("Grain"),
        dataset::ColumnSpec::new("ore", dataset::CellKind::Value, "Ore").label("Ore"),
    ],
    cadence: dataset::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "none",
};

static SINGLE_COL_COMPOSITE: dataset::Descriptor = dataset::Descriptor {
    name: "test.by-region",
    version: 1,
    title: "Invented by region",
    shape: dataset::Shape::Series,
    key: "slot|region",
    columns: &[dataset::ColumnSpec::new("units", dataset::CellKind::Value, "Units").label("Units")],
    cadence: dataset::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "none",
};

#[test]
fn series_state_label_state_and_mix_handle_values_missing_darkness_role_paint_and_composite_keys() {
    use std::collections::BTreeMap;
    use dataset::level::{Held, RECORDED};
    use dataset::stream::Dark;
    use crate::series::{KEY, LABELS, MixForm, MixLook, Names, OPTIONS, PART, SLOT, label_every_row, label_state, mix, part_key, state};

    let mut held: BTreeMap<u64, Held> = BTreeMap::new();
    held.insert(RECORDED, Held::Value(1));
    held.insert(3, Held::Value(12));
    held.insert(5, Held::Missing(Arc::from("The arsenal was not read for this country")));
    held.insert(7, Held::Value(4));
    held.insert(9, Held::Absent);

    static PLAIN_DESC: dataset::Descriptor = dataset::Descriptor {
        name: "test.nukes",
        version: 1,
        title: "Nukes",
        shape: dataset::Shape::Series,
        key: "slot",
        columns: &[dataset::ColumnSpec::new("nukes", dataset::CellKind::Value, "Nukes").label("Nukes")],
        cadence: dataset::Cadence::Hourly,
        content: false,
        params: &[],
        missing: "none",
    };

    let raw = state(&PLAIN_DESC, &held);
    assert_eq!(raw.missing, None);
    assert_eq!(raw.table.len(), 3, "absent slot 9 is omitted");
    assert!(raw.table.column("nukes").is_some() && raw.table.column(SLOT).is_some() && raw.table.column(PART).is_some() && raw.table.column(KEY).is_some());

    let mut countries_table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let known = |s: &str| Cell::Text(TextValue::from_option(Some(s), Reason::new("no name").unwrap()));
    countries_table.push(RowKey::from("KAA#3"), vec![known("Kandor"), Cell::Paint(Paint::Series(4)), Cell::Art(widget_data::Art::new("flag-chain/1/KAA", "KAA")), known("KAA")]).unwrap();
    let role_paint = dataset::Identity::unknown("KBB", "no identity").paint;
    countries_table.push(RowKey::from("KBB#5"), vec![known("Brell"), Cell::Paint(role_paint), Cell::Empty, known("KBB")]).unwrap();
    let countries = Arc::new(State::new(countries_table));
    let reads = [LABELS];
    let sides = [crate::Side::Read(Arc::clone(&countries))];
    let beside = crate::Beside::new(&reads, &sides);

    let labeled = label_state(&raw, &beside);
    let r3 = labeled.table.position(&RowKey::from("KAA#3")).expect("slot 3 takes its labels row key");
    let r5 = labeled.table.position(&RowKey::from("KBB#5")).expect("slot 5 takes its labels row key");
    assert_eq!(labeled.table.position(&RowKey::from("#7")), None, "a slot no country holds at this hour is not listed");
    let every = label_every_row(&raw, &beside);
    assert_eq!(every.table.position(&RowKey::from("#7")), None, "a slot no country has held is no country's line, in an export too");
    let name_col = labeled.table.column(dataset::NAME.key).unwrap();
    let paint_col = labeled.table.column(dataset::PAINT.key).unwrap();
    let art_col = labeled.table.column(dataset::ART.key).unwrap();
    let val_col = labeled.table.column("nukes").unwrap();
    assert_eq!(labeled.table.cell(r3, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Kandor"));
    assert_eq!(labeled.table.cell(r3, paint_col), &Cell::Paint(Paint::Series(4)));
    assert_eq!(labeled.table.cell(r3, art_col).art().map(|a| a.handle.as_ref()), Some("flag-chain/1/KAA"));
    assert_eq!(labeled.table.cell(r3, val_col).value(), Some(&Value::known(Fixed::integer(12))));
    assert_eq!(labeled.table.cell(r5, paint_col), &Cell::Empty, "Paint::Role from labels is never forwarded to bars or timelines");
    assert!(matches!(labeled.table.cell(r5, val_col).value(), Some(Value::NotRecorded(why)) if why.as_str().contains("not read")));
    let mut world = held.clone();
    world.insert(0, Held::Value(99));
    let every = label_every_row(&state(&PLAIN_DESC, &world), &beside);
    let r0 = every.table.position(&RowKey::from("#0")).expect("a data export keeps the world's line on slot 0, which is never a country");
    assert_eq!(every.table.cell(r0, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Nukes"), "the world's line is named by its measure");
    assert_eq!(label_state(&state(&PLAIN_DESC, &world), &beside).table.position(&RowKey::from("#0")), None, "a chart lists countries, not the world's line");
    let history = [crate::series::HOLDERS];
    let mut history_rows = (*holders_state(&[
        ("KCC", 7, 0, Some(20), "Cairhien", 6),
        ("KCC", 3, 21, None, "New holder", 4),
        ("KAA", 5, 0, Some(20), "Kandor", 1),
        ("KBB", 5, 10, Some(20), "Brell", 2),
    ])).clone();
    history_rows.table.set(1, art_col, Cell::Art(widget_data::Art::new("new-flag", "New holder")));
    let held_by = [crate::Side::Read(Arc::new(history_rows))];
    let every = label_every_row(&raw, &crate::Beside::new(&history, &held_by));
    let r7 = every.table.position(&RowKey::from("KCC#7")).expect("a slot whose country has left keeps that country's line in an export");
    assert_eq!(every.table.cell(r7, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Cairhien"), "named by the country that last held the slot");
    assert_eq!(every.table.cell(r7, paint_col), &Cell::Paint(Paint::Series(6)));
    assert_eq!(every.table.cell(r7, art_col).art().map(|art| art.handle.as_ref()), Some("flag-chain/1/KCC"));
    let shared = every.table.position(&RowKey::from("#5")).expect("a tie at the end leaves the original slot key");
    assert!(matches!(every.table.cell(shared, name_col).text(), Some(TextValue::NotRecorded(why)) if why.as_str().contains("More than one country")));
    assert_eq!(every.table.cell(shared, paint_col), &Cell::Empty);
    assert_eq!(every.table.cell(shared, art_col), &Cell::Empty);
    assert_eq!(every.table.cell(shared, val_col), raw.table.cell(raw.table.position(&RowKey::from("#5")).unwrap(), val_col));

    let mut dark_held = BTreeMap::new();
    dark_held.insert(RECORDED, Held::Dark(Dark::Blind(Arc::from("Nuke table was not read"))));
    let dark = state(&PLAIN_DESC, &dark_held);
    assert_eq!(dark.missing.as_deref(), Some("Nuke table was not read"));
    assert!(dark.table.is_empty());
    assert_eq!(label_state(&dark, &beside).missing.as_deref(), Some("Nuke table was not read"));

    let mut comp = BTreeMap::new();
    comp.insert(RECORDED, Held::Value(1));
    comp.insert(part_key(3, 0), Held::Value(30));
    comp.insert(part_key(3, 1), Held::Value(10));
    comp.insert(part_key(5, 0), Held::Value(20));
    comp.insert(part_key(5, 1), Held::Missing(Arc::from("Ore count was not recorded")));
    let comp_state = state(&COMPOSITE_SERIES, &comp);
    let comp_labeled = label_state(&comp_state, &beside);
    assert!(comp_labeled.table.position(&RowKey::from("KAA#3:0")).is_some());
    assert!(comp_labeled.table.position(&RowKey::from("KAA#3:1")).is_some());

    let mix_look = MixLook {
        measure: "Stockpile",
        format: widget_data::Format::Integer,
        form: MixForm::Shares,
        names: Names::Columns(&COMPOSITE_SERIES),
        absent: "No stock of this good at this hour.",
        parts: &[],
        presence: &[],
    };
    let opts = crate::Options::of(OPTIONS, Vec::new()).unwrap();
    let model = mix(&mix_look, &opts, &comp_labeled, &beside, 10).unwrap();
    let whole_col = model.rows.column(widget_models::bars::col::WHOLE).unwrap();
    let p0_col = model.rows.column(&format!("{}0", widget_models::bars::col::PART)).unwrap();
    let p1_col = model.rows.column(&format!("{}1", widget_models::bars::col::PART)).unwrap();
    let kaa = model.rows.position(&RowKey::from("KAA#3")).unwrap();
    let kbb = model.rows.position(&RowKey::from("KBB#5")).unwrap();
    assert_eq!(model.rows.cell(kaa, whole_col).value(), Some(&Value::known(Fixed::integer(40))));
    assert_eq!(model.rows.cell(kaa, p0_col).value(), Some(&Value::known(Fixed::integer(30))));
    assert_eq!(model.rows.cell(kaa, p1_col).value(), Some(&Value::known(Fixed::integer(10))));
    assert!(matches!(model.rows.cell(kbb, whole_col).value(), Some(Value::NotRecorded(why)) if why.as_str().contains("Ore count")), "a missing part makes the whole not recorded with its reason");

    let mut slot0_comp = BTreeMap::new();
    slot0_comp.insert(RECORDED, Held::Value(1));
    slot0_comp.insert(part_key(0, 11), Held::Value(7));
    let slot0_state = state(&SINGLE_COL_COMPOSITE, &slot0_comp);
    let regions_side = crate::Side::Read(labels(&[("#11", Some("Northern Reach"), 2)]));
    let slot0_countries = labels(&[("KZZ#0", Some("Zedland"), 1)]);
    let two_reads = [LABELS, crate::Read { dataset: &REGIONS, params: &[] }];
    let two_sides = [crate::Side::Read(slot0_countries), regions_side];
    let two_beside = crate::Beside::new(&two_reads, &two_sides);
    let stacked_look = MixLook {
        measure: "Units",
        format: widget_data::Format::Integer,
        form: MixForm::Stacked,
        names: Names::Labels(&REGIONS),
        absent: "No units in this region.",
        parts: &[],
        presence: &[],
    };
    let stacked = mix(&stacked_look, &opts, &slot0_state, &two_beside, 10).unwrap();
    assert_eq!(stacked.spec.0.form, widget_models::bars::Form::Stacked);
    assert_eq!(stacked.rows.len(), 1);
    assert!(stacked.rows.position(&RowKey::from("KZZ#0")).is_some(), "slot 0 in a 1-column composite series is still recovered via KEY");
    assert_eq!(&*stacked.rows.columns()[stacked.rows.column(&format!("{}11", widget_models::bars::col::PART)).unwrap()].label, "Northern Reach");

    let quiet_countries = labels(&[("KZZ#0", Some("Zedland"), 1), ("KYY#4", Some("Yonder"), 2)]);
    let quiet_sides = [crate::Side::Read(quiet_countries), crate::Side::Read(labels(&[("#11", Some("Northern Reach"), 2)]))];
    let quiet_beside = crate::Beside::new(&two_reads, &quiet_sides);
    let following = |tag: &str| crate::Options::of(OPTIONS, [("follow".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
    let pinned = |model: &widget_models::bars::BarsModel, tag: &str, column: &str| model.rows.cell(model.rows.position(&RowKey::from(tag)).expect("the followed country is pinned"), model.rows.column(column).unwrap()).clone();
    let quiet = mix(&stacked_look, &following("KYY"), &slot0_state, &quiet_beside, 10).unwrap();
    assert_eq!(pinned(&quiet, "KYY", widget_models::bars::col::NAME), Cell::Text(TextValue::from_option(Some("Yonder"), Reason::new("no name").unwrap())), "a followed country with no reading is named as its ranked rows are, never by its tag");
    assert!(matches!(pinned(&quiet, "KYY", widget_models::bars::col::ART), Cell::Art(art) if art.handle.contains("KYY")), "and keeps its flag");
    assert!(matches!(pinned(&quiet, "KYY", widget_models::bars::col::WHOLE).value(), Some(Value::NotRecorded(_))), "its reading is not recorded");
    let unheld = mix(&stacked_look, &following("KXX"), &slot0_state, &quiet_beside, 10).unwrap();
    assert!(matches!(pinned(&unheld, "KXX", widget_models::bars::col::NAME), Cell::Text(TextValue::NotRecorded(_))), "a tag no country holds has no recorded name");

    static READS_ONE: &[crate::Read] = &[crate::Read { dataset: &COMPOSITE_SERIES, params: &[] }, LABELS];
    static READS_TWO: &[crate::Read] = &[crate::Read { dataset: &COMPOSITE_SERIES, params: &[] }, LABELS, crate::Read { dataset: &REGIONS, params: &[] }];
    static READS_TABLE: &[crate::Read] = &[crate::Read { dataset: &dataset::catalogue::ARMY, params: &[] }, LABELS];
    let bars_series_ok = View {
        kind: "test",
        view: "race-ok",
        title: "Race",
        group: "Test",
        label: "Race",
        family: crate::Family::Bars,
        reads: READS_ONE,
        options: OPTIONS,
        program: Program::Bars(|_| widget_models::bars::Bind::race("grain")),
        choose: None,
    };
    let bars_series_two_beside = View { reads: READS_TWO, ..bars_series_ok };
    let bars_table_one_beside = View { reads: READS_TABLE, ..bars_series_ok };
    assert_eq!(bars_series_ok.hosted(), Ok(()));
    assert!(matches!(bars_series_two_beside.hosted(), Err(ViewError::Beside { dataset: "test.regions", .. })));
    assert!(matches!(bars_table_one_beside.hosted(), Err(ViewError::Beside { dataset: "world.countries", .. })));
}

#[test]
fn a_history_timeline_names_lanes_and_runs_from_labels_nests_lanes_draws_one_hour_events_and_adds_a_figure() {
    use widget_models::timeline::{L, R, Shape, lane_of, pick, run_key};
    let mut out = dataset::stream_out::HistoryOut::new();
    let mut decoder = dataset::stream::Decoder::default();
    let gains: Vec<(i32, crate::window::Gain)> = (0..=15)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            if (2..=6).contains(&hour) {
                out.present(100, 11, 1, hour == 2);
            } else {
                out.absent(100);
            }
            if hour == 5 {
                out.present(101, 12, 2, true);
            } else {
                out.absent(101);
            }
            if hour >= 8 {
                out.present(102, 13, 3, hour == 8);
            } else {
                out.absent(102);
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, crate::window::Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
        })
        .collect();
    let window = crate::window::Window::new(crate::window::Base::History { from: 0 }, 0, 15, gains.clone());

    let mut lane_table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let known = |s: &str| Cell::Text(TextValue::from_option(Some(s), Reason::new("no name").unwrap()));
    let role_paint = dataset::Identity::unknown("KBB", "no identity").paint;
    lane_table.push(RowKey::from("KAA#10"), vec![known("Kandor"), Cell::Paint(Paint::Series(1)), Cell::Art(widget_data::Art::new("flag-chain/1/KAA", "KAA")), known("KAA")]).unwrap();
    lane_table.push(RowKey::from("KBB#11"), vec![known("Brell"), Cell::Paint(role_paint), Cell::Art(widget_data::Art::new("flag-chain/1/KBB", "KBB")), known("KBB")]).unwrap();
    lane_table.push(RowKey::from("KCC#12"), vec![known("Covet"), Cell::Paint(Paint::Series(3)), Cell::Empty, known("KCC")]).unwrap();

    let run_labels = labels(&[("#100", Some("Vassal Pact"), 4), ("#101", Some("Border Flash"), 5)]);
    let reads = [crate::series::LABELS, crate::Read { dataset: &REGIONS, params: &[] }];
    let sides = [crate::Side::Read(Arc::new(State::new(lane_table))), crate::Side::Read(run_labels)];
    let beside = crate::Beside::new(&reads, &sides);

    let look = crate::history::Look {
        kind: Some(|run| if run.key == 100 { Some(Paint::Series(7)) } else { None }),
        parent: Some(|lane| match lane {
            11 | 12 => Some(10),
            _ => None,
        }),
        figure: Some(|run, _| (run.key == 100).then(|| "64%".to_owned())),
        ..crate::history::Look::of(&dataset::countries::COUNTRIES, &REGIONS, |run| run.key)
    };

    let model = crate::history::timeline(&look, &beside, &crate::window::Slice { window: Arc::clone(&window), through: 10 }, 10).unwrap();
    let lane_keys: Vec<&str> = model.lanes.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(lane_keys, ["lane10", "lane11", "lane12", "lane13"], "parent lane 10 is added above its children 11 and 12, followed by unparented lane 13");
    let l10 = model.lanes.position(&RowKey::from("lane10")).unwrap();
    let l11 = model.lanes.position(&RowKey::from("lane11")).unwrap();
    let l13 = model.lanes.position(&RowKey::from("lane13")).unwrap();
    assert_eq!(model.lanes.cell(l10, L::Name.at()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Kandor"));
    assert_eq!(model.lanes.cell(l10, L::Swatch.at()), &Cell::Paint(Paint::Series(1)));
    assert_eq!(model.lanes.cell(l10, L::Flag.at()).art().map(|a| a.handle.as_ref()), Some("flag-chain/1/KAA"));
    assert!(widget_models::timeline::opens_of(&model.lanes.rows()[l10]).is_some(), "parent lane opens");
    assert_eq!(model.lanes.cell(l11, L::Parent.at()), &Cell::Key(RowKey::from("lane10")));
    assert_eq!(model.lanes.cell(l11, L::Swatch.at()), &Cell::Empty, "Paint::Role is never passed as lane swatch");
    assert!(matches!(model.lanes.cell(l13, L::Name.at()), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("world.countries holds no country")), "missing lane label is NotRecorded with reason, never an id");

    let r100 = model.runs.row(&run_key("lane11", "100@2#1")).expect("bar run 100");
    let r101 = model.runs.row(&run_key("lane12", "101@5#2")).expect("event run 101");
    let r102 = model.runs.row(&run_key("lane13", "102@8#3")).expect("unlabeled run 102");
    assert_eq!(lane_of(r100), Some(&RowKey::from("lane11")));
    assert_eq!(pick(widget_models::timeline::SHAPES, &r100.cells[R::Shape.at()]), Some(Shape::Bar));
    assert_eq!(r100.cells[R::Paint.at()], Cell::Paint(Paint::Series(7)), "run kind sets paint");
    assert_eq!(r100.cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Vassal Pact (64%)"), "figure appears in the run's label");
    assert_eq!(pick(widget_models::timeline::SHAPES, &r101.cells[R::Shape.at()]), Some(Shape::Event), "a one-hour run is drawn as an event");
    assert_eq!(r101.cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Border Flash"));
    assert!(matches!(&r102.cells[R::Label.at()], Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("test.regions holds no name")), "missing run label is NotRecorded with reason, never an id");

    let flat_look = crate::history::Look::of(&dataset::countries::COUNTRIES, &REGIONS, |run| run.key);
    let mut stepped = crate::history::timeline(&flat_look, &beside, &crate::window::Slice { window: Arc::clone(&window), through: 5 }, 5).unwrap();
    let r101_open = stepped.runs.row(&run_key("lane12", "101@5#2")).unwrap();
    assert_eq!(pick(widget_models::timeline::SHAPES, &r101_open.cells[R::Shape.at()]), Some(Shape::Bar), "while open at hour 5, it is still a bar");
    crate::history::step(&flat_look, &beside, &mut stepped, &gains, 6).unwrap();
    let r101_closed = stepped.runs.row(&run_key("lane12", "101@5#2")).unwrap();
    assert_eq!(pick(widget_models::timeline::SHAPES, &r101_closed.cells[R::Shape.at()]), Some(Shape::Event), "when it closes after one hour at step 6, it becomes an event");
    let projected6 = crate::history::timeline(&flat_look, &beside, &crate::window::Slice { window: Arc::clone(&window), through: 6 }, 6).unwrap();
    assert_eq!(*stepped, *projected6, "stepped timeline with labels and 1-hour event equals freshly projected timeline");

    let mut nested = crate::history::timeline(&look, &beside, &crate::window::Slice { window: Arc::clone(&window), through: 3 }, 3).unwrap();
    crate::history::step(&look, &beside, &mut nested, &gains, 6).unwrap();
    let nested6 = crate::history::timeline(&look, &beside, &crate::window::Slice { window: Arc::clone(&window), through: 6 }, 6).unwrap();
    assert_eq!(*nested, *nested6, "stepping a newly entering child lane under an existing parent matches fresh projection");
    crate::history::step(&look, &beside, &mut nested, &gains, 10).unwrap();
    assert_eq!(*nested, *model, "stepping an unparented lane alongside nested lanes matches fresh projection");
}

const BELOW: &str = "Some of these losses have no recorded country, so this is the least it lost";

#[test]
fn a_lower_bound_is_kept_as_at_least_at_every_zoom_and_said_plain_never_as_a_break_or_an_exact_value() {
    use widget_models::time_chart::Answer;
    let mut source = series_hours(0, 63, |hour, out| {
        out.lit();
        match hour {
            0 => out.set(3, Stored::Value(10)),
            12 => out.set(3, Stored::AtLeast(15, Arc::from(BELOW))),
            30 => out.set(3, Stored::AtLeast(18, Arc::from(BELOW))),
            50 => out.set(3, Stored::Value(30)),
            _ => {}
        }
    });
    let side = || crate::Side::Read(holders_state(&[("AAA", 3, 0, None, "Alpha", 1)]));
    let all = vec![("top".to_owned(), OptionValue::Count(None))];
    let lines = lines_with(side(), all);
    let alpha = RowKey::from("AAA");
    for shift in [0, 4] {
        let mut played = Played::open(&mut source, 0, 25, shift);
        let mut stepped = crate::series::chart(&score_look(), &lines, &played.slice(25), 25).unwrap();
        let gains = played.extend(&mut source, 63);
        crate::series::step(&score_look(), &lines, &played.slice(63), &mut stepped, &gains, 63).unwrap();
        let projected = crate::series::chart(&score_look(), &lines, &played.slice(63), 63).unwrap();
        assert_eq!(*stepped, *projected, "shift {shift}: a lower bound steps in as a projection draws it");
        if shift != 0 {
            continue;
        }
        for hour in [33, 40] {
            match projected.answer(&alpha, hour) {
                Some(Answer::At { value: value @ Value::Partial { bound: widget_data::Bound::AtLeast, .. }, .. }) => {
                    assert_eq!(value.measured(), Some(Fixed::from(18)), "shift {shift} hour {hour}: the bound's figure");
                    let printed = widget_data::fact::printed(&value, &widget_data::Format::Integer);
                    assert_eq!(printed.spoken, "18", "shift {shift} hour {hour}: the spoken text is the plain figure");
                    assert!(matches!(widget_data::tooltip::TipValue::of(&printed), widget_data::tooltip::TipValue::Partial { ref reason, .. } if reason.as_str() == BELOW), "shift {shift} hour {hour}: the tooltip keeps the bound and its reason typed");
                }
                other => panic!("shift {shift} hour {hour}: a lower bound is read as at least, never exact nor missing: {other:?}"),
            }
        }
        assert!(matches!(projected.answer(&alpha, 55), Some(Answer::At { value: Value::Known(_), .. })), "an exact value after the bound is exact again");
    }
    let played = Played::open(&mut source, 0, 63, 4);
    let coarse = crate::series::chart(&score_look(), &lines, &played.slice(63), 63).unwrap();
    let flags = held_flags(&coarse, "AAA", 5);
    assert!(flags & flag::PARTIAL != 0 && flags & flag::EXACT != 0 && flags & flag::VALUE != 0, "a bucket holding exact hours and lower bounds is drawn as held, partly at least: {flags:#b}");
    assert_eq!(flags & (flag::MISSING | flag::BREAK_BEFORE | flag::BREAK_AFTER), 0, "a lower bound never breaks the line: {flags:#b}");
    for (hour, extents) in [(20, (15.0, 18.0)), (33, (18.0, 18.0))] {
        match coarse.answer(&alpha, hour) {
            Some(Answer::Held { sum, exact, .. }) => {
                assert!(sum.is_partial() && !sum.is_exact() && sum.has_value(), "hour {hour}: a bucket of lower bounds only is all partial and unbroken: {sum:?}");
                assert_eq!(exact.map(|(lo, hi)| (lo.approx_f64(), hi.approx_f64())), Some(extents), "hour {hour}: its extents are the stored bounds");
            }
            other => panic!("hour {hour}: a coarse bucket of lower bounds is held: {other:?}"),
        }
    }
}

#[test]
fn a_view_declares_its_axis_as_fixed_bounds_from_zero_or_fitted_and_a_step_keeps_it() {
    use crate::series::{Axis, chart_with, step};
    let look = crate::series::Look { measure: "Made-up share", format: widget_data::Format::RecordedPercent(3), decimals: 3, step: true, absent: NO_ROW };
    let mut source = series_hours(0, 40, |hour, out| {
        out.lit();
        out.set(3, Stored::Value(40_000 + i64::from(hour) * 100));
    });
    let lines = lines_with(crate::Side::Read(holders_state(&[("AAA", 3, 0, None, "Alpha", 1)])), vec![("top".to_owned(), OptionValue::Count(None))]);
    let bounds = |axis: Axis, played: &Played, at: i32| {
        let rule = chart_with(&look, axis, &lines, &played.slice(at), at).unwrap().spec().axis.clone();
        (rule.min.map(Fixed::approx_f64), rule.max.map(Fixed::approx_f64), rule.full.map(Fixed::approx_f64))
    };
    let mut played = Played::open(&mut source, 0, 20, 0);
    assert_eq!(bounds(Axis::Fixed { min: 0, max: 100_000 }, &played, 20), (Some(0.0), Some(100.0), None), "a fixed axis in stored units at the look's decimals: 0 to 100%");
    assert_eq!(bounds(Axis::Fixed { min: -100_000, max: 100_000 }, &played, 20), (Some(-100.0), Some(100.0), None), "a signed fixed axis");
    assert_eq!(bounds(Axis::FromZero, &played, 20), (Some(0.0), None, None), "from zero fixes only the bottom");
    assert_eq!(bounds(Axis::Fitted, &played, 20), (None, None, None), "fitted is today's rule");
    assert_eq!(crate::series::chart(&look, &lines, &played.slice(20), 20).unwrap().spec().axis, widget_models::time_chart::AxisRule::default(), "a view that declares nothing is fitted");
    assert!(chart_with(&look, Axis::Fixed { min: 5, max: 5 }, &lines, &played.slice(20), 20).is_err_and(|why| why.to_string().contains("fixed axis")), "an empty fixed axis is refused by name");
    let axis = Axis::Fixed { min: 0, max: 100_000 };
    let mut stepped = chart_with(&look, axis, &lines, &played.slice(20), 20).unwrap();
    let gains = played.extend(&mut source, 40);
    step(&look, &lines, &played.slice(40), &mut stepped, &gains, 40).unwrap();
    assert_eq!(*stepped, *chart_with(&look, axis, &lines, &played.slice(40), 40).unwrap(), "a step keeps the declared axis");
}

static POWER: dataset::Descriptor = dataset::Descriptor {
    name: "test.power",
    version: 1,
    title: "Invented power",
    shape: dataset::Shape::Series,
    key: "(slot << 32) | part",
    columns: &[dataset::ColumnSpec::new("power", dataset::CellKind::Value, "power").label("Power"), dataset::ColumnSpec::new("most", dataset::CellKind::Value, "most").label("Maximum")],
    cadence: dataset::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "none",
};
static WITH_CEILING: crate::series::Parts = crate::series::Parts { drawn: &[(0, widget_models::time_chart::Role::Primary), (1, widget_models::time_chart::Role::Ceiling)], ..crate::series::Parts::lines(crate::series::Names::Columns(&POWER)) };
static WITH_COMPARISON: crate::series::Parts = crate::series::Parts { drawn: &[(0, widget_models::time_chart::Role::Primary), (1, widget_models::time_chart::Role::Comparison)], ..crate::series::Parts::lines(crate::series::Names::Columns(&POWER)) };

#[test]
fn several_countries_are_each_drawn_with_their_parts_in_one_colour_and_a_role_decides_each_parts_stroke() {
    use crate::series::{EACH_OPTIONS, Lines, chart, part_key, step};
    use widget_models::time_chart::Role;
    let mut source = series_hours(0, 30, |hour, out| {
        out.lit();
        let alpha = if hour < 15 { 3 } else { 7 };
        if hour == 15 {
            out.gone(part_key(3, 0));
            out.gone(part_key(3, 1));
        }
        out.set(part_key(alpha, 0), Stored::Value(10 + i64::from(hour)));
        out.set(part_key(alpha, 1), Stored::Value(50));
        out.set(part_key(5, 0), Stored::Value(7));
        out.set(part_key(5, 1), Stored::Value(9));
        out.set(part_key(9, 0), Stored::Value(1));
    });
    let side = crate::Side::Read(holders_state(&[("AAA", 3, 0, Some(14), "Alpha", 1), ("AAA", 7, 15, None, "Alpha", 1), ("BBB", 5, 0, None, "Beta", 2), ("CCC", 9, 0, None, "Gamma", 3)]));
    let reads = [crate::series::HOLDERS];
    let sides = [side];
    let beside = crate::Beside::new(&reads, &sides);
    let options = |countries: &[&str], country: Option<&str>| {
        let mut given = vec![("countries".to_owned(), OptionValue::Countries(countries.iter().map(|&t| Arc::from(t)).collect()))];
        given.extend(country.map(|tag| ("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))));
        crate::Options::of(EACH_OPTIONS, given).unwrap()
    };
    let looks = |m: &widget_models::time_chart::TimeChartModel| m.keys().map(|k| (k.as_str().to_owned(), m.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()), m.role(k), m.paint(k))).collect::<Vec<_>>();
    let mut played = Played::open(&mut source, 0, 20, 0);
    let several = Lines::each(&options(&["AAA", "BBB"], Some("CCC")), &beside, &WITH_CEILING);
    let mut model = chart(&score_look(), &several, &played.slice(20), 20).unwrap();
    assert_eq!(
        looks(&model),
        [
            ("AAA~part0".to_owned(), Some("Alpha · Power".to_owned()), Role::Primary, Paint::Series(1)),
            ("AAA~part1".to_owned(), Some("Alpha · Maximum".to_owned()), Role::Ceiling, Paint::Series(1)),
            ("BBB~part0".to_owned(), Some("Beta · Power".to_owned()), Role::Primary, Paint::Series(2)),
            ("BBB~part1".to_owned(), Some("Beta · Maximum".to_owned()), Role::Ceiling, Paint::Series(2)),
        ],
        "each chosen country with each part, in its country's colour, the part's role deciding its stroke; the header country is not added to a chosen comparison"
    );
    let gains = played.extend(&mut source, 30);
    step(&score_look(), &several, &played.slice(30), &mut model, &gains, 30).unwrap();
    let projected = chart(&score_look(), &several, &played.slice(30), 30).unwrap();
    assert_eq!(*model, *projected, "a comparison steps as it projects");
    let mut early = Played::open(&mut source, 0, 10, 0);
    let mut before = chart(&score_look(), &several, &early.slice(10), 10).unwrap();
    let gains = early.extend(&mut source, 20);
    assert!(step(&score_look(), &several, &early.slice(20), &mut before, &gains, 20).is_err_and(|why| why.to_string().contains("projected again")), "a holder change inside the stepped hours projects again");
    let power = |m: &widget_models::time_chart::TimeChartModel, hour: i32| match m.answer(&RowKey::from("AAA~part0"), hour) {
        Some(widget_models::time_chart::Answer::At { value, .. }) => value.measured(),
        other => panic!("Alpha's power at {hour}: {other:?}"),
    };
    assert_eq!((power(&projected, 10), power(&projected, 20)), (Some(Fixed::from(20)), Some(Fixed::from(30))), "a country's part follows it from slot to slot");
    let overlap = [crate::Side::Read(holders_state(&[("AAA", 3, 0, Some(15), "Earlier", 1), ("AAA", 7, 15, None, "Later", 3), ("BBB", 5, 0, None, "Beta", 2)]))];
    let pinned = Lines::each(&options(&["AAA#3", "BBB"], None), &crate::Beside::new(&reads, &overlap), &WITH_CEILING);
    let pinned = chart(&score_look(), &pinned, &played.slice(30), 30).unwrap();
    assert_eq!(score_at(&pinned, "AAA#3~part0", 10), Some(Some(Fixed::from(20))));
    assert!(is_absent(pinned.answer(&RowKey::from("AAA#3~part0"), 20)));
    let followed = chart(&score_look(), &Lines::each(&options(&[], Some("BBB")), &beside, &WITH_CEILING), &played.slice(30), 30).unwrap();
    assert_eq!(
        looks(&followed).into_iter().map(|(k, n, r, _)| (k, n, r)).collect::<Vec<_>>(),
        [("part0".to_owned(), Some("Power".to_owned()), Role::Primary), ("part1".to_owned(), Some("Maximum".to_owned()), Role::Ceiling)],
        "with no countries chosen it follows the header's country, as the parts of one country"
    );
    let one = chart(&score_look(), &Lines::each(&options(&["CCC"], Some("BBB")), &beside, &WITH_CEILING), &played.slice(30), 30).unwrap();
    assert_eq!(one.keys().map(|k| k.as_str().to_owned()).collect::<Vec<_>>(), ["part0"], "one chosen country is its parts, ahead of the header's");
    let roles = |m: &widget_models::time_chart::TimeChartModel| m.keys().map(|k| m.role(k)).collect::<Vec<_>>();
    let lone = chart(&score_look(), &Lines::each(&options(&[], Some("AAA")), &beside, &WITH_COMPARISON), &played.slice(30), 30).unwrap();
    assert_eq!(roles(&lone), [Role::Primary, Role::Primary], "one country's parts differ by colour, so a comparison part is drawn as a value");
    let pair = chart(&score_look(), &Lines::each(&options(&["AAA", "BBB"], None), &beside, &WITH_COMPARISON), &played.slice(30), 30).unwrap();
    assert_eq!(roles(&pair), [Role::Primary, Role::Comparison, Role::Primary, Role::Comparison], "beside other countries a part sharing its country's colour is drawn in its role");
    assert!(chart(&score_look(), &Lines::each(&options(&[], None), &beside, &WITH_CEILING), &played.slice(30), 30).is_err(), "nothing chosen and no header country is refused");
    assert!(chart(&score_look(), &Lines::each(&options(&["ZZA", "ZZB"], None), &beside, &WITH_CEILING), &played.slice(30), 30).is_err_and(|why| why.to_string().contains("ZZA")), "chosen countries never held are refused by name");
}

#[test]
fn army_size_and_factories_views_select_all_measures_modes_and_attribution() {
    use crate::series::part_key;
    let mut army_table = Table::new(vec![
        Column::new("name", "name"),
        Column::new("paint", "paint"),
        Column::new("art", "art"),
        Column::new("battalions", "Battalions"),
        Column::new("support", "Support Companies"),
        Column::new("divisions", "Divisions"),
        Column::new("manpower", "Fielded Manpower"),
        Column::new("strength", "Strength").format(widget_data::Format::Number(widget_data::NumberFormat::new(2))),
        Column::new("equipment", "Equipment Value"),
        Column::new("part:infantry", "Infantry"),
        Column::new("part:armour", "Armour"),
        Column::new("tag", "Tag"),
    ]);
    let n = |v: i64| Cell::Value(Value::known(Fixed::integer(i128::from(v))));
    let s = |v: i64| Cell::Value(Value::known(Fixed::new(i128::from(v), 5).unwrap()));
    let nm = |t: &str| Cell::Text(TextValue::from_option(Some(t), Reason::new("no name").unwrap()));
    army_table.push(RowKey::from("KAA#3"), vec![nm("Kandor"), Cell::Paint(Paint::Series(0)), Cell::Empty, n(40), n(9), n(4), n(30_000), s(900_000), s(70_000_000), n(30), n(10), nm("KAA")]).unwrap();
    army_table.push(RowKey::from("KBB#5"), vec![nm("Brelen"), Cell::Paint(Paint::Series(1)), Cell::Empty, n(20), n(12), n(6), n(50_000), s(1_500_000), s(40_000_000), n(15), n(5), nm("KBB")]).unwrap();
    let army_state = State::new(army_table);

    let race_view = find("army-size", "race").unwrap();
    let Program::Bars(race_bind) = race_view.program else { panic!("army-size/race is Bars") };
    let colours = Arc::new([("KAA#3".to_owned(), [30, 90, 160])].into());
    let customised = race_view.options(Vec::new()).unwrap().with_country_colours(Some(colours));
    let race = widget_models::bars::project(&race_bind(&customised), &army_state.table, 5).unwrap();
    let paint = race.rows.column(widget_models::bars::col::PAINT).unwrap();
    let paint_of = |key: &str| race.rows.cell(race.rows.position(&RowKey::from(key)).unwrap(), paint).paint();
    assert_eq!(paint_of("KAA#3"), Some(Paint::rgb([30, 90, 160])));
    assert_eq!(paint_of("KBB#5"), Some(Paint::Series(1)));
    for (measure, first_key, expected) in [
        ("battalions", "KAA#3", Fixed::integer(40)),
        ("divisions", "KBB#5", Fixed::integer(6)),
        ("manpower", "KBB#5", Fixed::integer(50_000)),
        ("strength", "KBB#5", Fixed::new(1_500_000, 5).unwrap()),
        ("support", "KBB#5", Fixed::integer(12)),
        ("equipment", "KAA#3", Fixed::integer(700)),
    ] {
        let opts = race_view.options([("measure".to_owned(), OptionValue::Choice(Arc::from(measure)))]).unwrap();
        let model = widget_models::bars::project(&race_bind(&opts), &army_state.table, 5).unwrap();
        assert_eq!(model.rows.rows()[0].key.as_str(), first_key, "{measure} ranks highest first");
        assert_eq!(cell_of(&model, first_key, widget_models::bars::col::VALUE).measured(), Some(expected), "{measure} value");
    }
    let stacked_opts = race_view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("battalions"))), ("byType".to_owned(), OptionValue::Toggle(true))]).unwrap();
    let stacked = widget_models::bars::project(&race_bind(&stacked_opts), &army_state.table, 5).unwrap();
    assert_eq!(parts_of(&stacked).len(), 2, "byType splits battalion race bars by unit group");
    let action_col = stacked.rows.column(widget_models::bars::col::ACTION).unwrap();
    let country_col = stacked.rows.column(widget_models::bars::col::COUNTRY).unwrap();
    assert_eq!(
        (stacked.rows.cell(0, action_col).text(), stacked.rows.cell(0, country_col).text().and_then(TextValue::text).map(|t| t.as_str())),
        (None, Some("KAA")),
        "a race bar opens no popup: its parts and hover already show the breakdown, so a click shows its country"
    );

    let mix_view = find("army-size", "mix").unwrap();
    let Program::Bars(mix_bind) = mix_view.program else { panic!("army-size/mix is Bars") };
    let mix_opts = mix_view.options(Vec::new()).unwrap();
    let mix_model = widget_models::bars::project(&mix_bind(&mix_opts), &army_state.table, 5).unwrap();
    assert_eq!(cell_of(&mix_model, "KAA#3", widget_models::bars::col::WHOLE).measured(), Some(Fixed::integer(40)), "the mix follows the chosen measure, line battalions by default");
    assert_eq!(mix_model.rows.rows()[0].key.as_str(), "KAA#3", "rows run by their total");
    let shared = widget_models::bars::project(&mix_bind(&mix_view.options([("showAs".to_owned(), OptionValue::Choice(Arc::from("share"))), ("barLabels".to_owned(), OptionValue::Toggle(false))]).unwrap()), &army_state.table, 5).unwrap();
    assert!(mix_model.spec.0.counts && mix_model.spec.0.segment_labels, "a new mix draws stacks as long as their totals, as every mix does, with each part's share on it");
    assert!(!shared.spec.0.counts && !shared.spec.0.segment_labels, "Show As Share and Labels On Bars reach the bars");
    let manpower = widget_models::bars::project(&mix_bind(&mix_view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("manpower")))]).unwrap()), &army_state.table, 5).unwrap();
    let said = manpower.spec.0.empty.as_ref().map(|e| (e.label(), e.why().map(|why| why.as_str())));
    assert_eq!((manpower.rows.len(), said), (0, Some((crate::army_size::NO_BREAKDOWN, Some(crate::army_size::no_breakdown("Fielded Manpower").as_str())))), "a measure without parts says so in a short label instead of drawing grey bars, and why beneath it");
    assert_eq!(manpower.spec.0.empty.as_ref().and_then(|e| e.pick()), Some(&crate::army_size::broken_down()), "and offers the measure that has one as its one control");
    assert_eq!(crate::unoffered(mix_view, "manpower"), Some(crate::NO_PARTS));
    let support_mix = widget_models::bars::project(&mix_bind(&mix_view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("support")))]).unwrap()), &army_state.table, 5).unwrap();
    assert_eq!(cell_of(&support_mix, "KAA#3", widget_models::bars::col::WHOLE).measured(), Some(Fixed::integer(9)), "and counts support companies when they are chosen");
    let mix_action_col = mix_model.rows.column(widget_models::bars::col::ACTION).unwrap();
    let mix_country_col = mix_model.rows.column(widget_models::bars::col::COUNTRY).unwrap();
    assert_eq!((mix_model.rows.cell(0, mix_action_col).text(), mix_model.rows.cell(0, mix_country_col).text().and_then(TextValue::text).map(|t| t.as_str())), (None, Some("KAA")), "a mix row opens no popup either and shows its country");

    let army_lines = find("army-size", "lines").unwrap();
    let host_opts = army_lines.options([("countFor".to_owned(), OptionValue::Choice(Arc::from("host"))), ("measure".to_owned(), OptionValue::Choice(Arc::from("strength")))]).unwrap();
    assert_eq!(army_lines.sources(&host_opts).unwrap()[0].to_string(), "land.army?count=host&parts=none", "the lines read the race's instance, so a measure without parts reads none");
    let Program::TimeChart(army_step) = army_lines.program else { panic!("army-size/lines is TimeChart") };
    let mut army_src = series_hours(0, 10, |hour, out| {
        out.lit();
        out.set(part_key(3, dataset::army::PART_BATTALIONS), Stored::Value(40 + i64::from(hour)));
        out.set(part_key(3, dataset::army::PART_DIVISIONS), Stored::Value(4));
        out.set(part_key(3, dataset::army::PART_MANPOWER), Stored::Value(30_000));
        out.set(part_key(3, dataset::army::PART_STRENGTH), Stored::Value(1_250_000));
    });
    let holders = holders_state(&[("KAA", 3, 0, None, "Kandor", 1)]);
    let reads = [crate::series::HOLDERS];
    let sides = [crate::Side::Read(holders)];
    let beside = crate::Beside::new(&reads, &sides);
    let played = Played::open(&mut army_src, 0, 10, 0);
    let m_str = (army_step.project)(&host_opts, &played.slice(10), &beside, 10).unwrap();
    assert_eq!(m_str.spec().measure.as_ref(), "Strength");
    match m_str.answer(&RowKey::from("KAA"), 10) {
        Some(widget_models::time_chart::Answer::At { value, .. }) => assert_eq!(value.measured(), Some(Fixed::new(1_250_000, 5).unwrap())),
        other => panic!("unexpected strength answer: {other:?}"),
    }
    let split_strength = army_lines.options([("measure".to_owned(), OptionValue::Choice(Arc::from("strength"))), ("split".to_owned(), OptionValue::Toggle(true)), ("endLabels".to_owned(), OptionValue::Toggle(false))]).unwrap();
    let m_str = (army_step.project)(&split_strength, &played.slice(10), &beside, 10).unwrap();
    assert!(!m_str.spec().split && !m_str.spec().end_labels, "a measure without parts offers no Split and keeps its End Labels choice: {:?}", m_str.spec());

    let (infantry, armour, cavalry) = (dataset::parts::series_id("infantry"), dataset::parts::series_id("armour"), dataset::parts::series_id("cavalry"));
    let mut parted_src = series_hours(0, 12, |hour, out| {
        out.lit();
        out.set(part_key(3, dataset::army::PART_BATTALIONS), Stored::Value(if hour < 8 { 40 } else { 30 }));
        out.set(part_key(3, infantry), Stored::Value(30));
        if hour < 8 {
            out.set(part_key(3, armour), Stored::Value(10));
        } else {
            out.gone(part_key(3, armour));
        }
        if hour >= 10 {
            out.set(part_key(3, cavalry), Stored::Value(2));
        }
        out.set(part_key(5, dataset::army::PART_BATTALIONS), Stored::Value(45));
        out.set(part_key(5, infantry), Stored::Value(5));
        out.set(part_key(5, armour), if hour == 11 { Stored::Missing(Arc::from("The battalions of a unit group were not recorded at this hour")) } else { Stored::Value(40) });
    });
    let army_reads = [crate::series::HOLDERS, crate::army_size::READ];
    let army_sides = [crate::Side::Read(holders_state(&[("KAA", 3, 0, None, "Kandor", 1), ("KBB", 5, 0, None, "Brelen", 2)])), crate::Side::Read(Arc::new(army_state))];
    let army_beside = crate::Beside::new(&army_reads, &army_sides);
    let split_opts = army_lines.options([("measure".to_owned(), OptionValue::Choice(Arc::from("battalions"))), ("split".to_owned(), OptionValue::Toggle(true))]).unwrap();
    assert_eq!(army_lines.sources(&split_opts).unwrap()[0].to_string(), "land.army?count=host&parts=line");
    let mut parted = Played::open(&mut parted_src, 0, 6, 0);
    let mut stepped = (army_step.project)(&split_opts, &parted.slice(6), &army_beside, 6).unwrap();
    let gains = parted.extend(&mut parted_src, 9);
    (army_step.step)(&split_opts, &parted.slice(9), &army_beside, &mut stepped, &gains, 9).unwrap();
    let at_nine = (army_step.project)(&split_opts, &parted.slice(9), &army_beside, 9).unwrap();
    assert_eq!(*stepped, *at_nine, "a split steps as it projects");
    let gains = parted.extend(&mut parted_src, 12);
    assert!((army_step.step)(&split_opts, &parted.slice(12), &army_beside, &mut stepped, &gains, 12).is_err_and(|why| why.to_string().contains("projected again")), "a part a drawn country takes up projects the chart again");
    let model = (army_step.project)(&split_opts, &parted.slice(12), &army_beside, 12).unwrap();
    assert!(model.spec().split && model.spec().measure.as_ref() == "Line Battalions" && !model.spec().end_labels, "{:?}", model.spec());
    let parts_of = |model: &widget_models::time_chart::TimeChartModel, tag: &str| {
        model.parts_of(&RowKey::from(tag)).map(|k| (model.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()), model.paint(k), model.role(k))).collect::<Vec<_>>()
    };
    assert_eq!(
        parts_of(&model, "KAA"),
        [(Some("Armour".to_owned()), Paint::Series(0), widget_models::time_chart::Role::Part), (Some("Infantry".to_owned()), Paint::Series(1), widget_models::time_chart::Role::Part), (None, Paint::Series(2), widget_models::time_chart::Role::Part)],
        "a country's unit groups follow its line, largest across the chart first and coloured in that order, named from land.army's part columns"
    );
    assert!(matches!(model.name(&RowKey::new(format!("KAA~part{cavalry}"))), Some(TextValue::NotRecorded(why)) if why.as_str().contains("land.army")), "a part land.army does not name at the hour is not recorded, saying where its name was looked for");
    assert_eq!(parts_of(&model, "KBB").into_iter().map(|(name, paint, _)| (name, paint)).collect::<Vec<_>>(), [(Some("Armour".to_owned()), Paint::Series(0)), (Some("Infantry".to_owned()), Paint::Series(1))], "one part has one colour in every country");
    let part_at = |tag: &str, part: u32, hour: i32| model.answer(&RowKey::new(format!("{tag}~part{part}")), hour);
    assert!(matches!(part_at("KAA", armour, 12), Some(widget_models::time_chart::Answer::Absent { .. })), "a group the country no longer fields is absent");
    assert!(matches!(part_at("KBB", armour, 11), Some(widget_models::time_chart::Answer::Listed { value: Value::NotRecorded(why), .. }) if why.as_str().contains("not recorded")), "a part not recorded says why: {:?}", part_at("KBB", armour, 11));
    let chosen = army_lines.options([("measure".to_owned(), OptionValue::Choice(Arc::from("battalions"))), ("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KBB")]))]).unwrap();
    let only = (army_step.project)(&chosen, &parted.slice(12), &army_beside, 12).unwrap();
    assert!(!only.spec().split);
    assert!(only.keys().all(|k| k.as_str().starts_with("KBB")), "a chosen country keeps its parts for the hover, and no other country's: {:?}", only.keys().collect::<Vec<_>>());
    assert_eq!(only.parts_of(&RowKey::from("KBB")).count(), 2);

    let fac_lines = find("factories", "lines").unwrap();
    let Program::TimeChart(fac_step) = fac_lines.program else { panic!("factories/lines is TimeChart") };
    let mut fac_src = series_hours(0, 10, |_, out| {
        out.lit();
        out.set(part_key(3, dataset::factories::series_part("all", dataset::factories::PART_BUILT).unwrap()), Stored::Value(18));
        out.set(part_key(3, dataset::factories::series_part("all", dataset::factories::PART_AVAILABLE).unwrap()), Stored::Value(13));
        out.set(part_key(3, dataset::factories::series_part("military+civilian", dataset::factories::PART_BUILT).unwrap()), Stored::Value(17));
        out.set(part_key(3, dataset::factories::series_part("naval", dataset::factories::PART_AVAILABLE).unwrap()), Stored::Value(2));
        out.set(part_key(3, dataset::factories::series_part("military", dataset::factories::PART_AVAILABLE).unwrap()), Stored::Value(7));
        out.set(part_key(3, dataset::factories::series_part("civilian", dataset::factories::PART_AVAILABLE).unwrap()), Stored::Value(4));
        out.set(part_key(3, dataset::factories::use_part(0)), Stored::Value(3));
        out.set(part_key(3, dataset::factories::own_built_part(2)), Stored::Value(9));
    });
    let fplayed = Played::open(&mut fac_src, 0, 10, 0);
    for (mode, label, expected) in [("available", "Available", 13), ("built", "Built", 18)] {
        let opts = fac_lines.options([("mode".to_owned(), OptionValue::Choice(Arc::from(mode)))]).unwrap();
        let model = (fac_step.project)(&opts, &fplayed.slice(10), &beside, 10).unwrap();
        assert_eq!(model.spec().measure.as_ref(), label);
        match model.answer(&RowKey::from("KAA"), 10) {
            Some(widget_models::time_chart::Answer::At { value, .. }) => assert_eq!(value.measured(), Some(Fixed::integer(expected))),
            other => panic!("unexpected factory {mode} answer: {other:?}"),
        }
    }
    for (mode, types, expected) in [("built", "military+civilian", 17), ("available", "naval", 2)] {
        let opts = fac_lines.options([("mode".to_owned(), OptionValue::Choice(Arc::from(mode))), ("types".to_owned(), OptionValue::Choice(Arc::from(types)))]).unwrap();
        let model = (fac_step.project)(&opts, &fplayed.slice(10), &beside, 10).unwrap();
        match model.answer(&RowKey::from("KAA"), 10) {
            Some(widget_models::time_chart::Answer::At { value, .. }) => assert_eq!(value.measured(), Some(Fixed::integer(expected)), "{types} {mode}: the line is the chosen types' own count"),
            other => panic!("unexpected factory {types} {mode} answer: {other:?}"),
        }
    }
    let split = fac_lines.options([("split".to_owned(), OptionValue::Toggle(true)), ("endLabels".to_owned(), OptionValue::Toggle(true)), ("log".to_owned(), OptionValue::Toggle(true))]).unwrap();
    let model = (fac_step.project)(&split, &fplayed.slice(10), &beside, 10).unwrap();
    assert!(model.spec().split && !model.spec().end_labels && !model.spec().log, "Split hides End Labels and Log Scale: {:?}", model.spec());
    let parts: Vec<(String, Option<Fixed>)> = model
        .parts_of(&RowKey::from("KAA"))
        .map(|k| {
            let name = model.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()).unwrap_or_default();
            let value = match model.answer(k, 10) {
                Some(widget_models::time_chart::Answer::At { value, .. }) => value.measured(),
                _ => None,
            };
            (name, value)
        })
        .collect();
    assert_eq!(parts, [("Military".to_owned(), Some(Fixed::integer(7))), ("Naval".to_owned(), Some(Fixed::integer(2))), ("Civilian".to_owned(), Some(Fixed::integer(4)))], "the country's parts follow its line, which keeps its tag");
    assert!(model.keys().all(|k| k.as_str() == "KAA" || model.role(k) == widget_models::time_chart::Role::Part));

    let sources = find("factories", "sources").unwrap();
    let Program::TimeChart(sources_step) = sources.program else { panic!("factories/sources is TimeChart") };
    let layers = |side: &str| {
        let options = sources.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KAA")))), ("side".to_owned(), OptionValue::Choice(Arc::from(side)))]).unwrap();
        let model = (sources_step.project)(&options, &fplayed.slice(10), &beside, 10).unwrap();
        assert_eq!(model.spec().form, widget_models::time_chart::Form::Stacked);
        let named = |k: &RowKey| (model.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()).unwrap_or_default(), model.paint(k));
        model.keys().map(named).collect::<Vec<_>>()
    };
    assert_eq!(layers("Used"), [("Available".to_owned(), Paint::Series(3)), ("Consumer Goods".to_owned(), Paint::Series(7))], "one country's civilian factories over time, by where they go, named and coloured as the breakdown bars");
    assert_eq!(layers("From"), [("Own".to_owned(), Paint::Series(0))], "and by where they come from");
}

#[test]
fn a_lines_view_hands_its_chart_options_to_the_chart_and_reads_its_live_window_from_the_time_menu() {
    use crate::chart;
    use crate::series::part_key;
    let army_lines = find("army-size", "lines").unwrap();
    let Program::TimeChart(army_step) = army_lines.program else { panic!("army-size/lines is TimeChart") };
    let mut army_src = series_hours(0, 10, |hour, out| {
        out.lit();
        out.set(part_key(3, dataset::army::PART_BATTALIONS), Stored::Value(40 + i64::from(hour)));
    });
    let holders = holders_state(&[("KAA", 3, 0, None, "Kandor", 1)]);
    let reads = [crate::series::HOLDERS];
    let sides = [crate::Side::Read(holders)];
    let beside = crate::Beside::new(&reads, &sides);
    let played = Played::open(&mut army_src, 0, 10, 0);
    let spec_of = |options: &crate::Options| (army_step.project)(options, &played.slice(10), &beside, 10).unwrap().spec().clone();

    let defaults = army_lines.options(Vec::new()).unwrap();
    assert_eq!((army_step.trailing)(&defaults), None, "a new line chart grows from the campaign start");
    let spec = spec_of(&defaults);
    assert_eq!(spec.span, widget_models::time_chart::Span::All);
    assert!(spec.end_labels && !spec.log && spec.axis.min.is_none() && spec.axis.max.is_none(), "{spec:?}");
    assert_eq!(spec.unit.as_deref(), Some("Manpower"), "the unit sits at the plot's top left");

    let windows: Vec<(&str, Option<u32>)> = chart::WINDOWS.iter().map(|(key, _)| (*key, (army_step.trailing)(&army_lines.options([(chart::WINDOW.name.to_owned(), OptionValue::Choice(Arc::from(*key)))]).unwrap()))).collect();
    assert_eq!(windows, [(chart::START, None), (chart::YEAR, Some(365 * 24)), (chart::QUARTER, Some(92 * 24)), (chart::MONTH, Some(31 * 24))], "the time menu's Live windows");

    let set = army_lines
        .options([
            (chart::END_LABELS.name.to_owned(), OptionValue::Toggle(false)),
            (chart::LOG.name.to_owned(), OptionValue::Toggle(true)),
            (chart::AXIS.name.to_owned(), OptionValue::Choice(Arc::from(chart::CUSTOM))),
            (chart::FROM.name.to_owned(), OptionValue::Number(Some(-5))),
            (chart::TO.name.to_owned(), OptionValue::Number(Some(500))),
        ])
        .unwrap();
    let spec = spec_of(&set);
    assert!(!spec.end_labels && spec.log, "{spec:?}");
    assert_eq!((spec.axis.min, spec.axis.max), (Some(Fixed::integer(-5)), Some(Fixed::integer(500))));
    let auto = army_lines.options([(chart::FROM.name.to_owned(), OptionValue::Number(Some(-5)))]).unwrap();
    assert_eq!(spec_of(&auto).axis.min, None, "an automatic value axis keeps no bound");

    assert!(army_lines.options([(chart::FROM.name.to_owned(), OptionValue::Number(Some(2_000_000_000)))]).is_err(), "a bound outside the old app's range is refused");
    assert!(army_lines.options([("days".to_owned(), OptionValue::Count(Some(30)))]).is_err(), "the window length left the settings for the time menu");
}

#[test]
fn a_binary_scaled_chart_and_state_read_values_above_the_i64_decimal_limit_exactly_at_hourly_and_coarse_zoom() {
    use crate::series::{Axis, HOLDERS, Lines, Look, chart_scaled, state, step_scaled};
    use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
    use widget_data::Scale;

    let scale = Scale::Binary(15);
    let lo_raw = 50_000 * 32_768 + 1;
    let hi_raw = 250_000 * 32_768 + 32_767;
    let later_raw = 1_000_000 * 32_768 + 5;
    let lo = Fixed::from_ratio(i128::from(lo_raw), 32_768).unwrap();
    let hi = Fixed::from_ratio(i128::from(hi_raw), 32_768).unwrap();
    let later = Fixed::from_ratio(i128::from(later_raw), 32_768).unwrap();

    static DESC: Descriptor = Descriptor {
        name: "test.binary",
        version: 1,
        title: "Binary test",
        shape: Shape::Series,
        key: "Holder slot",
        columns: &[ColumnSpec::new("stock", CellKind::Value, "Binary scaled stock").label("Stock").binary(15)],
        cadence: Cadence::Hourly,
        content: false,
        params: &[],
        missing: "absent",
    };

    let mut held_map = std::collections::BTreeMap::new();
    held_map.insert(dataset::level::RECORDED, dataset::level::Held::Value(1));
    held_map.insert(3, dataset::level::Held::Value(lo_raw));
    let st = state(&DESC, &held_map);
    let val_col = st.table.column("stock").unwrap();
    assert_eq!(st.table.cell(0, val_col), &Cell::Value(Value::known(lo)));

    let mut src = series_hours(0, 35, |hour, out| {
        out.lit();
        let val = match hour {
            0..8 => lo_raw,
            8..32 => hi_raw,
            _ => later_raw,
        };
        out.set(3, Stored::Value(val));
    });
    let holders = holders_state(&[("KAA", 3, 0, None, "Kandor", 1)]);
    let reads = [HOLDERS];
    let sides = [crate::Side::Read(holders)];
    let beside = crate::Beside::new(&reads, &sides);
    let look = Look { measure: "Fuel", format: widget_data::Format::Integer, decimals: 15, step: false, absent: NO_ROW };
    let lines = Lines::of(&crate::Options::defaults(crate::series::OPTIONS), &beside);

    let hourly = Played::open(&mut src, 0, 31, 0);
    let mut model = chart_scaled(&look, scale, Axis::FromZero, &lines, &hourly.slice(31), 31).unwrap();
    match model.answer(&RowKey::from("KAA"), 0) {
        Some(widget_models::time_chart::Answer::At { value, .. }) => assert_eq!(value.measured(), Some(lo)),
        other => panic!("unexpected hourly answer at 0: {other:?}"),
    }
    match model.answer(&RowKey::from("KAA"), 20) {
        Some(widget_models::time_chart::Answer::At { value, .. }) => assert_eq!(value.measured(), Some(hi)),
        other => panic!("unexpected hourly answer at 20: {other:?}"),
    }
    let mut stepped = hourly;
    let gains = stepped.extend(&mut src, 35);
    step_scaled(&look, scale, &lines, &stepped.slice(35), &mut model, &gains, 35).unwrap();
    match model.answer(&RowKey::from("KAA"), 35) {
        Some(widget_models::time_chart::Answer::At { value, .. }) => assert_eq!(value.measured(), Some(later)),
        other => panic!("unexpected stepped answer at 35: {other:?}"),
    }

    let coarse = Played::open(&mut src, 0, 35, 4);
    let coarse_model = chart_scaled(&look, scale, Axis::FromZero, &lines, &coarse.slice(35), 35).unwrap();
    match coarse_model.answer(&RowKey::from("KAA"), 0) {
        Some(widget_models::time_chart::Answer::Held { exact: Some((e_lo, e_hi)), .. }) => {
            assert_eq!((e_lo, e_hi), (lo, hi));
            let fmt = &coarse_model.spec().format;
            assert_eq!(widget_data::format_value(&Value::known(e_lo), fmt, &widget_data::FormatOptions::default()).unwrap().exact, "50,000.000030517578125");
            assert_eq!(widget_data::format_value(&Value::known(e_hi), fmt, &widget_data::FormatOptions::default()).unwrap().exact, "250,000.999969482421875");
        }
        other => panic!("unexpected coarse answer at 0: {other:?}"),
    }
}

#[test]
fn time_chart_hosts_companion_log_and_steps_markers_and_overlay() {
    use dataset::log::{Birth, Entry, Occurrence};
    use dataset::log_read::{Ask, Cost, Page, Row as LogRow};
    use dataset::{Cadence, Descriptor, Shape};
    use widget_data::model::{Cell, Paint, RowKey};
    use widget_data::{Format, TextValue};
    use widget_models::time_chart::Role;

    static LOG_DESC: Descriptor = Descriptor {
        name: "test.markers",
        version: 1,
        title: "Test markers",
        shape: Shape::Log,
        key: "marker id",
        columns: &[],
        cadence: Cadence::Hourly,
        content: false,
        params: &[],
        missing: "dark when unrecorded",
    };
    static SERIES_DESC: Descriptor = Descriptor {
        name: "test.series",
        version: 1,
        title: "Test series",
        shape: Shape::Series,
        key: "slot",
        columns: &[],
        cadence: Cadence::Hourly,
        content: false,
        params: &[],
        missing: "dark when unrecorded",
    };
    static READS: &[crate::Read] = &[
        crate::Read { dataset: &SERIES_DESC, params: &[] },
        crate::series::HOLDERS,
        crate::Read { dataset: &LOG_DESC, params: &[] },
    ];
    let view = crate::View {
        kind: "test",
        view: "marked",
        title: "Marked",
        group: "Test",
        label: "Marked",
        family: crate::Family::TimeChart,
        reads: READS,
        options: crate::series::OPTIONS,
        choose: None,
        program: crate::Program::TimeChart(crate::Stepping {
            project: |_, _, _, _| Err(crate::not_recorded("unused".to_owned())),
            step: |_, _, _, _, _, _| Err(crate::not_recorded("unused".to_owned())),
            trailing: |_| None,
        }),
    };
    assert_eq!(view.hosted(), Ok(()));

    let k1 = crate::series::part_key(1, 0);
    let kcap = crate::series::part_key(0, 1);
    let mut src = series_hours(0, 40, |h, out| {
        out.lit();
        out.set(k1, Stored::Value(10 + i64::from(h)));
        out.set(kcap, Stored::Value(100));
    });
    let look = crate::series::Look { measure: "Score", format: Format::Integer, decimals: 0, step: true, absent: "absent" };
    let options = crate::Options::defaults(crate::series::OPTIONS);
    let overlay = crate::series::Overlay { key: kcap, id: Arc::from("cap"), name: "Cap", paint: Paint::Series(0), role: Role::Ceiling };

    let base_page = Page {
        hour: 20,
        ask: Ask { offset: 0, limit: u32::MAX, filter: None },
        total: 1,
        bounded: false,
        rows: vec![LogRow {
            position: 0,
            occurrence: Occurrence::of(10, Birth { id: 1, index: Vec::new(), cells: vec![Cell::Text(TextValue::Known(widget_data::value::Text::new("First event").unwrap()))], children: Vec::new() }),
        }],
        gaps: Vec::new(),
        light: None,
        cost: Cost::default(),
    };
    let log_win = crate::Window::new(crate::Base::Log(Box::new(base_page)), 0, 20, Vec::new());
    let wreads = [crate::Read { dataset: &LOG_DESC, params: &[] }];
    let wsides = [crate::WindowSide::Read(crate::Slice { window: Arc::clone(&log_win), through: 20 })];
    let beside = crate::Beside::with_windows(&[], &[], &wreads, &wsides);
    let lines = crate::series::Lines::part(&options, &beside, 0).with_overlay(overlay.clone());

    let mut played = Played::open(&mut src, 0, 20, 0);
    let markers = match crate::series::log_window(&beside, &LOG_DESC, 20) {
        crate::series::LogWindow::Page(page) => crate::series::MarkerSet {
            markers: page.rows.iter().map(|r| crate::series::MarkerEntry {
                key: format!("m:{}", r.occurrence.id),
                hour: r.occurrence.born,
                title: r.occurrence.cells[0].text().cloned().unwrap(),
                detail: None,
                art: None,
                paint: None,
            }).collect(),
            gaps: crate::series::log_marker_gaps(&page),
        },
        _ => panic!("expected log page"),
    };
    let mut model = crate::series::chart_marked(&look, &lines, &played.slice(20), 20, &markers).unwrap();
    assert!(model.has_line(&RowKey::from("cap")));
    assert_eq!(model.role(&RowKey::from("cap")), Role::Ceiling);
    assert_eq!(model.markers.len(), 1);

    let gains = played.extend(&mut src, 30);
    assert!(log_win.extend(
        30,
        vec![(
            25,
            crate::Gain::Log {
                hour: 25,
                entries: vec![Entry::Born(Birth {
                    id: 2,
                    index: Vec::new(),
                    cells: vec![Cell::Text(TextValue::Known(widget_data::value::Text::new("Second event").unwrap()))],
                    children: Vec::new(),
                })],
            },
        )],
    ));
    let wsides2 = [crate::WindowSide::Read(crate::Slice { window: Arc::clone(&log_win), through: 30 })];
    let beside2 = crate::Beside::with_windows(&[], &[], &wreads, &wsides2);
    let lines2 = crate::series::Lines::part(&options, &beside2, 0).with_overlay(overlay);
    crate::series::step_with_log_markers(&look, &lines2, &played.slice(30), &beside2, &LOG_DESC, true, &mut model, &gains, 30, |at, birth| {
        Some(crate::series::MarkerEntry {
            key: format!("m:{}", birth.id),
            hour: at,
            title: birth.cells.first()?.text()?.clone(),
            detail: None,
            art: None,
            paint: None,
        })
    })
    .unwrap();
    assert_eq!(model.markers.len(), 2);

    let refused = [crate::WindowSide::Without(widget_data::missing::Missing::whole("Markers were withheld"))];
    let beside_refused = crate::Beside::with_windows(&[], &[], &wreads, &refused);
    assert!(matches!(crate::series::log_window(&beside_refused, &LOG_DESC, 30), crate::series::LogWindow::Without(_)));
    let gap_set = crate::series::without_marker_gap(0, 30, "Markers were withheld");
    let refused_model = crate::series::chart_marked(&look, &lines2, &played.slice(30), 30, &gap_set).unwrap();
    assert_eq!(refused_model.marker_gap_spans().len(), 1);
}

#[test]
fn an_option_shown_by_another_reads_its_default_while_hidden_and_a_view_refuses_a_rule_it_cannot_keep() {
    use crate::{OptionKind, OptionSpec, Options, When};
    const KIND: OptionSpec = OptionSpec { name: "kind", label: "Count", kind: OptionKind::Choice { choices: &[("ships", "Ships"), ("convoys", "Convoys"), ("both", "Ships And Convoys")], default: "both" } };
    const SPLIT: OptionSpec = OptionSpec { name: "split", label: "Split Bars By Kind", kind: OptionKind::Toggle { default: false }.shown_when(When::equal("kind", "both")) };
    const NAMES: OptionSpec = OptionSpec { name: "names", label: "Names in bars", kind: OptionKind::Toggle { default: true }.shown_when(When::on("split")) };
    const WINDOW: OptionSpec = OptionSpec { name: "days", label: "Window Length In Days", kind: OptionKind::Count { min: 7, max: 3650, default: Some(14) }.shown_when(When::one_of("kind", &["ships", "convoys"])) };
    const LEGEND: OptionSpec = OptionSpec { name: "legend", label: "Legend", kind: OptionKind::Toggle { default: true }.shown_when(When::off("split")) };
    static SCHEMA: [OptionSpec; 5] = [KIND, SPLIT, NAMES, WINDOW, LEGEND];
    let of = |given: &[(&str, OptionValue)]| Options::of(&SCHEMA, given.iter().map(|(name, value)| ((*name).to_owned(), value.clone()))).unwrap();
    let choice = |value: &str| OptionValue::Choice(Arc::from(value));

    assert_eq!(SPLIT.kind.plain(), OptionKind::Toggle { default: false }, "a rule leaves the option's own kind as it was declared");
    assert_eq!(SPLIT.default_value(), OptionValue::Toggle(false));
    let shown = of(&[("split", OptionValue::Toggle(true)), ("names", OptionValue::Toggle(false))]);
    assert!(shown.toggle("split") && !shown.toggle("names"), "while its rule holds an option reads the value it holds");
    assert_eq!(shown.count("days"), Some(14), "and an option whose rule fails reads its default");
    let hidden = of(&[("kind", choice("ships")), ("split", OptionValue::Toggle(true)), ("names", OptionValue::Toggle(false)), ("days", OptionValue::Count(Some(30)))]);
    assert!(!hidden.toggle("split"), "a hidden option is not applied: the view reads its default");
    assert!(hidden.toggle("names"), "an option shown by a hidden option follows its default, so while Split is hidden Names is hidden too and reads its default");
    assert!(!of(&[("kind", choice("ships")), ("split", OptionValue::Toggle(true)), ("legend", OptionValue::Toggle(false))]).toggle("legend"), "and an option shown while a hidden switch is off stays shown, reading its value");
    assert!(of(&[("split", OptionValue::Toggle(true)), ("legend", OptionValue::Toggle(false))]).toggle("legend"), "while the shown switch is on it hides that option");
    assert_eq!(hidden.count("days"), Some(30), "one of several values shows an option");
    assert_eq!(hidden, of(&[("kind", choice("ships")), ("days", OptionValue::Count(Some(30)))]), "two widgets that differ only in hidden values read the same, so they share one read");
    assert!(matches!(Options::of(&SCHEMA, [("split".to_owned(), choice("on"))]), Err(crate::OptionError::Invalid { option: "split", .. })), "a hidden option still refuses a value of another kind");

    static FIXED: &[crate::Read] = &[crate::Read { dataset: &dataset::catalogue::ARMY, params: &[] }];
    static KEPT: View = View { kind: "test", view: "shown", title: "Shown", group: "Test", label: "Shown", family: crate::Family::Bars, reads: FIXED, options: &SCHEMA, program: Program::Bars(|_| widget_models::bars::Bind::race("men")), choose: None };
    assert_eq!(KEPT.hosted(), Ok(()));
    static LATE: [OptionSpec; 2] = [SPLIT, KIND];
    static OFFERED: [OptionSpec; 2] = [KIND, OptionSpec { name: "split", label: "Split", kind: OptionKind::Toggle { default: false }.shown_when(When::equal("kind", "tankers")) }];
    static KINDLESS: [OptionSpec; 2] = [KIND, OptionSpec { name: "split", label: "Split", kind: OptionKind::Toggle { default: false }.shown_when(When::on("kind")) }];
    for (options, why) in [(&LATE[..], "it is shown by an option the view does not declare before it"), (&OFFERED[..], "it is shown by a value its option does not offer"), (&KINDLESS[..], "it is shown by a value of another kind than its option holds")] {
        assert_eq!(View { options, ..KEPT }.hosted(), Err(ViewError::Shown { view: "test/shown".to_owned(), option: "split", why }), "a rule the menus could never honour is refused by name");
    }
}

#[test]
fn named_facts_give_each_line_one_fact_per_slot_its_parts_name_and_a_step_equals_a_projection() {
    use crate::series::{Look, Named, part_key};
    static COLLABORATION: Named = Named { from: 1 << 20, label: "Country collaboration", format: widget_data::Format::Percent2, decimals: 5 };
    const LOOK: Look = Look { measure: "Average Resistance", format: widget_data::Format::Percent2, decimals: 5, step: true, absent: NO_ROW };
    let source_of = |last: i32| {
        series_hours(0, last, |hour, out| {
            out.lit();
            out.set(part_key(3, 0), Stored::Value(4_000_000));
            out.set(part_key(5, 0), Stored::Value(1_000_000));
            out.set(part_key(3, COLLABORATION.from + 5), Stored::Value(if hour < 8 { 2_000_000 } else { 3_000_000 }));
            if hour >= 10 {
                out.set(part_key(3, COLLABORATION.from + 9), Stored::Value(500_000));
            }
        })
    };
    let state = labels(&[("KAA#3", Some("Kandor"), 4), ("KBB#5", Some("Brell"), 6), ("KCC#9", Some("Covet"), 8)]);
    let reads = [crate::series::HOLDERS];
    let sides = [crate::Side::Read(Arc::new(dataset::testing::holders_of(&state, 0)))];
    let beside = crate::Beside::new(&reads, &sides);
    let options = crate::Options::of(crate::series::OPTIONS, Vec::new()).unwrap();
    let lines = || crate::series::Lines::part(&options, &beside, 0).with_named_facts(&COLLABORATION);
    let facts = |model: &widget_models::time_chart::TimeChartModel, line: &str, hour: i32| model.fact_at(line, hour).into_iter().map(|(spec, value)| (spec.label.to_string(), value)).collect::<Vec<_>>();
    let share = |units: i128| Value::known(Fixed::new(units, 5).unwrap());

    let mut source = source_of(12);
    let whole = Played::open(&mut source, 0, 9, 0);
    let model = crate::series::chart(&LOOK, &lines(), &whole.slice(9), 9).unwrap();
    let keys: Vec<String> = model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["KAA", "KBB"], "a named part is never drawn as a line of its own");
    assert_eq!(facts(&model, "KAA", 7), [("Country collaboration: Brell".to_owned(), share(2_000_000))], "a line's fact is named by the slot its part names, read at the hovered hour");
    assert_eq!(facts(&model, "KAA", 9), [("Country collaboration: Brell".to_owned(), share(3_000_000))]);
    assert!(facts(&model, "KBB", 9).is_empty(), "a line whose slot names nobody has no such fact");

    let mut played = Played::open(&mut source, 0, 7, 0);
    let mut stepped = crate::series::chart(&LOOK, &lines(), &played.slice(7), 7).unwrap();
    let gains = played.extend(&mut source, 9);
    crate::series::step(&LOOK, &lines(), &played.slice(9), &mut stepped, &gains, 9).unwrap();
    assert_eq!(*stepped, *crate::series::chart(&LOOK, &lines(), &played.slice(9), 9).unwrap(), "stepping a named fact equals projecting it");
    let gains = played.extend(&mut source, 12);
    let refused = crate::series::step(&LOOK, &lines(), &played.slice(12), &mut stepped, &gains, 12).unwrap_err();
    assert!(refused.to_string().contains("named fact enters"), "a newly named slot projects the chart again, so its fact keeps the projection's order: {refused}");
    let again = crate::series::chart(&LOOK, &lines(), &played.slice(12), 12).unwrap();
    assert_eq!(facts(&again, "KAA", 12), [("Country collaboration: Brell".to_owned(), share(3_000_000)), ("Country collaboration: Covet".to_owned(), share(500_000))]);
}

#[test]
fn highlight_and_rank_changes_reach_a_views_options_beside_its_schema_and_its_bars_binding() {
    let race = &crate::army_size::RACE;
    let names: Vec<&str> = race.looks().iter().map(|spec| spec.name).collect();
    assert_eq!(names, [crate::common::HIGHLIGHT.name, crate::common::RANK_CHANGES.name, crate::common::NAMES.name], "a Race with a followed row offers both, and country names beside its flags");
    let table: Vec<&str> = crate::army_size::TABLE.looks().iter().map(|spec| spec.name).collect();
    assert_eq!(table, [crate::common::HIGHLIGHT.name, crate::common::NAMES.name], "a table offers the highlight and country names; its rank changes are table choices");
    assert!(crate::VIEWS.iter().chain(std::iter::once(&&crate::army_size::RACE)).all(|view| !view.looks().contains(&&crate::common::HIGHLIGHT) || matches!(view.family, crate::Family::Bars | crate::Family::Table | crate::Family::TimeChart)), "only families that draw a followed row offer the highlight");
    assert!(crate::VIEWS.iter().all(|view| !view.looks().contains(&&crate::common::NAMES) || view.family != crate::Family::Upgrades), "a view that draws no country names offers no switch for them");
    let plain = race.options(Vec::new()).unwrap();
    assert!(plain.emphasis() && plain.cues() && plain.names(), "all default on");
    let unnamed = race.options([(crate::common::NAMES.name.to_owned(), OptionValue::Toggle(false))]).unwrap();
    assert!(!unnamed.names() && unnamed.emphasis() && unnamed.cues(), "country names turn off on their own");
    let off = race.options([(crate::common::HIGHLIGHT.name.to_owned(), OptionValue::Toggle(false)), (crate::common::RANK_CHANGES.name.to_owned(), OptionValue::Toggle(false))]).unwrap();
    assert!(!off.emphasis() && !off.cues());
    assert_ne!(off, plain, "flipping the highlight rebuilds the widget");
    let bind = crate::common::countries(widget_models::bars::Bind::race("value"), &off);
    assert!(!bind.emphasis && !bind.cues, "the Race's binding draws no band and no triangles");
    assert!(matches!(race.options([(crate::common::HIGHLIGHT.name.to_owned(), OptionValue::Count(None))]), Err(ViewError::Option(_))), "a value of another kind is refused by name");
}

#[test]
fn side_same_ptr_checks_arc_identity_while_same_checks_value() {
    let shared = Arc::new(State::new(Table::new(Vec::new())));
    let distinct = Arc::new(State::new(Table::new(Vec::new())));
    let a = crate::Side::Read(Arc::clone(&shared));
    let b = crate::Side::Read(shared);
    let c = crate::Side::Read(distinct);
    assert!(a.same_ptr(&b) && a.same(&b), "cloned Arc shares identity and value");
    assert!(!a.same_ptr(&c) && a.same(&c), "distinct equal Arc differs by pointer identity");
}
