use std::sync::Arc;

use app_shell::access::{self, Window};
use app_shell::chrome::Act;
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
        endpoint: widget_flow::OTHERS.into(),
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
        playing: false,
    }
}

fn facts(members: usize) -> Arc<Tooltip> {
    let mut rows = vec![TipRow::new("Total", TipValue::Figure("1,234".into()))];
    rows.extend((0..members).map(|at| TipRow { indent: true, ..TipRow::new(format!("Country {at}"), TipValue::Figure(format!("{}", 100 - at))) }));
    rows.push(TipRow { indent: true, ..TipRow::new("Unknown partner", TipValue::NotRecorded("The recording names no partner here.".into())) });
    Arc::new(Tooltip::new("40 other partners", Some(48), rows, Rect::new(0.0, 0.0, 10.0, 10.0)))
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
        self.host.adopt(id, facts(members));
        id
    }

    fn sync(&mut self) {
        let view = self.details.viewport().expect("viewport");
        let px = Rect::new(view.x * self.ppp, view.y * self.ppp, view.right() * self.ppp, view.bottom() * self.ppp);
        self.host.sync(&self.details, px, &mut self.renderer, &self.tokens, &self.styles, self.styles.chrome.detail_row_height, &*self.text, self.ppp, 1).expect("windows draw");
    }

    fn at(&self, x: f32, y: f32) -> Option<(DetailId, Part)> {
        self.host.at(&self.details, [x * self.ppp, y * self.ppp])
    }

    fn access(&self) -> Vec<Window> {
        self.host.access(&self.details, self.ppp, &Default::default(), |_, _| false)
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
    assert_eq!(unknown.value.as_deref(), Some(app_shell::missing::DASH), "a missing figure is read as a dash, with no reason");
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

fn the_stability_chooser_offers_each_country_as_an_action(bench: &mut Bench) {
    use app_shell::details::drill;
    bench.reset(Area::new(0.0, 0.0, 800.0, 600.0), 1.0);
    let mut chooser = opening("ZZA,ZZB", Area::new(100.0, 100.0, 40.0, 20.0));
    chooser.endpoint = drill::STABILITY.into();
    bench.details.step(DetailsEvent::Open(chooser));
    let id = bench.details.top().unwrap().id;
    let rows = vec![
        TipRow::new(drill::CHOOSE_PROMPT, TipValue::Text(String::new())),
        TipRow::new("Zedland", TipValue::Text("ZZA".into())),
        TipRow::new("Bexmark", TipValue::Text("ZZB".into())),
    ];
    bench.host.replace(id, Arc::new(Tooltip::new(drill::STABILITY_TITLE, Some(48), rows, Rect::new(0.0, 0.0, 0.0, 0.0))));
    bench.sync();
    let windows = bench.access();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (tree, _) = pass(&ctx, &windows, Vec::new());
    let click = |label| {
        let (target_node, _) = find(&tree, label).expect("published row");
        let request = ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node, data: None };
        pass(&ctx, &windows, vec![egui::Event::AccessKitActionRequest(request)]).1
    };
    assert!(click(drill::CHOOSE_PROMPT).is_empty());
    for (label, row) in [("Zedland", 1), ("Bexmark", 2)] {
        let key = app_shell::details::layout::key(Part::Row(row));
        assert_eq!(find(&tree, label).unwrap().1, egui::accesskit::Role::Button);
        assert_eq!(click(label), [Act::ActivateDetail { id, key }]);
        assert_eq!(bench.host.part_of(id, key), Some(Part::Row(row)));
    }
}

fn only_loaded_links_and_enabled_menu_rows_are_actions(bench: &mut Bench) {
    use app_shell::details::{projects, reader::Readers};
    use egui::accesskit::Role;
    bench.reset(Area::new(0.0, 0.0, 800.0, 600.0), 1.0);
    let mut project = opening("Project", Area::new(100.0, 100.0, 40.0, 20.0));
    project.endpoint = projects::PROJECT.into();
    bench.details.step(DetailsEvent::Open(project));
    let mut readers = Readers::default();
    let job = readers.follow(&bench.details).pop().unwrap();
    let link = projects::Link { endpoint: projects::TECHNOLOGY, subject: "tech".into(), title: "Technology".into(), hour: job.hour };
    bench.host.adopt(job.id, facts(1));
    let menu = bench.open("Menu", Area::new(500.0, 100.0, 40.0, 20.0), 1);
    bench.sync();
    let access = |readers: &Readers| bench.host.access(&bench.details, bench.ppp, readers, |id, row| id == menu && row == 1);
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
    assert_eq!(row(&windows, menu, 0), (Role::ListItem, false));
    assert_eq!(row(&windows, menu, 1), (Role::MenuItem, true));
}

fn the_folded_list_endpoint_is_registered_under_the_name_the_flow_family_opens() {
    assert_eq!(app_shell::details::flow::OTHERS, widget_flow::OTHERS);
    assert!(app_shell::details::spec(widget_flow::OTHERS).is_some_and(|spec| spec.facts));
    assert!(app_shell::details::spec("event").is_none(), "an unbuilt body keeps its named refusal");
}

#[test]
fn detail_host_windows_hit_test_scroll_clip_report_cost_and_activate() {
    app_shell::install();
    let mut bench = Bench::new(Area::new(0.0, 40.0, 1280.0, 760.0), 1.5);
    two_overlapping_windows_hit_test_in_the_order_they_draw_and_raising_one_changes_both(&mut bench);
    a_window_dragged_past_the_viewport_is_clipped_to_it_for_drawing_and_hit_testing(&mut bench);
    a_long_list_scrolls_inside_its_window_and_only_visible_rows_are_published(&mut bench);
    the_host_retains_no_colour_target_and_reports_what_each_window_costs(&mut bench);
    a_window_is_a_dialog_whose_close_button_activates_only_from_the_stamp_the_reader_saw(&mut bench);
    the_stability_chooser_offers_each_country_as_an_action(&mut bench);
    only_loaded_links_and_enabled_menu_rows_are_actions(&mut bench);
    the_folded_list_endpoint_is_registered_under_the_name_the_flow_family_opens();
}
