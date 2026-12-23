use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use egui::accesskit::{Node, NodeId, Tree, TreeId, TreeUpdate};
use egui::epaint::ClippedShape;
use egui::{ClippedPrimitive, Color32, CornerRadius, FontId, Pos2, Rect, Shape, TextFormat};
use playback_clock::{Extent, Sample};
use widget_core::date::{format_date, format_date_time, format_time, game_date};

use crate::chrome::{HeaderShown, Shown};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub passes: u32,
    pub shaped: u32,
    pub tessellated: u32,
    pub nodes: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    pub hour: Option<i32>,
    pub position: Option<f64>,
    pub time: f64,
}

impl Now {
    pub fn of(sample: Option<Sample>, time: f64) -> Self {
        Now { hour: sample.map(|sample| sample.hour()), position: sample.map(|sample| sample.position), time }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DatePiece {
    pub node: egui::Id,
    pub label: String,
    pub rect: Rect,
    pub x: f32,
    pub right: f32,
    pub gap: f32,
    pub min_slot: f32,
    pub min_width: f32,
    pub date: TextFormat,
    pub text_ink: Color32,
    pub hour_font: FontId,
    pub hour_ink: Color32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Travel {
    pub left: f32,
    pub length: f32,
    pub first: i32,
    pub last: i32,
}

impl Travel {
    fn position(&self, now: Now) -> f64 {
        now.position.unwrap_or(f64::from(self.first)).clamp(f64::from(self.first), f64::from(self.last))
    }

    fn x_of(&self, hour: f64) -> f32 {
        let span = f64::from(self.last - self.first);
        if span <= 0.0 { self.left } else { self.left + ((hour - f64::from(self.first)) / span).clamp(0.0, 1.0) as f32 * self.length }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FillPiece {
    pub node: egui::Id,
    pub travel: Travel,
    pub enabled: bool,
    pub track: Rect,
    pub round: CornerRadius,
    pub ink: Color32,
    pub marks: Arc<[(i32, i32, String, bool)]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KnobPiece {
    pub travel: Travel,
    pub center_y: f32,
    pub diameter: f32,
    pub round: CornerRadius,
    pub ink: Color32,
    pub ring: Option<(f32, Color32)>,
    pub shadow: egui::Shadow,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpinnerPiece {
    pub centre: Pos2,
    pub ring: f32,
    pub stroke: f32,
    pub ink: Color32,
    pub turn_seconds: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Date(DatePiece),
    Fill(FillPiece),
    Knob(KnobPiece),
    Spinner(SpinnerPiece),
}

pub struct Drawn {
    pub shapes: Vec<Shape>,
    pub node: Option<(egui::Id, Patch)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Patch {
    Label(String),
    Slider { position: f64, value: String },
}

impl Patch {
    fn apply(&self, node: &mut Node) {
        match self {
            Patch::Label(label) => node.set_label(label.as_str()),
            Patch::Slider { position, value } => {
                node.set_numeric_value(*position);
                node.set_value(value.as_str());
            }
        }
    }
}

pub fn date_texts(value: Option<i32>) -> (String, Option<String>) {
    let date = value.and_then(game_date);
    let label = match (date, value) {
        (Some(date), _) => format_date(date),
        (None, Some(hour)) => format_date_time(hour),
        (None, None) => crate::components::calendar::NO_CAMPAIGN.to_owned(),
    };
    (label, date.map(|date| format_time(date.hour)))
}

pub(crate) fn slider_text(hour: Option<i32>, marks: &[(i32, i32, String, bool)]) -> String {
    match hour {
        None => crate::components::calendar::NO_CAMPAIGN.to_owned(),
        Some(hour) => {
            let gap = marks.iter().find(|(from, to, _, gap)| *gap && (*from..=*to).contains(&hour));
            let date = format_date_time(hour);
            match gap {
                Some((_, _, text, _)) => format!("{date} · {text}"),
                None => date,
            }
        }
    }
}

fn galley(at: Pos2, galley: Arc<egui::Galley>, ink: Color32, shapes: &mut Vec<Shape>) {
    if !galley.is_empty() {
        shapes.push(Shape::galley(at, galley, ink));
    }
}

impl Piece {
    pub fn draw(&self, ctx: &egui::Context, now: Now) -> Drawn {
        match self {
            Piece::Date(date) => {
                let (label, time) = date_texts(now.hour);
                let accessible = match &time {
                    Some(time) => format!("{}: {label} {time}", date.label),
                    None => format!("{}: {label}", date.label),
                };
                let mut shapes = Vec::new();
                let center_y = date.rect.center().y;
                let (date_max, hour) = match time {
                    Some(time) => {
                        let hour = ctx.fonts_mut(|fonts| fonts.layout_no_wrap(time, date.hour_font.clone(), date.hour_ink));
                        let hour_x = (date.right - hour.size().x).max(date.x + date.min_slot);
                        ((hour_x - date.x - date.gap).max(date.min_width), Some((hour_x, hour)))
                    }
                    None => ((date.right - date.x).max(date.min_width), None),
                };
                let mut job = egui::text::LayoutJob::single_section(label, date.date.clone());
                job.wrap.max_width = date_max;
                job.wrap.max_rows = 1;
                job.wrap.overflow_character = Some('…');
                let laid = ctx.fonts_mut(|fonts| fonts.layout_job(job));
                let height = laid.size().y;
                galley(egui::pos2(date.x, center_y - f32::midpoint(height, 0.0)), laid, date.text_ink, &mut shapes);
                if let Some((hour_x, hour)) = hour {
                    let height = hour.size().y;
                    galley(egui::pos2(hour_x, center_y - f32::midpoint(height, 0.0)), hour, date.hour_ink, &mut shapes);
                }
                Drawn { shapes, node: Some((date.node, Patch::Label(accessible))) }
            }
            Piece::Fill(fill) => {
                let position = fill.travel.position(now);
                let knob_x = fill.travel.x_of(position);
                let shapes = if fill.enabled && knob_x > fill.track.left() {
                    vec![Shape::Rect(egui::epaint::RectShape::filled(Rect::from_min_max(fill.track.min, egui::pos2(knob_x, fill.track.bottom())), fill.round, fill.ink))]
                } else {
                    Vec::new()
                };
                Drawn { shapes, node: Some((fill.node, Patch::Slider { position, value: slider_text(now.hour, &fill.marks) })) }
            }
            Piece::Knob(knob) => {
                let center = egui::pos2(knob.travel.x_of(knob.travel.position(now)), knob.center_y);
                let radius = f32::midpoint(knob.diameter, 0.0);
                let mut shapes = Vec::new();
                if let Some((ring, ink)) = knob.ring {
                    shapes.push(Shape::Circle(egui::epaint::CircleShape::filled(center, radius + ring, ink)));
                }
                shapes.push(knob.shadow.as_shape(Rect::from_center_size(center, egui::Vec2::splat(knob.diameter)), knob.round).into());
                shapes.push(Shape::Circle(egui::epaint::CircleShape::filled(center, radius, knob.ink)));
                Drawn { shapes, node: None }
            }
            Piece::Spinner(spinner) => {
                let turn = if spinner.turn_seconds > 0.0 {
                    (now.time as f32 / spinner.turn_seconds).fract() * std::f32::consts::TAU
                } else {
                    0.0
                };
                let steps = spinner.ring.ceil().max(1.0) as usize;
                let points: Vec<Pos2> = (0..=steps)
                    .map(|at| spinner.centre + egui::Vec2::angled(turn - std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_2 * at as f32 / steps as f32) * spinner.ring)
                    .collect();
                Drawn { shapes: vec![Shape::line(points, egui::Stroke::new(spinner.stroke, spinner.ink))], node: None }
            }
        }
    }
}

#[derive(Clone, Default)]
struct Recorded {
    pass: u64,
    pieces: Vec<(Piece, usize, bool)>,
}

fn recorded_id() -> egui::Id {
    egui::Id::new("kept pieces")
}

fn marker(index: usize) -> Rect {
    let at = egui::pos2(f32::NEG_INFINITY, index as f32);
    Rect::from_min_max(at, at)
}

pub fn piece(ui: &egui::Ui, piece: Piece, now: Now) {
    let ctx = ui.ctx();
    let drawn = piece.draw(ctx, now);
    let pass = ctx.cumulative_pass_nr();
    let bare = ui.painter().opacity() == 1.0;
    let count = drawn.shapes.len();
    let index = ctx.data_mut(|data| {
        let recorded = data.get_temp_mut_or_default::<Recorded>(recorded_id());
        if recorded.pass != pass {
            *recorded = Recorded { pass, pieces: Vec::new() };
        }
        recorded.pieces.push((piece, count, bare));
        recorded.pieces.len() - 1
    });
    egui::Painter::new(ctx.clone(), ui.layer_id(), marker(index)).add(Shape::Noop);
    ui.painter().extend(drawn.shapes);
}

pub struct Split {
    pub statics: Vec<Vec<ClippedShape>>,
    pub pieces: Vec<(Piece, Rect, Vec<Shape>)>,
    pub base: (usize, usize),
}

pub fn base_shapes(ctx: &egui::Context) -> usize {
    let mut layers = vec![egui::LayerId::background()];
    layers.extend(ctx.memory(|memory| memory.layer_ids().filter(|layer| layer.order == egui::Order::Background && *layer != egui::LayerId::background()).collect::<Vec<_>>()));
    ctx.graphics(|graphics| layers.iter().filter_map(|layer| graphics.get(*layer)).map(|list| list.all_entries().len()).sum())
}

pub(crate) fn has_animated(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr().saturating_sub(1);
    ctx.data(|data| data.get_temp::<Recorded>(recorded_id()))
        .is_some_and(|recorded| recorded.pass == pass && recorded.pieces.iter().any(|(piece, _, _)| matches!(piece, Piece::Spinner(_))))
}

pub(crate) fn take_animated(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr().saturating_sub(1);
    ctx.data_mut(|data| data.remove_temp::<Recorded>(recorded_id()))
        .is_some_and(|recorded| recorded.pass == pass && recorded.pieces.iter().any(|(piece, _, _)| matches!(piece, Piece::Spinner(_))))
}

pub fn split(ctx: &egui::Context, shapes: Vec<ClippedShape>, base: usize) -> Result<Split, (Vec<ClippedShape>, usize)> {
    let pass = ctx.cumulative_pass_nr().saturating_sub(1);
    let recorded = ctx.data_mut(|data| data.remove_temp::<Recorded>(recorded_id())).filter(|recorded| recorded.pass == pass).unwrap_or_default();
    let mut statics = vec![Vec::new()];
    let mut pieces: Vec<(Piece, Rect, Vec<Shape>)> = Vec::new();
    let mut sound = recorded.pieces.iter().all(|(_, _, bare)| *bare);
    let total = shapes.len();
    let mut cut = None;
    let mut shapes = shapes.into_iter();
    loop {
        if cut.is_none() && total - shapes.len() >= base {
            cut = Some((pieces.len(), statics.last().map_or(0, Vec::len)));
        }
        let Some(shape) = shapes.next() else { break };
        let next = pieces.len();
        if matches!(shape.shape, Shape::Noop) && shape.clip_rect == marker(next) && next < recorded.pieces.len() {
            let (piece, count, _) = &recorded.pieces[next];
            let taken: Vec<ClippedShape> = shapes.by_ref().take(*count).collect();
            let clip = taken.first().map_or(Rect::NOTHING, |first| first.clip_rect);
            sound &= taken.len() == *count && taken.iter().all(|taken| taken.clip_rect == clip);
            pieces.push((piece.clone(), clip, taken.into_iter().map(|taken| taken.shape).collect()));
            statics.push(Vec::new());
            continue;
        }
        if let Some(last) = statics.last_mut() {
            last.push(shape);
        }
    }
    let base = cut.unwrap_or_default();
    if sound && pieces.len() == recorded.pieces.len() {
        Ok(Split { statics, pieces, base })
    } else {
        let mut all: Vec<ClippedShape> = Vec::new();
        let mut before = 0;
        for (at, part) in statics.into_iter().enumerate() {
            if at == base.0 {
                before = all.len() + base.1;
            }
            all.extend(part);
            if let Some((_, clip, shapes)) = pieces.get(at) {
                all.extend(shapes.iter().cloned().map(|shape| ClippedShape { clip_rect: *clip, shape }));
            }
        }
        Err((all, before))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub open: bool,
    pub playing: bool,
    pub back: bool,
    pub on: bool,
    pub extent: Option<Extent>,
}

impl Clock {
    pub fn of(app: &app_state::app::App) -> Self {
        let sample = app.sample();
        let extent = app.playback().extent();
        let (first, last) = extent.map_or((0, 0), |extent| (extent.first, extent.last));
        let hour = sample.map_or(first, |sample| sample.hour());
        Clock { open: sample.is_some(), playing: sample.is_some_and(|sample| sample.playing), back: hour > first, on: hour < last, extent }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub size: [u32; 2],
    pub pixels_per_point: f32,
    pub zoom: f32,
    pub focused: bool,
}

#[derive(Clone, PartialEq)]
struct Header {
    role: app_state::session::Role,
    chosen: Option<crate::header::Country>,
    gone: bool,
    pending: bool,
    error: Option<String>,
    flag: Option<Result<egui::TextureId, String>>,
    campaign_flag: Option<egui::TextureId>,
    shield: Option<crate::shield_flag::Shield>,
    has_list: bool,
}

impl Header {
    fn of(header: &HeaderShown) -> Self {
        let HeaderShown { role, chosen, gone, pending, error, flag, campaign_flag, shield, list } = header;
        Header {
            role: *role,
            chosen: chosen.clone(),
            gone: *gone,
            pending: *pending,
            error: error.clone(),
            flag: flag.clone(),
            campaign_flag: *campaign_flag,
            shield: *shield,
            has_list: !list.is_empty(),
        }
    }

    fn same(&self, header: &HeaderShown) -> bool {
        self.role == header.role
            && self.chosen == header.chosen
            && self.gone == header.gone
            && self.pending == header.pending
            && self.error == header.error
            && self.flag == header.flag
            && self.campaign_flag == header.campaign_flag
            && self.shield == header.shield
            && self.has_list == !header.list.is_empty()
    }
}

fn map_tree(map: Option<&crate::access::MapTree<'_>>) -> Option<(Vec<(NodeId, Node)>, Option<egui::accesskit::Tree>, u32)> {
    map.map(|map| (map.tree.nodes.clone(), map.tree.tree.clone(), map.scale.to_bits()))
}

fn map_tree_same(kept: Option<&(Vec<(NodeId, Node)>, Option<egui::accesskit::Tree>, u32)>, shown: Option<&crate::access::MapTree<'_>>) -> bool {
    match (kept, shown) {
        (Some((nodes, tree, scale)), Some(map)) => *scale == map.scale.to_bits() && *tree == map.tree.tree && *nodes == map.tree.nodes,
        (None, None) => true,
        _ => false,
    }
}

fn spots_same(kept: &[crate::arrange::Spot], shown: &[crate::arrange::Spot], hover: Option<Pos2>) -> bool {
    kept.len() == shown.len()
        && kept.iter().zip(shown).all(|(kept, shown)| {
            let (a, b) = (&kept.controls, &shown.controls);
            let rects = [a.menu, a.country, a.time, a.view_menu, a.measure, a.icon] == [b.menu, b.country, b.time, b.view_menu, b.measure, b.icon];
            let labels = [a, b].map(|controls| [&controls.time_label, &controls.country_label, &controls.view_label, &controls.measure_label, &controls.menu_label].map(Option::as_deref));
            let hovered = hover.is_some_and(|at| [b.menu, b.country, b.time, b.view_menu, b.measure].iter().flatten().any(|rect| rect.contains(at)));
            kept.placement == shown.placement && kept.title == shown.title && kept.rect == shown.rect && kept.table == shown.table && rects && (!hovered || (kept.answered == shown.answered && labels[0] == labels[1]))
        })
}

pub struct Inputs {
    app: u64,
    clock: Clock,
    frame: Frame,
    map: Option<app_state::map::MapView>,
    map_refused: Option<String>,
    map_loading: Option<String>,
    page_note: Option<app_base::chrome_host::PageNote>,
    map_pane_cut: Option<String>,
    upgrades: BTreeMap<app_state::session::Role, app_base::ui_types::SaveUpgrade>,
    map_tile: Option<Rect>,
    grid_height: f32,
    grid_inset: f32,
    spots: Vec<crate::arrange::Spot>,
    unavailable: BTreeMap<app_state::layout::ViewRef, String>,
    header: Option<Header>,
    pointer: Option<Pos2>,
    announcement: Option<String>,
    recording: Option<usize>,
    export: ExportSeen,
    map_access: Option<(Vec<(NodeId, Node)>, Option<egui::accesskit::Tree>, u32)>,
}

struct ExportSeen {
    preview: Option<app_base::ui_types::ExportPreview>,
    counts: Option<(u64, f64)>,
    encoder: Option<String>,
    facts: Vec<app_base::ui_types::TileFacts>,
    choices: Option<crate::arrange::RowChoices>,
}

impl ExportSeen {
    fn of(shown: &app_base::ui_types::ExportShown<'_>) -> Self {
        Self { preview: shown.preview, counts: shown.counts, encoder: shown.encoder.map(str::to_owned), facts: shown.facts.iter().map(|facts| (*facts).clone()).collect(), choices: shown.choices.cloned() }
    }

    fn same(&self, shown: &app_base::ui_types::ExportShown<'_>) -> bool {
        self.preview == shown.preview && self.counts == shown.counts && self.encoder.as_deref() == shown.encoder && self.facts.iter().eq(shown.facts.iter().copied()) && self.choices.as_ref() == shown.choices
    }
}

impl Inputs {
    pub fn keepable(shown: &Shown<'_>) -> bool {
        let Shown {
            app,
            open_failure: _,
            map: _,
            map_refused: _,
            map_loading: _,
            page_note: _,
            map_pane_cut: _,
            upgrades: _,
            map_tile: _,
            grid_height: _,
            grid_inset: _,
            semantics: _,
            spots: _,
            tooltips,
            row_choices,
            widget_country_name: _,
            cells,
            unavailable: _,
            drilled_previews: _,
            map_still: _,
            header: _,
            diagnostics: _,
            detail,
            icon_menu,
            fonts: _,
            uses,
            inspected,
            pointer: _,
            announcement: _,
            map_access: _,
            map_ring,
            details,
            aircraft,
            recording: _,
            export: _,
            map_inputs: _,
            encoders: _,
            version: _,
            text: _,
            brand: _,
            maximised: _,
            full_screen: _,
            agent,
            stage: _,
        } = shown;
        let live_map_motion = app.page() == app_state::app::Location::Map
            && matches!(shown.map, Some(app_state::map::MapView::Ready { .. }))
            && shown.map_refused.is_none()
            && shown.map_loading.is_none()
            && !shown.full_screen
            && (matches!(app.playback(), app_state::playback::Playback::Scrubbing { .. })
                || app.sample().is_some_and(|sample| sample.playing));
        agent.is_none()
            && (app.page() == app_state::app::Location::Analytics || live_map_motion)
            && aircraft.as_ref().is_none_or(|a| !a.open)
            && !matches!(app.frames(), app_state::frame::Frames::Open { .. })
            && tooltips.is_empty()
            && row_choices.is_none()
            && cells.is_none()
            && detail.is_none()
            && icon_menu.is_none()
            && map_ring.is_none()
            && details.is_empty()
            && uses.is_empty()
            && inspected.is_none()
    }

    pub fn of(shown: &Shown<'_>, frame: Frame) -> Self {
        Inputs {
            app: shown.app.changes(),
            clock: Clock::of(shown.app),
            frame,
            map: shown.map.cloned(),
            map_refused: shown.map_refused.map(str::to_owned),
            map_loading: shown.map_loading.clone(),
            page_note: shown.page_note.clone(),
            map_pane_cut: shown.map_pane_cut.clone(),
            upgrades: shown.upgrades.clone(),
            map_tile: shown.map_tile,
            grid_height: shown.grid_height,
            grid_inset: shown.grid_inset,
            spots: shown.spots.to_vec(),
            unavailable: shown.unavailable.clone(),
            header: shown.header.map(Header::of),
            pointer: shown.pointer,
            announcement: shown.announcement.map(str::to_owned),
            recording: shown.recording.as_ref().map(|reader| reader.reader_id),
            export: ExportSeen::of(&shown.export),
            map_access: map_tree(shown.map_access.as_ref()),
        }
    }

    pub fn same(&self, shown: &Shown<'_>, frame: Frame, hover: Option<Pos2>) -> bool {
        self.app == shown.app.changes()
            && self.clock == Clock::of(shown.app)
            && self.frame == frame
            && self.map.as_ref() == shown.map
            && self.map_refused.as_deref() == shown.map_refused
            && self.map_loading == shown.map_loading
            && self.page_note == shown.page_note
            && self.map_pane_cut == shown.map_pane_cut
            && self.upgrades == shown.upgrades
            && self.map_tile == shown.map_tile
            && self.grid_height == shown.grid_height
            && self.grid_inset == shown.grid_inset
            && spots_same(&self.spots, shown.spots, shown.pointer.or(hover))
            && self.unavailable == *shown.unavailable
            && match (&self.header, shown.header) {
                (Some(kept), Some(header)) => kept.same(header),
                (None, None) => true,
                _ => false,
            }
            && self.pointer == shown.pointer
            && self.announcement.as_deref() == shown.announcement
            && self.recording == shown.recording.as_ref().map(|reader| reader.reader_id)
            && self.export.same(&shown.export)
            && map_tree_same(self.map_access.as_ref(), shown.map_access.as_ref())
    }
}

pub struct KeptPiece {
    pub piece: Piece,
    pub clip: Rect,
    pub shapes: Vec<Shape>,
    pub range: Range<usize>,
    pub node: Option<(egui::Id, Patch)>,
}

pub type Glyph = [u16; 2];

pub fn texts(shapes: &[Shape]) -> impl Iterator<Item = &egui::Galley> {
    shapes.iter().filter_map(|shape| match shape {
        Shape::Text(text) => Some(&*text.galley),
        _ => None,
    })
}

pub fn glyphs(shapes: &[Shape]) -> impl Iterator<Item = Glyph> + '_ {
    texts(shapes).flat_map(|galley| galley.rows.iter().flat_map(|row| row.row.glyphs.iter())).filter(|glyph| !glyph.uv_rect.is_nothing()).map(|glyph| glyph.uv_rect.min)
}

pub struct Kept {
    pub inputs: Inputs,
    pub primitives: Vec<ClippedPrimitive>,
    pub base: usize,
    pub base_pieces: usize,
    pub pieces: Vec<KeptPiece>,
    pub nodes: HashMap<egui::Id, Node>,
    pub region: Option<Node>,
    pub area: Option<Rect>,
    pub focus: NodeId,
    pub cursor: egui::CursorIcon,
    pub typing: Option<app_state::input::Field>,
    pub speed_keys: bool,
    pub central: Rect,
    pub scroll: f32,
    pub due: Option<f64>,
    pub quiet: bool,
}

impl Kept {
    pub fn animated(&self) -> bool {
        self.pieces.iter().any(|piece| matches!(piece.piece, Piece::Spinner(_)))
    }

    pub fn splice(&mut self, at: usize, primitives: Vec<ClippedPrimitive>, shapes: Vec<Shape>, node: Option<(egui::Id, Patch)>) {
        let range = self.pieces[at].range.clone();
        let grown = primitives.len() as isize - range.len() as isize;
        self.primitives.splice(range.clone(), primitives);
        if at < self.base_pieces {
            self.base = (self.base as isize + grown) as usize;
        }
        let end = (range.end as isize + grown) as usize;
        self.pieces[at].range = range.start..end;
        self.pieces[at].shapes = shapes;
        self.pieces[at].node = node;
        for later in &mut self.pieces[at + 1..] {
            later.range = (later.range.start as isize + grown) as usize..(later.range.end as isize + grown) as usize;
        }
    }

    pub fn patched(&mut self, id: egui::Id, patch: &Patch) -> Option<(NodeId, Node)> {
        let node = self.nodes.get_mut(&id)?;
        let mut changed = node.clone();
        patch.apply(&mut changed);
        if changed == *node {
            return None;
        }
        *node = changed.clone();
        Some((id.accesskit_id(), changed))
    }
}

#[derive(Default)]
pub struct Seen {
    glyphs: HashSet<Glyph>,
}

impl Seen {
    pub fn forget(&mut self) {
        self.glyphs.clear();
    }

    pub fn learn(&mut self, glyphs: impl Iterator<Item = Glyph>) {
        self.glyphs.extend(glyphs);
    }

    pub fn knows(&self, mut glyphs: impl Iterator<Item = Glyph>) -> bool {
        glyphs.all(|glyph| self.glyphs.contains(&glyph))
    }
}

#[derive(Default)]
pub struct Mirror {
    nodes: HashMap<NodeId, Node>,
    top: Option<Tree>,
    focus: Option<NodeId>,
}

impl Mirror {
    pub fn apply(&mut self, update: &mut TreeUpdate) {
        let mut moved = false;
        if let Some(tree) = &update.tree {
            moved |= self.root() != Some(tree.root);
            self.top = Some(tree.clone());
        }
        for (id, node) in &update.nodes {
            match self.nodes.get_mut(id) {
                Some(held) if held == node => {}
                Some(held) => {
                    moved |= held.children() != node.children();
                    *held = node.clone();
                }
                None => {
                    moved = true;
                    self.nodes.insert(*id, node.clone());
                }
            }
        }
        if moved {
            self.sweep();
        }
        if !self.nodes.contains_key(&update.focus)
            && let Some(root) = self.root()
        {
            update.focus = root;
        }
        self.focus = Some(update.focus);
    }

    fn root(&self) -> Option<NodeId> {
        self.top.as_ref().map(|tree| tree.root)
    }

    pub fn whole(&self) -> Option<TreeUpdate> {
        let tree = self.top.clone()?;
        let mut nodes = Vec::with_capacity(self.nodes.len());
        let mut seen = HashSet::from([tree.root]);
        let mut stack = vec![tree.root];
        while let Some(id) = stack.pop() {
            let mut node = self.nodes.get(&id)?.clone();
            let children: Vec<NodeId> = node.children().iter().copied().filter(|child| self.nodes.contains_key(child) && seen.insert(*child)).collect();
            stack.extend(&children);
            if children != node.children() {
                node.set_children(children);
            }
            nodes.push((id, node));
        }
        let focus = self.focus.filter(|focus| seen.contains(focus)).unwrap_or(tree.root);
        Some(TreeUpdate { nodes, tree: Some(tree), tree_id: TreeId::ROOT, focus })
    }

    fn sweep(&mut self) {
        let mut live = HashSet::with_capacity(self.nodes.len());
        let mut stack: Vec<NodeId> = self.root().into_iter().collect();
        while let Some(id) = stack.pop() {
            if live.insert(id)
                && let Some(node) = self.nodes.get(&id)
            {
                stack.extend(node.children().iter().copied());
            }
        }
        self.nodes.retain(|id, _| live.contains(id));
    }

    pub fn tree(&self) -> Vec<crate::chrome::A11y> {
        let mut out = Vec::new();
        let mut stack: Vec<(NodeId, usize)> = self.root().into_iter().map(|root| (root, 0)).collect();
        while let Some((id, depth)) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else { continue };
            let bounds = node.bounds().map(|b| Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)));
            let actions: Vec<String> = [
                egui::accesskit::Action::Click,
                egui::accesskit::Action::Focus,
                egui::accesskit::Action::SetValue,
                egui::accesskit::Action::Increment,
                egui::accesskit::Action::Decrement,
            ]
            .into_iter()
            .filter(|action| node.supports_action(*action))
            .map(|action| format!("{action:?}"))
            .collect();
            out.push(crate::chrome::A11y { id, depth, role: format!("{:?}", node.role()), label: node.label().map(str::to_owned), value: node.value().map(str::to_owned), bounds, focused: self.focus == Some(id), actions });
            stack.extend(node.children().iter().rev().map(|child| (*child, depth + 1)));
        }
        out
    }
}
