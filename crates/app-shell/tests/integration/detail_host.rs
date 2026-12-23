use std::sync::Arc;

use app_shell::access::{self, Window};
use app_shell::chrome::Act;
use app_shell::details::game::{self, Games, Step};
use app_shell::details::{Host, Part};
use app_state::details::{Area, DetailId, Details, DetailsEvent, Fit, Opening, Origin, Shown};
use app_state::layout::PlacementId;
use app_state::session::RecordingId;
use app_state::Machine;
use egui::accesskit::{Action, ActionRequest, NodeId, TreeId, TreeUpdate};
use scene_marks::Rect;
use scene_render::{Renderer, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::tooltip::{TipRow, TipValue, Tooltip};

fn shown() -> Shown {
    Shown { recording: RecordingId("one campaign".into()), revision: "r1".into(), branch: 1 }
}

fn opening(subject: &str, source: Area) -> Opening {
    Opening {
        endpoint: app_shell::details::reader::FACTION.into(),
        subject: subject.into(),
        title: format!("{subject} partners"),
        from: Origin::Widget { placement: PlacementId(2), key: 1 },
        source: Some(source),
        size: (300.0, 220.0),
        fit: Fit::Anchored,
        shown: shown(),
        hour: 48,
        stamp: 3,
        parent: None,
        pauses: false,
        clock: Default::default(),
    }
}

fn facts(title: &str, members: usize) -> Arc<Tooltip> {
    let mut rows = vec![TipRow::new("Total", TipValue::Figure("1,234".into()))];
    rows.extend((0..members).map(|at| TipRow { indent: true, ..TipRow::new(format!("Country {at}"), TipValue::Figure(format!("{}", 100 - at))) }));
    rows.push(TipRow { indent: true, ..TipRow::new("Unknown partner", TipValue::NotRecorded) });
    Arc::new(Tooltip::new(title, Some(48), rows, Rect::new(0.0, 0.0, 10.0, 10.0)))
}

struct Bench {
    gpu: &'static app_shell::shell::Gpu,
    renderer: Renderer,
    tokens: Tokens,
    styles: FamilyStyles,
    text: Arc<TextSystem>,
    details: Details,
    host: Host,
    ppp: f32,
}

fn shared_gpu() -> &'static app_shell::shell::Gpu {
    static GPU: std::sync::OnceLock<app_shell::shell::Gpu> = std::sync::OnceLock::new();
    GPU.get_or_init(|| app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device"))
}

impl Bench {
    fn new(viewport: Area, ppp: f32) -> Self {
        let gpu = shared_gpu();
        let text = Arc::new(TextSystem::bundled_only());
        let renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("renderer");
        let scale = Scale::new(ppp).expect("scale");
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let mut details = Details::default();
        details.step(DetailsEvent::Shown(Some(shown())));
        details.step(DetailsEvent::Viewport(viewport));
        Bench { gpu, renderer, tokens, styles, text, details, host: Host::default(), ppp }
    }

    fn reset(&mut self, viewport: Area, ppp: f32) {
        self.details = Details::default();
        self.details.step(DetailsEvent::Shown(Some(shown())));
        self.details.step(DetailsEvent::Viewport(viewport));
        let scale = Scale::new(ppp).expect("scale");
        self.tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        self.styles = FamilyStyles::at(scale);
        self.ppp = ppp;
        self.sync();
    }

    fn open(&mut self, subject: &str, source: Area, members: usize) -> DetailId {
        self.details.step(DetailsEvent::Open(opening(subject, source)));
        let id = self.details.top().expect("opened").id;
        self.host.replace(id, facts(&format!("{subject} partners"), members));
        id
    }

    fn sync(&mut self) {
        let view = self.details.viewport().expect("viewport");
        let px = Rect::new(view.x * self.ppp, view.y * self.ppp, view.right() * self.ppp, view.bottom() * self.ppp);
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, 1);
        self.host.sync(&self.details, px, &mut self.renderer, &cx, self.ppp, &Default::default()).expect("windows draw");
        crate::common::see(&mut self.details, |window| self.host.ready(window));
    }

    fn at(&self, x: f32, y: f32) -> Option<(DetailId, Part)> {
        self.host.at(&self.details, [x * self.ppp, y * self.ppp]).map(|(_, id, part)| (id, part))
    }

    fn access(&self) -> Vec<Window> {
        self.host.access(&self.details, self.ppp, &Default::default())
    }
}

