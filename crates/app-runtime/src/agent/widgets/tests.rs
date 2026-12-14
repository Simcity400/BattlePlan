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
    let shot = |placement: u32, state: State, frame: Option<&str>, reason: Option<&str>| Shot { placement, state, frame: frame.map(str::to_owned), path: Some(PathBuf::from(format!("s/{placement}-{}.png", state.name()))), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: reason.map(str::to_owned), card: (state == State::Hover).then_some(true), hour: None, country: Some("SPR".into()) };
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

    // N3 + N5 + distinct phase errors: partial reply + per-state errors keep each phase's failure
    // reason with its own outstanding states and summarize all distinct errors on the job.
    let pages = vec![page()];
    let views = vec![View { country: None, hour: 100, label: None }];
    let jobs = vec![job(0, 0, vec![State::Default, State::Hover, State::Expanded, State::Playing], 1, Scheme::Dark)];
    let reply = JobReply {
        page_title: "Army".into(),
        country: Some("SPR".into()),
        frame: [1920, 1400],
        widgets: vec![Seen { placement: 1, title: "Manpower".into(), kind: "chart".into(), view: "line".into() }],
        files: vec![
            Shot { placement: 1, state: State::Default, frame: None, path: Some(PathBuf::from("d.png")), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: None, card: None, hour: None, country: Some("SPR".into()) },
            Shot { placement: 1, state: State::Playing, frame: Some("a".into()), path: Some(PathBuf::from("pa.png")), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: None, card: None, hour: Some(120), country: Some("SPD".into()) },
            Shot { placement: 1, state: State::Playing, frame: Some("b".into()), path: Some(PathBuf::from("pb.png")), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: None, card: None, hour: Some(140), country: None },
        ],
    };
    let state_errors = BTreeMap::from([
        (State::Hover, "hover timed out".to_owned()),
        (State::Expanded, "gpu lost during expanded".to_owned()),
    ]);
    let summary = "hover timed out; gpu lost during expanded".to_owned();
    let done = vec![settle_outcome(&jobs[0], &pages, &views, Some(reply), Some(summary.clone()), &state_errors, |_, _| Ok(()))];
    assert_eq!(done[0].error.as_deref(), Some(summary.as_str()));
    let header = Header { recording: Path::new("r.battleplan"), pictured: Path::new("r.battleplan"), branch: 0, size: [1920, 1080], scale: 1.0, schemes: &[Scheme::Dark], states: &[State::Default, State::Hover, State::Expanded, State::Playing], seconds: 1.0 };
    let out = manifest(&header, &pages, &views, &jobs, &done);
    assert_eq!(out["jobs"][0]["error"], json!(summary));
    let manpower = out["widgets"].as_array().unwrap().iter().find(|w| w["placement"] == 1).unwrap();
    let files = manpower["files"].as_array().unwrap();
    assert_eq!(files.len(), 3, "completed shots from earlier phases remain listed");
    assert_eq!(files.iter().find(|f| f["file"] == "default-dark.png").unwrap()["country"], json!("SPR"));
    assert_eq!(files.iter().find(|f| f["file"] == "playing-a-dark.png").unwrap()["country"], json!("SPD"));
    // Vacancy direction 1: occupied at still hour (SPR), vacant at playing-b hour -> null, never borrows SPR.
    assert_eq!(files.iter().find(|f| f["file"] == "playing-b-dark.png").unwrap()["country"], Value::Null);
    let unpictured = out["unpictured"].as_array().unwrap();
    let hov = unpictured.iter().find(|u| u["widget"] == "army/1" && u["file"] == "hover-a-dark.png").unwrap();
    assert_eq!(hov["reason"], json!("hover timed out"));
    let exp = unpictured.iter().find(|u| u["widget"] == "army/1" && u["file"] == "expanded-dark.png").unwrap();
    assert_eq!(exp["reason"], json!("gpu lost during expanded"));
    let play_missing = unpictured.iter().find(|u| u["widget"] == "army/2" && u["file"] == "playing-a-dark.png").unwrap();
    assert_eq!(play_missing["reason"], json!("it wasn't on the page in its session"), "succeeding playing phase does not inherit hover/expanded failure");

    // Vacancy direction 2: vacant at still hour, occupied at playing hour (SPD) -> still stays null, never borrows SPD.
    let vacant_still_jobs = vec![job(0, 0, vec![State::Default, State::Playing], 0, Scheme::Dark)];
    let vacant_still_reply = JobReply {
        page_title: "Army".into(),
        country: None,
        frame: [1920, 1400],
        widgets: vec![Seen { placement: 1, title: "Manpower".into(), kind: "chart".into(), view: "line".into() }],
        files: vec![
            Shot { placement: 1, state: State::Default, frame: None, path: Some(PathBuf::from("d.png")), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: None, card: None, hour: None, country: None },
            Shot { placement: 1, state: State::Playing, frame: Some("a".into()), path: Some(PathBuf::from("pa.png")), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: None, card: None, hour: Some(120), country: Some("SPD".into()) },
        ],
    };
    let vacant_done = vec![settle_outcome(&vacant_still_jobs[0], &pages, &views, Some(vacant_still_reply), None, &BTreeMap::new(), |_, _| Ok(()))];
    let vacant_out = manifest(&header, &pages, &views, &vacant_still_jobs, &vacant_done);
    let vacant_files = vacant_out["widgets"].as_array().unwrap().iter().find(|w| w["placement"] == 1).unwrap()["files"].as_array().unwrap();
    assert_eq!(vacant_files.iter().find(|f| f["file"] == "default-dark.png").unwrap()["country"], Value::Null);
    assert_eq!(vacant_files.iter().find(|f| f["file"] == "playing-a-dark.png").unwrap()["country"], json!("SPD"));
}

