use dataset::level::Held;
use dataset::stream::Dark;
use dataset::Registration;
use views::{Program, View};
use widget_core::model::RowKey;
use widget_core::{Fixed, TextValue};

use crate::faction_tests::{EMBER, GREY, ORDINARY, UNLINKED, Variant, built, campaign, cell, country, defaults, faction_names_side, faction_states, figure, goal_progress, keys, members_side, pinned, pool_row, states, stored, tag, text, why};

#[test]
fn faction_goals_list_each_factions_held_completed_and_cancelled_goals_hour_by_hour() {
    let hours = states(&crate::faction_goals::DATASET);
    let at = |h: i32| &hours[&h];
    let held = |n: u32| pool_row(EMBER, &format!("held#{n}"));
    let ember_key = crate::factions::key(EMBER);
    let ember: Vec<&str> = keys(at(10)).into_iter().filter(|key| key.starts_with(&format!("{ember_key}/"))).collect();
    assert_eq!(ember, [pool_row(EMBER, "cancelled#0"), pool_row(EMBER, "completed#0"), held(0), held(1), held(2), pool_row(EMBER, "manifest")], "the held goals, the completed and cancelled lists and the manifest; no row for a list this app does not show");
    assert_eq!(text(cell(at(10), &pool_row(EMBER, "manifest"), "name")), Some(("Unity of the Pact".to_owned(), true)), "the manifest is the goal its recorded token names, read through the recorded content");
    assert!(matches!(cell(at(10), &pool_row(EMBER, "manifest"), "art"), Some(widget_core::model::Cell::Art(a)) if a.handle.contains("GFX_zz_goal_unity_group")), "with the goal's sprite");
    assert!(matches!(cell(at(10), &pool_row(GREY, "manifest"), "name"), Some(widget_core::model::Cell::Text(TextValue::NotApplicable(why))) if why.as_str() == crate::faction_goals::NO_MANIFEST), "a faction whose status holds no manifest has none, never a dash");
    assert_eq!(text(cell(at(10), &held(0), "name")), Some(("Unity of the Pact".to_owned(), true)), "a goal is named by its recorded definition");
    assert!(matches!(cell(at(10), &held(0), "art"), Some(widget_core::model::Cell::Art(a)) if a.handle.contains("GFX_zz_goal_unity_group")), "goal sprite comes from faction_goal_icon");
    assert_eq!(text(cell(at(10), &held(0), "term")), Some(("Long Term".to_owned(), true)), "goal term name is carried");
    assert_eq!(text(cell(at(10), &held(0), "description")), Some(("Unite every member under one banner.".to_owned(), true)), "goal description is carried");
    assert_eq!(text(cell(at(10), &held(1), "name")), None, "a goal the recorded content does not define is not recorded, never shown by its token");
    assert!(why(cell(at(10), &held(1), "name")).is_some_and(|why| why.contains("not in the recording's content")), "and says why");
    assert!(why(cell(at(10), &held(2), "name")).is_some_and(|why| why.contains("scripted expression")), "a name its definition cannot give says why");
    assert!(why(cell(at(10), &pool_row(EMBER, "completed#0"), "name")).is_some_and(|why| why.contains("gives it no name")), "a definition with an empty name is never shown as a name");
    assert_eq!(figure(cell(at(10), &held(0), "progress")), Some(Fixed::new(i128::from(goal_progress(10)), 3).unwrap()), "progress in percent from thousandths of a percent");
    assert_eq!(figure(cell(at(30), &held(0), "progress")), Some(Fixed::new(i128::from(goal_progress(30)), 3).unwrap()), "progress that moves is followed");
    assert_eq!(why(cell(at(10), &held(1), "progress")).as_deref(), Some(crate::faction_goals::NO_MEASURE), "a goal without a progress measure has none, never zero");
    assert_eq!(why(cell(at(10), &pool_row(EMBER, "completed#0"), "progress")).as_deref(), Some(crate::faction_goals::DONE));
    assert_eq!(text(cell(at(10), &held(0), "state")).map(|t| t.0).as_deref(), Some("In progress"));
    assert_eq!(text(cell(at(75), &held(0), "state")).map(|t| t.0).as_deref(), Some("Completing"), "a state that changes is followed");
    assert_eq!(text(cell(at(10), &pool_row(EMBER, "cancelled#0"), "state")).map(|t| t.0).as_deref(), Some("Cancelled"));
    assert_eq!(why(cell(at(10), &held(2), "state")).as_deref(), Some("State 9 is not one this app knows"), "an unknown state is named, never shown as in progress");
    assert_eq!(figure(cell(at(10), &pool_row(GREY, "held#0"), "progress")), Some(Fixed::from(100)));
    assert!(at(46).missing.is_some() && keys(at(46)).is_empty(), "an hour no session recorded is refused");
    assert!(at(101).missing.as_deref().is_some_and(|why| why.starts_with("Faction goals are not known at this hour")), "the hour is refused, naming why: {:?}", at(101).missing);
    assert_eq!(keys(at(110)).len(), 8, "the rows come back with the table: six goals and both factions' manifests");
}

