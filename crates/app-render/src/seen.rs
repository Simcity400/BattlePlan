use std::collections::{HashMap, HashSet};

use app_state::app::App;
use app_state::layout::PlacementId;

use crate::access::Frame;
use app_base::ui_types::{Spot, SpotControls};
use crate::dashboard::Dashboard;

struct Widget {
    epoch: Option<u64>,
    rect: scene_marks::Rect,
    title: String,
    name: String,
    answered: bool,
    scale: (f32, f32),
    semantics: Vec<scene_marks::Node>,
    controls: SpotControls,
}

const HELD_BELOW: &str = "Go back to change this";

impl Widget {
    fn holds(&self, epoch: Option<u64>, rect: scene_marks::Rect, shown: (&str, &str, bool), scale: (f32, f32)) -> bool {
        self.epoch == epoch && self.placed(rect, shown, scale)
    }

    fn placed(&self, rect: scene_marks::Rect, (title, name, answered): (&str, &str, bool), scale: (f32, f32)) -> bool {
        self.rect == rect && self.title == title && self.name == name && self.answered == answered && self.scale == scale
    }
}

#[derive(Default)]
pub struct Seen {
    widgets: HashMap<PlacementId, Widget>,
    frames: Vec<Frame>,
    frame_index: HashMap<u32, usize>,
    spots: Vec<Spot>,
    revision: u64,
    rebuilt: usize,
    spots_open: Option<PlacementId>,
    pending_access_sync: bool,
}

fn shift_controls(controls: &mut SpotControls, delta: egui::Vec2) {
    let shift = |r: &mut Option<egui::Rect>| {
        if let Some(rect) = r {
            *rect = rect.translate(delta);
        }
    };
    shift(&mut controls.menu);
    shift(&mut controls.expand);
    shift(&mut controls.country);
    shift(&mut controls.time);
    shift(&mut controls.view_menu);
    shift(&mut controls.measure);
    shift(&mut controls.icon);
}

fn points(rect: scene_marks::Rect, ppp: f32) -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(rect.x0 / ppp, rect.y0 / ppp), egui::pos2(rect.x1 / ppp, rect.y1 / ppp))
}

