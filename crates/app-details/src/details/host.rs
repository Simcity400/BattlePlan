use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::details::{Details, DetailId, Window};
use scene_marks::{Fades, Rect, Scene, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{FamilyStyles, Tokens};
use widget_data::tooltip::Tooltip;

use crate::details::layout::{self, Laid, Part};
use app_base::draw_pass::PixelClip;

struct Shown {
    widget: WidgetId,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<(Rect, f32, Option<Part>, u64)>,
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
    scroll: BTreeMap<DetailId, f32>,
    focused: BTreeMap<DetailId, Part>,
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

    pub fn sync(&mut self, details: &Details, viewport: Rect, renderer: &mut Renderer, tokens: &Tokens, styles: &FamilyStyles, detail_row: f32, text: &dyn TextMeasure, ppp: f32, revision: u64) -> Result<(), String> {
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
            let rect = pixels(window.rect, ppp);
            let shown = match self.shown.entry(window.id) {
                std::collections::btree_map::Entry::Occupied(held) => held.into_mut(),
                std::collections::btree_map::Entry::Vacant(free) => {
                    let widget = renderer.add_widget(Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                    free.insert(Shown { widget, scene: Scene::new(), rect, laid: None, drawn: None })
                }
            };
            if shown.rect != rect {
                renderer.set_placement(shown.widget, Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                shown.rect = rect;
            }
            let size = (rect.width(), rect.height());
            let body = size.1 - layout::HEADER * ppp - if facts.hour.is_some() { detail_row } else { 0.0 };
            let most = (layout::content_height(&facts, size.0, tokens, styles, text) - body.max(0.0)).max(0.0);
            let scroll = self.scroll.get(&window.id).copied().unwrap_or(0.0).clamp(0.0, most);
            self.scroll.insert(window.id, scroll);
            let focus = self.focused.get(&window.id).copied();
            let key = (Rect::new(0.0, 0.0, size.0, size.1), scroll, focus, revision);
            if shown.drawn != Some(key) {
                let laid = layout::lay(self.titles.get(&window.id).map_or(window.title.as_str(), String::as_str), &facts, size, scroll, focus, ppp, tokens, styles, text);
                shown.scene.reconcile(laid.build.clone(), Fades::NONE);
                renderer.apply(shown.widget, &shown.scene.patch()).map_err(|why| why.to_string())?;
                shown.laid = Some(laid);
                shown.drawn = Some(key);
            }
        }
        Ok(())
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

    pub fn scroll_by(&mut self, id: DetailId, by: f32) -> bool {
        let Some(at) = self.scroll.get_mut(&id) else { return false };
        let before = *at;
        *at = (*at + by).max(0.0);
        before != *at
    }

    pub fn scroll_to(&mut self, id: DetailId, to: f32) {
        self.scroll.insert(id, to.max(0.0));
    }

    pub fn focus(&mut self, id: DetailId, part: Option<Part>) {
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

    pub fn access(&self, details: &Details, ppp: f32, readers: &super::reader::Readers, menu_enabled: impl Fn(DetailId, usize) -> bool) -> Vec<crate::access::Window> {
        use egui::accesskit::Role;
        details
            .windows()
            .iter()
            .filter_map(|window| {
                let shown = self.shown.get(&window.id)?;
                let laid = shown.laid.as_ref()?;
                let facts = self.facts.get(&window.id)?;
                let rect = egui::Rect::from_min_max(egui::pos2(shown.rect.x0 / ppp, shown.rect.y0 / ppp), egui::pos2(shown.rect.x1 / ppp, shown.rect.y1 / ppp));
                let nodes = laid
                    .nodes
                    .iter()
                    .map(|(part, source)| {
                        let mut node = source.clone();
                        if let Part::Row(row) = *part {
                            let role = if menu_enabled(window.id, row) {
                                Some(Role::MenuItem)
                            } else if readers.link(window.id, row).is_some() {
                                Some(Role::Link)
                            } else {
                                super::drill::choice(&window.endpoint, facts, row).map(|_| Role::Button)
                            };
                            if let Some(role) = role {
                                node.role = role;
                                node.actionable = true;
                            }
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
