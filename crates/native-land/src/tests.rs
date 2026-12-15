use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Instance, Names, Registration, State};
use replay_data::rows::{CharacterRow, LandCombatDetailsRow, LandCombatSideDetails, LeaderBattleTotalRow, LeaderTraitDateRow, NavalCombatDetailsRow, NavalCombatSideDetails, Recorded, TableId, TagNameRow, UnitLeaderRow, UnitLeaderTraitRow};
use timeline::Span;
use views::{OptionValue, Program, View};
use widget_data::model::{Cell, RowKey};
use widget_data::{Fixed, TextValue, Value};
use widget_models::table::TableCell;

use crate::leaders::{self, ARMY, NAVY};

fn tag(slot: u32) -> String {
    format!("K{slot:02}")
}

const REFERENCE: u32 = 7;
const COUNTRY: u32 = 3000;

fn handle(id: u32) -> u64 {
    (u64::from(id) << 32) | u64::from(REFERENCE)
}

fn leader(id: u32, owner: u32, kind: u8, category: i32, character: u32) -> UnitLeaderRow {
    UnitLeaderRow { id, reference_type: REFERENCE, owner, kind, category, character_id: character, skill_valid: 1, skill_level: 3, components: [4, 3, 2, 1], template_visibility: 1, visible_state: Recorded::Value(Some(UnitLeaderRow::NO_ROLE)), ..Default::default() }
}

fn names() -> Names {
    let mut names = Names::default();
    for (key, text) in [("KZ_char_one", "Varo Quill"), ("KZ_char_three", "Ossa Brine"), ("fm_leader", "Marshal of Tests"), ("cc_leader", "Commander of Tests"), ("navy_leader", "Captain of Tests"), ("ztrait_alpha", "Alpha Knack")] {
        names.insert(key, text);
    }
    names
}

fn leaders_campaign(hours: u32) -> Campaign {
    let recording = recording(hours.div_ceil(720), |synthetic, h| write_leaders(synthetic, h, LeaderBattleTotalRow { leader: handle(1), fought: h / 5, won: h / 10, lost: h / 20 }));
    let last = i32::try_from(hours).unwrap() - 1;
    let facts = Facts { names: Arc::new(names()), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn write_leaders(synthetic: &mut replay_journal::synthetic::Synthetic, h: u32, battles: LeaderBattleTotalRow) {
    let holders: Vec<_> = (0..4).map(|slot| holder(&tag(slot), slot, slot, COUNTRY + slot)).collect();
    snapshot(synthetic, TableId::TagHolders, &holders);
    let names: Vec<TagNameRow> = (0..4).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
    snapshot(synthetic, TableId::TagNames, &names);
    let mut one = leader(1, COUNTRY, ARMY, 0, 10);
    if h >= 40 {
        one.skill_level = 6;
    }
    let mut two = leader(2, if h >= 60 { COUNTRY + 3 } else { COUNTRY + 1 }, ARMY, 1, 12);
    two.skill_valid = 0;
    let mut captured = leader(4, COUNTRY + 2, ARMY, 1, 10);
    captured.captured = 1;
    let mut scripted = leader(5, COUNTRY + 2, ARMY, 1, 10);
    scripted.visibility_choice = 1;
    scripted.visible_state = Recorded::Value(Some(UnitLeaderRow::VISIBLE));
    let rows = [one, two, leader(3, COUNTRY + 1, NAVY, 2, 13), captured, scripted, leader(6, 9999, ARMY, 1, 11), leader(8, 0, ARMY, 1, 11)];
    snapshot(synthetic, TableId::UnitLeaders, &rows);
    let characters = [(10, "KZ_char_one"), (11, ""), (13, "KZ_char_three")].map(|(id, token)| CharacterRow { id, token: token.as_bytes().to_vec(), ..Default::default() });
    snapshot(synthetic, TableId::Characters, &characters);
    let mut traits = vec![UnitLeaderTraitRow { leader_reference: handle(1), ordinal: 0, token: b"ztrait_alpha".to_vec(), ..Default::default() }, UnitLeaderTraitRow { leader_reference: handle(1), ordinal: 1, token: b"ztrait_beta".to_vec(), ..Default::default() }];
    if h >= 50 {
        traits.push(UnitLeaderTraitRow { leader_reference: handle(1), ordinal: 2, token: b"ztrait_gamma".to_vec(), ..Default::default() });
    }
    traits.push(UnitLeaderTraitRow { leader_reference: handle(3), ordinal: 0, token: b"ztrait_delta".to_vec(), ..Default::default() });
    snapshot(synthetic, TableId::UnitLeaderTraits, &traits);
    let mut dates = vec![LeaderTraitDateRow { leader: handle(1), token: 101, first_hour: 0, first_class: 0, gained_hour: None, spelling: b"ztrait_alpha".to_vec() }];
    if h >= 30 {
        dates.push(LeaderTraitDateRow { leader: handle(1), token: 102, first_hour: 30, first_class: 1, gained_hour: Some(30), spelling: b"ztrait_beta".to_vec() });
    }
    snapshot(synthetic, TableId::LeaderTraitDates, &dates);
    snapshot(synthetic, TableId::LeaderBattleTotals, &[battles]);
}

fn loaded_leaders(missed: bool) -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 10), (10, 10)], |synthetic, _, ordinal| {
        let fought = ordinal + 1;
        write_leaders(synthetic, 30 + ordinal, LeaderBattleTotalRow { leader: handle(1), fought, won: fought / 2, lost: fought / 5 });
    });
    let first_run_last = if missed { 8 } else { 9 };
    let facts = Facts { names: Arc::new(names()), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, first_run_last), (1, 10, 19)], span: Span::new(0, 19).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn battle_counts_carry_across_a_load() {
    let one = handle(1).to_string();
    let carried = loaded_leaders(false);
    let choices = dataset_fixtures::states(&carried, Registration::Chain(&crate::leader_choices::DATASET), &crate::leader_choices::LEADER_CHOICES.instance(crate::leader_choices::LEADER_CHOICES.defaults()));
    assert_eq!(number(cell(&choices[&19], &one, "serving")), whole(1), "a commander linked to its character whose role has no visible trigger serves, as the game shows it");
    assert_eq!(number(cell(&choices[&19], &handle(5).to_string(), "serving")), whole(2), "a commander whose role's visible trigger decides whether the game shows it is withheld");
    assert_eq!(crate::leader_choices::top_commander_of("K00", &choices[&19]), Ok(views::Followed::Row(one.clone())), "the country's serving army commander is followed");
    assert_eq!([&choices[&9], &choices[&19]].map(|at| (number(cell(at, &one, "fought")), number(cell(at, &one, "won")))), [(whole(10), whole(5)), (whole(20), whole(10))], "the recorder counts again from zero after a load, and the branch's counts so far are carried on");
    let career = dataset_fixtures::states(&carried, Registration::Chain(&crate::leader_career::DATASET), &crate::leader_career::LEADER_CAREER.instance(crate::leader_career::LEADER_CAREER.defaults()));
    assert_eq!(["fought", "won", "lost"].map(|c| number(cell(&career[&19], &one, c))), [20, 10, 4].map(whole), "the career carries the same counts");
    let army = dataset_fixtures::states(&carried, Registration::Chain(&leaders::DATASET), &force("army"));
    let view = &crate::generals::LAND;
    let reads = view.reads;
    let sides = [views::Side::Read(Arc::new(army[&19].clone())), views::Side::Read(Arc::new(career[&19].clone()))];
    let model = program(view)(&view.options(Vec::new()).unwrap(), &army[&19], &army[&19].population, &views::Beside::new(reads, &sides), 19).unwrap();
    let first = model.rows().position(&RowKey::from(one.as_str())).unwrap();
    let figure = |key: &str| match model.rows().cell(first, model.column(key).unwrap()) {
        TableCell::Figure(f) => f.value.clone(),
        other => panic!("{key} is a figure: {other:?}"),
    };
    assert_eq!(["won", "lost", "fought"].map(|c| figure(c).measured()), [10, 4, 20].map(whole), "the generals table shows the career's carried counts");

    let missed = loaded_leaders(true);
    let career = dataset_fixtures::states(&missed, Registration::Chain(&crate::leader_career::DATASET), &crate::leader_career::LEADER_CAREER.instance(crate::leader_career::LEADER_CAREER.defaults()));
    let fought = cell(&career[&19], &one, "fought").value().cloned().unwrap();
    let day = widget_data::date::format_day;
    let missed_words = format!("An hour on {} was not recorded, so anything in it is not counted. An hour on {} was only partly recorded, so anything in it may not be counted", day(9), day(10));
    assert!(matches!(&fought, Value::Partial { value, bound: widget_data::Bound::AtLeast, reason } if *value == Fixed::integer(19) && reason.as_str() == missed_words), "hours missed at the load make the carried count a lower bound naming them: {fought:?}");
}

