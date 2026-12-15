use app_harness::family_page::{JAN_1936, look};
use app_harness::{Gpu, Offscreen, Shot, ctx_revision};
use scene_marks::{ArtId, Fades, Rect, Scene};
use scene_render::{Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use widget_core::frame::{self, CountryChip, FrameContent, FrameControl, TimeChip, ViewSwitch};
use widget_core::{Art, ArtAtlas, Ctx, Icon, Out};

fn gpu() -> std::sync::MutexGuard<'static, Gpu> {
    static GPU: OnceLock<Mutex<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| Mutex::new(Gpu::new().expect("a GPU adapter for offscreen rendering")))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct FlagAtlas;

impl ArtAtlas for FlagAtlas {
    fn sprite(&self, handle: &str, _: scene_marks::ArtSize) -> Option<ArtId> {
        (handle == "flag:tri").then_some(ArtId(0))
    }
}

fn tricolour() -> Vec<u8> {
    let mut px = Vec::with_capacity(40 * 26 * 4);
    for _ in 0..26 {
        for x in 0..40 {
            let c = if x < 13 {
                [26, 67, 148, 255]
            } else if x < 27 {
                [245, 245, 245, 255]
            } else {
                [222, 56, 70, 255]
            };
            px.extend_from_slice(&c);
        }
    }
    px
}

fn render_header(
    off: &mut Offscreen,
    gpu: &Gpu,
    text: &Arc<TextSystem>,
    content: &FrameContent,
    width: f32,
    hover: Option<FrameControl>,
    lit: bool,
    mode: Mode,
    scale: f32,
    tokens: &Tokens,
    styles: &FamilyStyles,
) -> Shot {
    let header_h = styles.frame.header_height;
    let total_h = (120.0 * scale).round();
    let total_w = (width * scale).round();
    off.resize(gpu, (total_w as u32, total_h as u32));
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, total_w, total_h), layer: Layer::Page }).expect("widget handle");
    let atlas = FlagAtlas;
    let cx = Ctx::new(tokens, styles, text.as_ref(), ctx_revision(mode, scale)).with_art(&atlas);
    let layout = frame::layout(content, total_w, total_h, true, &cx);
    let mut out: Out<()> = Out::new();
    frame::marks(content, &layout, hover, lit, false, &cx, &mut out);
    let (build, _) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("patch applies");
    let full = off.shot(gpu);
    off.renderer.remove_widget(id).expect("widget removes");
    full.crop(0, 0, total_w as u32, (header_h.round() as u32).min(total_h as u32)).expect("header crop")
}