fn two_overlapping_windows_hit_test_in_the_order_they_draw_and_raising_one_changes_both(bench: &mut Bench) {
    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0), 1.5);
    let a = bench.open("A", Area::new(100.0, 100.0, 40.0, 20.0), 5);
    let b = bench.open("B", Area::new(200.0, 180.0, 40.0, 20.0), 5);
    bench.sync();
    let size = [1920, 1200];
    let order: Vec<DetailId> = bench.host.order(&bench.details, size).into_iter().map(|(id, _, _)| id).collect();
    assert_eq!(order, [a, b], "the later window draws above");
    let overlap = (260.0, 260.0);
    assert_eq!(bench.at(overlap.0, overlap.1).map(|(id, _)| id), Some(b), "the point both cover hits the one drawn on top");
    assert_eq!(bench.at(105.0, 130.0).map(|(id, _)| id), Some(a), "a point only A covers hits A");
    assert_eq!(bench.at(1000.0, 700.0), None, "a point no window covers falls through to the page or map beneath");
    bench.details.step(DetailsEvent::Raise(a));
    bench.sync();
    let order: Vec<DetailId> = bench.host.order(&bench.details, size).into_iter().map(|(id, _, _)| id).collect();
    assert_eq!(order, [b, a]);
    assert_eq!(bench.at(overlap.0, overlap.1).map(|(id, _)| id), Some(a), "hit-testing follows the raise as drawing does");
    let window = bench.details.window(a).unwrap().rect;
    assert_eq!(bench.at(window.x + 10.0, window.y + 10.0), Some((a, Part::Title)), "the title bar is the drag grip");
    assert_eq!(bench.at(window.right() - 10.0, window.y + 10.0), Some((a, Part::Close)));
    assert!(matches!(bench.at(window.x + 10.0, window.y + 80.0), Some((id, Part::Row(_))) if id == a));
}

fn designers_keep_the_hour_they_opened_during_playback(bench: &mut Bench) {
    use app_shell::details::{clock_for, game};
    use app_state::details::Clock;

    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0), 1.5);
    for endpoint in [game::DIVISION, game::DESIGNER] {
        let mut request = opening("recorded", Area::new(100.0, 100.0, 40.0, 20.0));
        request.endpoint = endpoint.into();
        request.clock = clock_for(endpoint, Clock::Playhead);
        bench.details.step(DetailsEvent::Open(request));
    }
    assert_eq!(bench.details.windows().len(), 2);
    for hour in [49, 100, 12] {
        bench.details.step(DetailsEvent::Playhead(hour));
        assert!(bench.details.windows().iter().all(|window| window.hour == 48));
    }
}

fn switching_subjects_releases_the_original_open_target(bench: &mut Bench) {
    use app_shell::details::game;
    use native_land::template_view::TemplateShown;

    bench.reset(Area::new(0.0, 40.0, 1280.0, 760.0), 1.5);
    let source = Area::new(100.0, 100.0, 40.0, 20.0);
    let dashboard = |template| TemplateShown { template, hour: 48, stats: vec![("soft_attack".into(), Ok("70".into()))] }.subject();
    let mut first = opening(&dashboard(1), source);
    first.endpoint = game::DIVISION.into();
    bench.details.step(DetailsEvent::Open(first.clone()));
    let id = bench.details.top().unwrap().id;
    let roster = TemplateShown { template: 2, hour: 48, stats: Vec::new() }.subject();
    bench.details.step(DetailsEvent::Retarget { id, subject: roster });
    assert_eq!(game::open_template(&bench.details, &dashboard(2), 48), Some(id));
    assert_eq!(game::open_template(&bench.details, &dashboard(2), 49), Some(id), "the window that is still on its way is the one asked for, whatever the hour");
    bench.details.step(DetailsEvent::Seen { id, playing: false });
    assert_eq!(game::open_template(&bench.details, &dashboard(2), 49), None);
    assert_eq!(game::open_template(&bench.details, &dashboard(1), 48), None);
    bench.details.step(DetailsEvent::Open(first));
    assert_ne!(bench.details.top().unwrap().id, id);
}

