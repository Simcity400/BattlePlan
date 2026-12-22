use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use app_capture::capture::{
    BudgetLedger, CapturedShot, CompletionHold, EXPORT_MEMORY_BUDGET_BYTES, ExportPhase, FrameKey, FrameKeyKind, Work, GpuResourceKind,
    PollMode, ReadbackPoll, ReadbackSlot, ReadbackState, RenderTarget, RGBA8_4K_TIGHT_BYTES, STILL_4K_BASE_GPU_BYTES,
    UHD_4K_SIZE,
};
use app_shell::chrome::{Chrome, Shown};
use app_shell::headless::Offscreen;
use app_shell::headless::draw::{
    CaptureError, DrawLayout, DrawPasses, DrawTarget, Drawn, Layer as Draw, PixelClip, PreparedPass,
    draw_and_submit_readback, BACKDROP_FIRST, CHROME_LAST,
};
use app_state::app::{App, Start};
use app_state::layout::GridMetrics;
use app_state::notice::Restored;
use app_state::settings::{Folders, PathSyntax, Settings};
use scene_marks::{
    Area, AreaPaint, ArtId, Build, Color, Corners, Fades, Glass, GlassSource, GradientStyle, Hatch, Key, Paint, Point,
    RampId, Rect, RectStyle, Scene, SceneBuilder, Shadow, SlotId, TextMeasure, Transform, Tween,
};
use scene_render::{BackdropSpec, GlassTier, Layer, Placement, Renderer, RendererOptions, Target};
use scene_style::{ColourRole, GlassSurface, Mode, RampKind, Scale, Theme, Tokens, TypeRole};
use scene_text::TextSystem;

fn offscreen_gpu() -> app_shell::shell::Gpu {
    let instance = viewer::embed::instance();
    app_shell::shell::Gpu::new(&instance, None, None).expect("offscreen graphics device")
}

fn synthetic_flag() -> Vec<u8> {
    (0..26 * 40)
        .flat_map(|i| {
            if (i % 40) < 13 {
                [36, 98, 196, 255]
            } else if (i % 40) < 27 {
                [244, 244, 244, 255]
            } else {
                [204, 48, 56, 255]
            }
        })
        .collect()
}

fn composed_page_build(t: &Tokens, text: &TextSystem, size: [u32; 2]) -> Build {
    let ink = |role: ColourRole| -> Color { t.colour(role).into() };
    let g = t.glass(GlassTier::Full, GlassSurface::Panel);
    let flat = t.glass(GlassTier::Flat, GlassSurface::Panel);
    let mut b = SceneBuilder::new();
    let w = size[0] as f32;
    let h = size[1] as f32;
    let panel = Rect::new(48.0, 48.0, w - 48.0, h - 48.0);
    for (i, s) in g.shadow.iter().enumerate() {
        b.shadow(
            Key::of(("shadow", i)),
            panel,
            g.radius,
            &Shadow { dx: s.x, dy: s.y, blur: s.blur, spread: s.spread, color: s.colour.into() },
        );
    }
    b.glass(
        Key::of("panel"),
        panel,
        g.radius,
        &Glass {
            tint: g.tint.into(),
            flat_tint: flat.tint.into(),
            highlight: g.highlight.into(),
            edge: g.edge.into(),
            edge_width: g.edge_width,
            blur: 16.0,
            source: GlassSource::Backdrop,
        },
    );
    let title = text.shape("Solvana Reserve 4,820", &t.type_scale.get(TypeRole::Title), None);
    b.text(Key::of("title"), Point::new(120.0, 140.0), &title, ink(ColourRole::TextPrimary));
    for i in 0..5u32 {
        let c: Color = t.series.slot(i as usize).expect("series slot").into();
        let y = 220.0 + i as f32 * 96.0;
        b.rect(
            Key::of(("bar", i)),
            Tween::new(
                Rect::new(120.0, y, 420.0, y + 56.0),
                Rect::new(120.0, y, 420.0 + (i + 1) as f32 * 260.0, y + 56.0),
            ),
            &RectStyle::fill(c).radius(8.0).corners(Corners::ROUND_RIGHT),
        );
    }
    let row = b.slot(Key::of("row"), Transform::translate(0.0, 12.0));
    b.set_slot(row);
    b.gradient(
        Key::of("grad"),
        Rect::new(1920.0, 220.0, 3400.0, 340.0),
        &GradientStyle::new(ink(ColourRole::Accent), ink(ColourRole::Positive), true).radius(12.0),
    );
    b.set_slot(SlotId::NONE);
    for i in 0..6u32 {
        let x = 1920.0 + i as f32 * 220.0;
        b.rect(
            Key::of(("heat", i)),
            Rect::new(x, 420.0, x + 180.0, 560.0),
            &RectStyle::paint(Paint::Ramp {
                ramp: RampId(0),
                t: Tween::new(i as f32 / 5.0, 1.0 - i as f32 / 5.0),
                alpha: 1.0,
            })
            .radius(8.0),
        );
    }
    b.hatch(
        Key::of("missing"),
        Rect::new(1920.0, 620.0, 3400.0, 760.0),
        &Hatch {
            pitch: 14.0,
            width: 3.0,
            radius: 8.0,
            line: ink(ColourRole::MissingHatch),
            ground: ink(ColourRole::MissingFill),
        },
    );
    let ring: Color = t.series.slot(2).expect("series slot").into();
    b.sector(Key::of("sector"), Point::new(460.0, 1240.0), (110.0, 210.0), Tween::new((-1.5, 1.0), (-1.5, 2.5)), 4.0, ring);
    let line: Color = t.series.slot(0).expect("series slot").into();
    b.area(
        Key::of("area"),
        Area { x0: 900.0, x1: 1680.0, top0: 1440.0, top1: 1080.0, bottom: 1580.0 },
        &AreaPaint::Gradient { top: line.with_alpha(0.4), bottom: line.with_alpha(0.0), y_top: 1080.0, y_bottom: 1580.0 },
    );
    b.line(Key::of("line"), (Point::new(900.0, 1440.0), Point::new(1680.0, 1080.0)), 4.0, line);
    b.art(Key::of("flag"), Rect::new(1920.0, 920.0, 2320.0, 1180.0), ArtId(0), 6.0, Color::hex(0xffffff));
    b.finish()
}

