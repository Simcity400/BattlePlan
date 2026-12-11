use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use app_state::app::{App, AppEvent};
use app_state::layout::{Catalogue, Placement, PlacementId, PresetEntry, PresetId, ViewEntry, ViewRef};
use app_state::pages::PagesEvent;
use app_state::settings::{CatalogueLook, GalleryColumns};
use egui::{Id, Sense, Vec2, WidgetInfo, WidgetType};
use scene_marks::Corners;
use scene_style::{ColourRole, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{Availability, Kind as ButtonKind, Kit, Size as ButtonSize};
use chrome_controls::metrics::IconButton;
use crate::icons::Icon;
use crate::menu::build::{RowState, Segments, centred, column, fixed, grow, pad, row, sq};
use crate::menu::{Kind, Lines, Look, Menu};

pub const TITLE: &str = "Add Widgets";
pub const SEARCH: &str = "Search";
pub const ALL_WIDGETS: &str = "All Widgets";
pub const ON_THIS_PAGE: &str = "On This Page";
pub const UNAVAILABLE: &str = "Unavailable";
pub const NOT_IN_RECORDING: &str = "Not In This Recording";
pub const ADDED: &str = "Added";
pub const BACK: &str = "Back";
pub const VIEW: &str = "View";
pub const READY_MADE: &str = "Ready-Made";
pub const MEASURE_LINE: &str = "Measure:";
pub const FIGURE_LINE: &str = "Figure:";
pub const NOTHING_FOUND: &str = "No Widgets Match";
pub const NOTHING_ON_PAGE: &str = "No Widgets On This Page Yet";
pub const ADD: &str = "Add";
pub const LIST: &str = "List";
pub const LAYOUT: &str = "Layout";
pub const COLUMNS: &str = "Columns";
pub const GALLERY: &str = "Gallery";
const ONE: &str = "1";
const TWO: &str = "2";
const THREE: &str = "3";
pub const ONE_PER_ROW: &str = "One Per Row";
pub const TWO_PER_ROW: &str = "Two Per Row";
pub const THREE_PER_ROW: &str = "Three Per Row";
pub const NEEDS_WIDER: &str = "Needs A Wider Window";
pub use app_base::ui_types::{MAP_DRAWING, MAP_LIVE_ON_PAGE, MAP_NO_STILL, MAP_STILL};
const MAP_LABEL: &str = "Map";

pub struct Card<'a> {
    pub kind: &'a str,
    pub title: &'a str,
    pub category: &'a str,
    pub views: Vec<&'a ViewEntry>,
}

pub fn cards(catalogue: &Catalogue) -> Vec<Card<'_>> {
    let mut out: Vec<Card<'_>> = Vec::new();
    let mut at: std::collections::HashMap<&str, usize> = std::collections::HashMap::with_capacity(catalogue.views.len());
    for entry in &catalogue.views {
        match at.get(entry.view.kind.as_str()) {
            Some(&index) => out[index].views.push(entry),
            None => {
                at.insert(&entry.view.kind, out.len());
                out.push(Card { kind: &entry.view.kind, title: &entry.title, category: &entry.category, views: vec![entry] });
            }
        }
    }
    out
}

pub fn view_label(entry: &ViewEntry) -> &str {
    match crate::catalogue::find(&entry.view) {
        Some(view) => crate::catalogue::view_label(view),
        None if entry.map => MAP_LABEL,
        None => &entry.title,
    }
}

impl<'a> Card<'a> {
    pub fn available(&self, unavailable: &BTreeMap<ViewRef, String>) -> bool {
        self.views.iter().any(|entry| !unavailable.contains_key(&entry.view))
    }

    pub fn first(&self, unavailable: &BTreeMap<ViewRef, String>) -> &'a ViewEntry {
        self.views.iter().copied().find(|entry| !unavailable.contains_key(&entry.view)).unwrap_or(self.views[0])
    }

    pub fn view(&self, chosen: Option<&ViewRef>, unavailable: &BTreeMap<ViewRef, String>) -> &'a ViewEntry {
        chosen.and_then(|chosen| self.views.iter().copied().find(|entry| entry.view == *chosen)).unwrap_or_else(|| self.first(unavailable))
    }

    pub fn placed(&self, placements: &[Placement]) -> usize {
        placements.iter().filter(|placement| placement.view.kind == self.kind).count()
    }

    pub fn glyph(&self) -> Icon {
        crate::catalogue::find(&self.views[0].view).map_or_else(|| crate::catalogue::kind_icon(self.kind), crate::catalogue::view_icon)
    }

    pub fn found(&self, query: &str) -> Option<Found> {
        if query.trim().is_empty() || !marks(self.title, query).is_empty() || self.views.iter().any(|entry| !marks(view_label(entry), query).is_empty()) {
            return Some(Found::Named);
        }
        let names = crate::catalogue::names(self.kind)?;
        let hits = |list: &[&'static str]| list.iter().copied().filter(|name| !marks(name, query).is_empty()).collect::<Vec<_>>();
        let measures = hits(&names.measures);
        if !measures.is_empty() {
            return Some(Found::Measure(measures));
        }
        let figures = hits(&names.figures);
        (!figures.is_empty()).then_some(Found::Figure(figures))
    }

    pub fn line(&self, found: Option<&Found>, shown: usize) -> (String, usize) {
        match found {
            Some(Found::Measure(names)) => matched_line(MEASURE_LINE, names),
            Some(Found::Figure(names)) => matched_line(FIGURE_LINE, names),
            Some(Found::Named) | None => (self.views_line(shown), 0),
        }
    }

    pub fn views_line(&self, shown: usize) -> String {
        let labels: Vec<&str> = self.views.iter().map(|entry| view_label(entry)).collect();
        let mut line = labels.iter().take(shown).copied().collect::<Vec<_>>().join(" · ");
        if labels.len() > shown {
            line.push_str(&format!(" · {} More", labels.len() - shown));
        }
        line
    }
}

fn matched_line(head: &str, names: &[&str]) -> (String, usize) {
    (format!("{head} {}", names.join(", ")), head.len() + 1)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Named,
    Measure(Vec<&'static str>),
    Figure(Vec<&'static str>),
}

pub fn marks(text: &str, query: &str) -> Vec<Range<usize>> {
    let fold = |ch: char| ch.to_lowercase().next().unwrap_or(ch);
    let needle: Vec<char> = query.trim().chars().map(fold).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let hay: Vec<(usize, char)> = text.char_indices().map(|(at, ch)| (at, fold(ch))).collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at + needle.len() <= hay.len() {
        if hay[at..at + needle.len()].iter().map(|(_, ch)| *ch).eq(needle.iter().copied()) {
            let end = hay.get(at + needle.len()).map_or(text.len(), |(byte, _)| *byte);
            out.push(hay[at].0..end);
            at += needle.len();
        } else {
            at += 1;
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    OnPage,
    Category(String),
}

pub type Group<'c, 'a> = (&'a str, Vec<&'c Card<'a>>);

pub fn listing<'c, 'a>(cards: &'c [Card<'a>], query: &str, filter: &Filter, placements: &[Placement]) -> Vec<Group<'c, 'a>> {
    let mut groups: Vec<Group<'c, 'a>> = Vec::new();
    for card in cards.iter().filter(|card| card.found(query).is_some()) {
        let kept = match filter {
            Filter::All => true,
            Filter::OnPage => card.placed(placements) > 0,
            Filter::Category(category) => card.category == category,
        };
        if !kept {
            continue;
        }
        match groups.last_mut() {
            Some((category, list)) if *category == card.category => list.push(card),
            _ => groups.push((card.category, vec![card])),
        }
    }
    groups
}

pub fn headings(query: &str, filter: &Filter) -> bool {
    !query.trim().is_empty() || !matches!(filter, Filter::Category(_))
}

pub fn crumb(query: &str, filter: &Filter) -> String {
    match (query.trim(), filter) {
        (query, _) if !query.is_empty() => format!("Results For “{query}”"),
        (_, Filter::All) => ALL_WIDGETS.to_owned(),
        (_, Filter::OnPage) => ON_THIS_PAGE.to_owned(),
        (_, Filter::Category(category)) => category.clone(),
    }
}

pub fn ready_made<'a>(catalogue: &'a Catalogue, kind: &str) -> Vec<&'a PresetEntry> {
    catalogue.presets.iter().filter(|preset| preset.view.kind == kind && !preset.options.is_empty()).collect()
}

pub fn addable(entry: &ViewEntry, unavailable: &BTreeMap<ViewRef, String>) -> bool {
    !unavailable.contains_key(&entry.view)
}

pub fn newest(opened: &BTreeSet<PlacementId>, now: &[Placement]) -> Option<PlacementId> {
    now.iter().map(|placement| placement.id).filter(|id| !opened.contains(id)).max()
}

pub use app_base::ui_types::Preview;

#[derive(Clone, Debug, Default)]
struct Shown {
    previews: Vec<Preview>,
    pass: u64,
}

fn previews_id() -> Id {
    Id::new("catalogue previews")
}

pub fn previews(ctx: &egui::Context) -> Vec<Preview> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|data| data.get_temp::<Shown>(previews_id())).filter(|shown| shown.pass.saturating_add(1) >= pass).map(|shown| shown.previews).unwrap_or_default()
}