fn a_window_dragged_past_the_viewport_is_clipped_to_it_for_drawing_and_hit_testing(bench: &mut Bench) {
    bench.reset(Area::new(0.0, 40.0, 640.0, 400.0), 1.0);
    let a = bench.open("A", Area::new(100.0, 100.0, 40.0, 20.0), 3);
    bench.details.step(DetailsEvent::Drag { id: a, dx: 500.0, dy: 0.0 });
    bench.sync();
    let rect = bench.details.window(a).unwrap().rect;
    assert!(rect.right() > 640.0, "the window hangs past the viewport: {rect:?}");
    let [(_, _, clip)] = bench.host.order(&bench.details, [1000, 1000])[..] else { panic!("one window") };
    assert_eq!(clip.x + clip.width, 640, "the draw clip is cut at the viewport's edge");
    assert_eq!(clip.y, rect.y as u32);
    assert_eq!(bench.at(700.0, rect.y + 10.0), None, "outside the viewport the window takes no input");
    assert!(bench.at(rect.x + 10.0, rect.y + 10.0).is_some());
}

fn a_long_list_scrolls_inside_its_window_and_only_visible_rows_are_published(bench: &mut Bench) {
    bench.reset(Area::new(0.0, 0.0, 1280.0, 800.0), 1.0);
    let a = bench.open("A", Area::new(100.0, 100.0, 40.0, 20.0), 40);
    bench.sync();
    let first = bench.access();
    let names = |windows: &[Window]| windows[0].nodes.iter().map(|node| node.name.clone()).collect::<Vec<_>>();
    assert!(names(&first).contains(&"Country 0".to_owned()));
    assert!(!names(&first).contains(&"Country 39".to_owned()), "rows below the window are not published");
    bench.host.scroll_by(a, 10_000.0);
    bench.sync();
    let last = bench.access();
    assert!(!names(&last).contains(&"Country 0".to_owned()), "rows above the visible area leave the tree");
    assert!(names(&last).contains(&"Country 39".to_owned()) && names(&last).contains(&"Unknown partner".to_owned()), "scrolled to the end: {:?}", names(&last));
    let unknown = last[0].nodes.iter().find(|node| node.name == "Unknown partner").unwrap();
    assert_eq!(unknown.value.as_deref(), Some(widget_core::missing::BLANK_VALUE), "a missing figure reads as a dash, never its reason");
}

fn the_host_retains_no_colour_target_and_reports_what_each_window_costs(bench: &mut Bench) {
    for (size, ppp) in [([1280u32, 800u32], 1.0f32), ([3840, 2160], 2.0)] {
        let viewport = Area::new(0.0, 40.0, size[0] as f32 / ppp, size[1] as f32 / ppp - 40.0);
        bench.reset(viewport, ppp);
        let before = bench.renderer.memory();
        bench.open("A", Area::new(100.0, 100.0, 40.0, 20.0), 12);
        bench.open("B", Area::new(200.0, 180.0, 40.0, 20.0), 12);
        bench.sync();
        bench.renderer.prepare(bench.gpu.device(), bench.gpu.queue());
        let after = bench.renderer.memory();
        let census = bench.host.census();
        assert_eq!(census.windows, 2);
        assert_eq!(census.targets, 0, "windows draw into the frame; none keeps a texture");
        assert_eq!(after.gpu.glyph_atlas, before.gpu.glyph_atlas, "windows share the page renderer's glyph atlas");
        assert_eq!(after.gpu.art_atlas, before.gpu.art_atlas, "and its art atlas");
        println!(
            "D1_CENSUS {}x{} @{ppp}: windows={} targets={} window_gpu_bytes={} window_cpu_bytes={} renderer_gpu_before={} renderer_gpu_after={}",
            size[0],
            size[1],
            census.windows,
            census.targets,
            census.gpu_bytes,
            census.cpu_bytes,
            before.gpu.tracked_total(),
            after.gpu.tracked_total()
        );
    }
}

fn pass(ctx: &egui::Context, windows: &[Window], events: Vec<egui::Event>) -> (TreeUpdate, Vec<Act>) {
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), events, ..Default::default() };
    let mut acts = Vec::new();
    let mut output = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| access::windows(ui, windows, 1.0, &mut acts));
    });
    output.textures_delta.clear();
    (output.platform_output.accesskit_update.expect("accessibility is on"), acts)
}

fn find(update: &TreeUpdate, label: &str) -> Option<(NodeId, egui::accesskit::Role)> {
    update.nodes.iter().find(|(_, node)| node.label() == Some(label)).map(|(id, node)| (*id, node.role()))
}