fn overlay_build(t: &Tokens) -> Build {
    let o = t.glass(GlassTier::Full, GlassSurface::Overlay);
    let f = t.glass(GlassTier::Flat, GlassSurface::Overlay);
    let mut b = SceneBuilder::new();
    b.glass(
        Key::of("overlay"),
        Rect::new(0.0, 0.0, 640.0, 360.0),
        o.radius,
        &Glass {
            tint: o.tint.into(),
            flat_tint: f.tint.into(),
            highlight: o.highlight.into(),
            edge: o.edge.into(),
            edge_width: o.edge_width,
            blur: 4.0,
            source: GlassSource::Live,
        },
    );
    b.finish()
}

fn build_scene_renderer(gpu: &app_shell::shell::Gpu, text: &Arc<TextSystem>, tokens: &Tokens, size: [u32; 2]) -> Renderer {
    let mut renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(text)).expect("scene renderer");
    renderer.set_backdrop(BackdropSpec::ambient(&tokens.backdrop(), tokens.glass_saturation));
    renderer.set_tier(GlassTier::Full);
    renderer.set_text_gamma(scene_render::TEXT_GAMMA[0], scene_render::TEXT_GAMMA[1]);
    renderer.set_ramp(RampId(0), tokens.ramp(RampKind::Sequential));
    renderer.set_art(gpu.queue(), ArtId(0), "solvana", 40, 26, &synthetic_flag()).expect("art uploads");

    let page_id = renderer
        .add_widget(Placement { rect: Rect::new(0.0, 0.0, size[0] as f32, size[1] as f32), layer: Layer::Page })
        .expect("page widget");
    let mut page_scene = Scene::new();
    page_scene.reconcile(composed_page_build(tokens, text, size), Fades::NONE);
    page_scene.set_fraction(0.5);
    renderer.apply(page_id, &page_scene.patch()).expect("page patch");

    let overlay_id = renderer
        .add_widget(Placement { rect: Rect::new(260.0, 260.0, 900.0, 620.0), layer: Layer::Overlay })
        .expect("overlay widget");
    let mut overlay_scene = Scene::new();
    overlay_scene.reconcile(overlay_build(tokens), Fades::NONE);
    renderer.apply(overlay_id, &overlay_scene.patch()).expect("overlay patch");
    renderer
}

fn build_chrome(gpu: &app_shell::shell::Gpu, text: &TextSystem, size: [u32; 2], pixels_per_point: f32) -> Chrome {
    let settings = Settings::default();
    let theme = app_shell::style::theme(&settings, Mode::Dark).expect("dark theme");
    let styled = app_shell::style::styled(&theme, pixels_per_point).expect("styled");
    let mut chrome = Chrome::new(gpu.device(), gpu.format, &styled.logical, &styled.logical_styles, false);
    let (app, _) = App::new(Start {
        catalogue: app_shell::catalogue::build(),
        pages: Restored::Missing,
        settings: Restored::Missing,
        notes: Restored::Missing,
        simulator: Restored::Missing,
        updates_off: None,
        content_ready: true,
        launch: None,
        session: Folders::default(),
        set_aside: Folders::default(),
        paths: if cfg!(windows) { PathSyntax::Windows } else { PathSyntax::Unix },
        grid: GridMetrics { row: styled.logical.grid.row, gap: styled.logical.grid.gap, least: styled.logical.grid.least },
    });
    let unavailable = BTreeMap::new();
    let draft_refused = app_shell::settings_page::DraftRefused::default();
    let game = app_shell::map_settings::GameSettings::default();
    let mods = app_shell::map_mods::Mods::default();
    let shown = Shown {
        open_failure: app_shell::io::open_failure,
        app: &app,
        map: None,
        map_refused: None,
        map_loading: None,
        page_note: None,
        map_pane_cut: None,
        upgrades: BTreeMap::new(),
        map_tile: None,
        grid_height: 0.0,
        grid_inset: 0.0,
        semantics: &[],
        spots: &[],
        tooltips: &[],
        row_choices: None,
        widget_country_name: &|_, _| None,
        cells: None,
        unavailable: &unavailable,
        drilled_previews: Default::default(),
        map_still: None,
        header: None,
        diagnostics: None,
        draft_refused: &draft_refused,
        detail: None,
        icon_menu: None,
        fonts: None,
        uses: &[],
        inspected: None,
        pointer: None,
        announcement: None,
        map_access: None,
        map_ring: None,
        details: &[],
        aircraft: None,
        recording: None,
        export: app_shell::export::dialog::Shown::default(),
        map_inputs: app_shell::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() },
        encoders: None,
        version: "0.1.0",
        text,
        brand: None,
        maximised: false,
        full_screen: false,
        agent: None,
        stage: &app_base::ui_types::Stage::Setting,
    };
    let _ = chrome.run(&shown, Vec::new(), size, pixels_per_point, 1.0, 0.0, true);
    chrome
}