fn under_way(synthetic: &mut replay_journal::synthetic::Synthetic, land: [u64; 2], naval: [u64; 2]) {
    let land_side = |commander| LandCombatSideDetails { commander, ..Default::default() };
    let naval_side = |commander| NavalCombatSideDetails { commander, ..Default::default() };
    snapshot(synthetic, TableId::LandCombatDetails, &[LandCombatDetailsRow { combat: 40, province: 7, sides: land.map(land_side), ..Default::default() }]);
    snapshot(synthetic, TableId::NavalCombatDetails, &[NavalCombatDetailsRow { combat: 41, province: 8, sides: naval.map(naval_side), custom_sea: Some(Vec::new()), ..Default::default() }]);
}

#[test]
fn a_battle_under_way_when_the_branch_began_is_fought_once_even_across_a_load() {
    let recording = dataset::testing::recording_runs(&[(0, 10), (10, 10)], |synthetic, run, ordinal| {
        let won = u32::from(run == 0 && ordinal >= 5);
        write_leaders(synthetic, 30 + ordinal, LeaderBattleTotalRow { leader: handle(1), fought: 0, won, lost: 0 });
        if run == 0 && ordinal < 5 || run == 1 && ordinal == 0 {
            under_way(synthetic, [handle(1), handle(2)], [handle(3), 0]);
        } else {
            under_way(synthetic, [0, 0], [0, 0]);
        }
    });
    let facts = Facts { names: Arc::new(names()), ..Facts::default() };
    let campaign = Campaign { facts, recording, stretches: vec![(0, 0, 9), (1, 10, 19)], span: Span::new(0, 19).unwrap(), witnessed: BTreeMap::new() };
    let (one, two, three) = (handle(1).to_string(), handle(2).to_string(), handle(3).to_string());
    let career = dataset_fixtures::states(&campaign, Registration::Chain(&crate::leader_career::DATASET), &crate::leader_career::LEADER_CAREER.instance(crate::leader_career::LEADER_CAREER.defaults()));
    let counts = |at: &State, key: &str| ["fought", "won", "lost"].map(|c| number(cell(at, key, c)));
    assert_eq!(counts(&career[&0], &one), [1, 0, 0].map(whole), "a commander leading a battle when the branch began has fought it, though the recorder held it as the run's baseline");
    assert_eq!(cell(&career[&0], &one, "fought").value().cloned(), Some(Value::known(Fixed::integer(1))), "and that count is whole");
    assert_eq!(counts(&career[&9], &one), [1, 1, 0].map(whole), "so its won battle is one it fought");
    assert_eq!(counts(&career[&19], &one), [1, 1, 0].map(whole), "a run after a load does not count again a battle the branch already counted");
    assert_eq!(counts(&career[&0], &three)[0], whole(1), "naval battles too");
    let choices = dataset_fixtures::states(&campaign, Registration::Chain(&crate::leader_choices::DATASET), &crate::leader_choices::LEADER_CHOICES.instance(crate::leader_choices::LEADER_CHOICES.defaults()));
    assert_eq!(number(cell(&choices[&19], &one, "fought")), whole(1), "the commander chooser counts the same");
    assert_eq!(number(cell(&choices[&0], &two, "fought")), whole(1));
}