#[test]
fn header_states_render_cleanly_at_every_theme_and_scale() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let out_dir = std::env::var_os("BATTLEPLAN_HEADER_CAPTURES").map(PathBuf::from);
    if let Some(dir) = &out_dir {
        std::fs::create_dir_all(dir).expect("create capture dir");
    }
    let sep_1939 = JAN_1936 + 24 * (365 * 3 + 243);
    let mar_1939 = JAN_1936 + 24 * (365 * 3 + 59);
    assert_eq!(widget_core::date::format_day(mar_1939), "1 Mar 1939");
    assert_eq!(widget_core::date::format_day(sep_1939), "1 Sep 1939");
    let flag = Art::new("flag:tri", "ARV");
    let cases: Vec<(&str, FrameContent, f32, Option<FrameControl>, bool)> = vec![
        (
            "live-country-views_wide",
            FrameContent {
                title: "Factories".into(),
                icon: Some(Icon::Factory.art()),
                icon_ink: None,
                summary: None,
                country: Some(CountryChip { label: "Arvenia".into(), art: Some(flag.clone()), count: None, shown: None, pinned: false }),
                views: Some(ViewSwitch { icon: widget_core::Icon::ChartBars, label: "Factories view".into(), choices: vec!["Lines".into(), "Mix".into(), "Race".into()], ids: Vec::new(), current: 0 }),
                time: Some(TimeChip::Live { playing: false }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            512.0,
            None,
            false,
        ),
        (
            "live-country-views_narrow",
            FrameContent {
                title: "Factories".into(),
                icon: Some(Icon::Factory.art()),
                icon_ink: None,
                summary: None,
                country: Some(CountryChip { label: "Arvenia".into(), art: Some(flag.clone()), count: None, shown: None, pinned: false }),
                views: Some(ViewSwitch { icon: widget_core::Icon::ChartBars, label: "Factories view".into(), choices: vec!["Lines".into(), "Mix".into(), "Race".into()], ids: Vec::new(), current: 0 }),
                time: Some(TimeChip::Live { playing: false }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            550.0,
            None,
            false,
        ),
        (
            "pinned-all-summary_wide",
            FrameContent {
                title: "Scoreboard".into(),
                icon: Some(Icon::Table.art()),
                icon_ink: None,
                summary: Some("12 countries".into()),
                country: Some(CountryChip { label: "All Countries".into(), art: Some(Icon::Globe.art()), count: None, shown: None, pinned: false }),
                views: None,
                time: Some(TimeChip::Pinned { hour: Some(sep_1939) }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            512.0,
            None,
            false,
        ),
        (
            "pinned-all-summary_narrow",
            FrameContent {
                title: "Scoreboard".into(),
                icon: Some(Icon::Table.art()),
                icon_ink: None,
                summary: Some("12 countries".into()),
                country: Some(CountryChip { label: "All Countries".into(), art: Some(Icon::Globe.art()), count: None, shown: None, pinned: false }),
                views: None,
                time: Some(TimeChip::Pinned { hour: Some(sep_1939) }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            550.0,
            None,
            false,
        ),
        (
            "range-viewmenu_wide",
            FrameContent {
                title: "Political Power Spending".into(),
                icon: Some(Icon::Sunburst.art()),
                icon_ink: None,
                summary: None,
                country: None,
                views: Some(ViewSwitch {
                    icon: widget_core::Icon::ChartBars,
                    label: "Political power spending view".into(),
                    choices: vec!["Ring".into(), "Parts".into(), "Mosaic".into(), "Months".into()],
                    ids: Vec::new(),
                    current: 0,
                }),
                time: Some(TimeChip::Range { span: Some((mar_1939, sep_1939)) }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            339.0,
            None,
            false,
        ),
        (
            "range-viewmenu_narrow",
            FrameContent {
                title: "Political Power Spending".into(),
                icon: Some(Icon::Sunburst.art()),
                icon_ink: None,
                summary: None,
                country: None,
                views: Some(ViewSwitch {
                    icon: widget_core::Icon::ChartBars,
                    label: "Political power spending view".into(),
                    choices: vec!["Ring".into(), "Parts".into(), "Mosaic".into(), "Months".into()],
                    ids: Vec::new(),
                    current: 0,
                }),
                time: Some(TimeChip::Range { span: Some((mar_1939, sep_1939)) }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            272.0,
            None,
            false,
        ),
        (
            "plain-loading_wide",
            FrameContent {
                title: "Faction Pooled Strength".into(),
                icon: Some(Icon::ChartBars.art()),
                icon_ink: None,
                summary: None,
                country: None,
                views: None,
                time: None,
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            340.0,
            None,
            false,
        ),
        (
            "plain-loading_narrow",
            FrameContent {
                title: "Faction Pooled Strength".into(),
                icon: Some(Icon::ChartBars.art()),
                icon_ink: None,
                summary: None,
                country: None,
                views: None,
                time: None,
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            272.0,
            None,
            false,
        ),
        (
            "live-multi-refused_wide",
            FrameContent {
                title: "Air Superiority".into(),
                icon: Some(Icon::Plane.art()),
                icon_ink: None,
                summary: None,
                country: Some(CountryChip { label: "Arvenia +2".into(), art: Some(flag.clone()), count: None, shown: None, pinned: false }),
                views: None,
                time: Some(TimeChip::Live { playing: false }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            339.0,
            None,
            false,
        ),
        (
            "live-multi-refused_narrow",
            FrameContent {
                title: "Air Superiority".into(),
                icon: Some(Icon::Plane.art()),
                icon_ink: None,
                summary: None,
                country: Some(CountryChip { label: "Arvenia +2".into(), art: Some(flag.clone()), count: None, shown: None, pinned: false }),
                views: None,
                time: Some(TimeChip::Live { playing: false }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            550.0,
            None,
            false,
        ),
        (
            "hover-menu_wide",
            FrameContent {
                title: "Factories".into(),
                icon: Some(Icon::Factory.art()),
                icon_ink: None,
                summary: None,
                country: Some(CountryChip { label: "Arvenia".into(), art: Some(flag.clone()), count: None, shown: None, pinned: false }),
                views: Some(ViewSwitch { icon: widget_core::Icon::ChartBars, label: "Factories view".into(), choices: vec!["Lines".into(), "Mix".into(), "Race".into()], ids: Vec::new(), current: 0 }),
                time: Some(TimeChip::Live { playing: false }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            512.0,
            Some(FrameControl::Menu),
            true,
        ),
        (
            "hover-time_wide",
            FrameContent {
                title: "Factories".into(),
                icon: Some(Icon::Factory.art()),
                icon_ink: None,
                summary: None,
                country: Some(CountryChip { label: "Arvenia".into(), art: Some(flag.clone()), count: None, shown: None, pinned: false }),
                views: Some(ViewSwitch { icon: widget_core::Icon::ChartBars, label: "Factories view".into(), choices: vec!["Lines".into(), "Mix".into(), "Race".into()], ids: Vec::new(), current: 0 }),
                time: Some(TimeChip::Live { playing: false }),
                editing: false,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            512.0,
            Some(FrameControl::Time),
            true,
        ),
        (
            "edit-grip_wide",
            FrameContent {
                title: "Factories".into(),
                icon: Some(Icon::Factory.art()),
                icon_ink: None,
                summary: None,
                country: Some(CountryChip { label: "Arvenia".into(), art: Some(flag), count: None, shown: None, pinned: false }),
                views: Some(ViewSwitch { icon: widget_core::Icon::ChartBars, label: "Factories view".into(), choices: vec!["Lines".into(), "Mix".into(), "Race".into()], ids: Vec::new(), current: 0 }),
                time: Some(TimeChip::Live { playing: false }),
                editing: true,
                measure: None,
                busy: false,
                window: None,
                back: None,
                exported: None,
                expand: None,
                expand_key: None,
                expand_note: None,
                short: None,
                counted: None,
                campaign: None,
                pane: false,
            },
            512.0,
            None,
            false,
        ),
    ];
    let mut off = Offscreen::new(&gpu, (512, 120), RendererOptions::default(), text.clone());
    off.renderer.set_art(&gpu.queue, ArtId(0), "flag:tri", 40, 26, &tricolour()).expect("flag uploads");
    for (mode, theme) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for (scale, tag) in [(1.0f32, ""), (2.0f32, "@2x")] {
            let s = Scale::new(scale).expect("scale");
            let tokens = Tokens::resolve(Theme::built_in(mode), s);
            let styles = FamilyStyles::at(s);
            look(&tokens).dress(&mut off.renderer);
            for (name, content, width, hover, lit) in &cases {
                let shot = render_header(&mut off, &gpu, &text, content, *width, *hover, *lit, mode, scale, &tokens, &styles);
                assert!(shot.width > 0 && shot.height > 0);
                if let Some(dir) = &out_dir {
                    let path = dir.join(format!("widget-header_{name}_{theme}{tag}.png"));
                    shot.write_png(&path).expect("write header capture");
                }
            }
        }
    }
}