#[test]
fn worker_panic_becomes_a_reported_failure_without_crashing_other_workers() {
    let mk_page = |id: &str| PageInfo {
        id: id.into(),
        title: id.into(),
        widgets: vec![WidgetInfo { placement: 1, title: "W1".into(), kind: "chart".into(), view: "line".into() }],
    };
    let pages = vec![mk_page("army"), mk_page("economy"), mk_page("politics")];
    let views = vec![View { country: None, hour: 100, label: None }];
    let jobs: Vec<Job> = (0..3)
        .map(|at| {
            let mut j = job(at, 0, vec![State::Default], 0, Scheme::Dark);
            j.page = at;
            j.plan.page = pages[at].id.clone();
            j
        })
        .collect();
    let cancel = Arc::new(AtomicBool::new(false));
    let started = AtomicUsize::new(0);
    let panicked_page = Arc::new(Mutex::new(None::<usize>));

    // Case 1: 2 workers; whichever claims page 0 panics, and the other completes the remaining groups.
    let done = work_with(
        &jobs,
        &pages,
        &views,
        2,
        &started,
        &|_| {},
        &cancel,
        &|index| Ok(index),
        &|_, group, on_done| {
            if group.page == 0 {
                *panicked_page.lock().unwrap() = Some(group.page);
                panic!("simulated worker crash");
            }
            for &at in &group.jobs {
                let job = &jobs[at];
                let reply = JobReply {
                    page_title: pages[job.page].title.clone(),
                    country: Some("ENG".into()),
                    frame: [1920, 1080],
                    widgets: vec![Seen { placement: 1, title: "W1".into(), kind: "chart".into(), view: "line".into() }],
                    files: vec![Shot { placement: 1, state: State::Default, frame: None, path: Some(PathBuf::from("ok.png")), size: Some([300, 200]), standing: "picture".into(), body: "picture".into(), reason: None, card: None, hour: None, country: Some("ENG".into()) }],
                };
                on_done(settle(job, &pages, &views, Ok(reply), |_, _| Ok(())), job);
            }
        },
        &|_| {},
    );
    assert_eq!(done.len(), 3, "all jobs are settled even after a worker panics");
    let crashed = panicked_page.lock().unwrap().expect("the worker that claimed page 0 panicked");
    assert_eq!(crashed, 0);
    assert!(done[crashed].error.as_deref().is_some_and(|why| why.contains("simulated worker crash")), "panicked job carries panic error: {:?}", done[crashed].error);
    let ok_count = done.iter().filter(|d| d.error.is_none()).count();
    assert_eq!(ok_count, 2, "healthy worker still completed the other two jobs: {:?}", done.iter().map(|d| &d.error).collect::<Vec<_>>());
    let header = Header { recording: Path::new("r.battleplan"), pictured: Path::new("r.battleplan"), branch: 0, size: [1920, 1080], scale: 1.0, schemes: &[Scheme::Dark], states: &[State::Default], seconds: 1.0 };
    let out = manifest(&header, &pages, &views, &jobs, &done);
    assert!(out["jobs"][crashed]["error"].as_str().is_some_and(|why| why.contains("simulated worker crash")));
    let unpictured = out["unpictured"].as_array().unwrap();
    assert_eq!(unpictured.len(), 1);
    assert!(unpictured[0]["reason"].as_str().is_some_and(|why| why.contains("simulated worker crash")));

    // Case 2: single worker panics on group 0 -> remaining queued groups also settle cleanly with the panic error.
    let done_single = work_with(
        &jobs,
        &pages,
        &views,
        1,
        &AtomicUsize::new(0),
        &|_| {},
        &cancel,
        &|index| Ok(index),
        &|_, _, _| panic!("single worker boom"),
        &|_| {},
    );
    assert_eq!(done_single.len(), 3);
    assert!(done_single.iter().all(|d| d.error.as_deref().is_some_and(|why| why.contains("single worker boom"))));

    // Case 3: worker 0 panics during startup while worker 1 starts cleanly -> all jobs succeed on worker 1.
    let done_start = work_with(
        &jobs,
        &pages,
        &views,
        2,
        &AtomicUsize::new(0),
        &|_| {},
        &cancel,
        &|index| {
            if index == 0 {
                panic!("startup boom");
            }
            Ok(index)
        },
        &|_, group, on_done| {
            for &at in &group.jobs {
                let job = &jobs[at];
                let reply = JobReply { page_title: pages[job.page].title.clone(), country: None, frame: [1920, 1080], widgets: Vec::new(), files: Vec::new() };
                on_done(settle(job, &pages, &views, Ok(reply), |_, _| Ok(())), job);
            }
        },
        &|_| {},
    );
    assert_eq!(done_start.len(), 3);
    assert!(done_start.iter().all(|d| d.error.is_none()), "startup panic on one worker must not fail jobs another worker can run");
}