fn poll_shot_until_ready(slot: &mut ReadbackSlot, device: &wgpu::Device) -> CapturedShot {
    for _ in 0..12 {
        match slot.poll_shot(device, PollMode::Finite(Duration::from_secs(10))).expect("poll shot") {
            ReadbackPoll::Ready(shot) => return shot,
            ReadbackPoll::Pending { .. } => continue,
            other => panic!("expected Ready or Pending shot, got {other:?}"),
        }
    }
    panic!("readback did not complete within 12 finite polls");
}

fn poll_until_held(slot: &mut ReadbackSlot, device: &wgpu::Device, hold: &CompletionHold) -> ReadbackPoll<CapturedShot> {
    let mut last = ReadbackPoll::Idle;
    for _ in 0..12 {
        last = slot.poll_shot(device, PollMode::Finite(Duration::from_secs(10))).expect("poll while held");
        if hold.held_count() > 0 {
            return last;
        }
    }
    panic!("held mapping callback did not arrive within 12 finite polls; last={last:?}");
}

#[test]
fn composed_4k_target_matches_screen_graph_with_zero_differing_pixels_and_records_4k_charges() {
    app_shell::install();
    let gpu = offscreen_gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::new(2.0).expect("scale 2"));
    let adapter_info = gpu.map.adapter.get_info();
    let adapter_name = format!("{} ({:?})", adapter_info.name, adapter_info.backend);

    let mut census = platform::meter::ChildCensus::new();
    let mut ledger = BudgetLedger::new("synthetic-composed-4k", adapter_name, UHD_4K_SIZE, EXPORT_MEMORY_BUDGET_BYTES, 64_000_000);
    let _ = ledger.record_sample(ExportPhase::Probe, "before-4k-alloc", &mut census, Some(gpu.device()), 0);

    let mut export_renderer = build_scene_renderer(&gpu, &text, &tokens, UHD_4K_SIZE);
    let mut export_chrome = build_chrome(&gpu, &text, UHD_4K_SIZE, 2.0);
    let export_target = RenderTarget::new(gpu.device(), UHD_4K_SIZE, gpu.format, wgpu::TextureUsages::empty()).expect("4K target");
    let wakes = Arc::new(AtomicU64::new(0));
    let wake_hits = Arc::clone(&wakes);
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        wake_hits.fetch_add(1, Ordering::SeqCst);
    });
    let mut slot = ReadbackSlot::for_rgba8(gpu.device(), UHD_4K_SIZE, wake).expect("4K readback slot");

    let frame = FrameKey::new(Work { job: 42, generation: 1 }, 0, FrameKeyKind::Recorded, Some(10), 0.5);
    let layout = DrawLayout::screen(UHD_4K_SIZE, 2.0).expect("4K layout");
    let (receipt, token) = draw_and_submit_readback(
        gpu.device(),
        gpu.queue(),
        &DrawTarget { texture: export_target.texture(), layout, frame },
        DrawPasses {
            canvas_clear: Some(tokens.colour(ColourRole::SurfaceCanvas)),
            renderers: vec![&mut export_renderer],
            layers: vec![Draw::Scene { renderer: 0, backdrop: true, only: None, clip: None }, Draw::Chrome(&mut export_chrome)],
        },
        &mut slot,
    )
    .expect("draw and submit 4K");
    assert_eq!(receipt.frame, frame);
    assert_eq!(receipt.size, UHD_4K_SIZE);

    let captured = poll_shot_until_ready(&mut slot, gpu.device());
    assert_eq!(captured.token, token);
    assert_eq!(captured.frame, frame);
    assert_eq!(slot.accepted_count(), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);

    let scene_mem = export_renderer.memory();
    ledger.gpu.sync_render_target("export-4k-target", Some(&export_target));
    ledger.gpu.sync_readback_slot("export-4k-staging", &slot);
    ledger.gpu.record_scene_renderer("export-4k-scene", &scene_mem.gpu);
    let render_sample = ledger.record_sample(
        ExportPhase::RenderEncode,
        "after-4k-draw-and-readback",
        &mut census,
        Some(gpu.device()),
        captured.shot.rgba.len() as u64,
    );
    assert_eq!(export_target.gpu_bytes(), RGBA8_4K_TIGHT_BYTES);
    assert_eq!(slot.charged_bytes(), RGBA8_4K_TIGHT_BYTES);
    assert!(render_sample.gpu_tracked_bytes >= STILL_4K_BASE_GPU_BYTES);
    assert_eq!(render_sample.host_staging_bytes, RGBA8_4K_TIGHT_BYTES);
    assert!(render_sample.gpu_by_kind.get(&GpuResourceKind::Blur).copied().unwrap_or(0) > 0);
    assert!(render_sample.gpu_by_kind.get(&GpuResourceKind::Atlas).copied().unwrap_or(0) > 0);

    assert!(slot.retire());
    ledger.gpu.sync_readback_slot("export-4k-staging", &slot);
    drop(export_target);
    ledger.gpu.sync_render_target("export-4k-target", None);
    let _ = ledger.record_sample(ExportPhase::Finalise, "after-4k-retire", &mut census, Some(gpu.device()), 0);
    let report = ledger.report();
    println!("4K_CAPTURE_REPORT:\n{}", report.format_summary());
    println!("4K_SCENE_GPU_MEMORY: {:?} tracked_total={}", scene_mem.gpu, scene_mem.gpu.tracked_total());
    println!("4K_SCENE_CPU_MEMORY: {:?} tracked_total={}", scene_mem.cpu, scene_mem.cpu.tracked_total());

    let mut screen_chrome = build_chrome(&gpu, &text, UHD_4K_SIZE, 2.0);
    let screen_target = Offscreen::new(&gpu, UHD_4K_SIZE);
    {
        let view = screen_target.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("screen graph") });
        export_renderer.prepare(gpu.device(), gpu.queue());
        let buffers = screen_chrome.prepare(gpu.device(), gpu.queue(), &mut encoder);
        export_renderer.render(
            gpu.device(),
            gpu.queue(),
            &mut encoder,
            &Target {
                view: &view,
                texture: Some(&screen_target.texture),
                size: (UHD_4K_SIZE[0], UHD_4K_SIZE[1]),
                backdrop: true,
            },
        );
        screen_chrome.render(&mut encoder, &view);
        gpu.queue().submit(buffers.into_iter().chain([encoder.finish()]));
    }
    let screen_shot = screen_target.shot(&gpu).expect("screen shot");

    let diff = captured.shot.compare(&screen_shot, 0).expect("same 4K dimensions");
    assert_eq!(diff.max, 0, "composed 4K target differed from screen graph: {diff:?}");
    assert_eq!(diff.over, 0,"composed 4K target had differing pixels: {diff:?}");
    assert_eq!(captured.shot.rgba.len(), RGBA8_4K_TIGHT_BYTES as usize);
    assert!(captured.shot == screen_shot);
}