#[test]
fn faction_goals_are_a_function_of_the_recording_and_pinned() {
    pinned(Registration::Chain(&crate::faction_goals::DATASET), 3, "11933 bytes 60df83299e4b06f03f57e4329ce8fa77f172aabc514cbe9139bd232076dfa20d");
}

#[test]
fn the_faction_goals_table_lists_the_chosen_countrys_faction_goals_by_progress() {
    let view: &View = &crate::faction_goals_table::TABLE;
    let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("faction goals is a table") };
    assert_eq!((view.kind, view.view), ("faction-goals", "default"));
    let state = states(&crate::faction_goals::DATASET).remove(&10).unwrap();
    let sides = [members_side(10)];
    let beside = views::Beside::new(view.beside(), &sides);
    let population = dataset::rows::population(&state);
    let model = program(&view.options(country(&tag(2))).unwrap(), &state, &population, &beside, 10).unwrap();
    assert_eq!(model.len(), 5, "only the goals of the country's own faction");
    let columns: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert!(columns.ends_with(&["item", "progress", "state"]), "the goal, its progress and its state: {columns:?}");
    let progress = model.column("progress").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(progress).unwrap(), widget_core::Direction::Descending)), "the furthest goal first");
    assert_eq!(program(&view.options(country(&tag(4))).unwrap(), &state, &population, &beside, 10).unwrap().len(), 1);
    let alone = program(&view.options(country(&tag(8))).unwrap(), &state, &population, &beside, 10).unwrap();
    assert_eq!((alone.len(), alone.spec().empty.as_ref().map(|e| &*e.message)), (0, Some(format!("{} is in no faction at this hour.", tag(8)).as_str())), "no faction is a known absence");
    assert!(view.unbound(&view.options(Vec::new()).unwrap()).is_some(), "the view asks for a country first");
}

#[test]
fn faction_strength_sums_its_members_available_factories_hour_by_hour() {
    let registration = Registration::Stream(&crate::faction_strength::DATASET);
    let read = bake::testing::series(&campaign(ORDINARY), registration, &defaults(registration));
    let at = |h: i32, key: u64| read.at(h, key);
    let sum = |slots: &[u32]| Held::Value(slots.iter().map(|&slot| built(slot)).sum());
    assert_eq!(at(10, EMBER), sum(&[0, 1, 2]), "the members' available factories, whole factories only");
    assert_eq!(at(10, GREY), sum(&[4, 5]));
    assert_eq!(at(35, EMBER), sum(&[0, 1, 2, 6]), "a member that joins is counted");
    assert_eq!((at(39, EMBER), at(41, EMBER)), (sum(&[0, 1, 2, 6]), sum(&[0, 1, 2, 6])), "a member stays counted when its slot's country id changes");
    assert_eq!(at(55, EMBER), sum(&[0, 1, 6]), "a member that leaves is not");
    assert!(matches!(at(22, GREY), Held::Missing(ref why) if why.contains(&format!("country {UNLINKED}"))), "a member the recording cannot place leaves the total not recorded, naming it: {:?}", at(22, GREY));
    assert!(matches!(at(85, GREY), Held::Missing(ref why) if why.contains(&tag(5))), "a member whose factories are not recorded leaves the total not recorded, naming it: {:?}", at(85, GREY));
    assert_eq!(at(10, 0), Held::Absent, "a country outside every faction draws no line");
    assert!(matches!(read.dark(46), Some(Dark::Gap(_))), "an hour no session recorded is a gap");
    assert!(matches!(read.dark(101), Some(Dark::Blind(why)) if why.contains("action members")), "the hour is blind while FactionMembers is not recorded, naming it: {:?}", read.dark(101));
    assert_eq!(at(110, EMBER), sum(&[0, 1, 6]), "the lines come back with the table");
}