fn a_window_is_a_dialog_whose_close_button_activates_only_from_the_stamp_the_reader_saw(bench: &mut Bench) {
    bench.reset(Area::new(0.0, 0.0, 800.0, 600.0), 1.0);
    let a = bench.open("A", Area::new(100.0, 100.0, 40.0, 20.0), 3);
    bench.sync();
    let mut windows = bench.access();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (first, _) = pass(&ctx, &windows, Vec::new());
    assert_eq!(find(&first, "A partners").map(|(_, role)| role), Some(egui::accesskit::Role::Dialog));
    let (close, role) = find(&first, app_shell::details::layout::CLOSE).expect("the close button");
    assert_eq!(role, egui::accesskit::Role::Button);
    let click = |target_node| vec![egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node, data: None })];
    let (_, acts) = pass(&ctx, &windows, click(close));
    assert_eq!(acts, [Act::ActivateDetail { id: a, key: app_shell::details::layout::key(Part::Close) }]);
    assert_eq!(bench.host.part_of(a, app_shell::details::layout::key(Part::Close)), Some(Part::Close));
    windows[0].stamp += 1;
    let (_, acts) = pass(&ctx, &windows, click(close));
    assert_eq!(acts, [Act::StaleActivation], "a late activation from a window replaced since is refused");
}

fn only_loaded_links_are_actions(bench: &mut Bench) {
    use app_shell::details::{projects, reader::Readers};
    use egui::accesskit::Role;
    bench.reset(Area::new(0.0, 0.0, 800.0, 600.0), 1.0);
    let mut project = opening("Project", Area::new(100.0, 100.0, 40.0, 20.0));
    project.endpoint = projects::PROJECT.into();
    bench.details.step(DetailsEvent::Open(project));
    let mut readers = Readers::default();
    let job = readers.follow(&bench.details).pop().unwrap();
    let link = projects::Link { endpoint: projects::TECHNOLOGY, subject: "tech".into(), title: "Technology".into(), hour: job.hour };
    bench.host.replace(job.id, facts("Project", 1));
    bench.sync();
    let access = |readers: &Readers| bench.host.access(&bench.details, bench.ppp, readers);
    let row = |windows: &[Window], id, at| {
        let window = windows.iter().find(|window| window.id == id).unwrap();
        let node = window.nodes.iter().find(|node| node.key == app_shell::details::layout::key(Part::Row(at))).unwrap();
        (node.role, node.actionable)
    };
    assert_eq!(row(&access(&readers), job.id, 1), (Role::ListItem, false));
    assert!(readers.loaded(job.id, job.ticket, None, vec![(1, link)]));
    let windows = access(&readers);
    assert_eq!(row(&windows, job.id, 1), (Role::Link, true));
    assert_eq!(row(&windows, job.id, 0), (Role::ListItem, false));
}

fn game_frame(bench: &mut Bench, games: &mut Games) -> Vec<Box<game::Job>> {
    let mut asked = Vec::new();
    for step in games.follow(&bench.details, bench.ppp, Some(("one campaign", "r1", 1)), None, &[]) {
        match step {
            Step::Compose(job) => asked.push(job),
            Step::Resize { id, rect } => drop(bench.details.step(DetailsEvent::Resize { id, rect })),
            Step::Move { id, dx, dy } => drop(bench.details.step(DetailsEvent::Drag { id, dx, dy })),
        }
    }
    games.close_gone(&bench.details, &mut bench.renderer);
    let view = bench.details.viewport().unwrap();
    let px = Rect::new(view.x * bench.ppp, view.y * bench.ppp, view.right() * bench.ppp, view.bottom() * bench.ppp);
    games.sync(&bench.details, px, &mut bench.renderer, &bench.tokens, &bench.styles, &*bench.text, bench.ppp, 1).unwrap();
    crate::common::see(&mut bench.details, |window| games.ready(window));
    let replaced: Vec<_> = bench.details.visible().flat_map(|window| games.replaced(&bench.details, window.id)).collect();
    for old in replaced {
        bench.details.step(DetailsEvent::Close(old));
    }
    asked
}

