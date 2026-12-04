use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use app_harness::capture::{ReadbackSlot, RenderTarget};
use app_state::map::{Camera, Kept};
use scene_marks::{Fades, Rect, Scene};
use scene_render::{BackdropSpec, GlassTier, Placement, Renderer, RendererOptions, WidgetId};
use scene_style::{ColourRole, FamilyStyles, Scale, Tokens};
use scene_text::TextSystem;
use video_export::readiness::{Missing, Readiness};
use video_export::schedule::frame_plan::{Absence, PlacementKey, PlannedFrame};
use video_export::FrameKey;
use viewer::embed::{self, Shot};
use widget_core::body::{Body, Span, Subject};

use super::{Control, Device, Run, Stage, Stopped, Watch, NOT_NATIVE, OTHER_FRAME, POLL, UNSETTLED};
use crate::headless::draw::{draw_and_submit_readback, draw_frame, DrawLayout, DrawPasses, DrawTarget, Layer};
use crate::map::{Folders, Host, MapView};

pub const MAP: PlacementKey = PlacementKey(0);

#[derive(Default)]
struct Woken {
    woken: Mutex<bool>,
    wake: Condvar,
}

impl Woken {
    fn wake(&self) {
        *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.wake.notify_all();
    }

    fn wait(&self) {
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut woken, _) = self.wake.wait_timeout_while(woken, POLL, |woken| !*woken).unwrap_or_else(PoisonError::into_inner);
        *woken = false;
    }
}

#[derive(Clone, Copy)]
enum Shown {
    Map,
    Card,
}

pub(super) struct Map {
    map: MapView,
    woken: Arc<Woken>,
    view: embed::View,
    card: Renderer,
    widget: WidgetId,
    scene: Scene,
    tokens: Tokens,
    styles: FamilyStyles,
    pub(super) target: RenderTarget,
    layout: DrawLayout,
    shown: Option<Shown>,
}

fn named(failed: &[video_export::readiness::Failed]) -> String {
    failed.iter().map(|failed| failed.name.as_str()).collect::<Vec<_>>().join("; ")
}

impl Map {
    pub(super) fn new(run: &Run<'_>) -> Result<Self, String> {
        let native = run.reader.native().ok_or(NOT_NATIVE)?;
        let inputs = &run.recipe.inputs;
        let job = &inputs.job;
        let woken = Arc::new(Woken::default());
        let wakes = Arc::clone(&woken);
        let mut map = MapView::new(Arc::new(move |delay: Duration| {
            if delay.is_zero() {
                wakes.wake();
            }
        }));
        let tokens = Tokens::resolve(&inputs.theme, Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        map.restyle(&tokens, &styles);
        let showing = app_state::map::Showing { recording: job.recording.clone(), path: run.reader.path(), branch: job.branch, revision: run.reader.revision(), joins: app_state::session::Joins::new() };
        let source = (embed::on_reader::Held::Reader(native.map_reader(job.branch)?), run.reader.revision());
        let token = app_state::machine::Mint::default().next();
        map.create((token, 1), (Camera::default(), &Kept::default()), &showing, Some(source), &run.device.map, run.device.format, (&Folders { game: inputs.game.clone(), user: inputs.user.clone() }, &inputs.map, Host { muted: true, diagnostics: false }))?;
        let [width, height] = run.recipe.size;
        let view = embed::View { area: embed::Area { x: 0, y: 0, width, height }, pixels_per_point: 1.0, focused: false, sample: None };
        let device = run.device;
        let mut card = Renderer::new(&device.device, device.format, RendererOptions::default(), Arc::clone(&run.text)).map_err(|error| error.to_string())?;
        card.set_backdrop(BackdropSpec::ambient(&tokens.backdrop(), tokens.glass_saturation, 8.0));
        card.set_tier(GlassTier::Full);
        let widget = card.add_widget(Placement { rect: Rect::new(0.0, 0.0, width as f32, height as f32), layer: scene_render::Layer::Page }).map_err(|error| error.to_string())?;
        let target = RenderTarget::new(&device.device, run.recipe.size, device.format, wgpu::TextureUsages::empty()).map_err(|error| format!("{error:?}"))?;
        let layout = DrawLayout::screen(run.recipe.size, 1.0).map_err(|error| format!("{error:?}"))?;
        Ok(Map { map, woken, view, card, widget, scene: Scene::new(), tokens, styles, target, layout, shown: None })
    }

    pub(super) fn settle(&mut self, frame: &PlannedFrame, text: &TextSystem, control: &Control, watch: &mut dyn Watch) -> Result<(), Stopped> {
        watch.at(Stage::Read, frame.key.frame_index);
        self.shown = None;
        loop {
            control.check()?;
            match self.map.export(self.view, frame, MAP) {
                Readiness::Ready(Shot::Picture(shot)) if shot.key == frame.key => {
                    self.shown = Some(Shown::Map);
                    return Ok(());
                }
                Readiness::Ready(Shot::Picture(_)) => return Err(Stopped::failed(OTHER_FRAME)),
                Readiness::Ready(Shot::Absent(missing)) => {
                    self.card(&missing, text).map_err(Stopped::failed)?;
                    self.shown = Some(Shown::Card);
                    return Ok(());
                }
                Readiness::Failed(failed) => return Err(control.stopped(named(&failed))),
                Readiness::Cancelled => return Err(Stopped::Cancelled),
                Readiness::Waiting(_) => {
                    if let Some((_, why)) = self.map.frame(self.view).failed {
                        return Err(control.stopped(why));
                    }
                    self.woken.wait();
                }
            }
        }
    }

    fn card(&mut self, missing: &Missing, text: &TextSystem) -> Result<(), String> {
        let body = match missing.absence {
            Absence::Gap { first, last } => Body::NotRecorded { reason: None, span: Some(Span { first, last }) },
            Absence::Outside { .. } => Body::Unavailable { message: widget_core::missing::DASH.to_owned() },
        };
        let said = body.text(&Subject { subject: String::new(), things: String::new(), loading_label: None, pinned: false });
        let [width, height] = self.target.size();
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, text, 1);
        let mut out = widget_core::out::Out::<()>::new();
        widget_core::states::marks(&body, &said, Rect::new(0.0, 0.0, width as f32, height as f32), &cx, &mut out);
        self.scene.reconcile(out.finish().0, Fades::NONE);
        self.card.apply(self.widget, &self.scene.patch()).map_err(|error| error.to_string())
    }

    pub(super) fn draw(&mut self, device: &Device, key: FrameKey, slot: Option<&mut ReadbackSlot>) -> Result<(), String> {
        let texture = self.target.texture().clone();
        let target = DrawTarget { texture: &texture, layout: self.layout, frame: key };
        let canvas_clear = Some(self.tokens.colour(ColourRole::SurfaceCanvas));
        let passes = match self.shown {
            Some(Shown::Map) => DrawPasses { canvas_clear, renderers: Vec::new(), layers: vec![Layer::Map { pass: &mut self.map, clip: None }] },
            Some(Shown::Card) => DrawPasses { canvas_clear, renderers: vec![&mut self.card], layers: vec![Layer::Scene { renderer: 0, backdrop: true, only: None, clip: None }] },
            None => return Err(UNSETTLED.to_owned()),
        };
        match slot {
            Some(slot) => draw_and_submit_readback(&device.device, &device.queue, &target, passes, slot).map(drop),
            None => draw_frame(&device.device, &device.queue, &target, passes).map(drop),
        }
        .map_err(|error| format!("{error:?}"))
    }
}
