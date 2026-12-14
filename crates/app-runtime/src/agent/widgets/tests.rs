use std::path::{Path, PathBuf};

use app_state::layout::{PageId, Share};
use app_state::machine::Machine;
use app_state::pages::{Pages, PagesEvent};

use super::*;

#[test]
fn widget_folders_and_files_are_named_from_page_placement_title_state_view_and_scheme() {
    assert_eq!(folder("overview", 3, "World Tension"), "overview-03-world-tension");
    assert_eq!(folder("economy", 104, "Pauses & Speed"), "economy-104-pauses-speed");
    assert_eq!(folder("Custom Page", 1, "Économie d’État (%)"), "custom-page-01-économie-d-état");
    assert_eq!(folder("intel", 2, "—"), "intel-02-widget", "a title with no letters or digits still names a folder");
    let long = slug("Factories, dockyards and military factories under construction by state");
    assert!(long.chars().count() <= 40 && !long.ends_with('-') && long.starts_with("factories-dockyards"), "{long}");
    assert_eq!(file(State::Default, None, None, Scheme::Dark), "default-dark.png");
    assert_eq!(file(State::Hover, Some("b"), None, Scheme::Light), "hover-b-light.png");
    assert_eq!(file(State::Hover, Some("a"), Some("eng"), Scheme::Dark), "hover-a-eng-dark.png");
    assert_eq!(file(State::Playing, Some("a"), None, Scheme::Dark), "playing-a-dark.png");
    let hour = data::when("1941.12.20.12").unwrap();
    assert_eq!(file(State::Expanded, None, Some(&hour_label(hour)), Scheme::Dark), "expanded-1941-12-20-12-dark.png");
}

#[test]
fn the_least_layout_takes_each_views_least_rows_from_the_catalogue_and_page_editing_lands_on_it() {
    let catalogue = crate::catalogue::build();
    let document = catalogue.document();
    let map = crate::catalogue::map_view();
    let mut rows = std::collections::BTreeSet::new();
    for page in &document.pages {
        let mut placements = page.layout().placements.clone();
        if let Some(first) = placements.first_mut() {
            first.view = map.clone();
        }
        for across in [1, 3, 5, 7] {
            let target = least_layout(&placements, across, |placement| catalogue.least_rows(&placement.view));
            assert_eq!(target.len(), placements.len());
            for placement in &target {
                assert_eq!(placement.cell.w, Share::new(1, across), "{}: one grid column wide", page.id.0);
                assert_eq!(placement.cell.h, catalogue.least_rows(&placement.view), "{}: its view's least rows, from the catalogue", page.id.0);
                rows.insert(placement.cell.h);
            }
            assert_eq!(app_state::layout::compact(target.clone()), target, "{} at {across} across: every column fills from the top", page.id.0);
            let mut pages = Pages::new(catalogue.clone(), Some(document.clone()));
            let _ = pages.step(PagesEvent::Show(page.id.clone()));
            for event in arranging(&target) {
                let _ = pages.step(event);
            }
            let cells = |placements: &[Placement]| placements.iter().map(|placement| (placement.id, placement.cell)).collect::<BTreeMap<_, _>>();
            assert_eq!(cells(pages.placements_of(&PageId(page.id.0.clone())).unwrap()), cells(&target), "{} at {across} across: editing the page lands every widget where the least layout puts it", page.id.0);
        }
    }
    assert!(rows.len() > 1 && rows.contains(&catalogue.least_rows(&map)), "views differ in their least rows, the map's among them: {rows:?}");
}

#[test]
fn a_widget_state_that_failed_or_was_still_waiting_is_named_with_why() {
    assert_eq!(unpictured(Standing::Current, None, true), None);
    assert_eq!(unpictured(Standing::Named("not-recorded"), None, true), None, "a recorded absence is a state worth picturing");
    assert!(unpictured(Standing::Pending("loading"), None, true).is_some_and(|why| why.contains("loading")));
    assert!(unpictured(Standing::Pending("other-hour"), None, true).is_some(), "a still frame must show its own hour");
    assert_eq!(unpictured(Standing::Pending("other-hour"), None, false), None, "during playback a picture just behind the playhead is what playback shows");
    assert!(unpictured(Standing::Pending("held"), None, false).is_some_and(|why| why.contains("held")), "its spinner over the held picture is reported");
    assert!(unpictured(Standing::Named("failed-retry"), Some("the reader failed"), true).is_some_and(|why| why.contains("the reader failed")));
}

fn page() -> PageInfo {
    let widget = |placement: u32, title: &str| WidgetInfo { placement, title: title.into(), kind: "chart".into(), view: "line".into() };
    PageInfo { id: "army".into(), title: "Army".into(), widgets: vec![widget(1, "Manpower"), widget(2, "Divisions")] }
}