#[test]
fn a_game_window_is_seen_once_its_picture_fits_it_and_is_not_there_for_anybody_before() {
    app_shell::install();
    let mut bench = Bench::new(Area::new(0.0, 40.0, 1920.0, 1000.0), 1.5);
    let blank = {
        let gpu = &bench.gpu.map;
        Arc::new(viewer_window_host::Composition::blank(&gpu.device, &gpu.queue, [1280, 720]).unwrap())
    };
    let designer = |subject: &str| Opening { endpoint: game::DESIGNER.into(), fit: Fit::Centred, size: (960.0, 720.0), ..opening(subject, Area::new(100.0, 100.0, 40.0, 20.0)) };
    for (view, pictures) in [(Area::new(0.0, 40.0, 1920.0, 1000.0), 1), (Area::new(0.0, 40.0, 960.0, 540.0), 2)] {
        bench.reset(view, 1.5);
        let mut games = Games::default();
        bench.details.step(DetailsEvent::Open(designer("first")));
        let first = bench.details.top().unwrap().id;
        let mut waiting: Vec<Box<game::Job>> = (0..4).flat_map(|_| game_frame(&mut bench, &mut games)).collect();
        assert_eq!(waiting.len(), 1, "laying the window out before the answer asks for no other picture");
        let middle = [view.w * 0.75, (view.y + view.h / 2.0) * 1.5];
        let mut answers = 0;
        while let Some(job) = waiting.pop() {
            assert!(!bench.details.window(first).unwrap().seen, "it is not seen with {answers} of its pictures");
            assert!(games.at(&bench.details, middle).is_none() && games.access(&bench.details, 1.5).is_empty(), "nor there for the pointer or a screen reader");
            assert!(games.composed(game::Reply { id: job.id, epoch: job.epoch, hour: job.asked.hour, scale: job.view.scale, result: Ok(Arc::clone(&blank)) }));
            answers += 1;
            waiting.extend((0..4).flat_map(|_| game_frame(&mut bench, &mut games)));
        }
        let window = bench.details.window(first).unwrap();
        let size = (1280.0_f32.min(view.w), 720.0_f32.min(view.h));
        assert_eq!((answers, window.seen, (window.rect.w, window.rect.h)), (pictures, true, size), "it is seen at its final size");
        assert!(games.at(&bench.details, middle).is_some_and(|(_, id, _)| id == first) && games.access(&bench.details, 1.5).len() == 1);

        bench.details.step(DetailsEvent::Drag { id: first, dx: 40.0, dy: 25.0 });
        let place = bench.details.window(first).unwrap().rect;
        let visible = |bench: &Bench| bench.details.visible().map(|window| (window.id, window.rect)).collect::<Vec<_>>();
        bench.details.step(DetailsEvent::Open(designer("second")));
        let second = bench.details.top().unwrap().id;
        let (mut asked, mut swapped) = (0, false);
        for frame in 0..10 {
            for job in game_frame(&mut bench, &mut games) {
                asked += 1;
                assert!(games.composed(game::Reply { id: job.id, epoch: job.epoch, hour: job.asked.hour, scale: job.view.scale, result: Ok(Arc::clone(&blank)) }));
            }
            swapped |= visible(&bench) == [(second, place)];
            assert_eq!(visible(&bench), [(if swapped { second } else { first }, place)], "in frame {frame} there is one of them, at the same place");
        }
        assert_eq!((asked, swapped), (pictures, true), "the new one takes the old one's place when its picture fits");

        bench.details.step(DetailsEvent::Open(designer("third")));
        let third = bench.details.top().unwrap().id;
        for _ in 0..3 {
            game_frame(&mut bench, &mut games);
        }
        assert_eq!(visible(&bench), [(second, place)], "the window it replaces stays until the next one is seen");
        bench.details.step(DetailsEvent::Late(third));
        let asked: Vec<_> = (0..2).flat_map(|_| game_frame(&mut bench, &mut games)).collect();
        assert_eq!((visible(&bench), asked.len()), (vec![(third, place)], 0), "a picture that does not come still gives a window");
        let nodes = |games: &Games| games.access(&bench.details, 1.5).pop().unwrap().nodes;
        let loading = |games: &Games| nodes(games).iter().any(|node| node.value.as_deref() == Some(game::READING));
        assert!(loading(&games) && nodes(&games).iter().any(|node| node.name.starts_with("Close")), "it says that it is loading and can be closed");
    }
}