#[test]
fn held_mapping_cancelled_on_4k_target_accepts_zero_frames_and_releases_charge_on_retirement() {
    app_shell::install();
    let gpu = offscreen_gpu();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let target = RenderTarget::new(gpu.device(), UHD_4K_SIZE, gpu.format, wgpu::TextureUsages::empty()).expect("4K target");
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let mut slot = ReadbackSlot::for_rgba8(gpu.device(), UHD_4K_SIZE, wake).expect("4K slot");
    let hold = slot.hold_completions();

    let mut ledger = BudgetLedger::new("cancel-4k", "adapter", UHD_4K_SIZE, EXPORT_MEMORY_BUDGET_BYTES, 0);
    ledger.gpu.sync_render_target("target", Some(&target));
    ledger.gpu.sync_readback_slot("staging", &slot);
    assert_eq!(ledger.gpu.by_kind().get(&GpuResourceKind::ReadbackStaging), Some(&RGBA8_4K_TIGHT_BYTES));

    let frame = FrameKey::new(Work { job: 99, generation: 2 }, 7, FrameKeyKind::Recorded, Some(15), 0.25);
    let layout = DrawLayout::screen(UHD_4K_SIZE, 1.0).expect("layout");
    let (_, token) = draw_and_submit_readback(
        gpu.device(),
        gpu.queue(),
        &DrawTarget { texture: target.texture(), layout, frame },
        DrawPasses {
            canvas_clear: Some(tokens.colour(ColourRole::SurfaceCanvas)),
            ..DrawPasses::default()
        },
        &mut slot,
    )
    .expect("submit 4K");

    assert_eq!(
        poll_until_held(&mut slot, gpu.device(), &hold),
        ReadbackPoll::Pending { token, frame }
    );
    assert_eq!(hold.held_count(), 1);
    assert_eq!(slot.accepted_count(), 0);

    assert_eq!(slot.cancel(), Some(token));
    assert_eq!(slot.state(), ReadbackState::Cancelling { token, frame });
    assert_eq!(slot.charged_bytes(), RGBA8_4K_TIGHT_BYTES);
    ledger.gpu.sync_readback_slot("staging", &slot);
    assert_eq!(ledger.gpu.by_kind().get(&GpuResourceKind::ReadbackStaging), Some(&RGBA8_4K_TIGHT_BYTES));

    assert_eq!(
        slot.poll_shot(gpu.device(), PollMode::NonBlocking).expect("poll cancelling"),
        ReadbackPoll::Cancelling { token, frame }
    );
    assert_eq!(slot.accepted_count(), 0);

    assert_eq!(hold.release_all(), 1);
    assert_eq!(
        slot.poll_shot(gpu.device(), PollMode::NonBlocking).expect("poll cancelled"),
        ReadbackPoll::Cancelled { token, frame }
    );
    assert_eq!(slot.accepted_count(), 0);
    assert_eq!(slot.cancelled_count(), 1);
    assert_eq!(slot.state(), ReadbackState::Retired);
    assert_eq!(slot.charged_bytes(), 0);
    ledger.gpu.sync_readback_slot("staging", &slot);
    assert_eq!(ledger.gpu.by_kind().get(&GpuResourceKind::ReadbackStaging), None);
}