#[derive(Clone, Debug, Default)]
struct Session {
    filter: Option<Filter>,
    opened: BTreeSet<PlacementId>,
    added: Option<(String, f64)>,
    readied: Option<(PresetId, f64)>,
    pane: Pane,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    List,
    Details,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escape {
    Back,
    Clear,
    Close,
}

pub fn escape(pane: Pane, searching: bool) -> Escape {
    match (pane, searching) {
        (Pane::Details, _) => Escape::Back,
        (Pane::List, true) => Escape::Clear,
        (Pane::List, false) => Escape::Close,
    }
}

pub fn clicked(pane: Pane, compact: bool) -> Pane {
    if compact { Pane::Details } else { pane }
}

pub fn stepped(kinds: &[&str], selected: Option<&str>, down: bool) -> Option<usize> {
    let last = kinds.len().checked_sub(1)?;
    let at = selected.and_then(|kind| kinds.iter().position(|held| *held == kind));
    let next = match (at, down) {
        (None, _) => 0,
        (Some(at), true) => (at + 1).min(last),
        (Some(at), false) => at.saturating_sub(1),
    };
    (Some(next) != at).then_some(next)
}

fn pages(event: PagesEvent) -> Act {
    Act::app(AppEvent::Pages(event))
}

struct Shape {
    side: bool,
    details: bool,
    size: Vec2,
    list: f32,
    body: f32,
    main: f32,
}

fn shaped(kit: &Kit, viewport: egui::Rect) -> Shape {
    let c = &kit.c;
    let inset = c.catalogue_inset + c.catalogue_inset;
    let size = Vec2::new(c.catalogue_max_width.min((viewport.width() - inset).max(c.catalogue_min_width)), c.catalogue_max_height.min((viewport.height() - inset).max(c.catalogue_min_height)));
    let side = viewport.width() >= c.catalogue_side_below;
    let details = viewport.width() >= c.catalogue_details_below;
    let main = size.x - if side { c.catalogue_side_width } else { 0.0 };
    Shape { side, details, size, list: if details { c.catalogue_list_width } else { main }, body: size.y - c.catalogue_head_height, main }
}

fn flash_left(at: f64, now: f64, ms: u32) -> Option<std::time::Duration> {
    let lasts = std::time::Duration::from_millis(u64::from(ms));
    let gone = now - at;
    (gone < lasts.as_secs_f64()).then(|| lasts.saturating_sub(std::time::Duration::from_secs_f64(gone.max(0.0))))
}

fn wanted(chosen: GalleryColumns) -> usize {
    chosen.count()
}

pub fn fitting(width: f32, kit: &Kit) -> usize {
    let c = &kit.c;
    let room = width - c.catalogue_gallery_pad - c.catalogue_gallery_pad + c.catalogue_gallery_gap_x;
    (room / (c.catalogue_tile_min_width + c.catalogue_gallery_gap_x)).floor().max(1.0) as usize
}

pub fn columns(chosen: GalleryColumns, width: f32, kit: &Kit) -> usize {
    wanted(chosen).min(fitting(width, kit))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnFace {
    pub text: &'static str,
    pub name: &'static str,
    pub choice: Option<GalleryColumns>,
    pub fits: bool,
    pub shown: bool,
}

pub fn column_faces(chosen: GalleryColumns, fits: usize) -> Vec<ColumnFace> {
    let shown = wanted(chosen).min(fits);
    let one = (fits < GalleryColumns::Two.count()).then_some(ColumnFace { text: ONE, name: ONE_PER_ROW, choice: None, fits: true, shown: true });
    one.into_iter()
        .chain([(TWO, TWO_PER_ROW, GalleryColumns::Two), (THREE, THREE_PER_ROW, GalleryColumns::Three)].map(|(text, name, choice)| {
            let count = wanted(choice);
            ColumnFace { text, name, choice: Some(choice), fits: count <= fits, shown: count == shown }
        }))
        .collect()
}

fn inside(rect: egui::Rect, view: egui::Rect) -> bool {
    rect.width() >= 1.0 && rect.height() >= 1.0 && view.contains_rect(rect)
}

pub(crate) fn search_id() -> Id {
    Id::new("picker query")
}

pub use app_base::ui_types::MapStill;

pub struct Offer<'a> {
    pub unavailable: &'a BTreeMap<ViewRef, String>,
    pub map: Option<&'a MapStill>,
}

fn cover_uv(image: [u32; 2], frame: Vec2) -> egui::Rect {
    let (image, frame) = (image[0].max(1) as f32 / image[1].max(1) as f32, frame.x.max(1.0) / frame.y.max(1.0));
    let (w, h) = if image > frame { (frame / image, 1.0) } else { (1.0, image / frame) };
    let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    egui::Rect::from_center_size(whole.center(), Vec2::new(w, h))
}

pub fn modal(ctx: &egui::Context, kit: &Kit, app: &App, query: &str, chosen: Option<&ViewRef>, offer: &Offer<'_>, acts: &mut Vec<Act>) {
    let unavailable = offer.unavailable;
    let id = Id::new("add widgets");
    let session_id = id.with("session");
    let viewport = ctx.content_rect();
    let shape = shaped(kit, viewport);
    let look = app.settings().value().catalogue;
    let gallery = look.look == CatalogueLook::Gallery;
    let placed: &[Placement] = crate::arrange::editing(app).map_or(&[], |(draft, _)| draft);
    let catalogue = app.pages().catalogue();
    let all = cards(catalogue);
    let now = ctx.input(|input| input.time);
    let mut session = ctx.data(|data| data.get_temp::<Session>(session_id)).unwrap_or_default();
    let fresh = session.filter.is_none();
    if fresh {
        session.filter = Some(Filter::All);
        session.opened = placed.iter().map(|placement| placement.id).collect();
    }
    let mut filter = session.filter.clone().unwrap_or(Filter::All);
    let searching = !query.trim().is_empty();
    let matched: std::collections::HashMap<&str, Found> = all.iter().filter_map(|card| card.found(query).map(|found| (card.kind, found))).collect();
    let groups = listing(&all, query, &filter, placed);
    let shown: Vec<&Card<'_>> = groups.iter().flat_map(|(_, list)| list.iter().copied()).collect();
    let selected = chosen.and_then(|chosen| shown.iter().copied().find(|card| card.kind == chosen.kind)).or_else(|| shown.first().copied());
    let selected_view = selected.map(|card| card.view(chosen, unavailable));
    let total = matched.len();
    let on_page = all.iter().filter(|card| matched.contains_key(card.kind) && card.placed(placed) > 0).count();
    let compact = !shape.details && !gallery;
    if !compact || selected.is_none() {
        session.pane = Pane::List;
    }
    let added_left = session.added.as_ref().and_then(|(_, at)| flash_left(*at, now, kit.c.catalogue_added_ms));
    let readied_left = session.readied.as_ref().and_then(|(_, at)| flash_left(*at, now, kit.c.catalogue_added_ms));
    let added_kind = session.added.as_ref().filter(|_| added_left.is_some()).map(|(kind, _)| kind.clone());
    let readied = session.readied.as_ref().filter(|_| readied_left.is_some()).map(|(preset, _)| preset.clone());
    if let Some(left) = added_left.into_iter().chain(readied_left).min() {
        ctx.request_repaint_after(left);
    }
    let slot = |kind: &str| all.iter().position(|card| card.kind == kind).map_or(0, |at| u32::try_from(at + 1).unwrap_or(u32::MAX));

    let search_id = search_id();
    let mut events: Vec<PagesEvent> = Vec::new();
    let mut close = false;
    let mut flash: Option<String> = None;
    let mut ready_flash: Option<PresetId> = None;
    let mut chosen_look = look;
    let card_key = |kind: &str| id.with(("card", kind));
    match escape(session.pane, searching) {
        Escape::Back if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) => session.pane = Pane::List,
        Escape::Clear if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) => events.push(PagesEvent::Query(String::new())),
        _ => {}
    }
    if !gallery {
        let kinds: Vec<&str> = shown.iter().map(|card| card.kind).collect();
        if let Some(focused) = ctx.memory(egui::Memory::focused).filter(|focused| kinds.iter().any(|kind| card_key(kind) == *focused)) {
            ctx.memory_mut(|memory| memory.set_focus_lock_filter(focused, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
        }
        let down = ctx.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                Some(true)
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                Some(false)
            } else {
                None
            }
        });
        if let Some(next) = down.and_then(|down| stepped(&kinds, selected.map(|card| card.kind), down)) {
            let card = shown[next];
            events.push(PagesEvent::Pick(card.first(unavailable).view.clone()));
            if session.pane == Pane::List {
                ctx.memory_mut(|memory| {
                    memory.request_focus(card_key(card.kind));
                    memory.move_focus(egui::FocusDirection::None);
                });
            }
        }
    }
    let pane = session.pane;
    let mut next_pane = pane;

    let config = crate::menu::Modal { id, label: TITLE, width: shape.size.x, height: Some(shape.size.y), radius: Some(kit.c.catalogue_radius) };
    let whole = Style { align_items: AlignItems::STRETCH, ..grow(row(0.0)) };
    let preview_key = id.with("preview");
    let tile_key = |kind: &str| id.with(("tile", kind));
    let body_key = id.with("body");
    let mut typed: Option<String> = None;
    let mut layer = None;
    let out = crate::menu::modal(ctx, kit, &config, |m| m.boxed(whole, |m| {
        let c = m.kit.c;
        layer = Some(m.ui.layer_id());
        if shape.side {
            let side = Style { size: Size { width: length(c.catalogue_side_width), height: auto() }, padding: pad(c.catalogue_side_pad_x, c.catalogue_side_pad_y), flex_shrink: 0.0, ..column(1.0) };
            let radius = m.kit.tokens.radius.get(c.catalogue_radius);
            let at = m.add(side, Kind::Shape { fill: Some(c.row_hover_band), line: None, radius, corners: Corners::ROUND_LEFT });
            m.inside(at, |m| {
                m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: auto(), right: length(0.0), top: length(0.0), bottom: length(0.0) }, size: Size { width: length(c.control_stroke), height: auto() }, ..Default::default() }, Kind::Rule);
                typed = search_row(m, search_id, query, fresh, app.keymap().first(app_state::keys::Action::Search));
                m.space(c.catalogue_search_margin_bottom);
                let height = shape.size.y - c.catalogue_side_pad_y - c.catalogue_side_pad_y - c.catalogue_search_height - c.catalogue_search_margin_bottom;
                m.scroll(id.with("rail"), height, |m| {
                    if rail_row(m, id.with(("rail", "all")), Icon::Grid, ALL_WIDGETS, total, filter == Filter::All, false).clicked() {
                        filter = Filter::All;
                    }
                    if rail_row(m, id.with(("rail", "page")), Icon::Check, ON_THIS_PAGE, on_page, filter == Filter::OnPage, false).clicked() {
                        filter = Filter::OnPage;
                    }
                    m.rule();
                    let mut categories: Vec<&str> = Vec::new();
                    for card in &all {
                        if !categories.contains(&card.category) {
                            categories.push(card.category);
                        }
                    }
                    for category in categories {
                        let count = all.iter().filter(|card| card.category == category && matched.contains_key(card.kind)).count();
                        let active = matches!(&filter, Filter::Category(held) if held == category);
                        if rail_row(m, id.with(("rail", category)), crate::catalogue::category_icon(category), category, count, active, searching && count == 0).clicked() {
                            filter = Filter::Category(category.to_owned());
                        }
                    }
                });
            });
        }
        m.boxed(grow(column(0.0)), |m| {
            let head = Style { size: Size { width: auto(), height: length(c.catalogue_head_height) }, padding: taffy::Rect { left: length(c.catalogue_head_pad_left), right: length(c.catalogue_head_pad_right), top: length(0.0), bottom: length(0.0) }, ..row(c.catalogue_crumb_gap) };
            m.boxed(head, |m| {
                m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: length(0.0), top: auto(), bottom: length(0.0) }, size: Size { width: auto(), height: length(c.control_stroke) }, ..Default::default() }, Kind::Rule);
                m.text(TITLE, TypeRole::Body, c.overlay_quiet_ink);
                m.icon(Icon::ChevronRight, c.catalogue_crumb_icon_size, c.overlay_quiet_ink, false);
                m.label(&crumb(query, &filter), TypeRole::BodyStrong, c.overlay_ink, false);
                m.row(c.catalogue_switch_gap, |m| {
                    if gallery {
                        let held = column_faces(look.columns, fitting(shape.main, &m.kit));
                        let faces: Vec<Face<'_>> = held.iter().map(|face| Face { icon: None, text: face.text, name: face.name, fits: face.fits }).collect();
                        let shown = held.iter().position(|face| face.shown).unwrap_or(0);
                        if let Some(choice) = switch(m, id.with("columns"), COLUMNS, &faces, shown).and_then(|at| held[at].choice) {
                            chosen_look.columns = choice;
                        }
                    }
                    let faces = [Face { icon: Some(Icon::List), text: "", name: LIST, fits: true }, Face { icon: Some(Icon::Grid), text: "", name: GALLERY, fits: true }];
                    let picked = switch(m, id.with("look"), LAYOUT, &faces, usize::from(gallery));
                    if let Some(at) = picked {
                        chosen_look.look = if at == 0 { CatalogueLook::List } else { CatalogueLook::Gallery };
                    }
                });
                if m.icon_button_sized(id.with("close"), Icon::Close, crate::arrange::CLOSE_PICKER, IconButton { hit: c.catalogue_close_size, glyph: c.catalogue_close_glyph_size }, false, Availability::Open).clicked() {
                    close = true;
                }
            });
            let mut height = shape.body;
            if !shape.side {
                m.boxed(Style { padding: taffy::Rect { left: length(c.catalogue_list_pad_left), right: length(c.catalogue_list_pad_right), top: length(c.catalogue_list_pad_y), bottom: length(0.0) }, ..column(0.0) }, |m| typed = search_row(m, search_id, query, fresh, app.keymap().first(app_state::keys::Action::Search)));
                height -= c.catalogue_list_pad_y + c.catalogue_search_height;
            }
            let titled = headings(query, &filter);
            let empty = |m: &mut Menu<'_>| {
                if shown.is_empty() {
                    let empty = if searching { format!("{NOTHING_FOUND} “{}”", query.trim()) } else { NOTHING_ON_PAGE.to_owned() };
                    m.note(&empty);
                }
            };
            let heading = |m: &mut Menu<'_>, category: &str| {
                m.boxed(Style { padding: taffy::Rect { left: length(c.catalogue_heading_pad_x), right: length(c.catalogue_heading_pad_x), top: length(0.0), bottom: length(c.catalogue_heading_pad_bottom) }, ..row(0.0) }, |m| m.group(category));
            };
            if gallery {
                let at = m.keyed(body_key, Style { size: Size { width: auto(), height: length(height) }, flex_shrink: 0.0, ..column(0.0) }, Kind::Box);
                m.inside(at, |m| {
                    m.scroll(id.with("gallery"), height, |m| {
                        let count = columns(look.columns, shape.main, &m.kit);
                        let width = ((shape.main - c.catalogue_gallery_pad - c.catalogue_gallery_pad - c.catalogue_gallery_gap_x * (count as f32 - 1.0)) / count as f32).floor();
                        let preview = (width * c.catalogue_preview_ratio).floor();
                        m.boxed(Style { padding: pad(c.catalogue_gallery_pad, c.catalogue_gallery_pad), ..column(c.catalogue_gallery_gap_y) }, |m| {
                            empty(m);
                            for (category, list) in &groups {
                                if titled {
                                    heading(m, category);
                                }
                                for line in list.chunks(count) {
                                    m.boxed(Style { align_items: AlignItems::FLEX_START, ..row(c.catalogue_gallery_gap_x) }, |m| {
                                        for card in line {
                                            let ticked = added_kind.as_deref() == Some(card.kind);
                                            if tile(m, id.with(("tile add", card.kind)), tile_key(card.kind), card, query, matched.get(card.kind), card.placed(placed), Vec2::new(width, preview), ticked, offer) {
                                                events.push(PagesEvent::Add(card.first(unavailable).view.clone()));
                                                flash = Some(card.kind.to_owned());
                                            }
                                        }
                                    });
                                }
                            }
                        });
                    });
                });
                return;
            }
            m.boxed(Style { size: Size { width: auto(), height: length(height) }, align_items: AlignItems::STRETCH, ..row(0.0) }, |m| {
                let in_place = compact && pane == Pane::Details;
                if !in_place {
                    let list = if shape.details { Style { size: Size { width: length(shape.list), height: auto() }, flex_shrink: 0.0, ..column(0.0) } } else { grow(column(0.0)) };
                    m.boxed(list, |m| {
                        m.scroll(id.with("cards"), height, |m| {
                            let inner = Style { padding: taffy::Rect { left: length(c.catalogue_list_pad_left), right: length(c.catalogue_list_pad_right), top: length(c.catalogue_list_pad_y), bottom: length(c.catalogue_list_pad_y) }, ..column(c.catalogue_card_gap) };
                            m.boxed(inner, |m| {
                                empty(m);
                                for (category, list) in &groups {
                                    if titled {
                                        heading(m, category);
                                    }
                                    for card in list {
                                        let is_selected = selected.is_some_and(|held| held.kind == card.kind);
                                        let view = if is_selected { selected_view.unwrap_or_else(|| card.first(unavailable)) } else { card.first(unavailable) };
                                        let ticked = added_kind.as_deref() == Some(card.kind);
                                        let did = card_row(m, card_key(card.kind), card, query, matched.get(card.kind), is_selected, ticked, card.placed(placed), unavailable);
                                        if did.picked && !is_selected {
                                            events.push(PagesEvent::Pick(card.first(unavailable).view.clone()));
                                        }
                                        if did.picked {
                                            next_pane = clicked(pane, compact);
                                        }
                                        if did.added && addable(view, unavailable) {
                                            events.push(PagesEvent::Add(view.view.clone()));
                                            flash = Some(card.kind.to_owned());
                                        }
                                    }
                                }
                            });
                        });
                    });
                }
                if shape.details || in_place {
                    let details = Style { padding: pad(c.catalogue_details_pad, c.catalogue_details_pad), flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), min_size: Size { width: length(0.0), height: auto() }, ..column(c.catalogue_details_gap) };
                    m.boxed(details, |m| {
                        if shape.details {
                            m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: auto(), top: length(0.0), bottom: length(0.0) }, size: Size { width: length(c.control_stroke), height: auto() }, ..Default::default() }, Kind::Rule);
                        }
                        let width = if shape.details { shape.main - shape.list } else { shape.main } - c.catalogue_details_pad - c.catalogue_details_pad;
                        let tall = (width * c.catalogue_preview_ratio).min((height - c.catalogue_details_pad - c.catalogue_details_pad) * c.catalogue_preview_max_ratio).floor();
                        if let (Some(card), Some(view)) = (selected, selected_view) {
                            let held = Held { placed: card.placed(placed), readied: readied.as_ref(), added: added_kind.as_deref() == Some(card.kind), back: in_place };
                            let did = details_pane(m, id, preview_key, card, view, catalogue, offer, &held, Vec2::new(width, tall));
                            events.extend(did.events);
                            if did.added {
                                flash = Some(card.kind.to_owned());
                            }
                            if did.back {
                                next_pane = Pane::List;
                            }
                            ready_flash = did.readied;
                        }
                    });
                }
            });
        });
    }));
    close |= out.dismissed;

    let mut live: Vec<Preview> = Vec::new();
    if gallery {
        if let Some(view) = out.rect_of(body_key) {
            for card in shown.iter().filter(|card| card.available(unavailable) && !card.views[0].map) {
                if let Some(rect) = out.whole_rect_of(tile_key(card.kind)).filter(|rect| inside(*rect, view)) {
                    live.push(Preview { placement: crate::dashboard::preview(slot(card.kind)), view: card.first(unavailable).view.clone(), rect });
                }
            }
        }
    } else if let (Some(view), Some(rect)) = (selected_view.filter(|view| (shape.details || pane == Pane::Details) && addable(view, unavailable) && !view.map), out.rect_of(preview_key)) {
        live.push(Preview { placement: crate::dashboard::preview(0), view: view.view.clone(), rect });
    }
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(previews_id(), Shown { previews: live, pass }));
    if let (Some(MapStill::Shown { texture, size, .. }), Some(layer)) = (offer.map, layer) {
        let painter = ctx.layer_painter(layer);
        let inset = kit.c.control_stroke;
        let paint = |rect: egui::Rect, clip: egui::Rect| {
            let rect = rect.shrink(inset);
            painter.with_clip_rect(clip).image(*texture, rect, cover_uv(*size, rect.size()), egui::Color32::WHITE);
        };
        if gallery {
            if let Some(view) = out.rect_of(body_key) {
                for card in shown.iter().filter(|card| card.available(unavailable) && card.views[0].map) {
                    if let Some(rect) = out.whole_rect_of(tile_key(card.kind)).filter(|rect| rect.intersects(view)) {
                        paint(rect, view);
                    }
                }
            }
        } else if let (Some(_), Some(rect)) = (selected_view.filter(|view| (shape.details || pane == Pane::Details) && addable(view, unavailable) && view.map), out.rect_of(preview_key)) {
            paint(rect, rect);
        }
    }

    if let Some(text) = typed {
        if !matches!(filter, Filter::OnPage) && query.trim().is_empty() {
            filter = Filter::All;
        }
        acts.push(pages(PagesEvent::Query(text)));
    }
    if chosen_look != look {
        acts.push(crate::chrome::changed_settings(app, |settings| settings.catalogue = chosen_look));
    }
    if let Some(kind) = flash {
        session.added = Some((kind, now));
    }
    if let Some(preset) = ready_flash {
        session.readied = Some((preset, now));
    }
    session.filter = Some(filter);
    session.pane = next_pane;
    acts.extend(events.into_iter().map(pages));
    if close {
        if let Some(placement) = newest(&session.opened, placed) {
            crate::arrange::reveal(ctx, placement);
        }
        ctx.data_mut(|data| {
            data.remove::<Session>(session_id);
            data.remove::<Shown>(previews_id());
        });
        crate::menu::modal::closed(ctx, id);
        acts.push(pages(PagesEvent::Back));
    } else {
        ctx.data_mut(|data| data.insert_temp(session_id, session));
    }
}

