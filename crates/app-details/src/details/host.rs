use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::details::{Details, DetailId, Window};
use scene_marks::{ArtSize, Fades, Rect, Scene};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use widget_core::ctx::Ctx;
use widget_data::tooltip::Tooltip;

use crate::details::layout::{self, Laid, Part};
use app_base::draw_pass::PixelClip;

struct Shown {
    widget: WidgetId,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<Drawn>,
}

#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    size: (f32, f32),
    scroll: f32,
    focus: Option<Part>,
    hovered: Option<Part>,
    revision: u64,
    art: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub windows: usize,
    pub targets: usize,
    pub gpu_bytes: u64,
    pub cpu_bytes: u64,
}

#[derive(Default)]
pub struct Host {
    facts: BTreeMap<DetailId, Arc<Tooltip>>,
    shown: BTreeMap<DetailId, Shown>,
    scroll: BTreeMap<DetailId, widget_core::list::SmoothScroll>,
    focused: BTreeMap<DetailId, Part>,
    hovered: Option<(DetailId, Part)>,
    viewport: Option<Rect>,
    titles: BTreeMap<DetailId, String>,
}

pub fn pixels(area: app_state::details::Area, ppp: f32) -> Rect {
    Rect::new((area.x * ppp).round(), (area.y * ppp).round(), ((area.x + area.w) * ppp).round(), ((area.y + area.h) * ppp).round())
}

