use std::sync::Arc;

use scene_marks::{Fades, Rect, Scene};
use scene_render::{Placement, Renderer, RendererOptions, WidgetId};
use scene_style::{FamilyStyles, Scale, Theme, Tokens};
use scene_text::TextSystem;
use video_export::schedule::{FrameKind, GapKind};
use widget_core::body::{Body, OUTSIDE_MESSAGE, Span, StateText};
use widget_core::date::{format_date_time, format_hour_span};
use widget_core::missing::RECORDING_GAP;

use super::Device;
use crate::headless::draw::{DrawPasses, Layer};

const SKIPPED: &str = "Recording Gap Skipped";

pub(super) struct Stamp {
    renderer: Renderer,
    widget: WidgetId,
    scene: Scene,
    tokens: Tokens,
    styles: FamilyStyles,
    frame: Rect,
    left: bool,
}

impl Stamp {
    pub(super) fn new(device: &Device, text: Arc<TextSystem>, theme: &Theme, size: [u32; 2], (scale, left): (f32, bool)) -> Result<Self, String> {
        let mut renderer = Renderer::new(&device.device, device.format, RendererOptions::default(), text).map_err(|error| crate::shell::unstarted(&error))?;
        let frame = Rect::new(0.0, 0.0, size[0] as f32, size[1] as f32);
        let widget = renderer.add_widget(Placement { rect: frame, layer: scene_render::Layer::Page }).map_err(|error| error.to_string())?;
        let tokens = Tokens::resolve(theme, Scale::new(scale).unwrap_or(Scale::ONE));
        let styles = tokens.styles();
        Ok(Stamp { renderer, widget, scene: Scene::new(), tokens, styles, frame, left })
    }

    pub(super) fn settle(&mut self, kind: &FrameKind, text: &TextSystem) -> Result<(), String> {
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, text, 1);
        let mut out = widget_core::out::Out::<()>::new();
        match *kind {
            FrameKind::Recorded { hour, .. } => widget_core::states::date_stamp(hour, self.frame, self.left, &cx, &mut out),
            FrameKind::GapCard { hour, gap_first, gap_last, kind, crossed_gap } => {
                let (body, title) = match kind {
                    GapKind::Recording => (Body::NotRecorded { reason: None, span: Some(Span { first: gap_first, last: gap_last }) }, RECORDING_GAP),
                    GapKind::Outside => (Body::OutsideRecording { covers: None }, OUTSIDE_MESSAGE),
                };
                let why = match crossed_gap {
                    Some(cut) => Some(format!("{SKIPPED} · {}", format_hour_span(cut.from_hour, cut.to_hour))),
                    None => (gap_first != gap_last).then(|| format_hour_span(gap_first, gap_last)),
                };
                let detail = why.map_or_else(|| format_date_time(hour), |why| format!("{} \u{b7} {why}", format_date_time(hour)));
                let said = StateText { title: Some(title.to_owned()), detail: Some(detail), ..StateText::default() };
                widget_core::states::marks(&body, &said, self.frame, &cx, &mut out);
            }
            FrameKind::SkipCutCard(cut) => {
                let span = Span { first: cut.from_hour.saturating_add(1), last: cut.to_hour.saturating_sub(1) };
                let body = Body::NotRecorded { reason: None, span: Some(span) };
                let said = StateText { title: Some(SKIPPED.to_owned()), detail: Some(format_hour_span(cut.from_hour, cut.to_hour)), ..StateText::default() };
                widget_core::states::marks(&body, &said, self.frame, &cx, &mut out);
            }
        }
        self.scene.reconcile(out.finish().0, Fades::NONE);
        self.renderer.apply(self.widget, &self.scene.patch()).map_err(|error| error.to_string())
    }

    pub(super) fn layers<'a>(&'a mut self, passes: &mut DrawPasses<'a>) {
        passes.layers.push(Layer::Scene { renderer: passes.renderers.len(), backdrop: false, only: None, clip: None });
        passes.renderers.push(&mut self.renderer);
    }
}