struct Face<'a> {
    icon: Option<Icon>,
    text: &'a str,
    name: &'a str,
    fits: bool,
}

fn switch(m: &mut Menu<'_>, id: Id, name: &str, faces: &[Face<'_>], selected: usize) -> Option<usize> {
    let labels: Vec<&str> = faces.iter().map(|face| if face.icon.is_some() { face.name } else { face.text }).collect();
    let icons: Vec<Icon> = faces.iter().filter_map(|face| face.icon).collect();
    let tips: Vec<String> = faces.iter().map(|face| if face.fits { face.name.to_owned() } else { format!("{} · {NEEDS_WIDER}", face.name) }).collect();
    let tips: Vec<&str> = tips.iter().map(String::as_str).collect();
    let held: Vec<usize> = faces.iter().enumerate().filter(|(_, face)| !face.fits).map(|(at, _)| at).collect();
    let icons = if icons.len() == faces.len() { icons.as_slice() } else { &[] };
    m.segments(id, &Segments::new(name, &labels, Some(selected)).tips(&tips).held(&held).icons(icons))
}

#[expect(clippy::too_many_arguments, reason = "a gallery tile draws its kind, the query and what it matched, its page count and its preview slot")]
fn tile(m: &mut Menu<'_>, id: Id, key: Id, card: &Card<'_>, query: &str, found: Option<&Found>, placed: usize, size: Vec2, ticked: bool, offer: &Offer<'_>) -> bool {
    let c = m.kit.c;
    let available = card.available(offer.unavailable);
    let still = offer.map.filter(|_| card.views[0].map);
    let control = m.kit.tokens.radius.get(c.control_radius);
    let mut added = false;
    m.boxed(Style { size: Size { width: length(size.x), height: auto() }, ..column(c.catalogue_tile_gap) }, |m| {
        let face = Style { size: sq(size.x, size.y), ..centred(column(c.catalogue_section_gap)) };
        if available {
            let at = m.keyed(key, face, Kind::Shape { fill: Some(c.row_hover_band), line: Some(c.control_line), radius: control, corners: Corners::ROUND });
            if !matches!(still, Some(MapStill::Shown { .. })) {
                m.inside(at, |m| m.icon(card.glyph(), c.catalogue_preview_glyph_size, c.overlay_quiet_ink, false));
            }
        } else {
            let at = m.keyed(key, face, Kind::Hatch { radius: control });
            m.inside(at, |m| m.text(NOT_IN_RECORDING, TypeRole::LabelStrong, c.warning_ink));
        }
        m.boxed(Style { padding: pad(c.catalogue_heading_pad_x, 0.0), ..row(c.catalogue_card_inner_gap) }, |m| {
            m.boxed(grow(column(c.catalogue_card_text_gap)), |m| {
                marked(m, card.title, query, 0, TypeRole::BodyStrong, c.overlay_ink, !available);
                m.row(c.catalogue_card_sub_gap, |m| {
                    sub_line(m, card, query, found);
                    if placed > 0 {
                        let note = if placed > 1 { format!("{ON_THIS_PAGE_SHORT} ×{placed}") } else { ON_THIS_PAGE_SHORT.to_owned() };
                        m.text(&note, TypeRole::LabelStrong, c.catalogue_mark_ink);
                    }
                });
                if let Some(still) = still.filter(|_| available) {
                    m.note(&still.caption());
                }
            });
            if available {
                let add = m.button_as(id, ButtonKind::Secondary, ButtonSize::Small, Some(if ticked { Icon::Check } else { Icon::Plus }), ADD, true);
                let name = format!("Add {}", card.title);
                add.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name.as_str()));
                added = add.clicked();
            }
        });
    });
    added
}

