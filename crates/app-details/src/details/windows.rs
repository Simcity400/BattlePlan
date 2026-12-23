use std::collections::BTreeMap;

use app_kit::draw_pass::PixelClip;
use app_state::details::{DetailId, Details, Window};
use scene_marks::{Rect, Scene};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub windows: usize,
    pub targets: usize,
    pub gpu_bytes: u64,
    pub cpu_bytes: u64,
}

impl Census {
    pub(crate) fn count(&mut self, scene: &Scene) {
        let (pool, order) = (scene.pool_len() as u64, scene.order_len() as u64);
        self.gpu_bytes += pool * 64 + order * 4;
        self.cpu_bytes += pool * 64 + order * 4 + scene.record_count() as u64 * 64;
    }

    pub fn plus(self, other: Self) -> Self {
        Self { windows: self.windows + other.windows, targets: self.targets + other.targets, gpu_bytes: self.gpu_bytes + other.gpu_bytes, cpu_bytes: self.cpu_bytes + other.cpu_bytes }
    }
}

pub fn clip_of(rect: Rect, size: [u32; 2]) -> Option<PixelClip> {
    let x0 = rect.x0.max(0.0) as u32;
    let y0 = rect.y0.max(0.0) as u32;
    let x1 = (rect.x1.max(0.0) as u32).min(size[0]);
    let y1 = (rect.y1.max(0.0) as u32).min(size[1]);
    (x1 > x0 && y1 > y0).then_some(PixelClip { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

pub fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let cut = Rect::new(a.x0.max(b.x0), a.y0.max(b.y0), a.x1.min(b.x1), a.y1.min(b.y1));
    (cut.x1 > cut.x0 && cut.y1 > cut.y0).then_some(cut)
}

pub fn seen(viewport: Option<Rect>, rect: Rect) -> Option<Rect> {
    viewport.map_or(Some(rect), |view| meet(rect, view))
}

pub fn points(rect: Rect, ppp: f32) -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(rect.x0 / ppp, rect.y0 / ppp), egui::pos2(rect.x1 / ppp, rect.y1 / ppp))
}

pub fn topmost<H, T>(details: &Details, px: [f32; 2], viewport: Option<Rect>, held: &BTreeMap<DetailId, H>, rect: impl Fn(&Window, &H) -> Option<Rect>, hit: impl Fn(&H, [f32; 2]) -> T) -> Option<(usize, DetailId, T)> {
    details.windows().iter().enumerate().rev().filter(|(_, window)| window.seen).find_map(|(index, window)| {
        let held = held.get(&window.id)?;
        let rect = rect(window, held)?;
        let r = seen(viewport, rect)?;
        if !(px[0] >= r.x0 && px[0] < r.x1 && px[1] >= r.y0 && px[1] < r.y1) {
            return None;
        }
        Some((index, window.id, hit(held, [px[0] - rect.x0, px[1] - rect.y0])))
    })
}