struct SolidTilePass {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    prepared_count: usize,
    rendered_clips: Vec<Option<PixelClip>>,
}

impl SolidTilePass {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, rgba: [f32; 4]) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("solid tile test shader"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
                @group(0) @binding(0) var<uniform> colour: vec4<f32>;

                @vertex
                fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
                    var pos = array<vec2<f32>, 3>(
                        vec2<f32>(-1.0, -1.0),
                        vec2<f32>(3.0, -1.0),
                        vec2<f32>(-1.0, 3.0),
                    );
                    return vec4<f32>(pos[index], 0.0, 1.0);
                }

                @fragment
                fn fs() -> @location(0) vec4<f32> {
                    return colour;
                }
                "#
                .into(),
            ),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("solid tile layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bytes: [u8; 16] = [
            rgba[0].to_le_bytes(),
            rgba[1].to_le_bytes(),
            rgba[2].to_le_bytes(),
            rgba[3].to_le_bytes(),
        ]
        .concat()
        .try_into()
        .expect("16 bytes");
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("solid tile uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        uniform.slice(..).get_mapped_range_mut().expect("mapped uniform").copy_from_slice(&bytes);
        uniform.unmap();
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("solid tile bind group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("solid tile pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("solid tile pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, uniform, bind_group, prepared_count: 0, rendered_clips: Vec::new() }
    }
}

impl PreparedPass for SolidTilePass {
    fn prepare(
        &mut self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        _encoder: &mut wgpu::CommandEncoder,
        _target_size: [u32; 2],
        _layout: &DrawLayout,
    ) -> Vec<wgpu::CommandBuffer> {
        let _ = &self.uniform;
        self.prepared_count += 1;
        Vec::new()
    }

    fn render(
        &mut self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        _target_size: [u32; 2],
        clip: Option<PixelClip>,
    ) {
        self.rendered_clips.push(clip);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("solid tile pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(clip) = clip {
            pass.set_scissor_rect(clip.x, clip.y, clip.width, clip.height);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn pixel_rgb(shot: &app_capture::Shot, x: u32, y: u32) -> [u8; 3] {
    let idx = ((y * shot.width + x) * 4) as usize;
    [shot.rgba[idx], shot.rgba[idx + 1], shot.rgba[idx + 2]]
}

#[test]
fn clipped_map_tile_passes_draw_in_z_order_inside_their_clips_before_covering_marks_and_skip_offscreen_tiles() {
    app_shell::install();
    let gpu = offscreen_gpu();
    let size = [256, 256];
    let target = RenderTarget::new(gpu.device(), size, gpu.format, wgpu::TextureUsages::empty()).expect("target");
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let mut slot = ReadbackSlot::for_rgba8(gpu.device(), size, wake).expect("slot");

    let mut tile_red = SolidTilePass::new(gpu.device(), gpu.format, [1.0, 0.0, 0.0, 1.0]);
    let mut tile_green = SolidTilePass::new(gpu.device(), gpu.format, [0.0, 1.0, 0.0, 1.0]);
    let mut tile_offscreen = SolidTilePass::new(gpu.device(), gpu.format, [0.0, 0.0, 1.0, 1.0]);

    let text = Arc::new(TextSystem::bundled_only());
    let mut covering = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), text).expect("covering renderer");
    let widget = covering
        .add_widget(Placement { rect: Rect::new(0.0, 0.0, 256.0, 256.0), layer: Layer::Page })
        .expect("widget");
    let mut cover_build = SceneBuilder::new();
    cover_build.rect(Key::of("cover"), Rect::new(80.0, 80.0, 128.0, 128.0), &RectStyle::fill(Color::hex(0xffff00)));
    let mut cover_scene = Scene::new();
    cover_scene.reconcile(cover_build.finish(), Fades::NONE);
    covering.apply(widget, &cover_scene.patch()).expect("cover patch");

    let canvas = scene_style::Colour { srgb: scene_style::Srgb8 { r: 20, g: 30, b: 40 }, alpha: 1.0 };
    let layout = DrawLayout::screen(size, 1.0).expect("layout");
    let frame = FrameKey::new(Work { job: 11, generation: 1 }, 2, FrameKeyKind::Recorded, Some(12), 0.0);

    let (receipt, _) = draw_and_submit_readback(
        gpu.device(),
        gpu.queue(),
        &DrawTarget { texture: target.texture(), layout, frame },
        DrawPasses {
            canvas_clear: Some(canvas),
            renderers: vec![&mut covering],
            layers: vec![
                Draw::Map { clip: Some(PixelClip { x: 16, y: 16, width: 96, height: 96 }), pass: &mut tile_red },
                Draw::Map { clip: Some(PixelClip { x: 64, y: 64, width: 96, height: 96 }), pass: &mut tile_green },
                Draw::Map { clip: Some(PixelClip { x: 500, y: 500, width: 64, height: 64 }), pass: &mut tile_offscreen },
                Draw::Scene { renderer: 0, backdrop: false, only: None, clip: None },
            ],
        },
        &mut slot,
    )
    .expect("draw clipped tiles");

    assert_eq!(receipt.map_passes_drawn, 2);
    assert_eq!(receipt.map_passes_clipped_out, 1);
    assert_eq!(tile_red.prepared_count, 1);
    assert_eq!(tile_green.prepared_count, 1);
    assert_eq!(tile_offscreen.prepared_count, 0);
    assert!(tile_offscreen.rendered_clips.is_empty());

    let shot = poll_shot_until_ready(&mut slot, gpu.device()).shot;
    assert_eq!(pixel_rgb(&shot, 8, 8), [20, 30, 40]);
    assert_eq!(pixel_rgb(&shot, 32, 32), [255, 0, 0]);
    assert_eq!(pixel_rgb(&shot, 140, 140), [0, 255, 0]);
    assert_eq!(pixel_rgb(&shot, 70, 70), [0, 255, 0]);
    assert_eq!(pixel_rgb(&shot, 100, 100), [255, 255, 0]);
}

#[test]
fn an_export_page_renderer_draws_heat_cells_on_either_colour_ramp() {
    app_shell::install();
    let gpu = offscreen_gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let tokens = Tokens::resolve(Theme::built_in(Mode::Light), Scale::new(1.0).expect("a unit scale"));
    let mut renderer = app_shell::export::page_renderer(&app_shell::export::Device::of(&gpu), &text, &tokens, (&Default::default(), 1.0)).expect("an export page renderer");
    let id = renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, 64.0, 32.0), layer: Layer::Page }).expect("a widget");
    let mut b = SceneBuilder::new();
    for (at, kind) in [RampKind::Sequential, RampKind::Diverging].into_iter().enumerate() {
        let x = at as f32 * 32.0;
        b.rect(Key::of(("heat", at)), Rect::new(x, 0.0, x + 30.0, 30.0), &RectStyle::paint(Paint::Ramp { ramp: widget_core::paint::ramp_id(kind), t: Tween::new(0.5, 0.5), alpha: 1.0 }));
    }
    let mut scene = Scene::new();
    scene.reconcile(b.finish(), Fades::NONE);
    renderer.apply(id, &scene.patch()).expect("both colour ramps are loaded, so heat cells draw in an export");
}

