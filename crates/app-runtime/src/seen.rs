use std::collections::{HashMap, HashSet};

use app_state::app::App;
use app_state::layout::PlacementId;

use crate::access::Frame;
use crate::arrange::{Spot, SpotControls};
use crate::dashboard::Dashboard;

struct Widget {
    epoch: Option<u64>,
    rect: scene_marks::Rect,
    title: String,
    name: String,
    scale: (f32, f32),
    semantics: Vec<scene_marks::Node>,
    controls: SpotControls,
}

impl Widget {
    fn holds(&self, epoch: Option<u64>, rect: scene_marks::Rect, widget: &crate::dashboard::Widget, scale: (f32, f32)) -> bool {
        self.epoch == epoch && self.placed(rect, widget, scale)
    }

    fn placed(&self, rect: scene_marks::Rect, widget: &crate::dashboard::Widget, scale: (f32, f32)) -> bool {
        self.rect == rect && self.title == widget.title && self.name == widget.name && self.scale == scale
    }
}

#[derive(Default)]
pub struct Seen {
    widgets: HashMap<PlacementId, Widget>,
    frames: Vec<Frame>,
    spots: Vec<Spot>,
    revision: u64,
    rebuilt: usize,
}

fn points(rect: scene_marks::Rect, ppp: f32) -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(rect.x0 / ppp, rect.y0 / ppp), egui::pos2(rect.x1 / ppp, rect.y1 / ppp))
}

fn controls(semantics: &[scene_marks::Node], rect: egui::Rect, title: &str, ppp: f32, header_height: f32) -> SpotControls {
    let mut controls = SpotControls::default();
    let menu_name = format!("Configure {title}");
    let grip_name = format!("Move {title}");
    let country_name = format!("{title}: choose countries");
    let time_prefix = format!("{title}: time, ");
    let view_prefix = format!("{title} view: ");
    let measure_prefix = format!("{title}: measure, ");
    let expand_names = [widget_core::Expand::Expand, widget_core::Expand::Restore].map(|expand| format!("{} {title}", expand.label()));
    for node in semantics {
        if node.bounds.is_empty() {
            continue;
        }
        let mapped = egui::Rect::from_min_max(egui::pos2(rect.min.x + node.bounds.x0 / ppp, rect.min.y + node.bounds.y0 / ppp), egui::pos2(rect.min.x + node.bounds.x1 / ppp, rect.min.y + node.bounds.y1 / ppp));
        match node.role {
            scene_marks::Role::Button => {
                if node.name == menu_name {
                    controls.menu = Some(mapped);
                } else if expand_names.contains(&node.name) {
                    controls.expand = Some(mapped);
                } else if node.name == grip_name {
                    controls.grip = Some(mapped);
                } else if node.name == country_name {
                    controls.country = Some(mapped);
                    controls.country_label = node.value.as_ref().map(|v| v.spoken.clone());
                } else if let Some(rest) = node.name.strip_prefix(&time_prefix) {
                    controls.time = Some(mapped);
                    controls.time_label = Some(rest.to_owned());
                } else if let Some(rest) = node.name.strip_prefix(&view_prefix) {
                    controls.view_menu = Some(mapped);
                    controls.view_label = Some(rest.to_owned());
                } else if let Some(rest) = node.name.strip_prefix(&measure_prefix) {
                    controls.measure = Some(mapped);
                    controls.measure_label = Some(rest.to_owned());
                }
            }
            scene_marks::Role::Label => {
                if let Some(rest) = node.name.strip_prefix(&time_prefix) {
                    controls.time = Some(mapped);
                    controls.time_label = Some(rest.to_owned());
                }
            }
            scene_marks::Role::Image if node.name == title && node.bounds.y1 <= header_height => {
                controls.icon = Some(mapped);
            }
            _ => {}
        }
    }
    controls
}