#[test]
fn battle_counts_handed_the_parents_reading_of_the_load_hour_count_it() {
    let recording = dataset::testing::recording_runs(&[(0, 10), (9, 11)], |synthetic, run, ordinal| {
        let fought = ordinal + u32::from(run == 0);
        write_leaders(synthetic, 30 + ordinal, LeaderBattleTotalRow { leader: handle(1), fought, won: fought / 2, lost: fought / 5 });
    });
    let facts = Facts { names: Arc::new(names()), ..Facts::default() };
    let campaign = Campaign { facts, recording, stretches: vec![(0, 0, 9), (1, 9, 19)], span: Span::new(0, 19).unwrap(), witnessed: BTreeMap::new() };
    let one = handle(1).to_string();
    for (registration, instance) in [
        (Registration::Chain(&crate::leader_career::DATASET), crate::leader_career::LEADER_CAREER.instance(crate::leader_career::LEADER_CAREER.defaults())),
        (Registration::Chain(&crate::leader_choices::DATASET), crate::leader_choices::LEADER_CHOICES.instance(crate::leader_choices::LEADER_CHOICES.defaults())),
    ] {
        let fought = |handed: i32| {
            let state = dataset_fixtures::across_a_load(&campaign, registration, &instance, (0, 0), (1, 9, 19), handed).state.expect("a table");
            cell(&state, &one, "fought").value().cloned()
        };
        assert_eq!(fought(9), Some(Value::known(Fixed::integer(20))), "handed the parent's reading of the hour of the load, the branch counts every battle an unbroken run would");
        let load_hour = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(9));
        assert_eq!(
            fought(8),
            Some(Value::partial(Fixed::integer(19), dataset::rows::reason(&load_hour), widget_data::Bound::AtLeast)),
            "handed the hour before, the run counts again from its second hour and misses the battle the parent counted in the hour of the load, so the count is a lower bound naming that load"
        );
    }
}

fn force(name: &str) -> Instance {
    leaders::LEADERS.instance(leaders::LEADERS.params([("force", name)]).unwrap())
}

fn row(state: &State, key: &str) -> Option<usize> {
    state.table.position(&RowKey::from(key))
}

fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
    let at = state.table.column(column).unwrap_or_else(|| panic!("no column {column}"));
    state.table.cell(row(state, key).unwrap_or_else(|| panic!("no row {key} at this hour")), at)
}

fn known(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(text) => text.text().map(|t| t.as_str().to_owned()),
        _ => None,
    }
}

fn missing(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::NotRecorded(why)) | Cell::Value(Value::NotRecorded(why)) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

fn number(cell: &Cell) -> Option<Fixed> {
    cell.value().and_then(Value::measured)
}

fn whole(n: i128) -> Option<Fixed> {
    Some(Fixed::integer(n))
}

#[test]
fn leaders_show_each_commander_of_the_force_with_its_traits_and_withhold_those_it_cannot_place() {
    let campaign = leaders_campaign(120);
    let army = dataset_fixtures::states(&campaign, Registration::Chain(&leaders::DATASET), &force("army"));
    dataset_fixtures::read_again_at_a_load(&campaign, Registration::Chain(&leaders::DATASET), &force("army"), (0, 0), 40, 65);
    let (one, two) = (handle(1).to_string(), handle(2).to_string());
    let at = &army[&30];
    assert_eq!(known(cell(at, &one, "name")).as_deref(), Some("Varo Quill"), "the commander is named by its character's recorded name key");
    assert_eq!(known(cell(at, &one, "rank")).as_deref(), Some("Marshal of Tests"), "a field marshal's rank is the recording's own localisation");
    assert_eq!(known(cell(at, &one, "country")).as_deref(), Some("K00"), "the commander serves the country whose slot holds its owner");
    assert_eq!(number(cell(at, &one, "skill")), whole(3));
    assert_eq!(["attack", "defense", "third", "fourth"].map(|c| number(cell(at, &one, c))), [4, 3, 2, 1].map(whole), "the four skills as recorded");
    assert!(["won", "lost", "fought"].iter().all(|c| at.table.column(c).is_none()), "battle counts run across loads, so the commander's career carries them, not this hour's table");
    let alpha = format!("{one}/0");
    assert_eq!(known(cell(at, &alpha, "parent")), Some(one.clone()), "a trait row names its commander");
    assert_eq!(known(cell(at, &alpha, "name")).as_deref(), Some("Alpha Knack"), "a trait is named from the recording's localisation");
    assert!(matches!(cell(at, &alpha, "art"), Cell::Art(art) if &*art.handle == "stand-in/1/GFX_trait_unknown/sprite/1/0/GFX_trait_ztrait_alpha"), "a trait's art is its sprite handle, standing in with the game's trait placeholder: {:?}", cell(at, &alpha, "art"));
    let beta = cell(at, &format!("{one}/1"), "name");
    assert!(matches!(beta, Cell::Text(TextValue::Known(t)) if t.as_str().starts_with("ztrait_")), "a trait the recording does not name shows its key: {beta:?}");
    assert_eq!(missing(cell(at, &two, "skill")).as_deref(), Some("The commander's skill was not recorded at this hour"), "a skill not recorded is missing, never zero");
    assert_eq!(missing(cell(at, &two, "name")).as_deref(), Some("The commander's character is not recorded at this hour"));
    for hidden in [3, 4, 5, 6, 8] {
        assert!(row(at, &handle(hidden).to_string()).is_none(), "commander {hidden} is not shown in the army table");
    }
    assert_eq!(at.population.unplaced, 2, "the scripted commander and the one whose country no slot holds are counted as not placed");
    assert_eq!(at.population.refused.as_ref().map(|r| r.as_str()), Some(leaders::HIDDEN_VISIBILITY));
    assert_eq!(number(cell(&army[&44], &one, "skill")), whole(6), "a skill rise is shown at its hour");
    assert!(army[&47].missing.is_some(), "an hour without a session is refused");
    assert!(row(&army[&55], &format!("{one}/2")).is_some(), "a trait gained is shown from its hour");
    assert_eq!(known(cell(&army[&65], &two, "country")).as_deref(), Some("K03"), "a commander that changes country is shown under its new one");
    let navy = dataset_fixtures::states(&campaign, Registration::Chain(&leaders::DATASET), &force("navy"));
    let three = handle(3).to_string();
    assert_eq!(known(cell(&navy[&30], &three, "rank")).as_deref(), Some("Captain of Tests"), "the navy table holds the admirals");
    assert!(row(&navy[&30], &one).is_none(), "and none of the generals");
    let labels: Vec<&str> = navy[&30].table.columns().iter().map(|c| &*c.label).collect();
    assert!(labels.contains(&"Maneuvering") && labels.contains(&"Coordination"), "a navy commander's third and fourth skills are named as the game names them: {labels:?}");
}

