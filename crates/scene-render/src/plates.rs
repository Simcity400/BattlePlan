use crate::{Layer, Placement, RenderError, Renderer, WidgetId};
use scene_marks::{Fades, Key, Rect, Scene, SceneBuilder};
use scene_style::Material;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    pub id: u64,
    pub rect: Rect,
    pub material: Material,
}

impl Plate {
    pub fn from_points(id: u64, [x0, y0, x1, y1]: [f32; 4], pixels_per_point: f32, material: Material) -> Self {
        let px = |v: f32| (v * pixels_per_point).round();
        Plate { id, rect: Rect::new(px(x0), px(y0), px(x1), px(y1)), material }
    }
}

pub struct ShellGlass {
    widget: WidgetId,
    layer: Layer,
    scene: Scene,
}

impl ShellGlass {
    pub fn new(renderer: &mut Renderer, layer: Layer) -> Result<Self, RenderError> {
        let widget = renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, 0.0, 0.0), layer })?;
        Ok(ShellGlass { widget, layer, scene: Scene::new() })
    }

    pub fn widget(&self) -> WidgetId {
        self.widget
    }

    pub fn show(&mut self, renderer: &mut Renderer, size: (u32, u32), plates: &[Plate]) -> Result<(), RenderError> {
        renderer.set_placement(self.widget, Placement { rect: Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32), layer: self.layer })?;
        let mut b = SceneBuilder::new();
        for p in plates {
            b.glass_surface(Key::of(("plate", p.id)), p.rect, &p.material);
        }
        self.scene.reconcile(b.finish(), Fades::NONE);
        let patch = self.scene.patch();
        if patch.is_empty() { Ok(()) } else { renderer.apply(self.widget, &patch) }
    }

    pub fn remove(self, renderer: &mut Renderer) -> Result<(), RenderError> {
        renderer.remove_widget(self.widget)
    }
}
