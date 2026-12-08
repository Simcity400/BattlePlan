use std::sync::Arc;

use scene_marks::{Fades, Rect, Scene};
use scene_render::{Placement, Renderer, RendererOptions, WidgetId};
use scene_style::{FamilyStyles, Scale, Theme, Tokens};
use scene_text::TextSystem;

use super::Device;
use crate::headless::draw::Layer;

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

    pub(super) fn settle(&mut self, hour: i32, text: &TextSystem) -> Result<(), String> {
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, text, 1);
        let mut out = widget_core::out::Out::<()>::new();
        widget_core::states::date_stamp(hour, self.frame, self.left, &cx, &mut out);
        self.scene.reconcile(out.finish().0, Fades::NONE);
        self.renderer.apply(self.widget, &self.scene.patch()).map_err(|error| error.to_string())
    }

    pub(super) fn renderer(&mut self) -> &mut Renderer {
        &mut self.renderer
    }

    pub(super) fn layer<'a>(renderer: usize) -> Layer<'a> {
        Layer::Scene { renderer, backdrop: false, only: None, clip: None }
    }
}