#[test]
fn failed_middle_expanded_readback_restores_before_playing_phase() {
    use crate::agent::ops::Frames;

    crate::widgets::install();
    widget_frame::install();
    app_details_ui::install();
    app_ui::install();
    let dir = std::env::temp_dir().join(format!("bp-expand-fail-restore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let recording = dir.join("campaign.battleplan");
    dashboard_base::test_fixtures::fixture_recording(&recording, b"expand-fail-restore", 96);

    let agent = dir.join("agent");
    let work_root = dir.join("work");
    let out = dir.join("out");
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::create_dir_all(&work_root).unwrap();
    std::fs::create_dir_all(&out).unwrap();

    let catalogue = crate::catalogue::build();
    let document = catalogue.document();
    let econ = document.pages.iter().find(|p| p.id.0 == "economy").expect("economy page");
    let page_info = PageInfo {
        id: econ.id.0.clone(),
        title: econ.label.clone(),
        widgets: econ
            .layout()
            .placements
            .iter()
            .map(|p| WidgetInfo {
                placement: p.id.0,
                title: p.title.clone().or_else(|| crate::catalogue::find(&p.view).map(|view| view.title.to_owned())).unwrap_or_else(|| p.view.view.clone()),
                kind: p.view.kind.clone(),
                view: p.view.view.clone(),
            })
            .collect(),
    };
    let asked = Asked {
        recording: recording.clone(),
        out: out.clone(),
        previous: None,
        hour: Some(10),
        also: Vec::new(),
        countries: Vec::new(),
        schemes: vec![Scheme::Dark],
        states: vec![State::Expanded, State::Playing],
        size: [1920, 1080],
        scale: 1.0,
        parallel: 1,
        branch: None,
        game: None,
        user: None,
    };
    let seed = Seed::open(&asked, &recording, 0, 10, &agent, work_root, vec![recording.clone()]).expect("seed opens");
    let mut frames = seed.worker(0).expect("worker starts");
    let cancel = Arc::new(AtomicBool::new(false));
    let direct = job::DirectOut { root: &out, page: &page_info, label: None, scheme: Scheme::Dark };

    // Pre-create a directory at economy/1's expanded PNG path so synchronous write fails mid-expansion.
    let w1 = page_info.widgets.iter().find(|w| w.placement == 1).expect("economy/1");
    let block_path = direct.path_for(&Seen { placement: w1.placement, title: w1.title.clone(), kind: w1.kind.clone(), view: w1.view.clone() }, State::Expanded, None);
    std::fs::create_dir_all(&block_path).unwrap();

    let base_plan = Plan {
        job: 0,
        recording: recording.clone(),
        guard: vec![recording],
        branch: Some(0),
        hour: 10,
        country: None,
        scheme: Scheme::Dark,
        least: false,
        page: "economy".into(),
        placements: vec![1, 22],
        states: vec![State::Expanded],
        hovers: 0,
        size: [1920, 1080],
        scale: 1.0,
    };
    let exp_outcome = job::run_plan_partial(&mut frames, &cancel, &base_plan, &out, None, Some(&direct), true);
    assert!(exp_outcome.error.is_some(), "injected directory collision must fail the expanded phase");
    assert_eq!(frames.view().app.expanded(), None, "failed expanded readback must restore and clear active expansion");

    let play_plan = Plan { states: vec![State::Playing], ..base_plan };
    let play_outcome = job::run_plan_partial(&mut frames, &cancel, &play_plan, &out, None, Some(&direct), true);
    assert_eq!(play_outcome.error, None, "subsequent playing phase succeeds cleanly: {:?}", play_outcome.error);
    let reply = play_outcome.reply.expect("playing reply");
    for frame_name in ["a", "b"] {
        let shot = reply
            .files
            .iter()
            .find(|s| s.placement == 22 && s.state == State::Playing && s.frame.as_deref() == Some(frame_name))
            .unwrap_or_else(|| panic!("missing playing-{frame_name} for economy/22"));
        assert!(shot.reason.as_deref().is_none_or(|why| !why.contains("outside")), "economy/22 playing-{frame_name} lay outside frame: {shot:?}");
        let [w, h] = shot.size.expect("size recorded");
        assert!(w >= 400 && h >= 200, "economy/22 playing-{frame_name} must be full size after failed expansion, got {w}x{h}");
    }

    frames.shell.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