fn search_row(m: &mut Menu<'_>, id: Id, query: &str, fresh: bool, search_key: Option<app_state::keys::Chord>) -> Option<String> {
    let mut text = query.to_owned();
    let found = m.search(id, &mut text, crate::arrange::FIND_VIEW, SEARCH, search_key);
    if fresh {
        found.field.request_focus();
    }
    (text != query).then_some(text)
}

fn rail_row(m: &mut Menu<'_>, id: Id, icon: Icon, label: &str, count: usize, active: bool, faded: bool) -> egui::Response {
    let c = m.kit.c;
    let style = Style { size: Size { width: auto(), height: length(c.catalogue_rail_row_height) }, padding: pad(c.catalogue_rail_pad_x, 0.0), ..row(c.catalogue_rail_gap) };
    let state = RowState { selected: active, availability: Availability::held_if(faded, ""), ..RowState::default() };
    let (response, ()) = m.menu_row(id, &state, style, |m, _| {
        m.icon(icon, c.catalogue_rail_icon_size, c.overlay_quiet_ink, faded);
        let (role, ink) = if active { (TypeRole::BodyStrong, c.overlay_ink) } else { (TypeRole::Body, c.overlay_quiet_ink) };
        m.label(label, role, ink, faded);
        m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: count.to_string(), role: TypeRole::Label, ink: c.overlay_quiet_ink, lines: Lines::One, dim: faded });
    });
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, !faded, label);
        info.selected = active.then_some(true);
        info
    });
    response
}