#[test]
fn a_larger_game_window_that_replaces_one_at_the_edge_lies_in_the_view() {
    app_shell::install();
    let view = Area::new(0.0, 40.0, 1280.0, 760.0);
    let mut bench = Bench::new(view, 1.0);
    let blank = |bench: &Bench, size| {
        let gpu = &bench.gpu.map;
        Arc::new(viewer_window_host::Composition::blank(&gpu.device, &gpu.queue, size).unwrap())
    };
    let mut games = Games::default();
    let mut open = |bench: &mut Bench, subject: &str, picture: &Arc<viewer_window_host::Composition>| {
        bench.details.step(DetailsEvent::Open(Opening { endpoint: game::DESIGNER.into(), fit: Fit::Centred, size: (960.0, 720.0), ..opening(subject, Area::new(100.0, 100.0, 40.0, 20.0)) }));
        for _ in 0..6 {
            for job in game_frame(bench, &mut games) {
                assert!(games.composed(game::Reply { id: job.id, epoch: job.epoch, hour: job.asked.hour, scale: job.view.scale, result: Ok(Arc::clone(picture)) }));
            }
        }
        let [window] = bench.details.windows() else { panic!("one designer is open") };
        assert!(window.seen);
        (window.id, window.rect)
    };
    let (small, large) = (blank(&bench, [960, 720]), blank(&bench, [1280, 720]));
    let (first, _) = open(&mut bench, "small", &small);
    bench.details.step(DetailsEvent::Drag { id: first, dx: 400.0, dy: 0.0 });
    let edge = bench.details.window(first).unwrap().rect;
    assert!(edge.right() > view.right(), "the first one hangs over the edge: {edge:?}");
    let (_, same) = open(&mut bench, "as small", &small);
    assert_eq!(same, edge, "one of the same size takes its place as it is");
    let (_, larger) = open(&mut bench, "large", &large);
    assert_eq!((larger.x, larger.w, larger.h), (0.0, 1280.0, 720.0), "a larger one is moved into the view");
}

#[test]
fn a_game_window_opened_while_time_plays_is_seen_with_its_first_whole_answer_and_never_with_a_picture_that_does_not_fit() {
    app_shell::install();
    let mut bench = Bench::new(Area::new(0.0, 40.0, 1920.0, 1000.0), 1.5);
    let blank = {
        let gpu = &bench.gpu.map;
        Arc::new(viewer_window_host::Composition::blank(&gpu.device, &gpu.queue, [1280, 720]).unwrap())
    };
    let (large, small) = (Area::new(0.0, 40.0, 1920.0, 1000.0), Area::new(0.0, 40.0, 960.0, 540.0));
    for (view, refused, late, answers) in [(large, false, false, 1), (small, false, false, 2), (large, true, false, 1), (small, false, true, 2)] {
        bench.reset(view, 1.5);
        let mut games = Games::default();
        let opening = Opening { endpoint: game::ORGANISATION.into(), fit: Fit::Centred, size: (960.0, 720.0), clock: app_state::details::Clock::Playhead, ..opening("playing", Area::new(100.0, 100.0, 40.0, 20.0)) };
        let mut hour = opening.hour;
        bench.details.step(DetailsEvent::Open(opening));
        let id = bench.details.top().unwrap().id;
        if late {
            bench.details.step(DetailsEvent::Late(id));
        }
        let (mut under_way, mut given) = (game_frame(&mut bench, &mut games), 0);
        let whole = |bench: &Bench, games: &Games| games.access(&bench.details, 1.5).pop().is_some_and(|window| window.nodes.iter().all(|node| node.value.as_deref() != Some(game::READING)));
        for frame in 0..20 {
            hour += 1;
            bench.details.step(DetailsEvent::Playhead(hour));
            let asked = game_frame(&mut bench, &mut games);
            assert_eq!(whole(&bench, &games), given == answers, "in frame {frame} with {given} of {answers} answers");
            assert_eq!(bench.details.window(id).unwrap().seen, late || given == answers);
            if given == answers {
                break;
            }
            for job in std::mem::replace(&mut under_way, asked) {
                let result = if refused { Err(viewer_window_host::GameWindowError::Refused("no such organisation".into())) } else { Ok(Arc::clone(&blank)) };
                assert!(games.composed(game::Reply { id: job.id, epoch: job.epoch, hour: job.asked.hour, scale: job.view.scale, result }) && job.asked.hour < hour, "every answer is of an hour that has passed");
                given += 1;
            }
        }
        assert_eq!(given, answers, "the first whole answer is enough");
        let said = games.access(&bench.details, 1.5).pop().unwrap().nodes.into_iter().filter_map(|node| node.value).collect::<Vec<_>>();
        assert_eq!(said.iter().any(|value| value == "no such organisation"), refused, "a refusal says why, also for an hour that has passed: {said:?}");
    }
}