fn clip_of(rect: Rect, size: [u32; 2]) -> Option<PixelClip> {
    let x0 = rect.x0.max(0.0) as u32;
    let y0 = rect.y0.max(0.0) as u32;
    let x1 = (rect.x1.max(0.0) as u32).min(size[0]);
    let y1 = (rect.y1.max(0.0) as u32).min(size[1]);
    (x1 > x0 && y1 > y0).then_some(PixelClip { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

impl Host {
    pub fn adopt(&mut self, id: DetailId, facts: Arc<Tooltip>) {
        self.facts.entry(id).or_insert(facts);
    }

    pub fn facts(&self, id: DetailId) -> Option<&Arc<Tooltip>> {
        self.facts.get(&id)
    }

    pub fn forget(&mut self) {
        self.shown.clear();
    }

    pub fn drop_all(&mut self, renderer: &mut Renderer) {
        for (_, shown) in std::mem::take(&mut self.shown) {
            let _ = renderer.remove_widget(shown.widget);
        }
    }

    pub fn sync(&mut self, details: &Details, viewport: Rect, renderer: &mut Renderer, cx: &Ctx<'_>, ppp: f32, readers: &super::reader::Readers) -> Result<(), String> {
        self.viewport = Some(viewport);
        let open: Vec<&Window> = details.windows().iter().collect();
        let gone: Vec<DetailId> = self.shown.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(shown) = self.shown.remove(&id) {
                renderer.remove_widget(shown.widget).map_err(|why| why.to_string())?;
            }
        }
        self.facts.retain(|id, _| open.iter().any(|window| window.id == *id));
        self.scroll.retain(|id, _| open.iter().any(|window| window.id == *id));
        self.focused.retain(|id, _| open.iter().any(|window| window.id == *id));
        self.titles.retain(|id, _| open.iter().any(|window| window.id == *id));
        for window in open {
            let Some(facts) = self.facts.get(&window.id).cloned() else { continue };
            let mut rect = pixels(window.rect, ppp);
            let shown = match self.shown.entry(window.id) {
                std::collections::btree_map::Entry::Occupied(held) => held.into_mut(),
                std::collections::btree_map::Entry::Vacant(free) => {
                    let widget = renderer.add_widget(Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                    free.insert(Shown { widget, scene: Scene::new(), rect, laid: None, drawn: None })
                }
            };
            let size = (rect.width(), rect.height());
            let scroll = self.scroll.get(&window.id).map_or(0.0, |smooth| smooth.current);
            let focus = self.focused.get(&window.id).copied();
            let hovered = self.hovered.filter(|(id, _)| *id == window.id).map(|(_, part)| part);
            let key = Drawn { size, scroll, focus, hovered, revision: cx.revision, art: cx.art.revision() };
            if shown.drawn != Some(key) {
                let title = self.titles.get(&window.id).unwrap_or(&window.title);
                let linked = |row| readers.link(window.id, row).is_some();
                let laid = layout::lay(&layout::Paint { title, facts: &facts, size, scroll, focus, hovered, linked: &linked }, cx);
                shown.scene.reconcile(laid.build.clone(), Fades::NONE);
                renderer.apply(shown.widget, &shown.scene.patch()).map_err(|why| why.to_string())?;
                let max_scroll = (laid.content_height - laid.body.height()).max(0.0);
                let entry = self.scroll.entry(window.id).or_default();
                entry.current = laid.scroll;
                entry.clamp(max_scroll);
                shown.drawn = Some(Drawn { scroll: laid.scroll, ..key });
                shown.laid = Some(laid);
            }
            if let Some(laid) = &shown.laid {
                rect.y1 = rect.y0 + laid.body.y1;
            }
            if shown.rect != rect {
                renderer.set_placement(shown.widget, Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                shown.rect = rect;
            }
        }
        Ok(())
    }

    pub fn wanted_art(&self) -> impl Iterator<Item = (Arc<str>, ArtSize)> + '_ {
        self.shown.values().filter_map(|shown| shown.laid.as_ref()).flat_map(|laid| laid.wants.iter().cloned())
    }

    pub fn scrollbar(&self, id: DetailId, styles: &scene_style::FamilyStyles) -> Option<widget_core::list::Rail> {
        let shown = self.shown.get(&id)?;
        let laid = shown.laid.as_ref()?;
        widget_core::list::Rail::inset_down(laid.body.translate(shown.rect.x0, shown.rect.y0), laid.scroll, laid.content_height, styles)
    }

    pub fn hover(&mut self, over: Option<(DetailId, Part)>) -> bool {
        std::mem::replace(&mut self.hovered, over) != over
    }

    pub fn order(&self, details: &Details, size: [u32; 2]) -> Vec<(DetailId, WidgetId, PixelClip)> {
        details.windows().iter().filter_map(|window| self.shown.get(&window.id).and_then(|shown| clip_of(self.visible(shown.rect)?, size).map(|clip| (window.id, shown.widget, clip)))).collect()
    }

    fn visible(&self, rect: Rect) -> Option<Rect> {
        let Some(view) = self.viewport else { return Some(rect) };
        let cut = Rect::new(rect.x0.max(view.x0), rect.y0.max(view.y0), rect.x1.min(view.x1), rect.y1.min(view.y1));
        (cut.x1 > cut.x0 && cut.y1 > cut.y0).then_some(cut)
    }

    pub fn at(&self, details: &Details, px: [f32; 2]) -> Option<(DetailId, Part)> {
        details.windows().iter().rev().find_map(|window| {
            let shown = self.shown.get(&window.id)?;
            let r = self.visible(shown.rect)?;
            if !(px[0] >= r.x0 && px[0] < r.x1 && px[1] >= r.y0 && px[1] < r.y1) {
                return None;
            }
            let local = scene_marks::Point::new(px[0] - shown.rect.x0, px[1] - shown.rect.y0);
            let part = shown.laid.as_ref().and_then(|laid| laid.nodes.iter().find_map(|(part, node)| node.bounds.contains(local).then_some(*part)));
            Some((window.id, part.unwrap_or(Part::Body)))
        })
    }

    fn max_scroll(&self, id: DetailId) -> f32 {
        self.shown.get(&id).and_then(|shown| shown.laid.as_ref()).map_or(f32::MAX, |laid| (laid.content_height - laid.body.height()).max(0.0))
    }

    pub fn scroll_by(&mut self, id: DetailId, by: f32) -> bool {
        let max = self.max_scroll(id);
        let Some(at) = self.scroll.get_mut(&id) else { return false };
        let before = at.current;
        at.add_direct(by, max);
        before != at.current
    }

    pub fn scroll_smooth_by(&mut self, id: DetailId, by: f32) -> bool {
        let max = self.max_scroll(id);
        let Some(at) = self.scroll.get_mut(&id) else { return false };
        let before = at.target;
        at.add_smooth(by, max);
        before != at.target || at.moving()
    }

    pub fn scroll_to(&mut self, id: DetailId, to: f32) {
        let max = self.max_scroll(id);
        self.scroll.entry(id).or_default().jump(to, max);
    }

    pub fn scrolling(&self) -> bool {
        self.scroll.values().any(widget_core::list::SmoothScroll::moving)
    }

    pub fn tick_scroll(&mut self, dt: f32, reduced: bool, eps: f32) -> bool {
        let mut moving = false;
        let ids: Vec<DetailId> = self.scroll.keys().copied().collect();
        for id in ids {
            let max = self.max_scroll(id);
            if let Some(smooth) = self.scroll.get_mut(&id) {
                smooth.tick(dt, max, reduced, eps);
                moving |= smooth.moving();
            }
        }
        moving
    }

    pub fn focus(&mut self, id: DetailId, part: Option<Part>) {
        if let Some(Part::Row(row)) = part
            && let Some(laid) = self.shown.get(&id).and_then(|shown| shown.laid.as_ref())
            && let Some(&[top, bottom]) = laid.row_edges.get(row..=row + 1)
        {
            let scroll = laid.scroll.max(bottom - laid.body.height()).min(top);
            let max = (laid.content_height - laid.body.height()).max(0.0);
            self.scroll.entry(id).or_default().jump(scroll, max);
        }
        match part {
            Some(part) => self.focused.insert(id, part),
            None => self.focused.remove(&id),
        };
    }

    pub fn focused(&self, id: DetailId) -> Option<Part> {
        self.focused.get(&id).copied()
    }

    pub fn part_of(&self, id: DetailId, key: scene_marks::Key) -> Option<Part> {
        let laid = self.shown.get(&id)?.laid.as_ref()?;
        laid.nodes.iter().find_map(|(part, node)| (node.key == key).then_some(*part))
    }

    pub fn access(&self, details: &Details, ppp: f32, readers: &super::reader::Readers) -> Vec<crate::access::Window> {
        use egui::accesskit::Role;
        details
            .windows()
            .iter()
            .filter_map(|window| {
                let shown = self.shown.get(&window.id)?;
                let laid = shown.laid.as_ref()?;
                self.facts.get(&window.id)?;
                let rect = egui::Rect::from_min_max(egui::pos2(shown.rect.x0 / ppp, shown.rect.y0 / ppp), egui::pos2(shown.rect.x1 / ppp, shown.rect.y1 / ppp));
                let nodes = laid
                    .nodes
                    .iter()
                    .map(|(part, source)| {
                        let mut node = source.clone();
                        if let Part::Row(row) = *part
                            && readers.link(window.id, row).is_some()
                        {
                            node.role = Role::Link;
                            node.actionable = true;
                        }
                        node
                    })
                    .collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title: self.titles.get(&window.id).cloned().unwrap_or_else(|| window.title.clone()), rect, nodes, controls: Vec::new() })
            })
            .collect()
    }

    pub fn replace(&mut self, id: DetailId, facts: Arc<Tooltip>) {
        self.titles.insert(id, facts.title.clone());
        self.facts.insert(id, facts);
        if let Some(shown) = self.shown.get_mut(&id) {
            shown.drawn = None;
        }
    }

    pub fn census(&self) -> Census {
        let mut census = Census { windows: self.shown.len(), targets: 0, ..Census::default() };
        for shown in self.shown.values() {
            let (pool, order) = (shown.scene.pool_len() as u64, shown.scene.order_len() as u64);
            census.gpu_bytes += pool * 64 + order * 4;
            census.cpu_bytes += pool * 64 + order * 4 + shown.scene.record_count() as u64 * 64;
        }
        census
    }
}
