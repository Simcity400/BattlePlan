use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use app_state::app::{App, AppEvent};
use app_state::layout::{Catalogue, Placement, PlacementId, PresetEntry, PresetId, ViewEntry, ViewRef};
use app_state::pages::PagesEvent;
use app_state::settings::{CatalogueLook, GalleryColumns};
use egui::{Id, Vec2, WidgetInfo, WidgetType};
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
pub(crate) const READY_MADE: &str = "Ready-Made";
pub(crate) const MEASURE_LINE: &str = "Measure:";
pub(crate) const FIGURE_LINE: &str = "Figure:";
pub(crate) const NOTHING_FOUND: &str = "No Matching Widgets";
pub(crate) const NOTHING_ON_PAGE: &str = "No Widgets On This Page Yet";
pub const ADD: &str = "Add";
pub const ADD_DRILL: &str = "Add Drill-Down";
pub const LIST: &str = "List";
pub const LAYOUT: &str = "Layout";
pub const COLUMNS: &str = "Columns";
pub const GALLERY: &str = "Gallery";
const ONE: &str = "1";
const TWO: &str = "2";
const THREE: &str = "3";
pub(crate) const ONE_PER_ROW: &str = "One Per Row";
pub(crate) const TWO_PER_ROW: &str = "Two Per Row";
pub(crate) const THREE_PER_ROW: &str = "Three Per Row";
pub(crate) const NEEDS_WIDER: &str = "Needs A Wider Window";
pub use app_base::ui_types::{MAP_DRAWING, MAP_NO_STILL};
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