#[test]
fn game_windows_keep_one_owner_per_open_campaign_and_ask_again_once_their_content_or_folders_change() {
    use app_shell::details::game::{Campaign, Job, Reply};
    use viewer_window_host::{GameWindowError, Service, WindowCache, WindowCacheKey};

    let folder = std::env::temp_dir().join(format!("bp-game-window-content-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let opened = |name: &str| {
        let path = folder.join(name);
        dashboard_base::test_fixtures::fixture_projects_recording(&path, dashboard_base::test_fixtures::CAMPAIGN);
        Arc::new(app_shell::io::open(&path, &app_state::session::Joins::new()).unwrap().1)
    };
    let (campaign, other) = (opened("native.battleplan"), opened("other.battleplan"));
    let resolve = content_reader_layers::ResolveOptions { game_dir: folder.join("game"), user_dir: folder.join("user"), cache_dir: folder.join("cache") };

    let mut details = Details::default();
    details.step(DetailsEvent::Shown(Some(shown())));
    details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 1280.0, 760.0)));
    details.step(DetailsEvent::Open(Opening { endpoint: game::EVENT.into(), fit: Fit::Centred, ..opening("event", Area::new(100.0, 100.0, 40.0, 20.0)) }));
    let id = details.top().unwrap().id;

    let mut games = Games::default();
    let show = |games: &mut Games, shown: &Arc<app_shell::io::Reader>, set_up: bool| {
        let folders = set_up.then_some((resolve.game_dir.as_path(), resolve.user_dir.as_path()));
        games.keep([&campaign, &other].into_iter(), folders);
        games.show(folders.map(|_| Campaign { reader: Arc::downgrade(shown), content: shown.content_generation(), revision: "r1".into(), resolve: resolve.clone() }), Service::default);
    };
    let ask = |games: &mut Games| -> Option<Box<Job>> {
        games.follow(&details, 1.0, Some(("one campaign", "r1", 1)), None, &[]).into_iter().find_map(|step| match step {
            Step::Compose(job) => Some(job),
            _ => None,
        })
    };
    let follow = |games: &mut Games| {
        show(games, &campaign, true);
        ask(games)
    };
    let answer = |job: &Job, why: &str| Reply { id: job.id, epoch: job.epoch, hour: job.asked.hour, scale: job.view.scale, result: Err(GameWindowError::Refused(why.into())) };

    show(&mut games, &campaign, false);
    let early = ask(&mut games).expect("an opened window asks even before the folders are chosen");
    assert!(games.scope().is_none(), "and nothing is kept without them");
    assert!(games.composed(answer(&early, "choose the folders")));
    assert!(games.take_let_go().is_none(), "and there is no store yet to trim");
    let titled = ask(&mut games).expect("a refused window asks once more, for its title");
    assert_eq!(titled.refused.as_deref(), Some("choose the folders"));
    assert!(games.composed(answer(&titled, "no title either")));
    assert!(ask(&mut games).is_none(), "and then rests");
    let first = follow(&mut games).expect("a window refused for want of folders asks again once they are chosen");
    assert_eq!(games.get(id).unwrap().refusal(), None);
    assert!(follow(&mut games).is_none(), "it asks once");
    campaign.reload_content();
    let second = follow(&mut games).expect("changed content is asked for again");
    assert!(first.cancel.load(std::sync::atomic::Ordering::SeqCst), "the answer under way is called off");
    assert!(!games.composed(answer(&first, "from the old content")), "and refused if it still arrives");
    assert_eq!(second.started_over, 1);
    assert!(games.composed(Reply { result: Err(GameWindowError::Cancelled), ..answer(&second, "") }));
    let second = follow(&mut games).expect("a window whose files changed while it was put together asks again");
    assert_eq!(second.started_over, game::START_OVER, "and is shown as the files stand once it has started over often enough");
    assert!(games.composed(answer(&second, "from the new content")));
    assert!(games.take_let_go().is_some() && games.take_let_go().is_none(), "each answer lets go of what it replaces, once");
    assert_eq!(games.get(id).unwrap().refusal(), Some("from the new content"));
    campaign.reload_content();
    let third = follow(&mut games).expect("a finished window asks again too");
    assert_eq!(games.get(id).unwrap().refusal(), None);
    assert!(third.epoch > second.epoch && third.started_over == 0);

    let kept = Arc::clone(games.scope().unwrap());
    let release_maps = || [&campaign, &other].map(|reader| reader.native().release_map());
    release_maps();
    show(&mut games, &other, true);
    assert!(!Arc::ptr_eq(&kept, games.scope().unwrap()), "another campaign has its own");
    assert_eq!(campaign.id, other.id);
    assert_ne!(ask(&mut games).unwrap().asked.source_id, third.asked.source_id, "even from another file of the same recording");
    release_maps();
    show(&mut games, &campaign, true);
    assert!(Arc::ptr_eq(&kept, games.scope().unwrap()), "coming back finds the first campaign's as it was, though its map was destroyed twice since");
    let back = ask(&mut games).expect("the window asks for the campaign shown again");
    assert_eq!(back.asked.source_id, third.asked.source_id);
    let old = games.forget().expect("a replaced graphics device takes its pictures along");
    let replaced = follow(&mut games).expect("a window left open asks again on the new device");
    assert!(replaced.epoch > back.epoch && !Arc::ptr_eq(&old, games.service().unwrap()));
    assert!(Arc::ptr_eq(&kept, games.scope().unwrap()), "and what was read for the shown campaign stays");
    show(&mut games, &campaign, false);
    let cleared = ask(&mut games).expect("a window left open asks again when a folder is cleared");
    assert!(games.scope().is_none() && cleared.epoch > replaced.epoch && kept.retired(), "and what was read from that folder goes");
    show(&mut games, &campaign, true);
    assert!(games.take_let_go().is_none());
    details.step(DetailsEvent::Close(id));
    games.close_gone(&details, &mut Bench::new(Area::new(0.0, 40.0, 1280.0, 760.0), 1.0).renderer);
    assert!(games.take_let_go().is_some() && games.take_let_go().is_none(), "a closed window lets go of its pictures, once, so that the store is trimmed");
    let kept = Arc::clone(games.scope().unwrap());
    games.keep([&other].into_iter(), Some((&resolve.game_dir, &resolve.user_dir)));
    assert!(games.scope().is_none() && kept.retired(), "closing a campaign drops its own");
    assert_eq!(Arc::strong_count(&kept), 1, "nothing holds what a closed campaign kept");

    let service = Arc::new(Service::default());
    let working = service.enter().expect("a graphics device in use takes work");
    let retired = std::thread::spawn({
        let service = Arc::clone(&service);
        move || service.close()
    });
    while service.enter().is_some() {
        std::thread::yield_now();
    }
    assert!(!retired.is_finished(), "a retiring device waits for the load on it");
    drop(working);
    retired.join().expect("and goes on once that is done");

    let key = |window: &str| WindowCacheKey { source_id: "1".into(), revision: "r1".into(), game_dir: folder.clone(), user_dir: folder.clone(), visual_revision: String::new(), language: String::new(), force_pow2_textures: false, art_stack: [0; 32], window: window.into() };
    let mut windows = WindowCache::new(100);
    let mut kept_after = |loaded: Option<&'static str>, in_use: &[&str]| {
        if let Some(window) = loaded {
            windows.insert(key(window), window, 50);
        }
        windows.shed(|held| in_use.contains(held))
    };
    assert!(kept_after(Some("open"), &["open"]).is_empty() && kept_after(Some("closed"), &["open", "closed"]).is_empty());
    assert_eq!(kept_after(Some("new"), &["open", "new"]), ["closed"], "a full store gives up the window that is closed, though it is the newer one");
    assert!(kept_after(Some("newest"), &["open", "new", "newest"]).is_empty(), "and none that is in use");
    assert_eq!(kept_after(None, &["newest"]), ["open"], "closing windows alone brings it back under its limit: the oldest go, no more than it takes");
    drop((campaign, other));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn detail_host_windows_hit_test_scroll_clip_report_cost_and_activate() {
    app_shell::install();
    let mut bench = Bench::new(Area::new(0.0, 40.0, 1280.0, 760.0), 1.5);
    two_overlapping_windows_hit_test_in_the_order_they_draw_and_raising_one_changes_both(&mut bench);
    designers_keep_the_hour_they_opened_during_playback(&mut bench);
    switching_subjects_releases_the_original_open_target(&mut bench);
    a_window_dragged_past_the_viewport_is_clipped_to_it_for_drawing_and_hit_testing(&mut bench);
    a_long_list_scrolls_inside_its_window_and_only_visible_rows_are_published(&mut bench);
    the_host_retains_no_colour_target_and_reports_what_each_window_costs(&mut bench);
    a_window_is_a_dialog_whose_close_button_activates_only_from_the_stamp_the_reader_saw(&mut bench);
    only_loaded_links_are_actions(&mut bench);
}