struct CardDid {
    picked: bool,
    added: bool,
}

fn marked(m: &mut Menu<'_>, text: &str, query: &str, from: usize, role: TypeRole, ink: ColourRole, dim: bool) {
    let c = m.kit.c;
    let space = (m.width("a a", role) - m.width("aa", role)).max(1.0);
    let found: Vec<Range<usize>> = marks(&text[from..], query).into_iter().map(|hit| hit.start + from..hit.end + from).collect();
    let mark_radius = m.kit.tokens.radius.get(c.catalogue_mark_radius);
    let wrap = Style { flex_wrap: FlexWrap::Wrap, gap: Size { width: length(space), height: length(0.0) }, align_self: Some(AlignSelf::STRETCH), ..row(0.0) };
    m.boxed(wrap, |m| {
        let mut start = 0;
        for word in text.split(' ') {
            let span = start..start + word.len();
            start = span.end + 1;
            if word.is_empty() {
                continue;
            }
            let inside: Vec<Range<usize>> = found.iter().filter(|hit| hit.start < span.end && hit.end > span.start).map(|hit| hit.start.max(span.start)..hit.end.min(span.end)).collect();
            if inside.is_empty() {
                m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: word.to_owned(), role, ink, lines: Lines::One, dim });
                continue;
            }
            m.row(0.0, |m| {
                let mut at = span.start;
                for hit in inside {
                    if hit.start > at {
                        m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: text[at..hit.start].to_owned(), role, ink, lines: Lines::One, dim });
                    }
                    let band = m.add(Style { padding: pad(c.catalogue_mark_pad_x, 0.0), ..row(0.0) }, Kind::Shape { fill: Some(c.placeholder_band), line: None, radius: mark_radius, corners: Corners::ROUND });
                    m.inside(band, |m| {
                        m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: text[hit.clone()].to_owned(), role, ink: c.catalogue_mark_ink, lines: Lines::One, dim });
                    });
                    at = hit.end;
                }
                if at < span.end {
                    m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: text[at..span.end].to_owned(), role, ink, lines: Lines::One, dim });
                }
            });
        }
    });
}