#[test]
fn a_rank_or_name_the_table_cannot_give_says_why() {
    let names = names();
    assert!(matches!(leaders::rank(&names, ARMY, 7), TextValue::NotRecorded(why) if why.as_str() == "This rank is not one the game names"));
    assert!(matches!(leaders::rank(&names, NAVY, 0), TextValue::NotRecorded(_)), "a navy commander is never a field marshal");
    let person = |name: &'static [u8], token: &'static [u8]| leaders::person(&names, Some(leaders::Person { name, token }));
    assert!(matches!(person(b"", b""), TextValue::NotRecorded(why) if why.as_str().contains("character's definition")));
    assert_eq!(person(b"", b"KZ_unknown"), TextValue::Known(widget_data::Text::new("KZ_unknown").unwrap()), "a name key the recording does not localise shows the key");
    assert!(matches!(person(b"", &[0xff, 0xfe]), TextValue::NotRecorded(_)));
    assert_eq!(person(b"Kazuo Tarnei", b""), TextValue::Known(widget_data::Text::new("Kazuo Tarnei").unwrap()), "a generated commander is named by the name the game stored for it");
}

fn program(view: &View) -> views::PerHour<widget_models::table::TableModel> {
    match view.program {
        Program::Table(program) | Program::Stamped(views::Stamped::Table(program)) => program,
        _ => panic!("{} is a table", view.kind),
    }
}

#[test]
fn the_generals_table_shows_commanders_with_their_trait_strip_sorted_by_skill() {
    let campaign = leaders_campaign(120);
    let army = dataset_fixtures::states(&campaign, Registration::Chain(&leaders::DATASET), &force("army"));
    let state = &army[&55];
    let view = &crate::generals::LAND;
    let leaders = view.options.iter().find(|spec| spec.name == "leaders").expect("one view switches between generals and admirals");
    assert_eq!(
        (leaders.label, leaders.kind),
        ("Leaders", views::OptionKind::Choice { choices: &[("army", "Generals"), ("navy", "Admirals")], default: "army" }),
        "the old Leaders switch, Generals by default"
    );
    let career_instance = crate::leader_career::LEADER_CAREER.instance(crate::leader_career::LEADER_CAREER.defaults());
    let countries = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    assert_eq!(view.sources(&view.options(Vec::new()).unwrap()).unwrap(), [force("army"), career_instance.clone(), countries.clone()], "the commanders' table, their careers for the battle counts, and the country names");
    let admirals = view.options([("leaders".to_owned(), OptionValue::Choice(Arc::from("navy")))]).unwrap();
    assert_eq!(view.sources(&admirals).unwrap(), [force("navy"), career_instance.clone(), countries], "Admirals reads the navy's commanders");
    let career = dataset_fixtures::states(&campaign, Registration::Chain(&crate::leader_career::DATASET), &career_instance);
    let sides = [views::Side::Read(Arc::new(state.clone())), views::Side::Read(Arc::new(career[&55].clone()))];
    let beside = views::Beside::new(view.reads, &sides);
    let model = program(view)(&view.options(Vec::new()).unwrap(), state, &state.population, &beside, 55).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["commander", "country", "skill", "attack", "defense", "third", "fourth", "traits", "won", "lost", "win-rate", "fought", "unresolved"]);
    assert_eq!(model.len(), 2, "one row per commander; traits are not rows");
    let hidden: Vec<&str> = model.spec().looks.iter().zip(model.columns()).skip(1).filter(|(look, _)| look.hidden).map(|(_, c)| &*c.key).collect();
    assert_eq!(hidden, ["fought", "unresolved"], "battles fought and unresolved are offered, hidden by default as the old table had them");
    let first = model.rows().position(&RowKey::from(handle(1).to_string().as_str())).unwrap();
    let figure = |key: &str| match model.rows().cell(first, model.column(key).unwrap()) {
        TableCell::Figure(f) => f.value.measured(),
        other => panic!("{key} is a figure: {other:?}"),
    };
    assert_eq!((figure("fought"), figure("unresolved")), (whole(11), whole(4)), "fought as the career carries it, and unresolved is fought less won and lost (11 - 5 - 2)");
    let flag_name = |model: &widget_models::table::TableModel| match model.rows().cell(first, model.column("country").unwrap()) {
        TableCell::Flags(widget_models::table::FlagList::Listed(items, _)) => items[0].name.text().map(|t| t.as_str().to_owned()),
        other => panic!("the country is a flag: {other:?}"),
    };
    let mut countries = widget_data::model::Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| widget_data::model::Column::new(c.key, c.label)).collect());
    let text = |s: &str| Cell::Text(TextValue::Known(widget_data::Text::new(s).unwrap()));
    countries.push(RowKey::from("K00#0"), vec![text("Korr Republic"), Cell::Empty, Cell::Empty, text("K00")]).unwrap();
    let named = [views::Side::Read(Arc::new(state.clone())), views::Side::Read(Arc::new(career[&55].clone())), views::Side::Read(Arc::new(dataset::testing::holders_of(&State::new(countries), 0)))];
    let named = program(view)(&view.options(Vec::new()).unwrap(), state, &state.population, &views::Beside::new(view.reads, &named), 55).unwrap();
    assert_eq!(flag_name(&named).as_deref(), Some("Korr Republic"), "the flag is named as the country, never its tag (ADR 0301)");
    let unread = program(view)(&view.options(Vec::new()).unwrap(), state, &state.population, &views::Beside::NONE, 55).unwrap();
    let first_unread = unread.rows().position(&RowKey::from(handle(1).to_string().as_str())).unwrap();
    assert!(matches!(unread.rows().cell(first_unread, unread.column("won").unwrap()), TableCell::Figure(f) if matches!(&f.value, Value::NotRecorded(_))), "without the careers the battle counts are not recorded, never zero");
    let date = |prefix: &str, hour: i32| format!("{prefix} {}", widget_data::date::format_date_time(hour));
    let trait_tips: Vec<(String, Option<String>, bool, bool)> = model
        .rows()
        .info(first)
        .tips
        .iter()
        .map(|t| match &t.figure {
            widget_models::table::TipFigure::Text(text) => (t.label.to_string(), text.text().map(|n| n.as_str().to_owned()), t.indent, t.divider),
            widget_models::table::TipFigure::Value(..) => (t.label.to_string(), None, t.indent, t.divider),
        })
        .collect();
    assert_eq!(
        trait_tips,
        [
            ("Alpha Knack".to_owned(), Some(date(crate::generals::HELD_BEFORE, 0)), true, true),
            ("ztrait_beta".to_owned(), Some(date(crate::generals::GAINED, 30)), true, false),
            ("ztrait_gamma".to_owned(), Some(crate::generals::UNDATED.to_owned()), true, false),
        ],
        "the hover lists each trait by its recorded name with when it was gained or first held"
    );
    let alpha = format!("{}/0", handle(1));
    assert_eq!((cell(state, &alpha, "trait-date").value().and_then(Value::measured), cell(state, &alpha, "trait-gain").value().and_then(Value::measured)), (Some(Fixed::ZERO), Some(Fixed::ZERO)), "a trait held before its first sighting is dated at it");
    let skill = model.column("skill").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(skill).unwrap(), widget_data::Direction::Descending)), "sorted by skill, highest first");
    let one = model.rows().position(&RowKey::from(handle(1).to_string().as_str())).unwrap();
    match model.rows().cell(one, model.column("traits").unwrap()) {
        TableCell::Icons(widget_models::table::Icons::Listed(icons, _)) => assert_eq!(icons.len(), 3, "the trait strip holds every trait the commander holds"),
        other => panic!("the traits are a strip of icons: {other:?}"),
    }
    assert!(model.spec().warnings.iter().any(|w| w.contains("scripted condition")), "the table says why commanders are missing: {:?}", model.spec().warnings);
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K01")]))]).unwrap();
    let model = program(view)(&only, state, &state.population, &beside, 55).unwrap();
    assert_eq!((model.len(), model.rows().key(0).as_str()), (1, handle(2).to_string().as_str()), "chosen countries keep only their commanders");
}