#[test]
fn draw_layout_validates_letterbox_viewport_and_pixel_clip_projection() {
    app_shell::install();
    let lb = DrawLayout::letterboxed([3840, 2160], [1080.0, 1080.0]).expect("square in 4K");
    assert_eq!(lb.pixels_per_point, 2.0);
    assert_eq!(lb.content_rect, Rect::new(840.0, 0.0, 3000.0, 2160.0));
    assert_eq!(
        lb.to_pixel_clip(Rect::new(100.0, 50.0, 200.0, 150.0)),
        Some(PixelClip { x: 1040, y: 100, width: 200, height: 200 })
    );

    let vp = DrawLayout::viewport([1920, 1080], 2.0, [0.0, 100.0]).expect("scrolled viewport");
    assert_eq!(
        vp.to_pixel_clip(Rect::new(10.0, 50.0, 110.0, 150.0)),
        Some(PixelClip { x: 20, y: 0, width: 200, height: 100 })
    );
    assert_eq!(vp.to_pixel_clip(Rect::new(10.0, 0.0, 110.0, 80.0)), None);

    assert_eq!(DrawLayout::screen([0, 1080], 1.0), Err(CaptureError::EmptyDimensions { width: 0, height: 1080 }));
    assert!(matches!(DrawLayout::screen([1920, 1080], 0.0), Err(CaptureError::InvalidLayout(_))));
    assert!(matches!(lb.validate([1920, 1080]), Err(CaptureError::InvalidLayout(_))));
}

fn solid_window(renderer: &mut Renderer, rect: Rect, colour: u32) -> scene_render::WidgetId {
    let widget = renderer.add_widget(Placement { rect, layer: Layer::Detached }).expect("window widget");
    let mut build = SceneBuilder::new();
    build.rect(Key::of("window"), Rect::new(0.0, 0.0, rect.width(), rect.height()), &RectStyle::fill(Color::hex(colour)));
    let mut scene = Scene::new();
    scene.reconcile(build.finish(), Fades::NONE);
    renderer.apply(widget, &scene.patch()).expect("window patch");
    widget
}