impl Seen {
    pub fn follow(&mut self, dashboard: &Dashboard, app: &App, ppp: f32, header_height: f32) {
        let scale = (ppp, header_height);
        let generation = dashboard.generation();
        let widgets = dashboard.widgets();
        self.rebuilt = 0;
        let mut moved = false;
        let mut live = HashSet::with_capacity(widgets.len());
        for (at, widget) in widgets.iter().enumerate().filter(|(_, widget)| !widget.excluded) {
            live.insert(widget.placement);
            let epoch = dashboard.semantics_epoch(at);
            let shown = dashboard.shown_rect(widget);
            if self.widgets.get(&widget.placement).is_some_and(|held| held.holds(epoch, shown, widget, scale)) {
                continue;
            }
            let semantics = dashboard.semantics(at);
            if let Some(held) = self.widgets.get_mut(&widget.placement).filter(|held| held.placed(shown, widget, scale) && held.semantics == semantics) {
                held.epoch = epoch;
                continue;
            }
            self.rebuilt += 1;
            let rect = points(shown, ppp);
            let view = app.pages().placement(widget.placement).and_then(|placed| crate::catalogue::find(&placed.view));
            let (nodes, spoken) = crate::access::widget(&semantics, view.map(|view| view.family), view.map_or(widget.title.as_str(), |view| view.title));
            let mut frame = Frame { placement: widget.placement.0, stamp: generation, revision: 0, title: widget.title.clone(), rect, nodes, spoken };
            let controls = controls(&semantics, rect, &widget.title, ppp, header_height);
            self.widgets.insert(widget.placement, Widget { epoch, rect: shown, title: widget.title.clone(), name: widget.name.clone(), scale, semantics, controls });
            match self.frames.iter_mut().find(|held| held.placement == frame.placement) {
                Some(held) if held.same(&frame) => {}
                Some(held) => {
                    self.revision += 1;
                    frame.revision = self.revision;
                    moved |= held.rect != frame.rect;
                    *held = frame;
                }
                None => {
                    self.revision += 1;
                    frame.revision = self.revision;
                    moved = true;
                    self.frames.push(frame);
                }
            }
        }
        let before = self.frames.len();
        self.frames.retain(|frame| live.contains(&PlacementId(frame.placement)));
        self.widgets.retain(|placement, _| live.contains(placement));
        moved |= self.frames.len() != before;
        for frame in &mut self.frames {
            frame.stamp = generation;
        }
        if moved {
            crate::access::reading_order(&mut self.frames);
        }
        let open = match app.frames() {
            app_state::frame::Frames::Open { placement, popover: app_state::frame::Popover::Settings, .. } => Some(*placement),
            _ => None,
        };
        if self.rebuilt > 0 || moved || open.is_some() || self.spots.iter().any(|spot| spot.table.is_some() || spot.drilled.is_some() || !spot.held.is_empty()) || self.spots.len() != live.len() {
            self.spots = widgets
                .iter()
                .enumerate()
                .filter(|(_, widget)| !widget.excluded)
                .filter_map(|(at, widget)| {
                    let held = self.widgets.get(&widget.placement)?;
                    let table = (open == Some(widget.placement)).then(|| dashboard.table_menu(at)).flatten();
                    let drilled = (open == Some(widget.placement)).then(|| dashboard.drilled(at)).flatten();
                    let kept = if open == Some(widget.placement) { dashboard.held(at) } else { Vec::new() };
                    Some(Spot { placement: widget.placement, title: widget.name.clone(), rect: points(held.rect, ppp), controls: held.controls.clone(), table, drilled, held: kept })
                })
                .collect();
        }
    }

    pub fn on_header_background(&self, placement: PlacementId, px: [f32; 2]) -> bool {
        let Some(held) = self.widgets.get(&placement) else { return false };
        let at = scene_marks::Point::new(px[0] - held.rect.x0, px[1] - held.rect.y0);
        let header = scene_marks::Rect::new(0.0, 0.0, held.rect.width(), held.scale.1);
        header.contains(at) && !held.semantics.iter().any(|node| node.role == scene_marks::Role::Button && node.bounds.contains(at))
    }

    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    pub fn spots(&self) -> &[Spot] {
        &self.spots
    }

    pub fn rebuilt(&self) -> usize {
        self.rebuilt
    }
}