struct DecoratedDefs;

impl dataset::definitions::DefinitionSource for DecoratedDefs {
    fn idea(&self, _: &str) -> Result<Option<dataset::definitions::Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<dataset::definitions::Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<dataset::definitions::Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<dataset::definitions::Operation>, String> { Ok(None) }
    fn division_name_group(&self, group: &[u8], order: i32, _ordered: bool) -> Result<String, String> {
        match group {
            b"ZZ_INF_GROUP" => Ok(if order == 1 { "1st Zorr Guard".to_owned() } else { format!("{order}th Zorr Guard") }),
            other => Err(format!("Unknown division name group {}", String::from_utf8_lossy(other))),
        }
    }
    fn medal(&self, ordinal: i32, token: &str) -> Result<Option<dataset::definitions::Medal>, String> {
        Ok((ordinal == 1 && token == "zz_star").then(|| dataset::definitions::Medal { icon: Some("GFX_zz_star".to_owned()), frame: 2 }))
    }
    fn define_fixed5_array(&self, namespace: &str, name: &str) -> Result<Vec<i64>, String> {
        if namespace == "NMilitary" && name == "UNIT_EXP_LEVELS" {
            return Ok(vec![10_000, 30_000, 75_000, 90_000]);
        }
        Err(format!("Unknown define array {namespace}.{name}"))
    }
    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"decorated-test-defs");
    }
}

fn summary(division: u64, available: u8, amount: i32) -> Arc<replay_data::rows::DivisionHistoryRow> {
    let reason = if available == 0 { b"the zz history was withheld".to_vec() } else { Vec::new() };
    Arc::new(replay_data::rows::DivisionHistoryRow { division, list: replay_data::rows::DivisionHistoryRow::SUMMARY, ordinal: 0, available, amount, reason, ..Default::default() })
}