#[test]
fn windows_and_map_passes_draw_in_list_order_inside_their_clips_and_detached_windows_stay_out_of_the_page_pass() {
    app_shell::install();
    let gpu = offscreen_gpu();
    let size = [256, 256];
    let target = RenderTarget::new(gpu.device(), size, gpu.format, wgpu::TextureUsages::empty()).expect("target");
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let mut slot = ReadbackSlot::for_rgba8(gpu.device(), size, wake).expect("slot");
    let text = Arc::new(TextSystem::bundled_only());
    let mut renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), text).expect("renderer");
    let lower = solid_window(&mut renderer, Rect::new(40.0, 40.0, 140.0, 140.0), 0x0000ff);
    let upper = solid_window(&mut renderer, Rect::new(100.0, 100.0, 200.0, 200.0), 0xffffff);
    let mut map = SolidTilePass::new(gpu.device(), gpu.format, [1.0, 0.0, 0.0, 1.0]);
    let mut inner = SolidTilePass::new(gpu.device(), gpu.format, [0.0, 1.0, 0.0, 1.0]);
    let canvas = scene_style::Colour { srgb: scene_style::Srgb8 { r: 20, g: 30, b: 40 }, alpha: 1.0 };
    let layout = DrawLayout::screen(size, 1.0).expect("layout");
    let central = PixelClip { x: 0, y: 0, width: 256, height: 220 };
    let (receipt, _) = draw_and_submit_readback(
        gpu.device(),
        gpu.queue(),
        &DrawTarget { texture: target.texture(), layout, frame: FrameKey::new(Work { job: 3, generation: 1 }, 0, FrameKeyKind::Recorded, Some(0), 0.0) },
        DrawPasses {
            canvas_clear: Some(canvas),
            renderers: vec![&mut renderer],
            layers: vec![
                Draw::Scene { renderer: 0, backdrop: false, only: None, clip: None },
                Draw::Map { pass: &mut map, clip: Some(central) },
                Draw::Scene { renderer: 0, backdrop: false, only: Some(vec![lower]), clip: Some(PixelClip { x: 40, y: 40, width: 100, height: 100 }) },
                Draw::Map { pass: &mut inner, clip: Some(PixelClip { x: 60, y: 60, width: 20, height: 20 }) },
                Draw::Scene { renderer: 0, backdrop: false, only: Some(vec![upper]), clip: Some(PixelClip { x: 100, y: 100, width: 100, height: 100 }) },
            ],
        },
        &mut slot,
    )
    .expect("draw windows over a map");
    assert_eq!(receipt.drawn.len(), 5);
    assert!(matches!(&receipt.drawn[2], Drawn::Scene { widgets: Some(w), .. } if w == &vec![lower]));
    assert_eq!(receipt.drawn[3], Drawn::Map(PixelClip { x: 60, y: 60, width: 20, height: 20 }));
    let shot = poll_shot_until_ready(&mut slot, gpu.device()).shot;
    assert_eq!(pixel_rgb(&shot, 10, 10), [255, 0, 0], "the map fills its clip and the detached windows are not in the page pass");
    assert_eq!(pixel_rgb(&shot, 10, 240), [20, 30, 40], "nothing outside the map clip");
    assert_eq!(pixel_rgb(&shot, 50, 50), [0, 0, 255], "the lower window covers the map");
    assert_eq!(pixel_rgb(&shot, 70, 70), [0, 255, 0], "the lower window's own map pass draws inside the window only");
    assert_eq!(pixel_rgb(&shot, 120, 120), [255, 255, 255], "the upper window covers the lower window");
    assert_eq!(pixel_rgb(&shot, 190, 190), [255, 255, 255]);
    assert_eq!(pixel_rgb(&shot, 210, 210), [255, 0, 0]);
}

#[test]
fn a_chrome_layer_anywhere_but_last_or_a_late_backdrop_is_refused_by_name() {
    app_shell::install();
    let gpu = offscreen_gpu();
    let target = RenderTarget::new(gpu.device(), [64, 64], gpu.format, wgpu::TextureUsages::empty()).expect("target");
    let text = Arc::new(TextSystem::bundled_only());
    let mut renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("renderer");
    let mut chrome = build_chrome(&gpu, &text, [64, 64], 1.0);
    let layout = DrawLayout::screen([64, 64], 1.0).expect("layout");
    let early = app_shell::headless::draw::draw_frame(
        gpu.device(),
        gpu.queue(),
        &DrawTarget { texture: target.texture(), layout, frame: FrameKey::screen(0) },
        DrawPasses { canvas_clear: None, renderers: vec![&mut renderer], layers: vec![Draw::Chrome(&mut chrome), Draw::Scene { renderer: 0, backdrop: false, only: None, clip: None }] },
    );
    assert!(matches!(early, Err(CaptureError::InvalidLayout(why)) if why == CHROME_LAST), "chrome popovers are drawn last");
    let late = app_shell::headless::draw::draw_frame(
        gpu.device(),
        gpu.queue(),
        &DrawTarget { texture: target.texture(), layout, frame: FrameKey::screen(1) },
        DrawPasses {
            canvas_clear: None,
            renderers: vec![&mut renderer],
            layers: vec![Draw::Scene { renderer: 0, backdrop: false, only: None, clip: None }, Draw::Scene { renderer: 0, backdrop: true, only: None, clip: None }],
        },
    );
    assert!(matches!(late, Err(CaptureError::InvalidLayout(why)) if why == BACKDROP_FIRST));
}