fn gallery_cards(catalogue: &Catalogue) -> Vec<Card<'_>> {
    catalogue.views.iter().map(|entry| Card {
        kind: &entry.view.kind, title: &entry.title, category: &entry.category, views: vec![entry],
    }).collect()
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

    fn preferred(&self, query: &str, unavailable: &BTreeMap<ViewRef, String>) -> &'a ViewEntry {
        self.matching_view(query).filter(|view| addable(view, unavailable)).unwrap_or_else(|| self.first(unavailable))
    }

    pub fn placed(&self, placements: &[Placement]) -> usize {
        placements.iter().filter(|placement| self.views.iter().any(|entry| entry.view == placement.view)).count()
    }

    pub fn glyph(&self) -> Icon {
        crate::catalogue::kind_icon(self.kind)
    }

    fn matching_view(&self, query: &str) -> Option<&'a ViewEntry> {
        if query.trim().is_empty() {
            return None;
        }
        self.views.iter().copied().find(|entry| {
            let label = view_label(entry);
            !marks(&format!("{} {label}", self.title), query).is_empty()
        })
    }

    pub fn found(&self, query: &str) -> Option<Found> {
        if query.trim().is_empty() || !marks(self.title, query).is_empty() || self.matching_view(query).is_some() {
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

    pub(crate) fn views_line(&self, shown: usize) -> String {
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
    let query = query.trim();
    if !query.is_empty() {
        for (_, cards) in &mut groups {
            cards.sort_by_key(|card| !card.title.eq_ignore_ascii_case(query));
        }
        groups.sort_by_key(|(_, cards)| !cards[0].title.eq_ignore_ascii_case(query));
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

pub(crate) fn ready_made<'a>(catalogue: &'a Catalogue, kind: &str) -> Vec<&'a PresetEntry> {
    catalogue.presets.iter().filter(|preset| preset.view.kind == kind && !preset.options.is_empty()).collect()
}

pub fn addable(entry: &ViewEntry, unavailable: &BTreeMap<ViewRef, String>) -> bool {
    !unavailable.contains_key(&entry.view)
}

pub fn newest(opened: &BTreeSet<PlacementId>, now: &[Placement]) -> Option<PlacementId> {
    now.iter().map(|placement| placement.id).filter(|id| !opened.contains(id)).max()
}

pub use app_base::ui_types::Preview;

fn picker_id() -> Id {
    Id::new("add widgets")
}

fn previews_id() -> Id {
    Id::new("catalogue previews")
}

#[derive(Clone, Default)]
struct Previews {
    widgets: Vec<Preview>,
    maps: Vec<(egui::Rect, egui::Rect)>,
}

pub fn previews(ctx: &egui::Context, kit: &Kit, menus: &[crate::menu::Sheet], map: Option<&MapStill>) -> Vec<Preview> {
    let mut sheets = menus.iter();
    let Some(picker) = sheets.find(|m| m.id == picker_id()) else {
        ctx.data_mut(|data| data.remove::<Previews>(previews_id()));
        return Vec::new();
    };
    let Some(mut previews) = ctx.data(|data| data.get_temp::<Previews>(previews_id())) else { return Vec::new() };
    for preview in &mut previews.widgets {
        preview.opacity = picker.opacity;
    }
    for sheet in sheets.filter(|sheet| sheet.opacity > 0.0) {
        let cover = crate::menu::egui_rect(sheet.rect());
        previews.widgets.retain_mut(|preview| {
            preview.clip = crate::menu::host::uncovered(preview.clip, preview.rect, cover);
            preview.clip.is_positive()
        });
    }
    let art = match map {
        Some(MapStill::Shown { texture, size }) => Some((*texture, *size)),
        _ => None,
    };
    let (changed, _) = crate::menu::since(ctx, picker_id().with("map texture"), &art);
    if let Some((texture, size)) = art && !previews.maps.is_empty() {
        let fade = crate::menu::eased(ctx, kit, kit.tokens.motion.control, changed);
        let tint = egui::Color32::WHITE.gamma_multiply(fade.min(picker.opacity));
        let painter = ctx.layer_painter(picker.layer);
        for (rect, clip) in previews.maps {
            painter.with_clip_rect(clip).image(texture, rect, cover_uv(size, rect.size()), tint);
        }
    }
    previews.widgets
}

#[derive(Clone, Debug, Default)]
struct Session {
    filter: Option<Filter>,
    opened: BTreeSet<PlacementId>,
    added: Option<(ViewRef, f64)>,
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

fn shaped(kit: &Kit, viewport: egui::Rect, gallery: bool) -> Shape {
    let c = &kit.c;
    let inset = c.catalogue_inset + c.catalogue_inset;
    let size = Vec2::new(c.catalogue_max_width.min((viewport.width() - inset).max(c.catalogue_min_width)), c.catalogue_max_height.min((viewport.height() - inset).max(c.catalogue_min_height)));
    let side = if gallery { viewport.width() >= c.catalogue_side_below } else { size.x >= c.catalogue_side_width + c.catalogue_details_below };
    let main = size.x - if side { c.catalogue_side_width } else { 0.0 };
    let details = main >= c.catalogue_list_width + c.catalogue_min_width;
    let list = if details { c.catalogue_list_width.min(main - c.catalogue_min_width) } else { main };
    Shape { side, details, size, list, body: size.y - c.catalogue_head_height, main }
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
pub(crate) struct ColumnFace {
    pub text: &'static str,
    pub name: &'static str,
    pub choice: Option<GalleryColumns>,
    pub fits: bool,
    pub shown: bool,
}

pub(crate) fn column_faces(chosen: GalleryColumns, fits: usize) -> Vec<ColumnFace> {
    let shown = wanted(chosen).min(fits);
    let one = (fits < GalleryColumns::Two.count()).then_some(ColumnFace { text: ONE, name: ONE_PER_ROW, choice: None, fits: true, shown: true });
    one.into_iter()
        .chain([(TWO, TWO_PER_ROW, GalleryColumns::Two), (THREE, THREE_PER_ROW, GalleryColumns::Three)].map(|(text, name, choice)| {
            let count = wanted(choice);
            ColumnFace { text, name, choice: Some(choice), fits: count <= fits, shown: count == shown }
        }))
        .collect()
}

pub(crate) fn search_id() -> Id {
    Id::new("picker query")
}

pub use app_base::ui_types::MapStill;

pub struct Offer<'a> {
    pub unavailable: &'a BTreeMap<ViewRef, String>,
    pub map: Option<&'a MapStill>,
    pub drilled: &'a BTreeMap<ViewRef, Placement>,
}

impl Offer<'_> {
    fn add(&self, entry: &ViewEntry) -> PagesEvent {
        match self.drilled.get(&entry.view) {
            Some(placement) => PagesEvent::AddDrawn(Box::new(placement.clone())),
            None => PagesEvent::Add(entry.view.clone()),
        }
    }
}

fn cover_uv(image: [u32; 2], frame: Vec2) -> egui::Rect {
    let (image, frame) = (image[0].max(1) as f32 / image[1].max(1) as f32, frame.x.max(1.0) / frame.y.max(1.0));
    let (w, h) = if image > frame { (frame / image, 1.0) } else { (1.0, image / frame) };
    let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    egui::Rect::from_center_size(whole.center(), Vec2::new(w, h))
}

pub fn modal(ctx: &egui::Context, kit: &Kit, app: &App, query: &str, chosen: Option<&ViewRef>, offer: &Offer<'_>, acts: &mut Vec<Act>) {
    let unavailable = offer.unavailable;
    let id = picker_id();
    let session_id = id.with("session");
    let viewport = ctx.content_rect();
    let look = app.settings().value().catalogue;
    let gallery = look.look == CatalogueLook::Gallery;
    let shape = shaped(kit, viewport, gallery);
    let placed: &[Placement] = crate::arrange::editing(app).map_or(&[], |(draft, _)| draft);
    let catalogue = app.pages().catalogue();
    let all = if gallery { gallery_cards(catalogue) } else { cards(catalogue) };
    let mut categories = Vec::new();
    for card in &all {
        if !categories.contains(&card.category) {
            categories.push(card.category);
        }
    }
    let now = ctx.input(|input| input.time);
    let mut session = ctx.data(|data| data.get_temp::<Session>(session_id)).unwrap_or_default();
    let fresh = session.filter.is_none();
    if fresh {
        session.filter = Some(Filter::All);
        session.opened = placed.iter().map(|placement| placement.id).collect();
    }
    let mut filter = session.filter.clone().unwrap_or(Filter::All);
    let searching = !query.trim().is_empty();
    let matched: std::collections::HashMap<&ViewRef, Found> = all.iter().filter_map(|card| card.found(query).map(|found| (&card.views[0].view, found))).collect();
    let groups = listing(&all, query, &filter, placed);
    let shown: Vec<&Card<'_>> = groups.iter().flat_map(|(_, list)| list.iter().copied()).collect();
    let selected = chosen.and_then(|chosen| shown.iter().copied().find(|card| card.kind == chosen.kind)).or_else(|| shown.first().copied());
    let selected_view = selected.map(|card| match chosen {
        Some(view) if view.kind == card.kind => card.view(chosen, unavailable),
        _ => card.preferred(query, unavailable),
    });
    let total = matched.len();
    let on_page = all.iter().filter(|card| matched.contains_key(&card.views[0].view) && card.placed(placed) > 0).count();
    let compact = !shape.details && !gallery;
    if !compact || selected.is_none() {
        session.pane = Pane::List;
    }
    let added_left = session.added.as_ref().and_then(|(_, at)| flash_left(*at, now, kit.c.catalogue_added_ms));
    let readied_left = session.readied.as_ref().and_then(|(_, at)| flash_left(*at, now, kit.c.catalogue_added_ms));
    let added_view = session.added.as_ref().filter(|_| added_left.is_some()).map(|(view, _)| view.clone());
    let readied = session.readied.as_ref().filter(|_| readied_left.is_some()).map(|(preset, _)| preset.clone());
    if let Some(left) = added_left.into_iter().chain(readied_left).min() {
        ctx.request_repaint_after(left);
    }
    let search_id = search_id();
    let mut events: Vec<PagesEvent> = Vec::new();
    let mut close = false;
    let mut flash = None;
    let mut preview_click = None;
    let mut ready_flash: Option<PresetId> = None;
    let mut chosen_look = look;
    let card_key = |kind: &str| id.with(("card", kind));
    let category_id = id.with("category");
    let category_open = crate::components::popover_is_open(ctx, category_id);
    if !category_open {
        match escape(session.pane, searching) {
            Escape::Back if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) => session.pane = Pane::List,
            Escape::Clear if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) => events.push(PagesEvent::Query(String::new())),
            _ => {}
        }
    }
    if !gallery && !category_open {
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
            events.push(PagesEvent::Pick(card.preferred(query, unavailable).view.clone()));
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
    let tile_key = |view: &ViewRef| id.with(("tile", view));
    let body_key = id.with("body");
    let mut typed: Option<String> = None;
    let out = crate::menu::modal(ctx, kit, &config, |m| m.boxed(whole, |m| {
        let c = m.kit.c;
        let mut search = |m: &mut Menu<'_>| {
            typed = search_row(m, search_id, query, fresh, app.keymap().first(app_state::keys::Action::Search));
        };
        if shape.side {
            let side = Style { size: Size { width: length(c.catalogue_side_width), height: auto() }, padding: pad(c.catalogue_side_pad_x, c.catalogue_side_pad_y), flex_shrink: 0.0, ..column(1.0) };
            let radius = m.kit.tokens.radius.get(c.catalogue_radius);
            let at = m.add(side, Kind::Shape { fill: Some(ColourRole::GlassChromeFlat), line: None, radius, corners: Corners::ROUND_LEFT });
            m.inside(at, |m| {
                m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: auto(), right: length(0.0), top: length(0.0), bottom: length(0.0) }, size: Size { width: length(c.control_stroke), height: auto() }, ..Default::default() }, Kind::Rule);
                search(m);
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
                    for &category in &categories {
                        let count = all.iter().filter(|card| card.category == category && matched.contains_key(&card.views[0].view)).count();
                        let active = matches!(&filter, Filter::Category(held) if held == category);
                        if rail_row(m, id.with(("rail", category)), crate::catalogue::category_icon(category), category, count, active, searching && count == 0).clicked() {
                            filter = Filter::Category(category.to_owned());
                        }
                    }
                });
            });
        }
        m.boxed(grow(column(0.0)), |m| {
            let search_in_list = !shape.side && shape.details && !gallery;
            let category = |m: &mut Menu<'_>, filter: &mut Filter| {
                let mut options = vec![(Filter::All, ALL_WIDGETS.to_owned()), (Filter::OnPage, ON_THIS_PAGE.to_owned())];
                options.extend(categories.iter().map(|&name| (Filter::Category(name.to_owned()), name.to_owned())));
                if let Some(picked) = m.select(category_id, "Category", filter, &options, 0.0) {
                    *filter = picked;
                }
            };
            let head = Style { size: Size { width: auto(), height: length(c.catalogue_head_height) }, padding: taffy::Rect { left: length(c.catalogue_head_pad_left), right: length(c.catalogue_head_pad_right), top: length(0.0), bottom: length(0.0) }, ..row(c.catalogue_crumb_gap) };
            m.boxed(head, |m| {
                m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: length(0.0), top: auto(), bottom: length(0.0) }, size: Size { width: auto(), height: length(c.control_stroke) }, ..Default::default() }, Kind::Rule);
                if shape.side {
                    m.text(TITLE, TypeRole::Body, c.overlay_quiet_ink);
                    m.icon(Icon::ChevronRight, c.catalogue_crumb_icon_size, c.overlay_quiet_ink, false);
                    m.label(&crumb(query, &filter), TypeRole::FigureLarge, c.overlay_ink, false);
                } else if search_in_list {
                    m.text(TITLE, TypeRole::FigureLarge, c.overlay_ink);
                    category(m, &mut filter);
                    m.filler();
                } else {
                    m.label(TITLE, TypeRole::FigureLarge, c.overlay_ink, false);
                }
                m.row(c.catalogue_switch_gap, |m| {
                    let fits = fitting(shape.main, &m.kit);
                    if gallery && fits >= GalleryColumns::Two.count() {
                        let held = column_faces(look.columns, fits);
                        let faces: Vec<Face<'_>> = held.iter().map(|face| Face { icon: None, text: face.text, name: face.name, fits: face.fits }).collect();
                        let shown = held.iter().position(|face| face.shown).unwrap_or(0);
                        if let Some(choice) = switch(m, id.with("columns"), COLUMNS, &faces, shown).and_then(|at| held[at].choice) {
                            chosen_look.columns = choice;
                        }
                    }
                    let faces = [(Icon::List, LIST), (Icon::Grid, GALLERY)].map(|(icon, name)| Face { icon: (!shape.details).then_some(icon), text: name, name, fits: true });
                    let picked = switch(m, id.with("look"), LAYOUT, &faces, usize::from(gallery));
                    if let Some(at) = picked {
                        chosen_look.look = if at == 0 { CatalogueLook::List } else { CatalogueLook::Gallery };
                    }
                });
                if m.icon_button_sized(id.with("close"), Icon::Close, crate::arrange::CLOSE_PICKER, IconButton { hit: c.catalogue_close_size, glyph: c.catalogue_close_glyph_size }, false, Availability::Open).clicked() {
                    close = true;
                }
            });
            let search_pad = taffy::Rect { left: length(c.catalogue_list_pad_left), right: length(c.catalogue_list_pad_right), top: length(c.catalogue_details_pad), bottom: length(0.0) };
            let height = if !shape.side && !search_in_list {
                let bar = Style { padding: search_pad, justify_content: JustifyContent::SPACE_BETWEEN, ..row(c.catalogue_switch_gap) };
                m.boxed(bar, |m| {
                    let width = c.catalogue_list_width - c.catalogue_list_pad_left - c.catalogue_list_pad_right;
                    m.boxed(Style { max_size: Size { width: length(width), height: auto() }, ..grow(column(0.0)) }, &mut search);
                    category(m, &mut filter);
                });
                shape.body - c.catalogue_details_pad - c.catalogue_search_height
            } else {
                shape.body
            };
            let titled = headings(query, &filter);
            let nothing = if searching { NOTHING_FOUND } else { NOTHING_ON_PAGE };
            let empty = |m: &mut Menu<'_>| {
                if shown.is_empty() {
                    m.note(nothing);
                }
            };
            let heading = |m: &mut Menu<'_>, category: &str| {
                m.boxed(Style { padding: taffy::Rect { left: length(c.catalogue_heading_pad_x), right: length(c.catalogue_heading_pad_x), top: length(0.0), bottom: length(c.catalogue_heading_pad_bottom) }, ..row(0.0) }, |m| m.group(category));
            };
            if shown.is_empty() && !search_in_list {
                let style = Style { size: Size { width: auto(), height: length(height) }, flex_shrink: 0.0, justify_content: JustifyContent::CENTER, align_items: AlignItems::CENTER, ..column(m.kit.space(scene_style::SpaceRole::Md)) };
                let at = m.keyed(body_key, style, Kind::Box);
                m.inside(at, |m| {
                    m.icon(if searching { Icon::Search } else { Icon::Grid }, c.empty_icon_size, c.quiet_ink, false);
                    m.text(nothing, TypeRole::BodyStrong, c.overlay_ink);
                });
            } else if gallery {
                let at = m.keyed(body_key, Style { size: Size { width: auto(), height: length(height) }, flex_shrink: 0.0, ..column(0.0) }, Kind::Box);
                m.inside(at, |m| {
                    m.scroll(id.with("gallery"), height, |m| {
                        let count = columns(look.columns, shape.main, &m.kit);
                        let width = ((shape.main - c.catalogue_gallery_pad - c.catalogue_gallery_pad - c.catalogue_gallery_gap_x * (count as f32 - 1.0)) / count as f32).floor();
                        let preview = (width * c.catalogue_preview_ratio).floor();
                        m.boxed(Style { padding: pad(c.catalogue_gallery_pad, c.catalogue_gallery_pad), ..column(c.catalogue_gallery_gap_y) }, |m| {
                            for (category, list) in &groups {
                                if titled {
                                    heading(m, category);
                                }
                                for line in list.chunks(count) {
                                    m.boxed(Style { align_items: AlignItems::FLEX_START, ..row(c.catalogue_gallery_gap_x) }, |m| {
                                        for card in line {
                                            let view = card.views[0];
                                            let ticked = added_view.as_ref() == Some(&view.view);
                                            let key = tile_key(&view.view);
                                            let (add, click) = tile(m, key, card, query, card.placed(placed), Vec2::new(width, preview), ticked, offer);
                                            preview_click = click.or(preview_click);
                                            if add {
                                                events.push(offer.add(view));
                                                flash = Some(view.view.clone());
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
            let selection = selected.zip(selected_view);
            let mut preview = |m: &mut Menu<'_>, card: &Card<'_>, view: &ViewEntry, size| {
                preview_click = preview_slot(m, preview_key, card, addable(view, unavailable), offer.map.filter(|_| view.map), size);
            };
            m.boxed(Style { size: Size { width: auto(), height: length(height) }, align_items: AlignItems::STRETCH, ..row(0.0) }, |m| {
                let in_place = compact && pane == Pane::Details;
                if !in_place {
                    let list = if shape.details { Style { size: Size { width: length(shape.list), height: auto() }, flex_shrink: 0.0, ..column(0.0) } } else { grow(column(0.0)) };
                    m.boxed(list, |m| {
                        if search_in_list {
                            m.boxed(Style { padding: search_pad, ..column(0.0) }, &mut search);
                            m.space(c.catalogue_search_margin_bottom);
                        }
                        if compact && let Some((card, view)) = selection {
                            let inset = c.catalogue_details_pad;
                            let padding = taffy::Rect { left: length(inset), right: length(inset), top: length(inset), bottom: length(0.0) };
                            let width = shape.main - inset - inset;
                            let tall = (width * c.catalogue_preview_ratio).min((height - inset - inset) * c.catalogue_preview_max_ratio).floor();
                            m.boxed(Style { padding, ..column(0.0) }, |m| preview(m, card, view, Some(Vec2::new(width, tall))));
                        }
                        m.scroll(id.with("cards"), height, |m| {
                            let top = if search_in_list { 0.0 } else { c.catalogue_list_pad_y };
                            let inner = Style { padding: taffy::Rect { left: length(c.catalogue_list_pad_left), right: length(c.catalogue_list_pad_right), top: length(top), bottom: length(c.catalogue_list_pad_y) }, ..column(c.catalogue_card_gap) };
                            m.boxed(inner, |m| {
                                empty(m);
                                for (category, list) in &groups {
                                    if titled {
                                        heading(m, category);
                                    }
                                    for card in list {
                                        let is_selected = selected.is_some_and(|held| held.kind == card.kind);
                                        let view = selected_view.filter(|_| is_selected).unwrap_or_else(|| card.preferred(query, unavailable));
                                        let ticked = added_view.as_ref() == Some(&view.view);
                                        let did = card_row(m, card_key(card.kind), card, query, matched.get(&card.views[0].view), is_selected, ticked, card.placed(placed), unavailable);
                                        if did.picked && !is_selected {
                                            events.push(PagesEvent::Pick(view.view.clone()));
                                        }
                                        if did.picked {
                                            next_pane = clicked(pane, compact);
                                        }
                                        if did.added && addable(view, unavailable) {
                                            events.push(offer.add(view));
                                            flash = Some(view.view.clone());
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
                        if let Some((card, view)) = selection {
                            preview(m, card, view, None);
                            let held = Held { readied: readied.as_ref(), added: added_view.as_ref() == Some(&view.view), back: in_place, height };
                            let did = details_pane(m, id, card, view, catalogue, offer, &held);
                            events.extend(did.events);
                            if did.added {
                                flash = Some(view.view.clone());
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
    if (shape.side || close) && category_open {
        crate::components::popover_close(ctx, category_id, false);
    }

    let mut live = Previews::default();
    let mut preview = |view: &ViewEntry, rect: egui::Rect, clip| {
        if view.map {
            if matches!(offer.map, Some(MapStill::Shown { .. })) {
                live.maps.push((rect.shrink(kit.c.control_stroke), clip));
            }
        } else if let Some(slot) = catalogue.views.iter().position(|entry| entry.view == view.view) {
            live.widgets.push(Preview { opacity: 1.0, placement: crate::dashboard::preview(slot as u32), view: view.view.clone(), rect, clip });
        }
    };
    if gallery {
        if let Some(viewport) = out.rect_of(body_key) {
            for card in shown.iter().filter(|card| card.available(unavailable)) {
                let view = card.views[0];
                if let Some(rect) = out.whole_rect_of(tile_key(&view.view)).filter(|rect| rect.intersect(viewport).is_positive()) {
                    preview(view, rect, viewport);
                }
            }
        }
    } else if let (Some(view), Some(rect)) = (selected_view.filter(|view| addable(view, unavailable)), out.rect_of(preview_key)) {
        preview(view, rect, rect);
    }
    ctx.data_mut(|data| data.insert_temp(previews_id(), live));
    if let Some(text) = typed {
        if !matches!(filter, Filter::OnPage) && query.trim().is_empty() {
            filter = Filter::All;
        }
        acts.push(pages(PagesEvent::Query(text)));
    }
    if chosen_look != look {
        acts.push(crate::chrome::changed_settings(app, |settings| settings.catalogue = chosen_look));
    }
    if let Some(pos) = preview_click {
        session.added = None;
        acts.push(Act::PreviewClick(pos));
    }
    if let Some(view) = flash {
        session.added = Some((view, now));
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
        ctx.data_mut(|data| data.remove::<Session>(session_id));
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

fn preview_slot(m: &mut Menu<'_>, key: Id, card: &Card<'_>, available: bool, still: Option<&MapStill>, size: Option<Vec2>) -> Option<egui::Pos2> {
    let c = m.kit.c;
    let radius = m.kit.tokens.radius.get(c.control_radius);
    let content = centred(column(c.catalogue_section_gap));
    let face = match size {
        Some(size) => Style { size: sq(size.x, size.y), ..content },
        None => grow(content),
    };
    if available && !card.views[0].map {
        let (response, ()) = m.hit(key, Look::Bare, egui::Sense::click(), face, |m, _| {
            m.icon(card.glyph(), c.catalogue_preview_glyph_size, c.overlay_quiet_ink, false);
        });
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{} preview", card.title)));
        if response.clicked() {
            return response.interact_pointer_pos();
        }
    } else if available {
        let at = m.keyed(key, face, Kind::Shape { fill: Some(c.row_hover_band), line: Some(c.control_line), radius, corners: Corners::ROUND });
        m.inside(at, |m| match still {
            Some(MapStill::Shown { .. }) => {}
            Some(MapStill::Drawing) => m.note(MAP_DRAWING),
            Some(MapStill::Failed(why)) => {
                m.status(key.with("map error"), &crate::components::Status::failed(MAP_NO_STILL).reason(why));
            }
            None => m.icon(card.glyph(), c.catalogue_preview_glyph_size, c.overlay_quiet_ink, false),
        });
    } else {
        let at = m.keyed(key, face, Kind::Hatch { radius });
        m.inside(at, |m| m.text(NOT_IN_RECORDING, TypeRole::LabelStrong, c.warning_ink));
    }
    None
}

#[expect(clippy::too_many_arguments, reason = "a gallery tile draws a single view, its page count and its preview slot")]
fn tile(m: &mut Menu<'_>, key: Id, card: &Card<'_>, query: &str, placed: usize, size: Vec2, ticked: bool, offer: &Offer<'_>) -> (bool, Option<egui::Pos2>) {
    let c = m.kit.c;
    let available = card.available(offer.unavailable);
    let still = offer.map.filter(|_| card.views[0].map);
    let view = card.views[0];
    let drilled = offer.drilled.get(&view.view);
    let mut added = false;
    let mut click = None;
    m.boxed(Style { size: Size { width: length(size.x), height: auto() }, ..column(c.catalogue_tile_gap) }, |m| {
        click = preview_slot(m, key, card, available, still, Some(size));
        m.boxed(Style { padding: pad(c.catalogue_heading_pad_x, 0.0), ..row(c.catalogue_card_inner_gap) }, |m| {
            m.boxed(grow(column(c.catalogue_card_text_gap)), |m| {
                marked(m, card.title, query, 0, TypeRole::BodyStrong, c.overlay_ink, !available);
                m.row(c.catalogue_card_sub_gap, |m| {
                    sub_line(m, card, query, None, placed);
                });
            });
            if available {
                let label = if drilled.is_some() { ADD_DRILL } else { ADD };
                let add = m.button_as(key.with("add"), ButtonKind::Secondary, ButtonSize::Small, Some(if ticked { Icon::Check } else { Icon::Plus }), label, true);
                let name = if view_label(view) == card.title { format!("{label} {}", card.title) } else { format!("{label} {} · {}", card.title, view_label(view)) };
                add.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name.as_str()));
                added = add.clicked();
            }
        });
    });
    (added, click)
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
    let response = m.nav_row(id, active, Availability::held_if(faded, ""), style, |m| {
        m.icon(icon, c.catalogue_rail_icon_size, if active { c.shell_ink } else { c.shell_quiet_ink }, faded);
        m.label(label, if active { TypeRole::BodyStrong } else { TypeRole::Body }, c.shell_ink, faded);
        m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: count.to_string(), role: TypeRole::Label, ink: c.shell_quiet_ink, lines: Lines::One, dim: faded });
    });
    let response = m.reveal_label(response);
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
    let state = RowState { selected, ..RowState::default() };
    let (response, ()) = m.menu_row(id, &state, style, |m, response| {
        let chip = m.kit.tokens.radius.get(c.chip_radius);
        let tile_band = if selected { c.primary_band } else { c.row_selected_band };
        let tile = m.add(Style { size: sq(c.catalogue_glyph_tile_size, c.catalogue_glyph_tile_size), ..centred(row(0.0)) }, Kind::Shape { fill: Some(tile_band), line: None, radius: chip, corners: Corners::ROUND });
        m.inside(tile, |m| m.icon(card.glyph(), c.catalogue_glyph_size, if selected { c.primary_ink } else { c.overlay_quiet_ink }, !available));
        m.boxed(grow(column(c.catalogue_card_text_gap)), |m| {
            marked(m, card.title, query, 0, TypeRole::BodyStrong, c.overlay_ink, !available);
            m.row(c.catalogue_card_sub_gap, |m| {
                if available {
                    sub_line(m, card, query, found, placed);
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

fn sub_line(m: &mut Menu<'_>, card: &Card<'_>, query: &str, found: Option<&Found>, placed: usize) {
    let c = m.kit.c;
    let (line, from) = card.line(found, c.catalogue_card_views_count as usize);
    if query.trim().is_empty() {
        m.label(&line, TypeRole::Label, c.overlay_quiet_ink, false);
    } else {
        m.boxed(grow(column(0.0)), |m| marked(m, &line, query, from, TypeRole::Label, c.overlay_quiet_ink, false));
    }
    match placed {
        0 => {}
        1 => { m.icon(Icon::Check, c.catalogue_ready_glyph_size, c.catalogue_mark_ink, false); }
        _ => { m.text(&format!("×{placed}"), TypeRole::LabelStrong, c.catalogue_mark_ink); }
    }
}

struct DetailsDid {
    events: Vec<PagesEvent>,
    added: bool,
    readied: Option<PresetId>,
    back: bool,
}

struct Held<'a> {
    readied: Option<&'a PresetId>,
    added: bool,
    back: bool,
    height: f32,
}

fn details_pane(m: &mut Menu<'_>, id: Id, card: &Card<'_>, view: &ViewEntry, catalogue: &Catalogue, offer: &Offer<'_>, held: &Held<'_>) -> DetailsDid {
    let c = m.kit.c;
    let unavailable = offer.unavailable;
    let mut did = DetailsDid { events: Vec::new(), added: false, readied: None, back: false };
    let why = unavailable.get(&view.view);
    if let Some(about) = app_base::about::widget(card.kind) {
        m.wrapped(about, TypeRole::Body, c.overlay_quiet_ink);
    }
    let ready = ready_made(catalogue, card.kind);
    if !ready.is_empty() {
        m.scroll(id.with(("presets", card.kind)), held.height * (1.0 - c.catalogue_preview_max_ratio), |m| {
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
    if card.views.len() > 1 {
        let labels: Vec<&str> = card.views.iter().map(|entry| view_label(entry)).collect();
        let current = card.views.iter().position(|entry| entry.view == view.view);
        if let Some(index) = m.segments(id.with(("view", card.kind)), &Segments::new(VIEW, &labels, current).full().wrap())
            && Some(index) != current
        {
            did.events.push(PagesEvent::Pick(card.views[index].view.clone()));
        }
    }
    let drilled = offer.drilled.contains_key(&view.view);
    m.row(c.catalogue_title_gap, |m| {
        if held.back {
            did.back = m.icon_button(id.with("back"), Icon::ChevronLeft, BACK, false, Availability::Open).clicked();
            m.label(card.title, c.heading_font, c.overlay_ink, false);
        } else {
            if why.is_none() && !drilled && crate::catalogue::find(&view.view).is_some_and(|entry| entry.family == views::Family::Bars) {
                m.label("Click a row marked › to drill down.", TypeRole::Label, c.overlay_quiet_ink, false);
            }
            m.filler();
        }
        if let Some(why) = why {
            let (reason, ()) = m.hit(egui::Id::new(("widget unavailable", why)), Look::Bare, egui::Sense::hover() | egui::Sense::focusable_noninteractive(), row(0.0), |m, _| {
                m.text(UNAVAILABLE, TypeRole::Label, c.warning_ink);
            });
            reason.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, UNAVAILABLE));
            m.ctx().accesskit_node_builder(reason.id, |node| node.set_description(why.as_str()));
            crate::components::reason_tip(reason, &m.kit, why);
        }
        let can = why.is_none();
        let add = if held.added {
            m.button_as(id.with("add"), ButtonKind::Secondary, ButtonSize::Regular, Some(Icon::Check), ADDED, can)
        } else {
            let label = if drilled { ADD_DRILL } else { crate::arrange::ADD_WIDGET };
            m.button_as(id.with("add"), ButtonKind::Primary, ButtonSize::Regular, Some(Icon::Plus), label, can)
        };
        if can && add.clicked() {
            did.events.push(offer.add(view));
            did.added = true;
        }
    });
    did
}