fn decorated_campaign(hours: u32) -> Campaign {
    let recording = recording(hours.div_ceil(720), |synthetic, h| write_divisions(synthetic, h, Some(1_234_567), false));
    let last = i32::try_from(hours).unwrap() - 1;
    Campaign { facts: decorated_facts(), recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn write_divisions(synthetic: &mut replay_journal::synthetic::Synthetic, h: u32, killed_raw: Option<i64>, departing: bool) {
    use replay_data::rows::{
        DivisionHistoryRow, DivisionKillsRow, DivisionLandInputsRow, DivisionManpowerContributor, DivisionRow, DivisionStatusRow, DivisionTemplateIconRow, DivisionTemplateRow, LexicalTokenRow,
        NameOperands, Recorded,
    };
    let holders: Vec<_> = (0..4).map(|slot| holder(&tag(slot), slot, slot, COUNTRY + slot)).collect();
    snapshot(synthetic, TableId::TagHolders, &holders);
    let names: Vec<TagNameRow> = (0..4).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
    snapshot(synthetic, TableId::TagNames, &names);
    snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 77, literal: b"zz_star".to_vec() }]);
    let division = |id: u64, owner: u32, template: u64| DivisionRow { id, roster_owner: owner, template, ..Default::default() };
    let mut divisions = vec![
        division(1, COUNTRY, 500),
        DivisionRow { expeditionary_owner: COUNTRY + 2, ..division(2, COUNTRY + 1, 501) },
        division(3, COUNTRY + 1, 500),
        DivisionRow { reveal_skip: 1, ..division(4, COUNTRY, 500) },
        division(5, COUNTRY + 3, 500),
        division(6, 9999, 500),
    ];
    if departing {
        divisions.push(division(7, COUNTRY, 500));
    }
    snapshot(synthetic, TableId::Divisions, &divisions);
    let award = |ordinal: u32| {
        Arc::new(DivisionHistoryRow {
            division: 1,
            list: DivisionHistoryRow::AWARDS,
            ordinal,
            available: 1,
            medal_token: Some(77),
            medal_definition: Some(1),
            medal_enabled: 1,
            ..Default::default()
        })
    };
    let history = [
        summary(1, 1, if h >= 40 { 3 } else { 1 }),
        award(0),
        award(1),
        summary(2, 1, 2),
        summary(3, 1, i32::from(h >= 60)),
        summary(4, 1, 5),
        summary(5, 0, 0),
        summary(6, 1, 1),
    ];
    snapshot(synthetic, TableId::DivisionHistory, &history);
    let status = [
        DivisionStatusRow {
            division: 1,
            career_counter: Recorded::Value(Some(120 + i32::try_from(h).unwrap())),
            name: Recorded::NotRecorded,
            naming: Recorded::Value(Some(NameOperands { kind: 0, group: b"ZZ_INF_GROUP".to_vec(), order: 1, ordered: 1, ..Default::default() })),
            experience: Recorded::Value(Some(40_000_000)),
            ..Default::default()
        },
        DivisionStatusRow { division: 2, ..Default::default() },
    ];
    snapshot(synthetic, TableId::DivisionStatus, &status);
    snapshot(
        synthetic,
        TableId::DivisionLandInputs,
        &[DivisionLandInputsRow { division: 1, manpower: vec![DivisionManpowerContributor { country: COUNTRY, amount: 1_000 }], ..Default::default() }],
    );
    if let Some(killed_raw) = killed_raw {
        let kills = [DivisionKillsRow { division: 1, killed_raw, incomplete_from: None }, DivisionKillsRow { division: 2, killed_raw: 10, incomplete_from: Some(5) }];
        snapshot(synthetic, TableId::DivisionKills, &kills);
    }
    let templates = [DivisionTemplateRow { template: 500, name: b"Zed Rifles".to_vec(), ..Default::default() }, DivisionTemplateRow { template: 501, name_key: Recorded::Value(b"ZZ_TEMPLATE_KEY".to_vec()), ..Default::default() }];
    snapshot(synthetic, TableId::DivisionTemplates, &templates);
    let icon = |template: u64, custom_icon: i32| DivisionTemplateIconRow { template, priority_unit: 3, priority_unit_name: b"zinfantry".to_vec(), custom_icon, ..Default::default() };
    snapshot(synthetic, TableId::DivisionTemplateIcons, &[icon(500, -1), icon(501, 4)]);
}

fn decorated_facts() -> Facts {
    let mut names = Names::default();
    names.insert("ZZ_TEMPLATE_KEY", "Quell Guard");
    names.insert("K02_ZZ_TEMPLATE_KEY", "Quell Vanguard");
    names.insert("zz_star", "Zorr Star");
    names.insert("UNIT_LEVEL_2", "Regular");
    Facts { names: Arc::new(names), definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(DecoratedDefs))), ..Facts::default() }
}

