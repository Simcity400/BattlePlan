use std::sync::Arc;

use app_shell::details::projects::{self, Link};
use app_shell::details::reader::{self, Readers};
use app_state::Machine;
use app_state::details::{Area, Details, DetailsEvent, Opening, Origin, Shown};
use app_state::layout::PlacementId;
use dashboard_engine::live::{Ask, Generation};
use replay_data::rows::facility_operand as kind;
use widget_core::date::format_date_time;
use widget_core::model::RowKey;
use widget_core::tooltip::{TipRow, TipValue, Tooltip};

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn shown_text(value: &TipValue) -> String {
    match value {
        TipValue::Text(text) | TipValue::Figure(text) => text.clone(),
        TipValue::Partial { figure, .. } => figure.clone(),
        _ => widget_core::missing::DASH.to_owned(),
    }
}

fn value_of<'a>(facts: &'a Tooltip, label: &str) -> Vec<&'a TipRow> {
    facts.rows.iter().filter(|row| row.label == label).collect()
}

fn one(facts: &Tooltip, label: &str) -> String {
    let rows = value_of(facts, label);
    assert!(!rows.is_empty(), "the window shows {label}: {:#?}", facts.rows);
    shown_text(&rows[0].value)
}

#[test]
fn a_special_project_window_reads_once_through_its_own_reader_opens_technology_and_entity_windows_inside_it_and_each_closes_leaving_no_interest() {
    let folder = Folder(std::env::temp_dir().join(format!("bp-special-project-window-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("native.battleplan");
    dashboard_base::test_fixtures::bakeable_projects_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, true);
    let opened = app_shell::native::Native::open(&path, app_shell::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
    let branch = opened.recording.branches[0].id;
    let shared = opened.native.live(branch).unwrap();
    let reader = opened.native.reader().clone();
    let hour = 30;
    let instance = native_research::projects::PROJECTS.instance(native_research::projects::PROJECTS.defaults());
    let dashboard = shared.apart().expect("the dashboard's reader of the same recording");
    let state = dashboard.answer(&[Ask { instance, at: dashboard.at(hour), sort: None, rows: None }], &Generation::new(0)).remove(0).expect("research.projects at the hour").state;
    drop(dashboard);
    let row = state.table.rows().iter().position(|row| row.key.as_str().contains("/p/701/1")).expect("the campaign records the project");
    let key = state.table.rows()[row].key.as_str().to_owned();
    let name = match state.table.cell(row, state.table.column(native_research::projects::COL_NAME).unwrap()) {
        widget_core::model::Cell::Text(text) => text.text().map(|text| text.as_str().to_owned()).expect("the project is named"),
        other => panic!("project name cell {other:?}"),
    };
    assert_eq!(name, "Zed Prism");
    assert!(state.table.position(&RowKey::from(key.as_str())).is_some());
    let before = reader.interest_held();

    let shown = Shown { recording: opened.recording.id.clone(), revision: opened.recording.revision, branch };
    let mut details = Details::default();
    let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
    let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
    let spec = app_shell::details::spec(projects::PROJECT).expect("the special project window is registered");
    let _ = details.step(DetailsEvent::Open(Opening {
        endpoint: projects::PROJECT.into(),
        subject: format!("running:{key}"),
        title: "Special Project".into(),
        from: Origin::Widget { placement: PlacementId(1), key: 1 },
        source: Some(Area::new(120.0, 140.0, 180.0, 32.0)),
        size: spec.size,
        fit: spec.fit,
        shown: shown.clone(),
        hour,
        stamp: 1,
        parent: None,
        pauses: false,
        playing: false,
    }));
    let parent = details.top().expect("opened").id;
    let mut readers = Readers::default();
    let jobs = readers.follow(&details);
    assert_eq!(jobs.len(), 1, "the window asks for its first picture once");
    let (handle, facts, links) = reader::run(&jobs[0], || Ok(Arc::clone(&shared)));
    let handle = handle.expect("a new-format recording gives the window its own handle");
    assert_eq!(handle.counts().batches, 1, "the project's dataset row is one batch of the reader");
    assert_eq!(handle.row_batches(), 2, "the project's recorded rows at the hour are one batch; its iterations' own hours and the scientists' daily read, asked because a template has conditions, a second");
    assert!(reader.interest_held().len() > before.len(), "the open window holds its interest in the recording's tables");
    assert!(links.is_empty(), "this project's effects name no technology");
    assert!(readers.loaded(jobs[0].id, jobs[0].ticket, Some(Arc::clone(&handle)), links));
    assert!(readers.follow(&details).is_empty(), "the same hour asks the reader nothing again");
    assert_eq!((handle.counts().batches, handle.row_batches()), (1, 2));

    assert_eq!(facts.title, name, "the title is the dashboard's project name");
    let cell = |column: &str| state.table.cell(row, state.table.column(column).unwrap()).clone();
    let text_cell = |column: &str| match cell(column) {
        widget_core::model::Cell::Text(text) => text.text().map_or_else(|| widget_core::missing::DASH.to_owned(), |text| text.as_str().to_owned()),
        _ => widget_core::missing::DASH.to_owned(),
    };
    assert_eq!(one(&facts, projects::STATE), text_cell(native_research::projects::COL_STATE));
    assert_eq!(one(&facts, projects::SCIENTIST), text_cell(native_research::projects::COL_SCIENTIST));
    let progress = cell(native_research::projects::COL_PROGRESS).value().and_then(widget_core::Value::measured).map(|value| value.trunc()).expect("progress");
    assert_eq!(one(&facts, projects::PROGRESS), format!("{progress}%"));
    assert_eq!(progress, i128::from(40 + hour / 24), "progress is the recorded prototype progress");
    assert_eq!(one(&facts, projects::READ), format_date_time(hour - hour % 24), "the projects' read hour is the recorded slice read");
    let pending: Vec<String> = value_of(&facts, projects::PENDING).iter().map(|row| shown_text(&row.value)).collect();
    assert!(pending.contains(&"Lens Choice".to_owned()), "the pending reward is named from the recorded content: {pending:?}");
    let options: Vec<String> = value_of(&facts, projects::OPTION).iter().map(|row| shown_text(&row.value)).collect();
    assert_eq!(options, ["Wide Lens", "zz_second"], "each option is named, an unlocalised one by its raw id");
    assert_eq!(one(&facts, projects::ITERATIONS), "1");
    let choice = dashboard_base::test_fixtures::PROJECT_CHOICE_READ;
    assert_eq!(one(&facts, &format_date_time(choice)), "Lens Choice · Wide Lens", "the iteration's date, reward and option");
    let at = |label: &str| facts.rows.iter().position(|row| row.label == label).unwrap_or_else(|| panic!("the window shows {label}: {:#?}", facts.rows));
    let (current, earlier, earliest) = (at(&format_date_time(choice)), at(projects::EARLIER), at(&format_date_time(2)));
    assert!(current < earlier && earlier < earliest, "the current attempt's iterations, then the earlier attempts' under their own heading");
    assert_eq!(shown_text(&facts.rows[earlier].value), "1", "one iteration came before the project's last completion");
    assert_eq!(shown_text(&facts.rows[earliest].value), "Lens Choice · Wide Lens");
    let output = &facts.rows[current + 1..earlier];
    assert!(
        output.iter().any(|row| row.label == "Political power +1.0") && output.iter().all(|row| row.label != projects::WITHHELD && row.label != projects::OUTPUT),
        "the iteration's output is its chosen option's recorded effect, read at the iteration's own hour, where the project's slice read proves the choice: {output:?}"
    );
    let refused = &facts.rows[earliest + 1];
    assert!(
        refused.label == projects::OUTPUT && matches!(&refused.value, TipValue::NotRecorded(why) if why.as_str() == native_research::detail::project::UNREAD_AT_CHOICE),
        "an iteration whose project was not read at its hour is refused by name: {refused:?}"
    );
    assert_eq!(one(&facts, "zz_var"), "2.5", "a project variable is its raw value over 100000");
    assert_eq!(one(&facts, projects::SEED), "77");
    assert_eq!(one(&facts, projects::SCIENTISTS), "1");
    assert_eq!(one(&facts, "Ada Quill"), projects::ASSIGNED);
    assert_eq!(one(&facts, projects::INJURY), "3");
    let skill = value_of(&facts, "Optics");
    assert_eq!(skill.len(), 2, "the scientist's skill and the country's specialization progress");
    assert_eq!(shown_text(&skill[0].value), format!("{} 2 · 12.5 {}", projects::LEVEL, projects::EXPERIENCE));
    assert_eq!(shown_text(&skill[1].value), "2.5", "breakthrough points over 10000");
    assert_eq!(one(&facts, projects::TRAITS), "zz_trait_keen", "a trait with no localisation shows its raw id");
    assert_eq!(one(&facts, projects::FACILITY_IN), "42");
    assert_eq!(one(&facts, projects::LEAD), "Ada Quill");
    assert_eq!(one(&facts, projects::DELAYED), "6");
    assert_eq!(one(&facts, projects::VISIBLE), projects::HIDDEN, "the scientist's retained template names its authored origin in the recorded content, whose visible trigger is false");
    let factor = |a: i64, b: i64| a * b / 100_000;
    let operand = |kind: u32| dashboard_base::test_fixtures::PROJECT_FACILITY.iter().find(|operand| operand.0 == kind).map(|operand| operand.3).unwrap();
    let scientist = factor(100_000, factor(100_000, operand(kind::TRAIT)));
    let modifiers = factor(scientist, factor(operand(kind::STATE), factor(operand(kind::COUNTRY), 100_000)));
    let skills = factor(100_000, operand(kind::SKILL));
    let speed = factor(factor(factor(factor(operand(kind::SUPPLY), skills), modifiers), operand(kind::RESOURCES)), operand(kind::BUILDING));
    assert_eq!(one(&facts, projects::SPEED), format!("{}×", projects::research_number(speed)), "the facility's speed is the game's product of its recorded operands");
    assert_eq!(one(&facts, "Country modifier · Research Push"), format!("{}×", projects::research_number(operand(kind::COUNTRY))), "a modifier source is named from the recorded modifier definitions and localisation");
    assert_eq!(one(&facts, "Scientist trait · zz_trait_keen · Lead: Ada Quill"), format!("{}×", projects::research_number(operand(kind::TRAIT))), "a scientist's source names the trait by its raw id and the lead scientist");
    assert_eq!(one(&facts, "Technology research bonus"), format!("{} {}", projects::research_number(operand(kind::TECHNOLOGY)), projects::RESEARCH_BONUS));
    assert!(facts.rows.iter().all(|row| !matches!(row.value, TipValue::Pending(_))), "the first picture is read, never left waiting");
    let open_parent = reader.interest_held();

    let link = Link { endpoint: projects::TECHNOLOGY, subject: projects::technology_subject(7, "zz_optic_relay", None), title: "Optic Relay".into(), hour };
    let tech_spec = app_shell::details::spec(projects::TECHNOLOGY).expect("the technology window is registered");
    let _ = details.step(DetailsEvent::Open(app_shell::details::child_opening(parent, 3, &link, tech_spec, shown.clone(), 2)));
    let child = details.top().expect("the child opened").id;
    assert_eq!(details.window(child).and_then(|window| window.parent), Some(parent), "the technology window keeps its parent");
    let jobs = readers.follow(&details);
    assert_eq!(jobs.len(), 1, "only the child asks; its parent keeps its picture");
    assert_eq!(jobs[0].id, child);
    let (child_handle, technology, _) = reader::run(&jobs[0], || Ok(Arc::clone(&shared)));
    let child_handle = child_handle.expect("the child reads through its own handle on the same reader");
    assert_eq!((child_handle.counts().batches, child_handle.row_batches()), (0, 1), "the technology's hour rows are one batch");
    assert_eq!(technology.title, "Optic Relay", "the technology is named from the recording's localisation");
    assert!(technology.rows.iter().any(|row| row.label == projects::EFFECTS && row.strong));
    assert!(technology.rows.iter().all(|row| !matches!(row.value, TipValue::Pending(_))));
    assert!(readers.loaded(child, jobs[0].ticket, Some(Arc::clone(&child_handle)), Vec::new()));
    drop(child_handle);

    let _ = details.step(DetailsEvent::Close(child));
    assert!(details.window(parent).is_some(), "the child closes alone");
    assert!(readers.follow(&details).is_empty());
    assert_eq!(reader.interest_held(), open_parent, "a closed child leaves no interest and its parent keeps its own");

    let _ = details.step(DetailsEvent::Open(app_shell::details::child_opening(parent, 3, &link, tech_spec, shown.clone(), 3)));
    let again = readers.follow(&details);
    assert_eq!(again.len(), 1);
    let (child_handle, _, _) = reader::run(&again[0], || Ok(Arc::clone(&shared)));
    assert!(readers.loaded(again[0].id, again[0].ticket, child_handle, Vec::new()));
    let technology_window = again[0].id;
    let unit = Link {
        endpoint: projects::ENTITY,
        subject: projects::entity_subject(dashboard_base::products::game_text::EntityKind::SubUnit, "zz_walkers"),
        title: "zz_walkers".into(),
        hour,
    };
    let entity_spec = app_shell::details::spec(projects::ENTITY).expect("the entity window is registered");
    let _ = details.step(DetailsEvent::Open(app_shell::details::child_opening(technology_window, 1, &unit, entity_spec, shown, 4)));
    let grandchild = details.top().expect("the entity window opened").id;
    assert_eq!(details.window(grandchild).and_then(|window| window.parent), Some(technology_window), "the entity window keeps the technology window as its parent");
    let jobs = readers.follow(&details);
    assert_eq!(jobs.len(), 1);
    let (entity_handle, stats, _) = reader::run(&jobs[0], || Ok(Arc::clone(&shared)));
    assert_eq!(stats.title, "Sub-unit");
    assert_eq!(one(&stats, "Sub-unit"), "zz_walkers", "a sub-unit with no localisation shows its raw id");
    assert!(stats.rows.iter().all(|row| !matches!(row.value, TipValue::Pending(_))));
    assert!(readers.loaded(jobs[0].id, jobs[0].ticket, entity_handle, Vec::new()));
    let _ = details.step(DetailsEvent::Close(parent));
    assert!(details.windows().is_empty(), "closing the parent closes its child and the child's child with it");
    assert!(readers.follow(&details).is_empty());
    drop(handle);
    assert_eq!(reader.interest_held(), before, "closed windows leave no interest in the recording");
    assert!(app_shell::details::withheld_from_rows(false).contains(&projects::PROJECT), "an older-format recording does not offer the project row's link");
}

#[test]
fn a_factory_parts_window_reads_once_shows_the_bars_counts_and_every_recorded_part_and_leaves_no_interest_when_closed() {
    use app_shell::details::factory_parts as parts;
    let folder = Folder(std::env::temp_dir().join(format!("bp-factory-parts-window-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("native.battleplan");
    dashboard_base::test_fixtures::bakeable_projects_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, true);
    let opened = app_shell::native::Native::open(&path, app_shell::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
    let branch = opened.recording.branches[0].id;
    let shared = opened.native.live(branch).unwrap();
    let reader = opened.native.reader().clone();
    let hour = 30;
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let dashboard = shared.apart().expect("the dashboard's reader");
    let state = dashboard.answer(&[Ask { instance, at: dashboard.at(hour), sort: None, rows: None }], &Generation::new(0)).remove(0).expect("world.factories at the hour").state;
    drop(dashboard);
    let row = state.table.rows().iter().position(|row| row.key.as_str().ends_with("#7")).expect("the campaign records the country's factories");
    let subject = state.table.rows()[row].key.as_str().to_owned();
    let before = reader.interest_held();

    let shown = Shown { recording: opened.recording.id.clone(), revision: opened.recording.revision, branch };
    let mut details = Details::default();
    let _ = details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
    let _ = details.step(DetailsEvent::Shown(Some(shown.clone())));
    let spec = app_shell::details::spec(parts::DETAIL).expect("the factory parts window is registered");
    let _ = details.step(DetailsEvent::Open(Opening {
        endpoint: parts::DETAIL.into(),
        subject,
        title: parts::TITLE.into(),
        from: Origin::Widget { placement: PlacementId(1), key: 1 },
        source: None,
        size: spec.size,
        fit: spec.fit,
        shown,
        hour,
        stamp: 1,
        parent: None,
        pauses: false,
        playing: false,
    }));
    let id = details.top().expect("opened").id;
    let mut readers = Readers::default();
    let jobs = readers.follow(&details);
    assert_eq!(jobs.len(), 1);
    let (handle, facts, _) = reader::run(&jobs[0], || Ok(Arc::clone(&shared)));
    let handle = handle.expect("its own handle");
    assert_eq!((handle.counts().batches, handle.row_batches()), (1, 1), "the counts are one batch at the hour, a stateless chain form needing no hour before, and the recorded parts one batch");
    assert!(reader.interest_held().len() > before.len());
    assert!(readers.loaded(id, jobs[0].ticket, Some(Arc::clone(&handle)), Vec::new()));
    assert!(readers.follow(&details).is_empty(), "the same hour asks nothing again");

    let count = |column: &str| state.table.cell(row, state.table.column(column).unwrap()).value().and_then(widget_core::Value::measured).map(|value| value.trunc().to_string()).unwrap();
    let mut groups = facts.rows.split(|row| row.strong).skip(1);
    for group in dataset::catalogue::FACTORY_GROUPS {
        let rows = groups.next().expect("a section per factory group");
        for (mode, label) in parts::MODES {
            let shown = rows.iter().find(|row| row.label == label).map(|row| shown_text(&row.value));
            assert_eq!(shown, Some(count(&format!("{group}.{mode}"))), "{group} {label} equals the bar's world.factories at hour {hour}");
        }
        let listed: Vec<(String, String)> = rows.iter().filter(|row| !parts::MODES.iter().any(|(_, label)| *label == row.label)).map(|row| (row.label.clone(), shown_text(&row.value))).collect();
        let expected: Vec<(&str, i64)> = match group {
            "military" => vec![(parts::CONTROLLED, 10), (parts::OWNED, 11), (parts::DAMAGED, 2), (parts::FROM_SUBJECTS, 3), (parts::TO_OTHERS, 1)],
            "naval" => vec![(parts::CONTROLLED, 4), (parts::OWNED, 4)],
            _ => vec![(parts::CONTROLLED, 19), (parts::OWNED, 20), (parts::DAMAGED, 1), (parts::TRADE_EXPORTS, 2), (parts::CONSUMER_GOODS, 5), (parts::CONTRACTS, 1), (parts::PROJECTS, 2), (parts::TRADE_IMPORTS, 1), (parts::UNEXPLAINED, 1)],
        };
        let expected: Vec<(String, String)> = expected.into_iter().map(|(label, value)| (label.to_owned(), value.to_string())).collect();
        assert_eq!(listed, expected, "{group}: every nonzero recorded part, and the unexplained residual of what the game withholds");
    }
    assert!(app_shell::details::withheld_from_rows(false).contains(&parts::DETAIL));
    let _ = details.step(DetailsEvent::Close(id));
    assert!(readers.follow(&details).is_empty());
    drop(handle);
    assert_eq!(reader.interest_held(), before, "a closed window leaves no interest in the recording");
}