#[test]
fn two_overlapping_detail_windows_over_a_map_pass_draw_the_same_frame_on_screen_and_through_the_headless_capture() {
    app_shell::install();
    use app_state::details::{Area, Details, DetailsEvent, Fit, Opening, Origin, Shown};
    use app_state::Machine;
    let gpu = offscreen_gpu();
    let size = [640, 400];
    let text = Arc::new(TextSystem::bundled_only());
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let mut renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("renderer");
    let shown = Shown { recording: app_state::session::RecordingId("one campaign".into()), revision: "r1".into(), branch: 1 };
    let mut details = Details::default();
    details.step(DetailsEvent::Shown(Some(shown.clone())));
    details.step(DetailsEvent::Viewport(Area::new(0.0, 40.0, 640.0, 360.0)));
    let mut host = app_shell::details::Host::default();
    for (subject, x) in [("A", 60.0), ("B", 180.0)] {
        details.step(DetailsEvent::Open(Opening {
            endpoint: "test:facts".into(),
            subject: subject.into(),
            title: format!("{subject} partners"),
            from: Origin::Map,
            source: Some(Area::new(x, x, 20.0, 20.0)),
            size: (260.0, 200.0),
            fit: Fit::Anchored,
            shown: shown.clone(),
            hour: 12,
            stamp: 1,
            parent: None,
            pauses: false,
            playing: false,
            clock: Default::default(),
        }));
        let rows = vec![widget_core::TipRow::new("Total", widget_core::TipValue::Figure("300".into())), widget_core::TipRow::new("Unknown", widget_core::TipValue::NotRecorded)];
        host.adopt(details.top().unwrap().id, Arc::new(widget_core::Tooltip::new(format!("{subject} partners"), Some(12), rows, Rect::new(0.0, 0.0, 1.0, 1.0))));
    }
    let styles = scene_style::FamilyStyles::at(Scale::ONE);
    let cx = widget_core::Ctx::new(&tokens, &styles, &*text, 1);
    host.sync(&details, Rect::new(0.0, 40.0, 640.0, 400.0), &mut renderer, &cx, 1.0, &Default::default()).expect("windows draw");
    let order = host.order(&details, size);
    assert_eq!(order.len(), 2);
    let central = Some(PixelClip { x: 0, y: 40, width: 640, height: 360 });
    let mut map = SolidTilePass::new(gpu.device(), gpu.format, [1.0, 0.0, 0.0, 1.0]);
    let mut screen_chrome = build_chrome(&gpu, &text, size, 1.0);
    let mut export_chrome = build_chrome(&gpu, &text, size, 1.0);
    let canvas = tokens.colour(ColourRole::SurfaceCanvas);
    let layout = DrawLayout::screen(size, 1.0).expect("layout");

    let screen = Offscreen::new(&gpu, size);
    let receipt = app_shell::headless::draw::draw_frame(
        gpu.device(),
        gpu.queue(),
        &DrawTarget { texture: &screen.texture, layout, frame: FrameKey::screen(1) },
        DrawPasses { canvas_clear: Some(canvas), renderers: vec![&mut renderer], layers: app_shell::details::layers(false, Some((&mut map, central)), order.clone(), Some(&mut screen_chrome)) },
    )
    .expect("screen frame");
    assert_eq!(receipt.drawn.last(), Some(&Drawn::Chrome), "chrome stays the last layer");
    assert!(matches!(receipt.drawn[0], Drawn::Map(_)));
    let on_screen = screen.shot(&gpu).expect("screen shot");

    let target = RenderTarget::new(gpu.device(), size, gpu.format, wgpu::TextureUsages::empty()).expect("target");
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let mut slot = ReadbackSlot::for_rgba8(gpu.device(), size, wake).expect("slot");
    draw_and_submit_readback(
        gpu.device(),
        gpu.queue(),
        &DrawTarget { texture: target.texture(), layout, frame: FrameKey::new(Work { job: 9, generation: 1 }, 0, FrameKeyKind::Recorded, Some(12), 0.0) },
        DrawPasses { canvas_clear: Some(canvas), renderers: vec![&mut renderer], layers: app_shell::details::layers(false, Some((&mut map, central)), order, Some(&mut export_chrome)) },
        &mut slot,
    )
    .expect("headless frame");
    let headless = poll_shot_until_ready(&mut slot, gpu.device()).shot;
    assert!(headless == on_screen, "the headless frame differs from the screen frame: {:?}", headless.compare(&on_screen, 0));
    assert_eq!(pixel_rgb(&headless, 630, 390), [255, 0, 0], "the map shows where no window covers it");
    let b = details.windows()[1].rect;
    assert_ne!(pixel_rgb(&headless, (b.x + 20.0) as u32, (b.y + 60.0) as u32), [255, 0, 0], "the upper window covers the map");
}
