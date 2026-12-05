use std::sync::Arc;

use app_shell::details::army::{self, Army, Loaded, WantedKind};
use app_state::details::{Area, Details, DetailsEvent, Opening, Origin, Read, Shown};
use app_state::Machine;
use app_state::layout::PlacementId;
use app_state::session::RecordingId;
use dashboard_engine::live::{Ask, Generation};
use native_land::detail::army_size::{ArmyForceState, ArmyMeasure, ArmyScope};
use scene_marks::Rect;
use scene_render::{Renderer, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::art::NoArt;
use widget_core::model::RowKey;

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn shown() -> Shown {
    Shown { recording: RecordingId("campaign".into()), revision: "revision".into(), branch: 0 }
}

#[test]
fn an_army_size_window_reads_its_first_picture_once_through_its_own_reader_and_leaves_no_interest_when_closed() {
    let folder = Folder(std::env::temp_dir().join(format!("bp-army-size-window-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("native.battleplan");
    dashboard_base::test_fixtures::bakeable_native_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, 48);
    let opened = app_shell::native::Native::open(&path, app_shell::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
    let branch = opened.recording.branches[0].id;
    let shared = opened.native.live(branch).unwrap();
    let reader = opened.native.reader().clone();
    let army_instance = dataset::army::ARMY.instance(dataset::army::ARMY.defaults());
    let dashboard = shared.apart().expect("the dashboard's reader of the same recording");
    let dataset_at = |hour: i32| dashboard.answer(&[Ask { instance: army_instance.clone(), at: dashboard.at(hour), sort: None, rows: None }], &Generation::new(0)).remove(0).ok().map(|answer| answer.state);
    let (hour, state) = [12, 24, 47, 0].into_iter().find_map(|hour| dataset_at(hour).filter(|state| state.table.len() > 0).map(|state| (hour, state))).expect("the campaign records an army at some hour");
    drop(dashboard);
    let before = reader.interest_held();
    let subject = state.table.rows()[0].key.as_str().to_owned();

    let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
    let text = Arc::new(TextSystem::bundled_only());
    let mut renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("renderer");
    let scale = Scale::new(1.0).expect("scale");
    let (tokens, styles) = (Tokens::resolve(Theme::built_in(Mode::Dark), scale), FamilyStyles::at(scale));
    let mut details = Details::default();
    details.step(DetailsEvent::Shown(Some(shown())));
    details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
    let spec = app_shell::details::spec(army::SIZE_DETAIL).expect("the army size window is registered");
    details.step(DetailsEvent::Open(Opening {
        endpoint: army::SIZE_DETAIL.into(),
        subject: subject.clone(),
        title: army::SIZE_TITLE.into(),
        from: Origin::Widget { placement: PlacementId(1), key: 1 },
        source: Some(Area::new(120.0, 140.0, 180.0, 32.0)),
        size: spec.size,
        fit: spec.fit,
        shown: shown(),
        hour,
        stamp: 1,
        parent: None,
        pauses: spec.pauses,
        playing: false,
    }));
    let id = details.top().expect("opened").id;
    let mut window = Army::default();

    let wanted = window.follow(&details, None, &mut renderer);
    assert_eq!(wanted.len(), 1, "the window asks for its first picture");
    let live = Arc::new(app_shell::details::reading::Handle::over(&shared).expect("a new-format recording gives a window its own reader"));
    let on = Arc::clone(live.live().reader().expect("read through the recording's reader"));
    let (batches, hours) = (on.counts().batches, on.counts().hours_read);
    let read = army::read_detail(live.live(), &wanted[0].kind);
    let first = (on.counts().batches - batches, on.counts().hours_read - hours);
    assert_eq!(first, (2, 2), "the army and the countries are read together, the hour before in one batch and the hour in a second, so each followed column holds one plane");
    let opened_interest = reader.interest_held();
    assert!(opened_interest.len() > before.len(), "the open window holds its interest in the recording's tables");
    assert!(window.loaded(id, wanted[0].ticket, read, Some(Arc::clone(&live))));
    drop(live);

    let view = Rect::new(0.0, 40.0, 1280.0, 800.0);
    window.sync(&details, view, &mut renderer, &tokens, &styles, &*text, &NoArt, 1.0, 1).expect("the window draws");
    assert_eq!(window.census().targets, 0, "the window keeps no colour target");
    assert!(window.follow(&details, None, &mut renderer).is_empty(), "the same hour asks the reader nothing again");
    assert_eq!(on.counts().batches - batches, first.0);

    let Some(Read::Ready(loaded)) = window.read_of(id) else { panic!("the window read its army: {:?}", window.read_of(id).map(|_| ())) };
    let Loaded::Size(detail) = loaded.as_ref();
    assert_eq!(detail.state, ArmyForceState::Recorded, "{subject} at hour {hour}");
    let row = state.table.position(&RowKey::from(subject.as_str())).expect("the row");
    for reading in &detail.measures {
        let column = match reading.measure {
            ArmyMeasure::Battalions => "battalions",
            ArmyMeasure::Support => "support",
            ArmyMeasure::Divisions => "divisions",
            ArmyMeasure::Manpower => "manpower",
            ArmyMeasure::Strength => "strength",
            ArmyMeasure::Equipment => "equipment",
        };
        let cell = state.table.cell(row, state.table.column(column).expect("the measure column"));
        assert_eq!(Some(&reading.value), cell.value(), "{column} equals the dashboard's land.army at hour {hour}");
    }
    assert!(matches!(&wanted[0].kind, WantedKind::Size { scope: ArmyScope::Owner, .. }));

    details.step(DetailsEvent::Close(id));
    assert!(window.follow(&details, None, &mut renderer).is_empty());
    drop(on);
    assert_eq!(reader.interest_held(), before, "a closed window leaves no interest in the recording");
}