#[test]
fn faction_strength_is_keyed_by_faction_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Stream(&crate::faction_strength::DATASET);
    assert_eq!(stored(registration, Variant { ids: 8000 }), stored(registration, ORDINARY), "members are found through their slots, so other ids on the same slots store the same bytes");
    pinned(registration, 1, "2813 bytes 5e145da1b473ac4665472be80f72a56e13de5ede57102e3690ead1c2e343aa32");
}

#[test]
fn faction_territory_reads_the_recorded_faction_totals_under_the_chosen_measure_and_rule() {
    use crate::faction_strength::{DATASET, FACTION_STRENGTH, TERRITORY_MISSING};
    let registration = Registration::Stream(&DATASET);
    let territory = |given: &[(&str, &str)]| {
        let instance = FACTION_STRENGTH.instance(FACTION_STRENGTH.params(given.iter().copied()).unwrap());
        bake::testing::series(&campaign(ORDINARY), registration, &instance)
    };
    let states = territory(&[("measure", "territory")]);
    assert_eq!(states.at(10, EMBER), Held::Value(faction_states(10)), "the faction's controlled states as FactionTotals records them");
    assert_eq!(states.at(35, EMBER), Held::Value(faction_states(35)), "followed as they change");
    assert_eq!(states.at(10, GREY), Held::Value(9));
    assert_eq!(states.at(65, GREY), Held::Absent, "a faction FactionTotals holds no row for is absent, never zero");
    assert_eq!(states.at(75, GREY), Held::Value(9), "and comes back with its row");
    assert!(matches!(states.at(85, GREY), Held::Missing(ref why) if why.as_ref() == TERRITORY_MISSING), "a total FactionTotals does not hold is not recorded, naming why: {:?}", states.at(85, GREY));
    assert!(matches!(states.dark(46), Some(Dark::Gap(_))), "an hour no session recorded is a gap");
    assert!(matches!(states.dark(101), Some(Dark::Blind(why)) if why.contains("action totals")), "the hour is blind while FactionTotals is not recorded, naming it: {:?}", states.dark(101));
    assert_eq!(territory(&[("measure", "territory"), ("rule", "owned")]).at(10, EMBER), Held::Value(18), "the rule picks the owned count");
    assert_eq!(territory(&[("measure", "territory"), ("territoryMeasure", "provinces"), ("rule", "owned")]).at(10, EMBER), Held::Value(70), "the territory measure picks provinces");
    assert_eq!(territory(&[("rule", "owned")]).at(10, EMBER), Held::Value(built(0) + built(1) + built(2)), "territory choices leave the factory count alone");

    assert_eq!(crate::faction_strength_race::RACE.hosted(), Ok(()));
    assert_eq!(crate::faction_strength_lines::LINES.hosted(), Ok(()));
    let options = crate::faction_strength_race::RACE.options([("measure".to_owned(), views::OptionValue::Choice(std::sync::Arc::from("territory")))]).unwrap();
    assert_eq!(crate::faction_strength_race::chosen(&options), crate::faction_strength::Measure { field: Some("controlled_states"), count: crate::faction_strength::Count::Free, label: "States Controlled", unit: "States" });
    let counted = |count: &str| crate::faction_strength_race::chosen(&crate::faction_strength_race::RACE.options([("count".to_owned(), views::OptionValue::Choice(std::sync::Arc::from(count)))]).unwrap());
    assert_eq!([counted("free").label, counted("built").label, counted("topBar").label], ["Available Factories", "Built Factories", "Top Bar Factories"], "the factory count names the measure");
    assert_eq!(crate::faction_strength_race::RACE.options(Vec::new()).unwrap().choice("count"), "free", "available factories by default");
    let built_instance = FACTION_STRENGTH.instance(FACTION_STRENGTH.params([("count", "built")]).unwrap());
    let sources = crate::faction_strength_race::RACE.sources(&crate::faction_strength_race::RACE.options([("count".to_owned(), views::OptionValue::Choice(std::sync::Arc::from("built")))]).unwrap()).unwrap();
    assert_eq!(sources[0], built_instance, "the chosen count reads its own instance");
    assert_eq!(bake::testing::series(&campaign(ORDINARY), registration, &built_instance).at(10, EMBER), Held::Value(built(0) + built(1) + built(2)), "with nothing damaged, given away or withheld, every count is the built count");
}