#[expect(clippy::too_many_arguments, reason = "one card draws its kind, the query and what it matched, its page count and its live states")]
fn card_row(m: &mut Menu<'_>, id: Id, card: &Card<'_>, query: &str, found: Option<&Found>, selected: bool, ticked: bool, placed: usize, unavailable: &BTreeMap<ViewRef, String>) -> CardDid {
    let c = m.kit.c;
    let available = card.available(unavailable);
    let style = Style {
        min_size: Size { width: auto(), height: length(c.catalogue_card_min_height) },
        padding: taffy::Rect { left: length(c.catalogue_card_pad_left), right: length(c.catalogue_card_pad_right), top: length(c.catalogue_card_pad_y), bottom: length(c.catalogue_card_pad_y) },
        ..row(c.catalogue_card_inner_gap)
    };
    let mut added = false;
    let (response, ()) = m.hit(id, Look::Card { selected }, Sense::click(), style, |m, response| {
        let chip = m.kit.tokens.radius.get(c.chip_radius);
        let tile_band = if selected { c.primary_band } else { c.row_selected_band };
        let tile = m.add(Style { size: sq(c.catalogue_glyph_tile_size, c.catalogue_glyph_tile_size), ..centred(row(0.0)) }, Kind::Shape { fill: Some(tile_band), line: None, radius: chip, corners: Corners::ROUND });
        m.inside(tile, |m| m.icon(card.glyph(), c.catalogue_glyph_size, if selected { c.primary_ink } else { c.overlay_quiet_ink }, !available));
        m.boxed(grow(column(c.catalogue_card_text_gap)), |m| {
            marked(m, card.title, query, 0, TypeRole::BodyStrong, c.overlay_ink, !available);
            m.row(c.catalogue_card_sub_gap, |m| {
                if available {
                    sub_line(m, card, query, found);
                    if placed > 0 {
                        let note = if placed > 1 { format!("{ON_THIS_PAGE_SHORT} ×{placed}") } else { ON_THIS_PAGE_SHORT.to_owned() };
                        m.text(&note, TypeRole::LabelStrong, c.catalogue_mark_ink);
                    }
                } else {
                    m.label(NOT_IN_RECORDING, TypeRole::Label, c.warning_ink, false);
                }
            });
        });
        let size = c.catalogue_quick_add_size;
        if available && (response.contains_pointer() || selected || ticked) {
            let label = format!("Add {}", card.title);
            let quick = m.icon_button_sized(id.with("quick add"), if ticked { Icon::Check } else { Icon::Plus }, &label, IconButton { hit: size, glyph: c.catalogue_quick_add_glyph_size }, false, Availability::Open);
            added = quick.clicked();
        } else {
            m.add(fixed(size, size), Kind::Box);
        }
    });
    let name = if available { card.title.to_owned() } else { format!("{} · {NOT_IN_RECORDING}", card.title) };
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, true, name.as_str());
        info.selected = selected.then_some(true);
        info
    });
    let entered = response.has_focus() && m.ui.input(|input| input.key_pressed(egui::Key::Enter));
    CardDid { picked: response.clicked(), added: available && (added || response.double_clicked() || entered) }
}

pub const ON_THIS_PAGE_SHORT: &str = "On Page";

fn sub_line(m: &mut Menu<'_>, card: &Card<'_>, query: &str, found: Option<&Found>) {
    let c = m.kit.c;
    let (line, from) = card.line(found, c.catalogue_card_views_count as usize);
    if query.trim().is_empty() {
        m.label(&line, TypeRole::Label, c.overlay_quiet_ink, false);
    } else {
        m.boxed(grow(column(0.0)), |m| marked(m, &line, query, from, TypeRole::Label, c.overlay_quiet_ink, false));
    }
}

struct DetailsDid {
    events: Vec<PagesEvent>,
    added: bool,
    readied: Option<PresetId>,
    back: bool,
}

struct Held<'a> {
    placed: usize,
    readied: Option<&'a PresetId>,
    added: bool,
    back: bool,
}