fn job(at: usize, view: usize, states: Vec<State>, hovers: usize, scheme: Scheme) -> Job {
    let plan = Plan { job: at, recording: PathBuf::from("r.battleplan"), guard: Vec::new(), branch: None, hour: 100, country: None, scheme, least: false, page: "army".into(), placements: Vec::new(), states, hovers, size: [1920, 1080], scale: 1.0 };
    Job { plan, view, page: 0 }
}

#[test]
fn the_manifest_lists_every_widget_and_file_and_every_picture_owed_but_not_made() {
    let pages = vec![page()];
    let views = vec![View { country: None, hour: 100, label: None }, View { country: Some("ENG".into()), hour: 100, label: Some("eng".into()) }];
    let jobs = vec![job(0, 0, vec![State::Default, State::Hover], 2, Scheme::Dark), job(1, 1, vec![State::Expanded], 1, Scheme::Dark)];
    let shot = |placement: u32, state: State, frame: Option<&str>, reason: Option<&str>| Shot { placement, state, frame: frame.map(str::to_owned), path: Some(PathBuf::from(format!("s/{placement}-{}.png", state.name()))), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: reason.map(str::to_owned), card: (state == State::Hover).then_some(true), hour: None, country: None };
    let reply = JobReply {
        page_title: "Army".into(),
        country: Some("SPR".into()),
        frame: [1920, 1400],
        widgets: vec![Seen { placement: 1, title: "Manpower".into(), kind: "chart".into(), view: "line".into() }],
        files: vec![
            shot(1, State::Default, None, None),
            shot(1, State::Hover, Some("a"), None),
            shot(1, State::Hover, Some("b"), Some("it still showed `loading` when pictured")),
            Shot { path: None, size: None, ..shot(2, State::Default, None, Some("part of it lay outside the 1920x1400 frame")) },
        ],
    };
    let mut placed = Vec::new();
    let done = vec![
        settle(&jobs[0], &pages, &views, Ok(reply), |from, to| {
            placed.push((from.to_owned(), to.to_owned()));
            Ok(())
        }),
        settle(&jobs[1], &pages, &views, Err("session widgets-1 stopped answering".into()), |_, _| unreachable!("a failed job delivers nothing")),
    ];
    assert_eq!(placed[0], (PathBuf::from("s/1-default.png"), "army-01-manpower/default-dark.png".to_owned()));
    assert!(placed.iter().any(|(_, to)| to == "army-01-manpower/hover-b-dark.png"));
    let header = Header { recording: Path::new("r.battleplan"), pictured: Path::new("r.battleplan"), branch: 0, size: [1920, 1080], scale: 1.0, schemes: &[Scheme::Dark], states: &[State::Default, State::Hover, State::Expanded], seconds: 1.0 };
    let manifest = manifest(&header, &pages, &views, &jobs, &done);
    let widgets = manifest["widgets"].as_array().unwrap();
    let manpower = widgets.iter().find(|widget| widget["placement"] == 1).unwrap();
    assert_eq!((&manpower["page"], &manpower["title"], &manpower["kind"], &manpower["view"], &manpower["folder"]), (&json!("army"), &json!("Manpower"), &json!("chart"), &json!("line"), &json!("army-01-manpower")));
    let files = manpower["files"].as_array().unwrap();
    assert_eq!(files.len(), 3, "the pictures that exist are listed; the failed expanded one isn't a file");
    let default = files.iter().find(|file| file["file"] == "default-dark.png").unwrap();
    assert_eq!((&default["state"], &default["scheme"], &default["country"], &default["hour"]["hour"], &default["pictured"]), (&json!("default"), &json!("dark"), &json!("SPR"), &json!(100), &json!(true)));
    let unpictured = manifest["unpictured"].as_array().unwrap();
    let why = |widget: &str, file: &str| unpictured.iter().find(|entry| entry["widget"] == widget && entry["file"] == file).map(|entry| entry["reason"].as_str().unwrap().to_owned());
    assert!(why("army/1", "hover-b-dark.png").is_some_and(|why| why.contains("loading")), "a picture taken while loading is reported");
    assert!(why("army/2", "default-dark.png").is_some_and(|why| why.contains("outside")), "a widget outside the frame is reported, and no file stands for it");
    assert!(why("army/2", "hover-a-dark.png").is_some_and(|why| why.contains("wasn't on the page")), "a picture the session didn't make is reported");
    assert!(widgets.iter().find(|widget| widget["placement"] == 2).unwrap()["files"].as_array().unwrap().is_empty());
    for widget in ["army/1", "army/2"] {
        assert!(why(widget, "expanded-eng-dark.png").is_some_and(|why| why.contains("stopped answering")), "every picture a failed job owed is reported with why");
    }
    assert_eq!(unpictured.iter().find(|entry| entry["file"] == "expanded-eng-dark.png").unwrap()["country"], json!("ENG"));
    assert_eq!(unpictured.len(), 1 + 3 + 2, "no more and no less than what wasn't pictured");
}