#[test]
fn a_members_factory_count_is_available_built_or_the_top_bars() {
    use crate::faction_strength::{Count, member_count};
    use game_model::factories::Unknown;
    let figures = [
        Some(1_250_000), Some(199_999), Some(1), Some(0),
        Some(300_000), Some(0), Some(0), Some(1),
        Some(2_000_000), Some(100_000), Some(2), Some(1),
        Some(3), Some(1), Some(0), Some(2), Some(1),
    ];
    assert_eq!(member_count(Count::Built, figures), Ok(12 + 3 + 20), "every built factory, damaged ones included");
    assert_eq!(member_count(Count::TopBar, figures), Ok((12 - 1 - 1) + (3 - 1) + (20 - 1 - 3)), "built less damaged and given away");
    assert_eq!(member_count(Count::Free, figures), Ok((12 - 1 - 1) + (3 - 1) + (20 - 1 - 3 - 7)), "and civilian factories less what they withhold");
    let mut unknown_damage = figures;
    unknown_damage[1] = None;
    assert_eq!(member_count(Count::Built, unknown_damage), Ok(35), "the built count needs no damage");
    assert_eq!(member_count(Count::TopBar, unknown_damage), Err(Unknown::NotRecorded), "a count not recorded leaves the figure not recorded, never zero");
    let mut unknown_withheld = figures;
    unknown_withheld[12] = None;
    assert_eq!(member_count(Count::TopBar, unknown_withheld), Ok(28), "the top bar does not read what civilian factories withhold");
    assert_eq!(member_count(Count::Free, unknown_withheld), Err(Unknown::NotRecorded));
}

#[test]
fn the_faction_strength_lines_are_named_by_their_factions() {
    let view: &View = &crate::faction_strength_lines::LINES;
    let Program::TimeChart(stepping) = view.program else { panic!("faction strength is a line chart") };
    assert_eq!((view.kind, view.view), ("faction-strength", "lines"));
    let mut source = crate::tests::source(crate::faction_strength::ABSENT, &[(EMBER, 60), (GREY, 110)], 10);
    let slice = crate::tests::slice(&mut source, 10);
    let sides = [faction_names_side(10)];
    let model = (stepping.project)(&view.options(Vec::new()).unwrap(), &slice, &views::Beside::new(view.beside(), &sides), 10).unwrap();
    let mut keys: Vec<&str> = model.keys().map(RowKey::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, [GREY.to_string(), EMBER.to_string()], "a line for every faction");
    let name = |key: u64| model.name(&RowKey::from(key.to_string().as_str())).cloned();
    assert!(matches!(name(EMBER), Some(TextValue::Known(ref text)) if text.as_str() == "Ember Pact"), "a line is named by its faction: {:?}", name(EMBER));
    assert!(matches!(name(GREY), Some(TextValue::Known(ref text)) if text.as_str() == format!("Grey Accord {}", crate::faction_tests::BOUND_TOKEN)), "a faction named through its template is named by it: {:?}", name(GREY));
}