#[expect(clippy::too_many_arguments, reason = "the details pane shows one card's chosen view, its ready-mades and the preview slot the dashboard fills")]
fn details_pane(m: &mut Menu<'_>, id: Id, preview_key: Id, card: &Card<'_>, view: &ViewEntry, catalogue: &Catalogue, offer: &Offer<'_>, held: &Held<'_>, preview: Vec2) -> DetailsDid {
    let c = m.kit.c;
    let unavailable = offer.unavailable;
    let mut did = DetailsDid { events: Vec::new(), added: false, readied: None, back: false };
    let why = unavailable.get(&view.view);
    let still = offer.map.filter(|_| view.map && why.is_none());
    let control = m.kit.tokens.radius.get(c.control_radius);
    let slot = Style { size: sq(preview.x, preview.y), flex_shrink: 0.0, ..centred(column(c.catalogue_section_gap)) };
    if why.is_some() {
        let at = m.keyed(preview_key, slot, Kind::Hatch { radius: control });
        m.inside(at, |m| m.text(NOT_IN_RECORDING, TypeRole::LabelStrong, c.warning_ink));
    } else {
        let at = m.keyed(preview_key, slot, Kind::Shape { fill: Some(c.row_hover_band), line: Some(c.control_line), radius: control, corners: Corners::ROUND });
        if !matches!(still, Some(MapStill::Shown { .. })) {
            m.inside(at, |m| m.icon(card.glyph(), c.catalogue_preview_glyph_size, c.overlay_quiet_ink, false));
        }
    }
    if let Some(still) = still {
        m.note(&still.caption());
    }
    m.row(c.catalogue_title_gap, |m| {
        if held.back && m.icon_button(id.with("back"), Icon::ChevronLeft, BACK, false, Availability::Open).clicked() {
            did.back = true;
        }
        m.text(card.title, c.heading_font, c.overlay_ink);
        m.text(card.category, TypeRole::Body, c.overlay_quiet_ink);
    });
    if card.views.len() > 1 {
        m.column(c.catalogue_section_gap, |m| {
            m.group(VIEW);
            let labels: Vec<&str> = card.views.iter().map(|entry| view_label(entry)).collect();
            let current = card.views.iter().position(|entry| entry.view == view.view);
            if let Some(index) = m.segments(id.with(("view", card.kind)), &Segments::new(VIEW, &labels, current).full())
                && Some(index) != current
            {
                did.events.push(PagesEvent::Pick(card.views[index].view.clone()));
            }
        });
    }
    let ready = ready_made(catalogue, card.kind);
    if !ready.is_empty() {
        m.column(c.catalogue_section_gap, |m| {
            m.group(READY_MADE);
            for preset in ready {
                let usable = !unavailable.contains_key(&preset.view);
                let style = Style { size: Size { width: auto(), height: length(c.catalogue_ready_height) }, padding: pad(c.catalogue_ready_pad_x, 0.0), ..row(m.kit.menu.gap) };
                let ticked = held.readied == Some(&preset.id);
                let state = RowState { availability: Availability::held_if(!usable, ""), ..RowState::default() };
                let (response, ()) = m.menu_row(id.with(("ready", preset.id.0.as_str())), &state, style, |m, _| {
                    m.label(&preset.title, TypeRole::Body, c.overlay_ink, !usable);
                    m.icon(if ticked { Icon::Check } else { Icon::Plus }, c.catalogue_ready_glyph_size, c.overlay_quiet_ink, !usable);
                });
                let name = format!("Add {}", preset.title);
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, usable, name.as_str()));
                if usable && response.clicked() {
                    did.events.push(PagesEvent::AddPreset(preset.id.clone()));
                    did.readied = Some(preset.id.clone());
                }
            }
        });
    }
    m.filler();
    m.row(m.kit.menu.gap, |m| {
        match (why, held.placed) {
            (Some(why), _) => {
                let (held, ()) = m.hit(egui::Id::new(("widget unavailable", why)), Look::Bare, egui::Sense::hover() | egui::Sense::focusable_noninteractive(), grow(row(0.0)), |m, _| m.label(UNAVAILABLE, TypeRole::Label, c.warning_ink, false));
                held.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, UNAVAILABLE));
                m.ctx().accesskit_node_builder(held.id, |node| node.set_description(why.as_str()));
                crate::components::reason_tip(held, &m.kit, why);
            }
            (None, 0) => m.label("", TypeRole::Label, c.overlay_quiet_ink, false),
            (None, 1) => m.label(ON_THIS_PAGE, TypeRole::Label, c.overlay_quiet_ink, false),
            (None, n) => m.label(&format!("{ON_THIS_PAGE} ×{n}"), TypeRole::Label, c.overlay_quiet_ink, false),
        }
        let can = why.is_none();
        let add = if held.added {
            m.button_as(id.with("add"), ButtonKind::Secondary, ButtonSize::Regular, Some(Icon::Check), ADDED, can)
        } else {
            m.button_as(id.with("add"), ButtonKind::Primary, ButtonSize::Regular, Some(Icon::Plus), crate::arrange::ADD_WIDGET, can)
        };
        if can && add.clicked() {
            did.events.push(PagesEvent::Add(view.view.clone()));
            did.added = true;
        }
    });
    did
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use app_state::layout::{PlacementId, ViewRef};

    use super::{Escape, Filter, Found, Pane, cards, clicked, crumb, escape, headings, listing, marks, newest, ready_made, stepped, view_label};

    #[test]
    fn the_catalogue_offers_one_card_per_widget_kind_with_its_views_in_order() {
        let catalogue = crate::catalogue::build();
        let all = cards(&catalogue);
        let kinds: BTreeSet<&str> = catalogue.views.iter().map(|entry| entry.view.kind.as_str()).collect();
        assert_eq!(all.len(), kinds.len(), "one card per kind, not per view or preset");
        assert_eq!(all.iter().map(|card| card.views.len()).sum::<usize>(), catalogue.views.len(), "every view sits on its kind's card");
        assert!(all.iter().any(|card| card.kind == "map"), "the campaign map is a card too");
        let army = all.iter().find(|card| card.kind == "army-size").expect("army size is a widget");
        let order: Vec<&str> = army.views.iter().map(|entry| entry.view.view.as_str()).collect();
        assert_eq!(order, ["race", "lines", "mix", "breakdown", "table"], "views follow the catalogue's view order");
        let shown = scene_style::FamilyStyles::at(scene_style::Scale::ONE).chrome.catalogue_card_views_count as usize;
        assert!(army.views_line(shown).ends_with(" · 2 More"), "{}", army.views_line(shown));
        let mut seen = BTreeSet::new();
        for card in &all {
            assert!(seen.insert(card.kind), "{} has one card", card.kind);
            assert!(card.views.iter().all(|entry| entry.title == card.title && entry.category == card.category), "a kind's views share its title and category");
        }
    }

    #[test]
    fn search_matches_titles_and_view_labels_and_groups_results_by_category() {
        let catalogue = crate::catalogue::build();
        let all = cards(&catalogue);
        let found = listing(&all, "casualt", &Filter::All, &[]);
        assert!(!found.is_empty());
        for (category, list) in &found {
            assert!(list.iter().all(|card| card.category == *category), "each group holds only its own category");
        }
        let categories: Vec<&str> = found.iter().map(|(category, _)| *category).collect();
        let unique: BTreeSet<&str> = categories.iter().copied().collect();
        assert_eq!(categories.len(), unique.len(), "a category heads one group");
        assert!(found.iter().flat_map(|(_, list)| list).all(|card| card.found("casualt").is_some()));
        assert!(found.iter().flat_map(|(_, list)| list).any(|card| card.found("casualt") == Some(Found::Named)), "a title or view label match is a plain match");

        let by_label = all.iter().find(|card| card.views.iter().any(|entry| view_label(entry) == "Butterfly") && marks(card.title, "butterfly").is_empty()).expect("a widget with a Butterfly view whose title doesn't say so");
        let hits = listing(&all, "BUTTER", &Filter::All, &[]);
        assert!(hits.iter().flat_map(|(_, list)| list).any(|card| card.kind == by_label.kind), "a view label finds its widget, ignoring case");

        assert_eq!(marks("Casualties Breakdown", "casualt").first(), Some(&(0..7)));
        assert_eq!(marks("Army Size", "army s").first(), Some(&(0..6)));
        assert_eq!(marks("Army Size", "a").len(), 1, "a match is counted once");
        assert!(marks("Army Size", "").is_empty());
        assert!(listing(&all, "zzzz", &Filter::All, &[]).is_empty());

        let army = all.iter().find(|card| card.kind == "army-size").expect("army size is a widget");
        assert!(marks(army.title, "manpower").is_empty() && army.views.iter().all(|entry| marks(view_label(entry), "manpower").is_empty()), "army size names no manpower in its title or views");
        let measure = army.found("manpower");
        assert_eq!(measure, Some(Found::Measure(vec!["Fielded Manpower"])), "a measure name finds its widget");
        assert!(listing(&all, "manpower", &Filter::Category("Army".into()), &[]).iter().flat_map(|(_, list)| list).any(|card| card.kind == "army-size"));
        let (line, from) = army.line(measure.as_ref(), scene_style::FamilyStyles::at(scene_style::Scale::ONE).chrome.catalogue_card_views_count as usize);
        assert_eq!((line.as_str(), &line[from..]), ("Measure: Fielded Manpower", "Fielded Manpower"), "the match takes the views line's place");
        assert_eq!(marks(&line[from..], "manpower").first(), Some(&(8..16)));

        let exiles = all.iter().find(|card| card.kind == "governments-in-exile").expect("governments in exile is a widget");
        let figure = exiles.found("manpower cap");
        assert_eq!(figure, Some(Found::Figure(vec!["Manpower Cap"])), "a figure name from the datasets it reads finds its widget");
        let shown = scene_style::FamilyStyles::at(scene_style::Scale::ONE).chrome.catalogue_card_views_count as usize;
        assert_eq!(exiles.line(figure.as_ref(), shown).0, "Figure: Manpower Cap");
        assert_eq!(exiles.line(Some(&Found::Named), shown).0, exiles.views_line(shown), "a name or view match keeps the views line");
        let names = crate::catalogue::names("governments-in-exile").expect("every kind is indexed");
        assert!(names.figures.iter().all(|name| !name.contains('-') && name.chars().next().is_some_and(char::is_uppercase)), "figures are labels, never column keys: {:?}", names.figures);
        assert_eq!(crumb("casualt", &Filter::Category("Army".into())), "Results For “casualt”");
        assert_eq!(crumb("", &Filter::Category("Army".into())), "Army");
        assert!(!headings("", &Filter::Category("Army".into())), "browsing one category needs no heading");
        assert!(headings("casualt", &Filter::Category("Army".into())) && headings("", &Filter::All));
    }

    #[test]
    fn up_and_down_move_the_selection_through_the_visible_list_across_category_headings() {
        let catalogue = crate::catalogue::build();
        let all = cards(&catalogue);
        let groups = listing(&all, "", &Filter::All, &[]);
        assert!(groups.len() > 1);
        let kinds: Vec<&str> = groups.iter().flat_map(|(_, list)| list.iter().map(|card| card.kind)).collect();
        let last_of_first = groups[0].1.last().unwrap().kind;
        let at = kinds.iter().position(|kind| *kind == last_of_first).unwrap();
        assert_eq!(stepped(&kinds, Some(last_of_first), true), Some(at + 1), "down crosses the heading into the next category");
        assert_eq!(groups[1].1[0].kind, kinds[at + 1]);
        assert_eq!(stepped(&kinds, Some(kinds[at + 1]), false), Some(at), "and up comes back");
        assert_eq!(stepped(&kinds, Some(kinds[0]), false), None, "up wraps at neither end");
        assert_eq!(stepped(&kinds, Some(kinds[kinds.len() - 1]), true), None, "nor does down");
        assert_eq!(stepped(&kinds, None, true), Some(0));
        assert_eq!(stepped(&[], None, true), None);
    }

    #[test]
    fn in_a_compact_window_a_click_opens_the_details_in_place_and_back_or_esc_returns_to_the_list() {
        assert_eq!(clicked(Pane::List, true), Pane::Details, "below the details width a click opens the details in place of the list");
        assert_eq!(clicked(Pane::List, false), Pane::List, "a wide window keeps the list beside the details");
        assert_eq!(escape(Pane::Details, true), Escape::Back, "Esc goes back to the list first, even while searching");
        assert_eq!(escape(Pane::List, true), Escape::Clear);
        assert_eq!(escape(Pane::List, false), Escape::Close);
    }

    #[test]
    fn unavailable_widgets_stay_listed_but_cannot_be_added() {
        let catalogue = crate::catalogue::build();
        let all = cards(&catalogue);
        let army = all.iter().find(|card| card.kind == "army-size").unwrap();
        let mut unavailable: BTreeMap<ViewRef, String> = army.views.iter().map(|entry| (entry.view.clone(), "not recorded".to_owned())).collect();
        assert!(!army.available(&unavailable));
        assert!(!super::addable(army.first(&unavailable), &unavailable), "no view of an unavailable widget can be added");
        let army_page = listing(&all, "", &Filter::Category("Army".into()), &[]);
        assert!(army_page.iter().flat_map(|(_, list)| list).any(|card| card.kind == "army-size"), "it stays in place");
        unavailable.remove(&army.views[1].view);
        assert!(army.available(&unavailable));
        assert_eq!(army.first(&unavailable).view, army.views[1].view, "the first view the recording can fill is the one offered");
    }

    #[test]
    fn ready_mades_set_an_option_and_the_newest_added_widget_is_found() {
        let catalogue = crate::catalogue::build();
        assert!(ready_made(&catalogue, "army-size").is_empty(), "a view-only preset is not a ready-made");
        let navy = ready_made(&catalogue, "generals");
        assert_eq!(navy.iter().map(|preset| preset.title.as_str()).collect::<Vec<_>>(), ["Admirals"]);
        let view = ViewRef { kind: "generals".into(), view: "default".into() };
        let placements: Vec<_> = [3, 9, 12].into_iter().map(|id| catalogue.placement(&view, PlacementId(id), None).unwrap()).collect();
        let opened: BTreeSet<PlacementId> = [PlacementId(3)].into();
        assert_eq!(newest(&opened, &placements), Some(PlacementId(12)));
        assert_eq!(newest(&[3, 9, 12].map(PlacementId).into(), &placements), None);
    }

    #[test]
    fn a_map_still_covers_its_frame_and_says_why_it_is_not_live() {
        let wide = super::cover_uv([960, 540], egui::vec2(400.0, 400.0));
        assert!((wide.width() - 0.5625).abs() < 1e-4 && (wide.height() - 1.0).abs() < 1e-4 && (wide.center().x - 0.5).abs() < 1e-4, "{wide:?}");
        let tall = super::cover_uv([960, 540], egui::vec2(800.0, 300.0));
        assert!((tall.width() - 1.0).abs() < 1e-4 && tall.height() < 1.0, "{tall:?}");
        let shown = super::MapStill::Shown { texture: egui::TextureId::default(), size: [960, 540], hour: 0 };
        assert!(shown.caption().starts_with(super::MAP_STILL) && shown.caption().ends_with(super::MAP_LIVE_ON_PAGE));
        assert!(super::MapStill::Failed("the map is still loading".into()).caption().contains("the map is still loading"));
    }

    #[test]
    fn the_column_switch_shows_the_columns_drawn_and_holds_back_what_does_not_fit() {
        use app_state::settings::GalleryColumns::{Three, Two};
        let seen = |chosen, fits| super::column_faces(chosen, fits).iter().map(|face| (face.text, face.fits, face.shown)).collect::<Vec<_>>();
        assert_eq!(seen(Three, 3), [("2", true, false), ("3", true, true)]);
        assert_eq!(seen(Three, 2), [("2", true, true), ("3", false, false)], "three chosen but two fit: two is what is drawn, and three can't be chosen");
        assert_eq!(seen(Three, 1), [("1", true, true), ("2", false, false), ("3", false, false)], "one column is named even though it is never a choice");
        assert_eq!(seen(Two, 1), seen(Three, 1));
        assert_eq!(super::column_faces(Three, 1)[0].choice, None);
    }
}