fn loaded_divisions(missed: bool) -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 10), (10, 10)], |synthetic, _, ordinal| write_divisions(synthetic, 30 + ordinal, Some(i64::from(ordinal + 1) * 100_000), false));
    let first_run_last = if missed { 8 } else { 9 };
    Campaign { facts: decorated_facts(), recording, stretches: vec![(0, 0, first_run_last), (1, 10, 19)], span: Span::new(0, 19).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn enemy_killed_carries_across_a_load() {
    let choices_instance = crate::division_choices::DIVISION_CHOICES_DESC.instance(crate::division_choices::DIVISION_CHOICES_DESC.defaults());
    let choices = dataset_fixtures::states(&loaded_divisions(false), Registration::Chain(&crate::division_choices::DATASET), &choices_instance);
    assert_eq!([9, 19].map(|hour| number(cell(&choices[&hour], "1", "enemy-killed"))), [whole(10), whole(20)], "the recorder counts kills again from zero after a load, and the branch's kills so far are carried on");
    assert_eq!(missing(cell(&choices[&19], "2", "enemy-killed")).as_deref(), Some(game_model::division_career::KILLS_UNKNOWN), "kills not known in a run stay not known");
    let decorated = dataset_fixtures::states(&loaded_divisions(false), Registration::Chain(&crate::decorated::DATASET), &decorated_defaults());
    let view = &crate::decorated_view::TABLE;
    let sides = [views::Side::Read(Arc::new(decorated[&19].clone())), views::Side::Read(Arc::new(choices[&19].clone()))];
    let model = program(view)(&view.options(Vec::new()).unwrap(), &decorated[&19], &decorated[&19].population, &views::Beside::new(view.reads, &sides), 19).unwrap();
    let first = model.rows().position(&RowKey::from("1")).unwrap();
    assert!(matches!(model.rows().cell(first, model.column("enemy-killed").unwrap()), TableCell::Figure(f) if f.value.measured() == whole(20)), "the decorated table shows the carried kills");

    let missed = dataset_fixtures::states(&loaded_divisions(true), Registration::Chain(&crate::division_choices::DATASET), &choices_instance);
    let killed = cell(&missed[&19], "1", "enemy-killed").value().cloned().unwrap();
    assert!(matches!(&killed, Value::Partial { value, bound: widget_data::Bound::AtLeast, reason } if *value == Fixed::integer(19) && reason.as_str() == crate::division_choices::MISSED_AT_LOAD), "hours missed at the load make the carried kills a lower bound: {killed:?}");

    let recording = dataset::testing::recording_runs(&[(0, 10), (9, 11)], |synthetic, _, ordinal| write_divisions(synthetic, 30 + ordinal, Some(i64::from(ordinal + 1) * 100_000), false));
    let at_the_last_hour = Campaign { facts: decorated_facts(), recording, stretches: vec![(0, 0, 9), (1, 9, 19)], span: Span::new(0, 19).unwrap(), witnessed: BTreeMap::new() };
    let handed_before = dataset_fixtures::across_a_load(&at_the_last_hour, Registration::Chain(&crate::division_choices::DATASET), &choices_instance, (0, 0), (1, 9, 19), 8).state.expect("a table");
    assert_eq!(cell(&handed_before, "1", "enemy-killed").value(), Some(&Value::known(Fixed::integer(20))), "a run loaded at its parent's last hour counts that hour's kills from the damage rows it reads there, so handed the hour before it counts every kill an unbroken run would, exactly");
}

#[test]
fn a_division_gone_before_kills_were_first_read_has_the_kills_read_when_it_left() {
    let recording = recording(1, |synthetic, h| write_divisions(synthetic, 30 + h, (h > 0).then_some(100_000), h == 0));
    let campaign = Campaign { facts: decorated_facts(), recording, stretches: vec![(0, 0, 4)], span: Span::new(0, 4).unwrap(), witnessed: BTreeMap::new() };
    let choices_instance = crate::division_choices::DIVISION_CHOICES_DESC.instance(crate::division_choices::DIVISION_CHOICES_DESC.defaults());
    let choices = dataset_fixtures::states(&campaign, Registration::Chain(&crate::division_choices::DATASET), &choices_instance);
    assert!(missing(cell(&choices[&0], "7", "enemy-killed")).is_some(), "kills are not known before the kills table is first read");
    assert_eq!(number(cell(&choices[&4], "7", "enemy-killed")), whole(0), "a division that left before the recording saw it kill anyone killed no one the recording counted: {:?}", cell(&choices[&4], "7", "enemy-killed"));
}

fn decorated_defaults() -> Instance {
    crate::decorated::DECORATED.instance(crate::decorated::DECORATED.defaults())
}

#[test]
fn decorated_divisions_rank_the_divisions_holding_medals_with_their_counter_and_figures() {
    let states = dataset_fixtures::states(&decorated_campaign(120), Registration::Chain(&crate::decorated::DATASET), &decorated_defaults());
    let at = &states[&30];
    assert_eq!(known(cell(at, "1", "name")).as_deref(), Some("1st Zorr Guard"), "a division is named from its recorded name group");
    assert_eq!(known(cell(at, "1", "template")).as_deref(), Some("Zed Rifles"), "its template's recorded name stays alongside it");
    assert!(
        matches!(cell(at, "2", "name"), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "Quell Vanguard"),
        "a division without recorded name operands falls back to its template name, marked partial: {:?}",
        cell(at, "2", "name")
    );
    assert_eq!(known(cell(at, "2", "template")).as_deref(), Some("Quell Vanguard"), "a template without a literal name is named from its key, its owner's own key first");
    assert!(matches!(cell(at, "1", "counter"), Cell::Art(art) if &*art.handle == "unit/1/zinfantry"), "the counter is the priority unit's: {:?}", cell(at, "1", "counter"));
    assert!(matches!(cell(at, "2", "counter"), Cell::Art(art) if art.handle.starts_with("template/1/4/")), "a custom icon is the template's own, its priority unit kept for when the content declares no such picture: {:?}", cell(at, "2", "counter"));
    assert_eq!(known(cell(at, "1", "country")).as_deref(), Some("K00"));
    assert_eq!(known(cell(at, "2", "country")).as_deref(), Some("K02"), "a lent division counts for its expeditionary owner");
    assert_eq!(number(cell(at, "1", "medals")), whole(1));
    assert_eq!(known(cell(at, "1", "level-name")).as_deref(), Some("Regular"), "experience level is resolved from NMilitary.UNIT_EXP_LEVELS");
    assert_eq!(number(cell(at, "1", "experience")), Some(Fixed::from_i64(40_000, 5).unwrap()));
    assert_eq!(known(cell(at, "1/m/1", "parent")).as_deref(), Some("1"));
    assert_eq!(known(cell(at, "1/m/1", "name")).as_deref(), Some("Zorr Star"));
    assert_eq!(number(cell(at, "1/m/1", "medals")), whole(2), "duplicate awards of the same medal are counted together");
    assert!(matches!(cell(at, "1/m/1", "counter"), Cell::Art(art) if art.handle.contains("GFX_zz_star")));
    assert!(at.table.column("enemy-killed").is_none(), "kills run across loads, so the division's service summary carries them, not this hour's table");
    assert_eq!(number(cell(at, "1", "casualties")), whole(150));
    assert!(missing(cell(at, "2", "casualties")).is_some(), "casualties not recorded are missing, never zero");
    for absent in ["3", "4", "5", "6"] {
        assert!(row(at, absent).is_none(), "division {absent} is not ranked at hour 30");
    }
    assert_eq!(at.population.unplaced, 2, "a refused history and a division whose country no slot holds are counted as not placed");
    assert_eq!(number(cell(&states[&44], "1", "medals")), whole(3), "a medal awarded is counted from its hour");
    assert!(states[&47].missing.is_some(), "an hour without a session is refused");
    assert!(row(&states[&65], "3").is_some(), "a division's first medal brings it into the table");
    let view = &crate::decorated_view::TABLE;
    let choices = dataset_fixtures::states(&decorated_campaign(120), Registration::Chain(&crate::division_choices::DATASET), &crate::division_choices::DIVISION_CHOICES_DESC.instance(crate::division_choices::DIVISION_CHOICES_DESC.defaults()));
    let sides = [views::Side::Read(Arc::new(at.clone())), views::Side::Read(Arc::new(choices[&30].clone()))];
    let beside = views::Beside::new(view.reads, &sides);
    let model = program(view)(&view.options(Vec::new()).unwrap(), at, &at.population, &beside, 30).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["division", "country", "medals", "awards", "experience", "enemy-killed", "casualties"]);
    let killed = |key: &str| match model.rows().cell(model.rows().position(&RowKey::from(key)).unwrap(), model.column("enemy-killed").unwrap()) {
        TableCell::Figure(f) => f.value.clone(),
        other => panic!("enemy killed is a figure: {other:?}"),
    };
    assert_eq!(killed("1").measured(), whole(12), "enemy killed in whole men, rounded, from the division's service summary");
    assert!(matches!(killed("2"), Value::NotRecorded(why) if why.as_str() == game_model::division_career::KILLS_UNKNOWN), "kills after an unrecorded battle exit are not known, never a lower number");
    let unread = program(view)(&view.options(Vec::new()).unwrap(), at, &at.population, &views::Beside::NONE, 30).unwrap();
    assert!(matches!(unread.rows().cell(unread.rows().position(&RowKey::from("1")).unwrap(), unread.column("enemy-killed").unwrap()), TableCell::Figure(f) if matches!(&f.value, Value::NotRecorded(_))), "without the service summaries the kills are not recorded, never zero");
    let medals = model.column("medals").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(medals).unwrap(), widget_data::Direction::Descending)), "most decorated first");
    let one = model.rows().position(&RowKey::from("1")).unwrap();
    match model.rows().cell(one, model.column("division").unwrap()) {
        TableCell::Who(who) => assert_eq!(who.sub.as_ref().and_then(TextValue::text).map(widget_data::Text::as_str), Some("Zed Rifles"), "the template name always sits on the division's second line"),
        other => panic!("expected division who cell: {other:?}"),
    }
    match model.rows().cell(one, model.column("awards").unwrap()) {
        TableCell::Icons(widget_models::table::Icons::Listed(icons, _)) => {
            assert_eq!(icons.len(), 1);
            assert_eq!((icons[0].name.as_str(), icons[0].count), ("Zorr Star", Some(2)));
        }
        other => panic!("expected award icon strip: {other:?}"),
    }
    assert!(model.rows().info(one).tips.is_empty(), "the awards are listed once, by the strip itself, each with how many times it was given");
    assert!(model.spec().warnings.iter().any(|w| w.contains("2 divisions")), "the table says how many divisions are not ranked: {:?}", model.spec().warnings);
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K02")]))]).unwrap();
    let model = program(view)(&only, at, &at.population, &beside, 30).unwrap();
    assert_eq!((model.len(), model.rows().key(0).as_str()), (1, "2"), "chosen countries keep only their divisions");
}