pub fn controls(semantics: &[scene_marks::Node], rect: egui::Rect, title: &str, ppp: f32, header_height: f32) -> SpotControls {
    let mut controls = SpotControls::default();
    let menu_name = format!("Configure {title}");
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
        let said = || node.value.as_ref().map(|value| value.spoken.clone());
        match node.role {
            scene_marks::Role::Button => {
                if node.name == menu_name {
                    controls.menu = Some(mapped);
                    controls.menu_label = said();
                } else if expand_names.contains(&node.name) {
                    controls.expand = Some(mapped);
                } else if node.name == country_name {
                    controls.country = Some(mapped);
                    controls.country_label = said();
                    controls.country_shown.clone_from(&node.label);
                } else if let Some(rest) = node.name.strip_prefix(&time_prefix) {
                    controls.time = Some(mapped);
                    controls.time_label = said().or_else(|| Some(rest.to_owned()));
                } else if let Some(rest) = node.name.strip_prefix(&view_prefix) {
                    controls.view_menu = Some(mapped);
                    controls.view_label = said().or_else(|| Some(rest.to_owned()));
                    controls.view_shown.clone_from(&node.label);
                } else if let Some(rest) = node.name.strip_prefix(&measure_prefix) {
                    controls.measure = Some(mapped);
                    controls.measure_label = said().or_else(|| Some(rest.to_owned()));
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
    pub fn follow(&mut self, dashboard: &Dashboard, app: &App, scale: (f32, f32), feed_counts: Option<&std::sync::Arc<[(std::sync::Arc<str>, u64)]>>, scrolling: bool, defer_content: bool, shown_rect: impl Fn(&crate::dashboard::Widget) -> scene_marks::Rect) {
        let (ppp, header_height) = scale;
        let generation = dashboard.generation();
        let widgets = dashboard.widgets();
        self.rebuilt = 0;
        let mut moved = false;
        let mut spots_dirty = false;
        let mut live_count = 0usize;
        for (at, widget) in widgets.iter().enumerate().filter(|(_, widget)| !widget.excluded) {
            live_count += 1;
            let epoch = dashboard.semantics_epoch(at);
            let shown = shown_rect(widget);
            let (title, name) = dashboard.titles(at);
            let (title, name, answered) = (&*title, &*name, dashboard.showing(at).is_none_or(|showing| showing.answered));
            if self.widgets.get(&widget.placement).is_some_and(|held| held.holds(epoch, shown, (title, name, answered), scale)) {
                continue;
            }
            if defer_content && self.widgets.get(&widget.placement).is_some_and(|held| held.placed(shown, (title, name, answered), scale)) {
                self.pending_access_sync = true;
                continue;
            }
            if let Some(held) = self.widgets.get_mut(&widget.placement)
                && held.epoch == epoch
                && held.title == title
                && held.name == name
                && held.answered == answered
                && held.scale == scale
                && (held.rect.width() - shown.width()).abs() <= 0.01
                && (held.rect.height() - shown.height()).abs() <= 0.01
            {
                let delta = egui::vec2((shown.x0 - held.rect.x0) / ppp, (shown.y0 - held.rect.y0) / ppp);
                shift_controls(&mut held.controls, delta);
                held.rect = shown;
                spots_dirty = true;
                if let Some(&idx) = self.frame_index.get(&widget.placement.0) {
                    let rect = points(shown, ppp);
                    if self.frames[idx].rect != rect {
                        self.frames[idx].rect = rect;
                        if scrolling {
                            self.pending_access_sync = true;
                        } else {
                            self.revision += 1;
                            self.frames[idx].revision = self.revision;
                            moved = true;
                        }
                    }
                }
                continue;
            }
            let semantics = dashboard.semantics(at);
            if let Some(held) = self.widgets.get_mut(&widget.placement).filter(|held| held.placed(shown, (title, name, answered), scale) && held.semantics == semantics) {
                held.epoch = epoch;
                continue;
            }
            self.rebuilt += 1;
            let rect = points(shown, ppp);
            let view = dashboard.showing(at).map(|showing| showing.placement.view).or_else(|| app.pages().placement(widget.placement).and_then(|placed| crate::catalogue::find(&placed.view)));
            let (nodes, spoken) = crate::access::widget(&semantics, view.map(|view| view.family), view.map_or(title, |view| view.title));
            let mut frame = Frame { placement: widget.placement.0, stamp: generation, revision: 0, title: title.to_owned(), rect, nodes, spoken };
            let controls = controls(&semantics, rect, title, ppp, header_height);
            let prev = self.widgets.insert(widget.placement, Widget { epoch, rect: shown, title: title.to_owned(), name: name.to_owned(), answered, scale, semantics, controls });
            if prev.as_ref().is_none_or(|p| {
                let now = &self.widgets[&widget.placement];
                p.rect != now.rect || p.name != now.name || p.answered != now.answered || p.controls != now.controls || p.scale.0 != now.scale.0
            }) {
                spots_dirty = true;
            }
            match self.frame_index.get(&frame.placement).copied() {
                Some(idx) if self.frames[idx].same(&frame) => {}
                Some(idx) => {
                    self.revision += 1;
                    frame.revision = self.revision;
                    moved |= self.frames[idx].rect != frame.rect;
                    self.frames[idx] = frame;
                }
                None => {
                    self.revision += 1;
                    frame.revision = self.revision;
                    moved = true;
                    let idx = self.frames.len();
                    self.frame_index.insert(frame.placement, idx);
                    self.frames.push(frame);
                }
            }
        }
        if live_count != self.widgets.len() || self.frames.len() != live_count {
            let live: HashSet<PlacementId> = widgets.iter().filter(|w| !w.excluded).map(|w| w.placement).collect();
            let before = self.frames.len();
            self.frames.retain(|frame| live.contains(&PlacementId(frame.placement)));
            self.widgets.retain(|placement, _| live.contains(placement));
            if self.frames.len() != before {
                moved = true;
                spots_dirty = true;
            }
        }
        for frame in &mut self.frames {
            frame.stamp = generation;
        }
        if !scrolling && !defer_content && std::mem::take(&mut self.pending_access_sync) {
            self.revision += 1;
            for frame in &mut self.frames {
                frame.revision = self.revision;
            }
            moved = true;
        }
        if moved {
            crate::access::reading_order(&mut self.frames);
            self.frame_index.clear();
            for (idx, frame) in self.frames.iter().enumerate() {
                self.frame_index.insert(frame.placement, idx);
            }
        }
        let open = match app.frames() {
            app_state::frame::Frames::Open { placement, popover: app_state::frame::Popover::Settings | app_state::frame::Popover::View, .. } => Some(*placement),
            _ => None,
        };
        let had_open = self.spots_open.is_some();
        if spots_dirty || moved || open.is_some() || had_open || self.spots.len() != live_count {
            self.spots_open = open;
            self.spots = widgets
                .iter()
                .enumerate()
                .filter(|(_, widget)| !widget.excluded)
                .filter_map(|(at, widget)| {
                    let held = self.widgets.get(&widget.placement)?;
                    let table = (open == Some(widget.placement)).then(|| dashboard.table_menu(at)).flatten().map(|mut menu| {
                        if menu.counts.is_empty()
                            && let Some(counts) = feed_counts
                            && app.pages().placement(widget.placement).is_some_and(|placed| placed.view.kind == "event-feed")
                        {
                            menu.counts = std::sync::Arc::clone(counts);
                        }
                        menu
                    });
                    let drilled = (open == Some(widget.placement)).then(|| dashboard.drilled(at)).flatten();
                    let mut kept = if open == Some(widget.placement) { dashboard.held(at) } else { Vec::new() };
                    let mut drawn_sibling = None;
                    if open == Some(widget.placement)
                        && let Some(placed) = app.pages().placement(widget.placement)
                        && let Some(sibling) = dashboard.drawn_by_at(at).and_then(|step| step.view)
                    {
                        kept.extend(crate::catalogue::unused_below(&placed.view, &sibling.view).into_iter().map(|option| widget_core::HeldOption { option: option.into(), why: HELD_BELOW.into() }));
                        drawn_sibling = crate::catalogue::drawn(app.pages().catalogue(), placed, &sibling);
                    }
                    let drawn_view = (open == Some(widget.placement)).then(|| dashboard.drawn_view(at)).flatten();
                    let names_countries = open != Some(widget.placement) || dashboard.names_countries(at);
                    Some(Spot { names_countries, answered: held.answered, placement: widget.placement, title: held.name.clone(), rect: points(held.rect, ppp), controls: held.controls.clone(), table, drilled, held: kept, drawn_view, sibling: drawn_sibling })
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

    pub fn pending_access_sync(&self) -> bool {
        self.pending_access_sync
    }

    pub fn spots(&self) -> &[Spot] {
        &self.spots
    }

    pub fn rebuilt(&self) -> usize {
        self.rebuilt
    }
}