#[cfg(test)]
mod catalogue_order_tests {
    #[test]
    fn the_catalogue_heads_its_groups_in_the_default_pages_order_and_lists_a_widgets_views_in_the_switchs_order() {
        let built = app_base::catalogue::build();
        let pages: Vec<&str> = built.pages.iter().map(|page| page.label.as_str()).collect();
        let all = crate::add_widgets::cards(&built);
        let heads = |query: &str| crate::add_widgets::listing(&all, query, &crate::add_widgets::Filter::All, &[]).into_iter().map(|(group, _)| group).collect::<Vec<_>>();
        assert_eq!(heads(""), pages, "the catalogue's headings follow the old app's category order, as the default pages do");
        let narrowed = heads("s");
        assert!(narrowed.len() < pages.len() || narrowed == pages);
        assert!(narrowed.iter().map(|group| pages.iter().position(|page| page == group).unwrap()).is_sorted(), "a search keeps that order: {narrowed:?}");
        let views_of = |kind: &str| all.iter().find(|card| card.kind == kind).map(|card| card.views.iter().map(|entry| entry.view.view.as_str()).collect::<Vec<_>>()).unwrap_or_default();
        for kind in ["army-size", "factories", "air-force-size", "territory"] {
            let kin = app_base::catalogue::kin(kind);
            let owned: Vec<String> = crate::arrange::own_views(kind).into_iter().map(|(view, _, _)| view.view).collect();
            assert_eq!(views_of(kind), kin.iter().map(|view| view.view).collect::<Vec<_>>(), "{kind}: the card lists its views in the switch's order");
            assert_eq!(owned, views_of(kind), "{kind}: the View tab lists them in that order too");
        }
        let factories: Vec<&str> = app_base::catalogue::kin("factories").iter().map(|view| view.view).collect();
        assert_eq!(factories, ["race", "lines", "mix", "country"], "Factories reads Race, Lines, Mix as the old app did, then the view it did not have");
    }
}