#[test]
fn enemy_killed_rounds_to_whole_men_and_a_counter_needs_a_priority_unit() {
    use crate::template::counter;
    use game_model::division_career::enemy_killed_men;
    assert_eq!([149_999, 49_999, 150_000].map(enemy_killed_men), [1, 0, 2], "half a man rounds up, as the game shows it");
    assert!(counter(0, b"zinfantry", -1).is_none(), "a template without a priority unit has no counter");
    assert!(counter(3, b"", -1).is_none(), "nor one whose unit is unnamed");
    assert_eq!(counter(3, b"zinfantry", 121), Some(dataset::art::template(121, Some("zinfantry"), "zinfantry")), "a custom icon keeps the priority unit the game draws when no such picture is declared");
    assert_eq!(counter(3, b"", 7), Some(dataset::art::template(7, None, "custom")));
    assert_eq!(counter(3, b"zinfantry", 0x8000), Some(dataset::art::unit("zinfantry", "zinfantry")), "an index the game reads as negative is no custom icon");
}

#[test]
fn decorated_divisions_are_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::decorated::DATASET);
    let instance = decorated_defaults();
    let campaign = decorated_campaign(120);
    dataset_fixtures::shapes::property(&campaign, registration, &instance, 16).unwrap();
}

fn decorated_holders() -> Arc<State> {
    use widget_data::model::{Column, Paint, Table};
    let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let num = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
    for slot in 0..4u32 {
        let t = tag(slot);
        let name = format!("Korrland Province {slot}");
        table
            .push(RowKey::new(format!("{t}#{slot}@0")), vec![Cell::Text(TextValue::Known(widget_data::Text::new(name.as_str()).unwrap())), Cell::Paint(Paint::Series(0)), Cell::Art(dataset::art::flag([t.as_str()], t.as_str())), Cell::Text(TextValue::Known(widget_data::Text::new(t.as_str()).unwrap())), num(i64::from(slot)), num(0), Cell::Empty])
            .unwrap();
    }
    Arc::new(State::new(table))
}

#[test]
fn a_decorated_divisions_country_is_named_from_the_recorded_holders_at_the_shown_hour_never_by_its_tag() {
    let choices_instance = crate::division_choices::DIVISION_CHOICES_DESC.instance(crate::division_choices::DIVISION_CHOICES_DESC.defaults());
    let choices = dataset_fixtures::states(&loaded_divisions(false), Registration::Chain(&crate::division_choices::DATASET), &choices_instance);
    let decorated = dataset_fixtures::states(&loaded_divisions(false), Registration::Chain(&crate::decorated::DATASET), &decorated_defaults());
    let view = &crate::decorated_view::TABLE;
    let named = |sides: &[views::Side]| {
        let model = program(view)(&view.options(Vec::new()).unwrap(), &decorated[&19], &decorated[&19].population, &views::Beside::new(view.reads, sides), 19).unwrap();
        let col = model.column("country").unwrap();
        (0..model.len())
            .map(|row| match model.rows().cell(row, col) {
                TableCell::Flags(widget_models::table::FlagList::Listed(items, _)) => items[0].name.clone(),
                other => panic!("a flag list: {other:?}"),
            })
            .collect::<Vec<TextValue>>()
    };
    let with = [views::Side::Read(Arc::new(decorated[&19].clone())), views::Side::Read(Arc::new(choices[&19].clone())), views::Side::Read(decorated_holders())];
    let names = named(&with);
    assert!(!names.is_empty());
    for n in &names {
        let text = n.text().map(|t| t.as_str().to_owned()).unwrap_or_default();
        assert!(text.starts_with("Korrland Province "), "a division's country is named as the recording names it at the shown hour, never by its tag: {n:?}");
    }
    let without = [views::Side::Read(Arc::new(decorated[&19].clone())), views::Side::Read(Arc::new(choices[&19].clone()))];
    for n in named(&without) {
        assert!(matches!(n, TextValue::NotRecorded(_)), "with no country names beside it, the country's name is not recorded, never its tag: {n:?}");
    }
}