#[test]
fn page_groups_split_views_and_schedule_heavy_pages_first() {
    let mk_page = |id: &str, count: u32| PageInfo {
        id: id.into(),
        title: id.into(),
        widgets: (1..=count).map(|n| WidgetInfo { placement: n, title: format!("W{n}"), kind: "chart".into(), view: "line".into() }).collect(),
    };
    let pages = vec![mk_page("research", 5), mk_page("army", 18), mk_page("economy", 22)];
    let mk_job = |at: usize, page: usize, view: usize, scheme: Scheme| {
        let mut j = job(at, view, vec![State::Default], 0, scheme);
        j.page = page;
        j.plan.page = pages[page].id.clone();
        j
    };
    let jobs = vec![
        mk_job(0, 0, 0, Scheme::Dark),
        mk_job(1, 0, 1, Scheme::Dark),
        mk_job(2, 1, 0, Scheme::Dark),
        mk_job(3, 1, 0, Scheme::Light),
        mk_job(4, 1, 1, Scheme::Dark),
        mk_job(5, 2, 0, Scheme::Dark),
        mk_job(6, 2, 1, Scheme::Dark),
    ];
    let groups = group_by_page(&jobs, &pages);
    let keys: Vec<(&str, usize, Vec<usize>)> = groups.iter().map(|g| (pages[g.page].id.as_str(), g.view, g.jobs.clone())).collect();
    assert_eq!(
        keys,
        vec![
            ("army", 0, vec![2, 3]),
            ("economy", 0, vec![5]),
            ("economy", 1, vec![6]),
            ("army", 1, vec![4]),
            ("research", 0, vec![0]),
            ("research", 1, vec![1]),
        ]
    );
}

#[test]
fn partial_split_failure_per_shot_country_and_deduped_views_are_preserved() {
    // N8: duplicate normalised tags and hours collapse into distinct views.
    let views = views_of(100, &["ENG".into(), " eng ".into(), "GER".into()], &[200, 200, 300]);
    let labels: Vec<Option<&str>> = views.iter().map(|v| v.label.as_deref()).collect();
    assert_eq!(labels, vec![None, Some("eng"), Some("ger"), Some(&hour_label(200)), Some(&hour_label(300))]);

    // N3 + N5: partial reply + error preserves completed shots, attaches error to missing shots and job,
    // and uses per-shot country rather than the post-playback country.
    let pages = vec![page()];
    let views = vec![View { country: None, hour: 100, label: None }];
    let jobs = vec![job(0, 0, vec![State::Default, State::Playing, State::Expanded], 0, Scheme::Dark)];
    let reply = JobReply {
        page_title: "Army".into(),
        country: Some("SPR".into()),
        frame: [1920, 1400],
        widgets: vec![Seen { placement: 1, title: "Manpower".into(), kind: "chart".into(), view: "line".into() }],
        files: vec![
            Shot { placement: 1, state: State::Default, frame: None, path: Some(PathBuf::from("d.png")), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: None, card: None, hour: None, country: Some("SPR".into()) },
            Shot { placement: 1, state: State::Playing, frame: Some("a".into()), path: Some(PathBuf::from("pa.png")), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: None, card: None, hour: Some(120), country: Some("SPD".into()) },
        ],
    };
    let done = vec![settle_outcome(&jobs[0], &pages, &views, Some(reply), Some("gpu lost during expanded".into()), |_, _| Ok(()))];
    assert_eq!(done[0].error.as_deref(), Some("gpu lost during expanded"));
    let header = Header { recording: Path::new("r.battleplan"), pictured: Path::new("r.battleplan"), branch: 0, size: [1920, 1080], scale: 1.0, schemes: &[Scheme::Dark], states: &[State::Default, State::Playing, State::Expanded], seconds: 1.0 };
    let out = manifest(&header, &pages, &views, &jobs, &done);
    assert_eq!(out["jobs"][0]["error"], json!("gpu lost during expanded"));
    let manpower = out["widgets"].as_array().unwrap().iter().find(|w| w["placement"] == 1).unwrap();
    let files = manpower["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "completed shots from earlier phases remain listed");
    assert_eq!(files.iter().find(|f| f["file"] == "default-dark.png").unwrap()["country"], json!("SPR"));
    assert_eq!(files.iter().find(|f| f["file"] == "playing-a-dark.png").unwrap()["country"], json!("SPD"));
    let unpictured = out["unpictured"].as_array().unwrap();
    let exp = unpictured.iter().find(|u| u["widget"] == "army/1" && u["file"] == "expanded-dark.png").unwrap();
    assert_eq!(exp["reason"], json!("gpu lost during expanded"));
}
