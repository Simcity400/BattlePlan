use scene_marks::{Fades, Key, Node, Patch, Point, Rect, Scene, Stamp};

use crate::body::{Body, Failure, Retry, Subject};
use crate::ctx::Ctx;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::family::{Button, Family, Hit, Input, Intent, Mods, Nav, Previous, Rest, Step};
use crate::model::Valid;
pub use crate::frame::KeyStop;
use crate::frame::{self, FrameContent, FrameControl, FrameLayout, TimeChip};
use crate::out::{Out, Picture, Target, hit_key};
use crate::pose::{Clock, Pose};
use crate::states::{self, HeldLook};
use crate::tooltip::Tooltip;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Env {
    revision: u64,
    art_reset: u64,
    art_load: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Scaled {
    space: f32,
    ty: f32,
}

impl Scaled {
    fn is_one(self) -> bool {
        self.space == 1.0 && self.ty == 1.0
    }

    fn drawable(self) -> bool {
        [self.space, self.ty].iter().all(|z| z.is_finite() && *z > 0.0)
    }
}

struct Zoomed {
    revision: u64,
    zoom: Scaled,
    base_scale: f32,
    tokens: scene_style::Tokens,
    styles: scene_style::FamilyStyles,
}

impl Zoomed {
    fn matches(&self, cx: &Ctx<'_>, zoom: Scaled) -> bool {
        let scene_style::Tokens { mode, typography, appearance, colour, marks, series, sequential, diverging, .. } = &self.tokens;
        let scene_style::Tokens {
            mode: other_mode,
            typography: other_typography,
            appearance: other_appearance,
            colour: other_colour,
            marks: other_marks,
            series: other_series,
            sequential: other_sequential,
            diverging: other_diverging,
            ..
        } = cx.tokens;
        self.revision == cx.revision
            && self.zoom == zoom
            && self.base_scale == cx.tokens.scale.factor()
            && mode == other_mode
            && typography == other_typography
            && appearance == other_appearance
            && colour == other_colour
            && marks == other_marks
            && series == other_series
            && sequential == other_sequential
            && diverging == other_diverging
    }
}

struct ZoomCache {
    revision: u64,
    live: Vec<Weak<Zoomed>>,
    recent: VecDeque<Arc<Zoomed>>,
}

static ZOOM_CACHE: Mutex<ZoomCache> = Mutex::new(ZoomCache {
    revision: 0,
    live: Vec::new(),
    recent: VecDeque::new(),
});

impl ZoomCache {
    fn sync_revision(&mut self, revision: u64) -> Vec<Arc<Zoomed>> {
        if self.revision != revision {
            self.revision = revision;
            self.recent.drain(..).collect()
        } else {
            Vec::new()
        }
    }

    fn lookup(&mut self, cx: &Ctx<'_>, zoom: Scaled) -> (Option<Arc<Zoomed>>, Vec<Arc<Zoomed>>) {
        let dropped = self.sync_revision(cx.revision);
        let mut found = None;
        self.live.retain(|weak| {
            if found.is_some() {
                return weak.strong_count() > 0;
            }
            match weak.upgrade() {
                Some(entry) => {
                    if entry.matches(cx, zoom) {
                        found = Some(entry);
                    }
                    true
                }
                None => false,
            }
        });
        if let Some(entry) = &found
            && let Some(pos) = self.recent.iter().position(|held| Arc::ptr_eq(held, entry))
            && pos + 1 < self.recent.len()
            && let Some(held) = self.recent.remove(pos)
        {
            self.recent.push_back(held);
        }
        (found, dropped)
    }

    fn insert_or_get(&mut self, cx: &Ctx<'_>, entry: Arc<Zoomed>, kept: usize) -> ((Arc<Zoomed>, bool), Vec<Arc<Zoomed>>) {
        let (existing, mut dropped) = self.lookup(cx, entry.zoom);
        if let Some(existing) = existing {
            dropped.push(entry);
            return ((existing, false), dropped);
        }
        self.live.push(Arc::downgrade(&entry));
        if kept > 0 {
            while self.recent.len() >= kept {
                if let Some(old) = self.recent.pop_front() {
                    dropped.push(old);
                }
            }
            self.recent.push_back(Arc::clone(&entry));
        }
        ((entry, true), dropped)
    }
}

fn shared_zoomed(cx: &Ctx<'_>, zoom: Scaled) -> Option<Arc<Zoomed>> {
    if zoom.is_one() || !zoom.drawable() {
        return None;
    }
    let (found, dropped) = {
        let mut cache = ZOOM_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        cache.lookup(cx, zoom)
    };
    drop(dropped);
    if let Some(entry) = found {
        return Some(entry);
    }
    let (tokens, styles) = zoomed_pair(cx, zoom)?;
    let created = Arc::new(Zoomed {
        revision: cx.revision,
        zoom,
        base_scale: cx.tokens.scale.factor(),
        tokens,
        styles,
    });
    let kept = cx.styles.frame.zoom_kept_count as usize;
    let (result, dropped) = {
        let mut cache = ZOOM_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        cache.insert_or_get(cx, created, kept)
    };
    drop(dropped);
    Some(result.0)
}

fn bodied<'a>(zoomed: Option<&'a Arc<Zoomed>>, (zoom, names): (Scaled, bool), cx: &Ctx<'a>) -> Ctx<'a> {
    match zoomed.filter(|z| z.zoom == zoom && z.revision == cx.revision) {
        Some(z) => Ctx { tokens: &z.tokens, styles: &z.styles, text: cx.text.restyled(&z.tokens), names, ..*cx },
        None => cx.naming(names),
    }
}

fn zoomed_pair(cx: &Ctx<'_>, zoom: Scaled) -> Option<(scene_style::Tokens, scene_style::FamilyStyles)> {
    if zoom.is_one() || !zoom.drawable() {
        return None;
    }
    let base = cx.tokens.scale.factor();
    let scale = scene_style::Scale::new(base * zoom.space).ok()?;
    let tokens = cx.tokens.rescaled(scene_style::Scale::new(base * zoom.ty).ok()?);
    let mut styles = scene_style::FamilyStyles::at(scale);
    styles.frame.rail_width = cx.styles.frame.rail_width;
    styles.frame.rail_gap = cx.styles.frame.rail_gap;
    styles.frame.rail_min_length = cx.styles.frame.rail_min_length;
    styles.frame.body_pad_bottom = cx.styles.frame.body_pad_bottom;
    styles.frame.tile_width = cx.styles.frame.tile_width;
    styles.frame.tile_height = cx.styles.frame.tile_height;
    let texts = scene_style::FamilyStyles::at(scene_style::Scale::new(base * zoom.ty).ok()?);
    (styles.table.subject_art_w, styles.table.subject_art_h) = (texts.table.subject_art_w, texts.table.subject_art_h);
    (styles.frame.plot_least, styles.frame.named_plot_least, styles.frame.time_plot_least, styles.frame.named_time_plot_least) = (texts.frame.plot_least, texts.frame.named_plot_least, texts.frame.time_plot_least, texts.frame.named_time_plot_least);
    Some((tokens, styles))
}

fn within<'a>(zoomed: &'a Option<Arc<Zoomed>>, cx: &Ctx<'a>) -> Ctx<'a> {
    match zoomed {
        Some(z) => Ctx { tokens: &z.tokens, styles: &z.styles, text: cx.text.restyled(&z.tokens), ..*cx },
        None => *cx,
    }
}

pub struct Measure<F: Family> {
    frame: FrameContent,
    footers: bool,
    size: (f32, f32),
    state: F::State,
    zoom: Scaled,
    zoomed: Option<Arc<Zoomed>>,
    natural: Option<crate::natural::Natural>,
}

impl<F: Family> Measure<F> {
    pub fn measure(&self, model: &F::Model, cx: &Ctx<'_>) {
        let zoomed = match &self.zoomed {
            _ if self.zoom.is_one() => None,
            Some(held) if held.matches(cx, self.zoom) => Some(Arc::clone(held)),
            _ => shared_zoomed(cx, self.zoom),
        };
        let laid_frame = frame::layout_in(&self.frame, self.size, true, crate::natural::column(&cx.styles.frame, self.size.0, self.natural), cx);
        let counted = frame::counted_scope(self.frame.counted.as_ref(), frame::dropped(&self.frame, &laid_frame).as_ref());
        let header = frame::header_words(&self.frame, &laid_frame, F::body_heading(model));
        let full = laid_frame.body;
        let foot = parted(F::foot(model, &self.state, &within(&zoomed, cx)), counted.as_ref(), &header);
        let share = foot.share.as_deref().or_else(|| F::drillable(model).and_then(|d| d.share.as_deref()));
        let content = foot_content(&self.frame, &foot, share, true, cx);
        let measured = if self.footers { frame::foot_height(&content, cx) } else { 0.0 };
        let body = Rect::new(full.x0, full.y0, full.x1, full.y1 - measured.min(full.height()));
        let body_cx = Ctx { header_measure: frame::shown_measure(&self.frame, &laid_frame), footer: (measured > 0.0).then_some(&foot), ..within(&zoomed, cx) };
        let layout = F::layout(model, None, &self.state, body, &body_cx, None);
        let mut out = Out::new();
        F::marks(model, &layout, &self.state, &body_cx, &mut out);
        if !self.footers {
            return;
        }
        let seen = F::in_view(model, &self.state, &layout).map(|seen| parted(seen, counted.as_ref(), &header)).filter(|seen| frame::foot_height(&foot_content(&self.frame, seen, share, true, cx), cx) == measured);
        let content = seen.as_ref().map_or(content, |seen| foot_content(&self.frame, seen, share, true, cx));
        if !F::empty(model, &layout) {
            frame::foot(&mut out, &content, full, F::body_total(&layout), None, cx);
        }
    }
}

struct Laid<F: Family> {
    layout: F::Layout,
    state: F::State,
    body: Rect,
    inputs: Option<(Valid<F::Model>, Option<Valid<F::Model>>)>,
}

struct Origin<F: Family> {
    layout: Option<F::Layout>,
    state: F::State,
    body: Rect,
    inputs: Option<(Valid<F::Model>, Option<Valid<F::Model>>)>,
    zoom: Scaled,
}

struct Press<T> {
    target: Option<Target<T>>,
    lost: bool,
}

struct Presses<T> {
    primary: Option<Press<T>>,
    secondary: Option<Press<T>>,
}

impl<T> Presses<T> {
    const NONE: Presses<T> = Presses { primary: None, secondary: None };

    fn of(&mut self, b: Button) -> &mut Option<Press<T>> {
        match b {
            Button::Primary => &mut self.primary,
            Button::Secondary => &mut self.secondary,
        }
    }
}

#[derive(PartialEq)]
struct FrameInputs {
    content: FrameContent,
    size: (f32, f32),
    column: Option<f32>,
    spans: bool,
    shows: bool,
    hover: Option<FrameControl>,
    keyed: Option<KeyStop>,
    lit: bool,
    reduced: bool,
}

pub struct Panel<F: Family> {
    frame: FrameContent,
    body: Body,
    fault: Option<Body>,
    subject: Subject,
    size: (f32, f32),
    built_size: Option<(f32, f32)>,
    resized: bool,
    zoom: f32,
    grow: f32,
    grow_type: f32,
    base: Option<crate::natural::Natural>,
    measured: Option<crate::natural::Natural>,
    regrown: bool,
    rebased: bool,
    grow_held: Option<(Rect, f32)>,
    relaying: u32,
    names: bool,
    footers: bool,
    natural: Option<crate::natural::Natural>,
    zoomed: Option<Arc<Zoomed>>,
    model: Option<Valid<F::Model>>,
    next: Option<Valid<F::Model>>,
    state: F::State,
    scene: Scene,
    pose: Pose,
    out: Out<F::Target>,
    env: Option<Env>,
    frame_inputs: Option<FrameInputs>,
    frame_stamp: Stamp,
    frame_layout: Option<FrameLayout>,
    laid: Option<Laid<F>>,
    retired: VecDeque<Valid<F::Model>>,
    hover: Option<FrameControl>,
    opened: Option<FrameControl>,
    pressed: Presses<F::Target>,
    frame_held: Option<FrameControl>,
    pointer: Option<Point>,
    focused: bool,
    keyed: Option<KeyStop>,
    under: Option<Target<F::Target>>,
    picked: Option<u64>,
    dirty: bool,
    rested: Option<Rested>,
    steady: Option<TimeChip>,
    held_for: f32,
    loading_for: f32,
    said: bool,
    playing: bool,
    reduced: bool,
    drilling: crate::drill::Drilling,
    kept_moved: bool,
    held_jump: u32,
    foot: frame::Foot,
    counted: Option<frame::Scope>,
    header: Vec<String>,
    placed: frame::FootPlaced,
    foot_height: f32,
    drawn_view: Option<frame::ViewDrawn>,
    offering: bool,
    picker: Option<Box<states::Picker>>,
    back_pick: Option<crate::body::Pick>,
    scroll_due: Option<f32>,
    scrolled: bool,
    rail_drag: Option<crate::list::RailDrag>,
    plate: Option<crate::natural::Plate>,
    below: f32,
    shown_hour: Option<i32>,
    whole: Option<Rect>,
    click: Option<crate::tooltip::Click>,
    hushed: Option<(Point, Option<Target<F::Target>>)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Rested {
    fraction: f32,
    interval: f32,
    playing: bool,
    reduced: bool,
}

impl<F: Family> Panel<F> {
    pub fn new(frame: FrameContent, subject: Subject, size: (f32, f32)) -> Self {
        Self {
            frame,
            body: Body::Loading { label: crate::body::LoadingLabel::Loading, label_shown: false },
            fault: None,
            subject,
            size,
            built_size: None,
            resized: false,
            zoom: 1.0,
            grow: 1.0,
            grow_type: 1.0,
            base: None,
            measured: None,
            regrown: false,
            rebased: false,
            grow_held: None,
            relaying: 0,
            names: true,
            footers: true,
            natural: None,
            zoomed: None,
            model: None,
            next: None,
            state: F::State::default(),
            scene: Scene::new(),
            pose: Pose::new(),
            out: Out::new(),
            env: None,
            frame_inputs: None,
            frame_stamp: Stamp::fresh(),
            frame_layout: None,
            laid: None,
            retired: VecDeque::new(),
            hover: None,
            opened: None,
            pressed: Presses::NONE,
            frame_held: None,
            pointer: None,
            focused: false,
            keyed: None,
            under: None,
            picked: None,
            dirty: true,
            rested: None,
            steady: None,
            held_for: 0.0,
            loading_for: 0.0,
            said: false,
            playing: false,
            reduced: false,
            drilling: crate::drill::Drilling::default(),
            kept_moved: false,
            held_jump: 0,
            foot: frame::Foot::default(),
            counted: None,
            header: Vec::new(),
            placed: frame::FootPlaced::default(),
            foot_height: 0.0,
            drawn_view: None,
            offering: false,
            picker: None,
            back_pick: None,
            scroll_due: None,
            scrolled: false,
            rail_drag: None,
            plate: None,
            below: 0.0,
            shown_hour: None,
            whole: None,
            click: None,
            hushed: None,
        }
    }

    pub fn carry_on(&mut self, old: &Self) {
        self.state.clone_from(&old.state);
        self.drilling.clone_from(&old.drilling);
        self.back_pick.clone_from(&old.back_pick);
        (self.offering, self.plate, self.below) = (old.offering, old.plate, old.below);
        (self.opened, self.focused) = (old.opened, old.focused);
    }

    pub fn stand_at(&mut self, hour: i32) {
        if self.steady.is_none_or(|chip| matches!(chip, TimeChip::Live { .. } | TimeChip::Reading { .. })) {
            self.steady = Some(TimeChip::Held { hour });
            self.dirty = true;
        }
    }

    pub fn take_kept_moved(&mut self) -> bool {
        std::mem::take(&mut self.kept_moved)
    }

    pub fn set_jump_hours(&mut self, hours: u32) {
        self.held_jump = hours;
    }

    pub fn next(&self) -> Option<&Valid<F::Model>> {
        self.next.as_ref()
    }

    pub fn set_model(&mut self, model: Valid<F::Model>, next: Option<Valid<F::Model>>) -> Option<Valid<F::Model>> {
        if let Some((hour, kept)) = F::kept(&model) {
            let before = self.model.as_deref().and_then(F::kept).map(|(h, _)| h);
            let jump = self.held_jump.max(1);
            let kept = if crate::pose::jumped(before, Some(hour), jump) { crate::drill::Kept::default() } else { kept.clone() };
            if kept != self.drilling.kept {
                self.drilling.kept = kept;
                self.kept_moved = true;
            }
        }
        let old = self.model.replace(model);
        let old_next = std::mem::replace(&mut self.next, next);
        self.dirty = true;
        match (&mut self.laid, old) {
            (Some(laid), Some(old)) if laid.inputs.is_none() => {
                laid.inputs = Some((old, old_next));
                None
            }
            (_, old) => old,
        }
    }

    fn retire(&mut self, inputs: Option<(Valid<F::Model>, Option<Valid<F::Model>>)>) {
        if let Some((m, _)) = inputs {
            self.retired.push_back(m);
        }
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        let zoom = if zoom.is_finite() && zoom > 0.0 { zoom } else { 1.0 };
        if self.zoom != zoom {
            self.natural = self.natural.map(|n| n.at(zoom / self.zoom));
            self.base = self.base.map(|n| n.at(zoom / self.zoom));
            self.zoom = zoom;
            self.resized = true;
            self.grow_held = None;
            self.relaid();
            self.dirty = true;
        }
    }

    pub fn set_names(&mut self, names: bool) {
        if self.names != names {
            self.names = names;
            self.relaid();
            self.out.forget();
            self.dirty = true;
        }
    }

    pub fn set_footers(&mut self, show: bool) {
        if self.footers != show {
            self.footers = show;
            self.relaid();
            self.out.forget();
            self.dirty = true;
        }
    }

    pub fn set_hour(&mut self, hour: Option<i32>) {
        if self.shown_hour != hour {
            let day = |hour: Option<i32>| hour.map(crate::date::format_day);
            self.dirty |= !self.body().shows_picture() && day(self.shown_hour) != day(hour);
            self.shown_hour = hour;
        }
    }

    fn expanded(&self) -> bool {
        self.plate.is_some()
    }

    fn held_body(&self, body: Rect) -> Rect {
        self.natural.filter(|_| self.expanded()).map_or(body, |natural| natural.held(body))
    }

    fn column(&self, cx: &Ctx<'_>) -> Option<f32> {
        self.plate.and_then(crate::natural::Plate::column).filter(|&column| column < self.size.0).or_else(|| crate::natural::column(&cx.styles.frame, self.size.0, self.natural))
    }

    fn spans(&self) -> bool {
        self.plate.and_then(crate::natural::Plate::column).is_some_and(|column| column < self.size.0)
    }

    fn relaid(&mut self) {
        if let Some(laid) = self.laid.take() {
            self.retire(laid.inputs);
        }
    }

    fn scale(&self) -> Scaled {
        Scaled { space: self.zoom * self.grow, ty: self.zoom * self.grow_type }
    }

    fn ensure_zoom(&mut self, cx: &Ctx<'_>) {
        let scale = self.scale();
        if scale.is_one() {
            self.zoomed = None;
        } else if !self.zoomed.as_ref().is_some_and(|z| z.matches(cx, scale)) {
            self.zoomed = shared_zoomed(cx, scale);
        }
    }

    fn regrow(&mut self, content: Rect, cx: &Ctx<'_>) -> bool {
        let grow = match self.natural.filter(|_| self.expanded()) {
            None if !self.expanded() => {
                self.grow_held = None;
                1.0
            }
            None => return false,
            Some(natural) => {
                let measured = natural.at(1.0 / self.grow);
                let tall = |h: f32| !natural.grows && h > content.height() + 1.0 && measured.height.is_some_and(|b| b <= content.height());
                let over = natural.width.is_some_and(|w| w > content.width() + 1.0) || natural.height.is_some_and(tall);
                let base = if over { measured } else { self.base.unwrap_or(measured) };
                let area = (content.width(), content.height());
                let wanted = crate::natural::Grow::of(&cx.styles.frame, area).by(base, area);
                let step = cx.styles.frame.grow_step_ratio;
                let held = self.grow_held.filter(|(at, _)| *at == content).map(|(_, most)| most);
                let rebased = std::mem::take(&mut self.rebased) && wanted + step + f32::midpoint(step, 0.0) < self.grow;
                if wanted < self.grow && (over || rebased || self.resized) {
                    if over {
                        self.grow_held = Some((content, wanted));
                    }
                    wanted
                } else if wanted > self.grow + step + f32::midpoint(step, 0.0) && held.is_none_or(|most| wanted <= most) {
                    wanted
                } else {
                    return false;
                }
            }
        };
        if grow == self.grow {
            return false;
        }
        self.natural = self.natural.map(|n| n.at(grow / self.grow));
        self.regrown = true;
        self.resized = true;
        self.grow = grow;
        self.grow_type = grow.min(cx.styles.frame.grow_type_ratio.max(1.0));
        self.relaid();
        true
    }

    pub fn set_subject(&mut self, subject: Subject) {
        if self.subject != subject {
            self.subject = subject;
            self.dirty = true;
        }
    }

    pub fn clear_model(&mut self) -> Option<Valid<F::Model>> {
        self.fault = None;
        if self.model.is_none() && self.next.is_none() {
            return None;
        }
        self.pressed = Presses::NONE;
        self.rail_drag = None;
        self.relight();
        let pending = match self.laid.take() {
            Some(Laid { inputs: Some(shown), .. }) => {
                self.retire(Some(shown));
                self.model.take()
            }
            Some(Laid { inputs: None, .. }) => {
                let shown = self.model.take().map(|m| (m, None));
                self.retire(shown);
                None
            }
            None => self.model.take(),
        };
        self.next = None;
        self.out.forget();
        self.dirty = true;
        pending
    }

    pub fn set_body(&mut self, body: Body) {
        if self.body != body {
            if !matches!(&body, Body::Blocked { ask, .. } if !ask.rows.is_empty()) && self.picker.take().is_some() {
                self.scroll_due = None;
                self.pressed = Presses::NONE;
                self.rail_drag = None;
                self.relight();
            }
            self.held_for = 0.0;
            self.body = body;
            self.dirty = true;
        }
    }

    pub fn set_frame(&mut self, frame: FrameContent) {
        if let Some(chip) = frame.time.filter(|chip| !matches!(chip.unwrapped(), TimeChip::Held { .. })) {
            self.steady = Some(chip.unwrapped());
        }
        if F::expanded(&mut self.state, frame.expand == Some(crate::Expand::Restore) || self.plate.is_some()) {
            self.dirty = true;
        }
        if self.frame != frame {
            self.frame = frame;
            self.dirty = true;
        }
    }

    pub fn set_playback(&mut self, hour: Option<i32>) {
        if F::played(&mut self.state, hour) {
            self.dirty = true;
        }
    }

    pub fn loading(&self) -> bool {
        matches!(self.body, Body::Loading { .. } | Body::UpdatingAnalytics { .. }) || self.model.is_none() && self.body.shows_picture()
    }

    fn held(&self, cx: &Ctx<'_>) -> HeldLook {
        match self.body {
            Body::Held { .. } => states::held_look(self.held_for, self.playing, &cx.styles.frame),
            _ => HeldLook::default(),
        }
    }


    pub fn resize(&mut self, size: (f32, f32)) {
        if self.size != size {
            self.size = size;
            self.dirty = true;
        }
    }

    pub fn retime(&mut self, hour: i32, next: Option<i32>) -> bool {
        let Some(laid) = self.laid.as_ref().filter(|l| l.inputs.is_none()) else { return false };
        let Some(model) = self.model.as_ref().filter(|_| next.is_some() == self.next.is_some()) else { return false };
        let Some(now) = F::retime(model, &laid.layout, hour) else { return false };
        let ahead = match (self.next.as_ref(), next) {
            (Some(n), Some(h)) => match F::retime(n, &laid.layout, h) {
                Some(delta) => Some(delta),
                None => return false,
            },
            _ => None,
        };
        if self.model.as_mut().is_none_or(|m| m.apply(&now).is_err()) {
            return false;
        }
        if let (Some(n), Some(delta)) = (self.next.as_mut(), ahead)
            && n.apply(&delta).is_err()
        {
            self.next = None;
            self.dirty = true;
        }
        self.scene.set_clock(hour);
        self.rested = None;
        true
    }

    pub fn model(&self) -> Option<&Valid<F::Model>> {
        self.model.as_ref()
    }

    pub fn measuring(&self) -> Measure<F> {
        Measure { frame: backed(std::borrow::Cow::Borrowed(&self.frame), self.drill()).into_owned(), footers: self.footers, size: self.size, state: self.state.clone(), zoom: self.scale(), zoomed: self.zoomed.clone(), natural: self.natural }
    }

    pub fn state(&self) -> &F::State {
        &self.state
    }

    pub fn set_state(&mut self, state: F::State) {
        if state != self.state {
            self.state = state;
            self.dirty = true;
        }
    }

    pub fn foot(&self) -> &frame::Foot {
        &self.foot
    }

    pub fn layout(&self) -> Option<&F::Layout> {
        self.laid.as_ref().map(|l| &l.layout)
    }

    pub fn picture(&self) -> &Picture<F::Target> {
        self.out.picture()
    }

    fn env_of(cx: &Ctx<'_>) -> Env {
        Env { revision: cx.revision, art_reset: cx.art.invalidation_revision(), art_load: cx.art.revision() }
    }

    fn env_reset(&self, env: Env) -> bool {
        self.env.is_none_or(|held| held.revision != env.revision || held.art_reset != env.art_reset)
    }

    fn art_moved(&self, cx: &Ctx<'_>) -> bool {
        self.env.is_some_and(|held| held.art_load != cx.art.revision()) && self.out.art_moved(cx.art)
    }

    pub fn needs_rebuild(&self, cx: &Ctx<'_>) -> bool {
        self.dirty || self.env_reset(Self::env_of(cx)) || self.art_moved(cx)
    }

    pub fn rebuild(&mut self, cx: &Ctx<'_>, fades: Fades) -> bool {
        let env = Self::env_of(cx);
        let art_invalidated = self.env.is_none_or(|held| held.art_reset != env.art_reset);
        let reset = self.env_reset(env);
        let moved = !reset && self.art_moved(cx);
        if let Some(held) = self.env.as_mut().filter(|_| !self.dirty && !reset && !moved) {
            held.art_load = env.art_load;
            return false;
        }
        let only_art = !std::mem::take(&mut self.dirty) && moved;
        self.rested = None;
        if self.pointer.is_some() && self.laid.as_ref().is_none_or(|laid| laid.inputs.is_some()) {
            self.picked = None;
            self.click = None;
        }
        self.fault = None;
        self.resized |= self.built_size.is_some_and(|built| built != self.size);
        self.built_size = Some(self.size);
        let _within = crate::missing::within(if self.frame.title.is_empty() { &self.subject.subject } else { &self.frame.title });
        self.env = Some(env);
        let outlives = moved && self.shown().is_some_and(|(model, layout)| F::outlives_art(model, layout, cx));
        if outlives {
            if self.out.redraw_art(cx.art).contains(&Key::of("frame")) {
                self.frame_inputs = None;
            }
        } else if reset || moved {
            self.out.forget();
            self.relaid();
            self.frame_inputs = None;
        }
        if self.expanded() && self.laid.as_ref().is_some_and(|l| F::changed_level(&l.state, &self.state)) {
            self.grow_held = None;
            self.base = None;
            self.natural = None;
            self.grow = 1.0;
            self.grow_type = 1.0;
            self.regrown = false;
            self.rebased = false;
            self.relaid();
        }
        self.ensure_zoom(cx);
        self.out.begin();
        self.out.b.bind(&self.scene);
        let loading = Body::Loading { label: crate::body::LoadingLabel::Loading, label_shown: false };
        let shows = {
            let state_body = if self.model.is_none() && self.body.shows_picture() { &loading } else { &self.body };
            let said = states::said_after(state_body, self.said);
            said.as_ref().unwrap_or(state_body).shows_picture()
        };
        let held = self.held(cx);
        let column = self.column(cx);
        let spans = self.spans();
        let (full, measured) = {
            let presented = backed(presented(&self.frame, self.steady, self.playing, held, self.drawn_view.as_ref()), self.drill());
            let looks = (self.lifted(), self.keyed, self.lit(), self.reduced);
            let fl = lay_frame((&mut self.frame_layout, &mut self.frame_inputs, &mut self.frame_stamp), &presented, (self.size, column, spans, shows), looks, cx);
            let full = fl.body;
            self.counted = frame::counted_scope(self.frame.counted.as_ref(), frame::dropped(&presented, fl).as_ref());
            self.header = frame::header_words(&presented, fl, self.model.as_deref().and_then(F::body_heading));
            let body_cx = bodied(self.zoomed.as_ref(), (self.scale(), self.names), cx);
            self.foot = match (&self.model, shows) {
                (Some(model), true) => parted(F::foot(model, &self.state, &body_cx), self.counted.as_ref(), &self.header),
                (None, _) if self.body == Body::Picture => frame::Foot { scope: self.counted.clone(), ..frame::Foot::default() },
                _ => frame::Foot::default(),
            };
            let share = self.foot.share.clone().or_else(|| self.drillable().and_then(|d| d.share.as_deref().map(str::to_owned)));
            let content = foot_content(&presented, &self.foot, share.as_deref(), shows, cx);
            (full, frame::foot_height(&content, cx))
        };
        let full = Rect::new(full.x0, full.y0, full.x1, (full.y1 - self.below).max(full.y0));
        let foot_h = if self.footers { measured.min(full.height()) } else { 0.0 };
        self.foot_height = foot_h;
        self.out.rail_edge = Some((full.x1, self.size.0 - cx.styles.frame.body_pad_x)).filter(|(column, plate)| column < plate);
        let whole = Rect::new(full.x0, full.y0, full.x1, full.y1 - foot_h);
        if self.regrow(whole, cx) {
            self.ensure_zoom(cx);
        }
        let body = self.held_body(whole);
        self.whole = Some(whole);
        let laid = match self.laid.take_if(|laid| only_art && outlives && laid.body == body) {
            Some(laid) => Some(laid.layout),
            None => self.fitted(shows, body, cx),
        };
        let drawn_view = match (&laid, self.model.as_deref()) {
            (Some(layout), Some(model)) => F::drawn_view(model, layout).map(|mut drawn| {
                if self.offering {
                    let body_cx = bodied(self.zoomed.as_ref(), (self.scale(), self.names), cx);
                    drawn.refused.extend(F::other_views_refused(model, &self.state, body, &body_cx));
                }
                drawn
            }),
            _ => None,
        };
        let presented = if drawn_view == self.drawn_view {
            backed(presented(&self.frame, self.steady, self.playing, held, self.drawn_view.as_ref()), self.drill())
        } else {
            self.drawn_view = drawn_view;
            let presented = backed(presented(&self.frame, self.steady, self.playing, held, self.drawn_view.as_ref()), self.drill());
            let looks = (self.lifted(), self.keyed, self.lit(), self.reduced);
            let fl = lay_frame((&mut self.frame_layout, &mut self.frame_inputs, &mut self.frame_stamp), &presented, (self.size, column, spans, shows), looks, cx);
            let counted = frame::counted_scope(self.frame.counted.as_ref(), frame::dropped(&presented, fl).as_ref());
            let header = frame::header_words(&presented, fl, self.model.as_deref().and_then(F::body_heading));
            if counted != self.counted || header != self.header {
                self.header = header;
                self.counted = counted;
                self.dirty = true;
            }
            presented
        };
        let fl = self.frame_layout.as_mut().expect("frame layout");
        let back = fl.back.and_then(|_| laid.as_ref().and_then(F::back_disc));
        if fl.back_disc != back {
            fl.back_disc = back;
            self.frame_stamp = Stamp::fresh();
        }
        let fl = self.frame_layout.as_ref().expect("frame layout");
        let (hover, keyed, lit, reduced) = (self.lifted(), self.keyed, self.lit(), self.reduced);
        self.out.group(Key::of("frame"), self.frame_stamp, |out| {
            frame::marks(&presented, fl, hover, lit, reduced, cx, out);
            if let Some(stop) = keyed {
                frame::ring(fl, stop, None, cx, out);
            }
        });
        frame::lights(&presented, fl, frame::Lights { hover, pressed: self.frame_held.is_some(), lit }, cx, &mut self.out);
        let body_cx = bodied(self.zoomed.as_ref(), (self.scale(), self.names), cx);
        let empty = match (&laid, self.model.as_deref()) {
            (Some(layout), Some(model)) => F::empty(model, layout),
            _ => false,
        };
        let share = self.foot.share.clone().or_else(|| self.drillable().and_then(|d| d.share.as_deref().map(str::to_owned)));
        if let (Some(layout), Some(model)) = (&laid, self.model.as_deref())
            && let Some(seen) = F::in_view(model, &self.state, layout).map(|seen| parted(seen, self.counted.as_ref(), &self.header)).filter(|seen| !self.footers || frame::foot_height(&foot_content(&presented, seen, share.as_deref(), shows, cx), cx) == measured)
        {
            self.foot = seen;
        }
        let on_title = !self.footers && !self.frame.pane;
        if (on_title || foot_h > 0.0) && !empty {
            let content = foot_content(&presented, &self.foot, share.as_deref(), shows, cx);
            let body_total = laid.as_ref().and_then(F::body_total);
            let stamp = crate::paint::drawn_stamp((content, crate::paint::rect_bits(full), body_total.map(crate::paint::rect_bits), hover, on_title.then_some(self.frame_stamp)));
            let mut drawn = None;
            self.out.group(Key::of("crumbs"), stamp, |out| {
                drawn = Some(if on_title { frame::foot_on_title(out, &content, fl, cx) } else { frame::foot(out, &content, full, body_total, hover, cx).1 });
            });
            if let Some(placed) = drawn {
                self.placed = placed;
            }
        } else {
            self.placed = frame::FootPlaced::default();
        }
        drop(presented);
        let state_body = if self.model.is_none() && self.body.shows_picture() { &loading } else { &self.body };
        let said = states::said_after(state_body, self.said);
        let state_body = said.as_ref().unwrap_or(state_body);
        self.out.subject = self.frame.icon.as_ref().and_then(|icon| crate::icons::Icon::from_handle(&icon.handle));
        self.out.begin_body(states::opacity(state_body, held, &body_cx));
        match (laid, self.model.as_deref()) {
            (Some(layout), Some(model)) => {
                self.out.hold(self.pose.held());
                F::marks(model, &layout, &self.state, &body_cx, &mut self.out);
                if let (Some(stop @ KeyStop::Body(at)), Some(fl)) = (keyed, self.frame_layout.as_ref())
                    && let Some(&(_, rect)) = F::stops(model, &layout).get(usize::from(at))
                {
                    frame::ring(fl, stop, Some(rect), cx, &mut self.out);
                }
                self.laid = Some(Laid { layout, state: self.state.clone(), body, inputs: None });
            }
            _ => {
                if let Body::Blocked { ask, .. } = state_body && !ask.rows.is_empty() {
                    self.picker.get_or_insert_default().marks(&ask.rows, body, &body_cx, &mut self.out);
                } else {
                    let text = state_body.text(&self.subject);
                    states::marks(state_body, &text, body, &body_cx, &mut self.out);
                }
                if let Some(laid) = self.laid.take() {
                    self.retired.extend(laid.inputs.map(|(m, _)| m));
                }
            }
        }
        let scrolled = std::mem::take(&mut self.scrolled);
        let fade_in_play = F::FADES_IN_PLAY && self.out.picture().row_clips.is_empty();
        self.scene.reconcile_from(&mut self.out.b, if self.resized || scrolled || art_invalidated || (self.playing && !fade_in_play) { Fades::NONE } else { fades });
        let faults = self.scene.faults();
        if !faults.is_empty() {
            let detail = faults.to_string();
            let failed = Body::Failed {
                failure: Failure { reason: Some(format!("Scene fault: {detail}")), detail },
                retry: Retry::Render,
            };
            if let Some(laid) = self.laid.take() {
                self.retire(laid.inputs);
            }
            self.out.forget();
            self.out.begin();
            self.frame_layout = Some(frame::layout(&self.frame, self.size.0, self.size.1, false, cx));
            self.frame_inputs = Some(FrameInputs { content: self.frame.clone(), size: self.size, column: None, spans: false, shows: false, hover: self.lifted(), keyed: self.keyed, lit: self.lit(), reduced: self.reduced });
            self.frame_stamp = Stamp::fresh();
            let fl = self.frame_layout.as_ref().expect("frame layout");
            let (content, hover, lit, reduced) = (&self.frame, self.lifted(), self.lit(), self.reduced);
            self.out.group(Key::of("frame"), self.frame_stamp, |out| frame::marks(content, fl, hover, lit, reduced, cx, out));
            self.out.begin_body(states::opacity(&failed, HeldLook::default(), cx));
            let text = failed.text(&self.subject);
            states::marks(&failed, &text, fl.body, cx, &mut self.out);
            self.scene.reconcile_from(&mut self.out.b, Fades::NONE);
            self.scene.preserve_faults(faults);
            self.fault = Some(failed);
        }
        for press in [&mut self.pressed.primary, &mut self.pressed.secondary].into_iter().flatten().filter(|p| !p.lost) {
            if let Some(t) = &press.target {
                let key = hit_key(t);
                press.lost = !self.scene.hit_keys().any(|k| k == key);
            }
        }
        let (targets, live) = (self.out.target_count(), self.scene.hit_key_count());
        if targets > live + live {
            let live: widget_data::hash::HashSet<Key> = self.scene.hit_keys().collect();
            self.out.retain_targets(|k| live.contains(k));
        }
        let column = self.column(cx);
        if self.fault.is_none() && self.relaying < cx.styles.frame.relayout_count && (self.frame_inputs.as_ref().is_some_and(|f| f.column != column) || self.held_body(whole) != body || self.regrow(whole, cx)) {
            self.dirty = true;
            self.relaying += 1;
            let rebuilt = self.rebuild(cx, fades);
            self.relaying -= 1;
            return rebuilt;
        }
        true
    }

    fn fitted(&mut self, shows: bool, body: Rect, cx: &Ctx<'_>) -> Option<F::Layout> {
        let zoom = self.scale();
        let mut origin = self.laid.take().map(|Laid { layout, state, body, inputs }| Origin { layout: Some(layout), state, body, inputs, zoom });
        self.ensure_zoom(cx);
        let laid = self.lay(shows, body, cx, origin.as_mut());
        self.natural = self.natural_of(laid.as_ref());
        let was = std::mem::replace(&mut self.measured, self.natural);
        if self.grow == 1.0 {
            self.base = self.natural;
        } else if !std::mem::take(&mut self.regrown) && was.is_some() && was != self.natural {
            self.base = self.natural.map(|n| n.at(1.0 / self.grow));
            self.rebased = true;
        }
        if let Some(origin) = origin {
            self.retire(origin.inputs);
        }
        laid
    }

    fn lay(&mut self, shows: bool, body: Rect, cx: &Ctx<'_>, origin: Option<&mut Origin<F>>) -> Option<F::Layout> {
        let model: &F::Model = self.model.as_deref().filter(|_| shows)?;
        let header_measure = self.frame_layout.as_ref().and_then(|fl| frame::shown_measure(&self.frame, fl));
        let body_cx = Ctx { header_measure, footer: (self.foot_height > 0.0).then_some(&self.foot), ..bodied(self.zoomed.as_ref(), (self.scale(), self.names), cx) };
        let layout = match origin {
            Some(origin) => {
                let (m, n) = match &origin.inputs {
                    Some((m, n)) => (&**m, n.as_deref()),
                    None => (model, self.next.as_deref()),
                };
                let at = match origin.layout.take() {
                    Some(layout) if origin.zoom == self.scale() => layout,
                    _ => F::layout(m, n, &origin.state, origin.body, &body_cx, None),
                };
                let previous = Previous { model: m, next: n, state: &origin.state, body: origin.body, layout: at };
                F::layout(model, self.next.as_deref(), &self.state, body, &body_cx, Some(previous))
            }
            None => F::layout(model, self.next.as_deref(), &self.state, body, &body_cx, None),
        };
        let settled = F::settle(model, &layout, &self.state);
        Some(if settled == self.state {
            layout
        } else {
            let before = std::mem::replace(&mut self.state, settled);
            let previous = Previous { model, next: self.next.as_deref(), state: &before, body, layout };
            F::layout(model, self.next.as_deref(), &self.state, body, &body_cx, Some(previous))
        })
    }

    fn natural_of(&self, laid: Option<&F::Layout>) -> Option<crate::natural::Natural> {
        let (layout, model) = (laid?, self.model.as_deref()?);
        F::natural(model, layout, &self.state).filter(|_| !F::empty(model, layout))
    }

    pub fn pose(&mut self, cx: &Ctx<'_>, clock: &Clock) -> bool {
        let resized = std::mem::take(&mut self.resized) && !self.pose.changes_level(self.out.picture());
        let clock = &Clock { reset: clock.reset || resized, ..*clock };
        let before = self.held(cx);
        self.held_for = counted(self.held_for, matches!(self.body, Body::Held { .. }), clock.dt);
        self.playing = clock.playing;
        self.dirty |= F::running(&mut self.state, clock.playing);
        self.dirty |= self.held(cx) != before || self.reduced != clock.reduced;
        self.reduced = clock.reduced;
        let frame = &cx.styles.frame;
        self.loading_for = counted(self.loading_for, self.loading(), clock.dt);
        let said = self.loading_for >= crate::pose::seconds(frame.loading_label_delay_ms);
        self.dirty |= said != std::mem::replace(&mut self.said, said);
        let rest_after = crate::pose::seconds(frame.scroll_rest_ms);
        if self.rail_drag.is_none()
            && let Some(scroll) = self.vertical_scroll()
        {
            let moved = scroll.tick(clock.dt, cx.tokens.motion.get(frame.scroll_motion), rest_after, clock.reduced);
            self.scroll_due = scroll.due(rest_after);
            self.dirty |= moved;
            self.scrolled |= moved;
        }
        let rest = Rested { fraction: clock.fraction, interval: clock.interval, playing: clock.playing, reduced: clock.reduced };
        if !clock.reset && self.rested == Some(rest) && self.scene.is_settled() {
            return false;
        }
        self.scene.advance(clock.dt);
        self.pose.pass_text(cx.styles.ranked_row.pass_text_opacity);
        let moved = self.pose.apply(self.out.picture(), clock, cx.tokens, &mut self.scene);
        self.dirty |= self.pose.take_reordered();
        self.rested = (clock.dt > 0.0 && !moved && self.scene.is_settled()).then_some(rest);
        let Some(at) = self.pointer else { return true };
        if self.picked == Some(self.scene.pick_epoch()) {
            return true;
        }
        let over = self.pick(at);
        let refresh = self.point_at(over.as_ref());
        let Some(laid) = &self.laid else { return true };
        let Some(model) = laid.inputs.as_ref().map(|(m, _)| m).or(self.model.as_ref()) else { return true };
        let rest = Rest { at, over: over.and_then(body) };
        self.dirty |= F::rest(model, &laid.layout, &mut self.state, &rest);
        if refresh {
            self.click = self.click_does(cx, at, rest.over);
        }
        true
    }

    pub fn waited_long(&self) -> bool {
        self.said
    }

    pub fn hour(&self) -> Option<i32> {
        self.out.picture().hour
    }

    pub fn patch_into(&mut self, patch: &mut Patch) {
        self.scene.patch_into(patch);
    }

    pub fn recycle(&mut self) -> Option<Valid<F::Model>> {
        self.retired.pop_front()
    }

    pub fn pick(&self, at: Point) -> Option<Hit<Target<F::Target>>> {
        let hit = self.scene.pick(at)?;
        Some(Hit { target: self.out.picture().target(hit.key)?, rect: hit.rect, local: hit.local })
    }

    pub fn over(&self, at: Point) -> Option<Target<F::Target>> {
        self.pick(at).map(|h| h.target)
    }

    fn posed(&self, target: &F::Target) -> Option<Rect> {
        let key = hit_key(&Target::Body(target.clone()));
        let under = self.pointer.and_then(|at| self.scene.pick(at)).filter(|h| h.key == key);
        under.map(|h| h.rect).or_else(|| self.scene.extent(key))
    }

    fn shown(&self) -> Option<(&F::Model, &F::Layout)> {
        let laid = self.laid.as_ref()?;
        let model = match &laid.inputs {
            Some((m, _)) => m,
            None => self.model.as_ref()?,
        };
        Some((&**model, &laid.layout))
    }




    fn drillable(&self) -> Option<&crate::drill::Drillable> {
        self.model.as_deref().and_then(F::drillable)
    }

    pub fn drill(&self) -> Option<crate::frame::Drill> {
        F::back(self.model.as_deref(), &self.state).or_else(|| self.drilling.frame(self.drillable())).or_else(|| {
            let pick = self.back_pick.as_ref().filter(|_| self.body.shows_picture())?;
            Some(crate::frame::Drill { title: None, suffix: String::new(), parent: Some(pick.label.to_string()), path: Vec::new() })
        })
    }

    pub fn drilling(&self) -> &crate::drill::Drilling {
        &self.drilling
    }

    pub fn set_drilling(&mut self, drilling: crate::drill::Drilling) {
        if drilling != self.drilling {
            self.drilling = drilling;
            self.dirty = true;
        }
    }

    pub fn set_root(&mut self, root: &[String]) {
        let state = F::rooted(&self.state, root);
        if state != self.state {
            self.state = state;
            self.dirty = true;
        }
        let rooted = crate::drill::Drilling::rooted(root);
        if rooted.root != self.drilling.root || rooted.label != self.drilling.label {
            self.set_drilling(rooted);
        }
    }

    pub fn hold_drill(&mut self, drill: &[String]) {
        match F::holding(&self.state, drill) {
            Some(state) if state != self.state => {
                self.state = state;
                self.dirty = true;
            }
            Some(_) => {}
            None => self.set_drilling(self.drilling.holding(drill)),
        }
    }

    pub fn drawn_view(&self) -> Option<&frame::ViewDrawn> {
        self.drawn_view.as_ref()
    }

    pub fn names_countries(&self) -> bool {
        self.model.as_deref().is_none_or(crate::model::Model::names_countries)
    }

    pub fn held_options(&self) -> Vec<crate::hold::HeldOption> {
        let mut held = self.model.as_deref().map(|model| F::held_options(model, &self.state)).unwrap_or_default();
        held.extend(self.drillable().into_iter().flat_map(|d| d.held.iter().cloned()));
        held
    }

    pub fn tooltip(&self) -> Option<Tooltip> {
        if self.rail_drag.is_some() || self.hushed.is_some() {
            return None;
        }
        if matches!(self.hover, Some(FrameControl::Title | FrameControl::Scope))
            && let (Some(note), Some(anchor)) = (&self.placed.title_note, self.placed.scope)
        {
            let title = self.drill().map_or_else(|| self.frame.title.clone(), |d| d.path(&self.frame.title));
            return Some(Tooltip::new(title, None, Vec::new(), anchor).sub(Some(note.clone())));
        }
        if self.hover == Some(FrameControl::Total)
            && let (Some(total), Some(anchor)) = (self.foot.total.as_ref(), self.placed.total)
        {
            return Some(frame::total_tooltip(&total.of_all(self.foot.all), anchor));
        }
        if self.hover == Some(FrameControl::Scope)
            && let (Some(scope), Some(anchor)) = (self.foot.scope.as_ref(), self.placed.scope)
        {
            return Some(Tooltip::new(scope.text(), None, Vec::new(), anchor));
        }
        if let Some(FrameControl::Crumb(n)) = self.hover
            && self.placed.collapsed == Some(n)
            && let (Some(d), Some(anchor)) = (self.drill(), self.placed.band)
        {
            return Some(Tooltip::new(d.path(&self.frame.title), None, Vec::new(), anchor));
        }
        if self.hover == Some(FrameControl::Expand)
            && let Some(expand) = self.frame.expand
        {
            let anchor = self.frame_layout.as_ref().and_then(|l| l.controls.iter().find(|p| p.control == FrameControl::Expand)).map(|p| p.rect)?;
            return Some(Tooltip::new(expand.label(), None, Vec::new(), anchor).keys(self.frame.expand_key.clone()));
        }
        if let Some(control @ (FrameControl::Back | FrameControl::Title)) = self.hover
            && let Some(d) = self.drill()
        {
            let anchor = self.frame_layout.as_ref().and_then(|l| if control == FrameControl::Back {
                l.back_rect().filter(|_| l.back_disc.is_none())
            } else {
                l.title.as_ref().map(|(x, t)| Rect::new(*x, 0.0, x + t.width, l.body.y0))
            })?;
            let title = if control == FrameControl::Back { d.back(&self.frame.title) } else { d.path(&self.frame.title) };
            return Some(Tooltip::new(title, None, Vec::new(), anchor));
        }
        if self.hover == Some(FrameControl::Title) {
            let anchor = self.frame_layout.as_ref().and_then(|l| l.title.as_ref().filter(|(_, t)| t.truncated).map(|(x, t)| Rect::new(*x, 0.0, x + t.width, l.body.y0)))?;
            return Some(Tooltip::new(self.frame.title.clone(), None, Vec::new(), anchor));
        }
        if let Some(picker) = &self.picker {
            return picker.tip.clone().filter(|_| self.scroll_due.is_none());
        }
        let (model, layout) = self.shown()?;
        if F::empty(model, layout) {
            return None;
        }
        let inside = true;
        let _within = crate::missing::within(if self.frame.title.is_empty() { &self.subject.subject } else { &self.frame.title });
        if let Some(KeyStop::Body(at)) = self.keyed
            && let Some((target, rect)) = F::stops(model, layout).into_iter().nth(usize::from(at))
        {
            return F::tooltip(model, layout, &target, Some(rect)).filter(Tooltip::adds).map(|tip| Tooltip { inside, ..tip });
        }
        if self.scroll_due.is_some() {
            return None;
        }
        let target = F::pointed(model, &self.state, layout)?;
        let tip = F::tooltip(model, layout, &target, self.posed(&target))?;
        let tip = Tooltip { click: self.click.or(tip.click), inside, ..tip };
        (tip.adds() || tip.click.is_some()).then_some(tip)
    }

    fn body_input(&mut self, cx: &Ctx<'_>, input: Input<F::Target>) -> Vec<Intent> {
        self.ensure_zoom(cx);
        let body_cx = bodied(self.zoomed.as_ref(), (self.scale(), self.names), cx);
        if let Some(picker) = &mut self.picker {
            let input = match input {
                Input::Wheel { at, delta, step } if picker.wheels(at) => Input::Wheel { at, delta, step },
                Input::Key { nav, mods, time_ms } if !mods.ctrl && !mods.alt => Input::Key { nav, mods, time_ms },
                Input::Focus { on } => Input::Focus { on },
                _ => return Vec::new(),
            };
            let before = picker.list.scroll.at();
            let intents = picker.input(input, &body_cx);
            if self.reduced {
                picker.list.scroll.snap();
            }
            self.scrolled |= picker.list.scroll.at() != before;
            self.scroll_due = picker.list.scroll.due(crate::pose::seconds(cx.styles.frame.scroll_rest_ms));
            self.dirty = true;
            return intents;
        }
        let was = F::scroll(&mut self.state).map(|scroll| (scroll.at(), scroll.target()));
        let across = F::scroll_x(&mut self.state).copied();
        let Some((model, layout)) = self.shown() else { return Vec::new() };
        let (mut state, intents) = F::reduce(model, layout, &self.state, &input, &body_cx);
        let scroll_due = F::scroll(&mut state).map(|scroll| {
            if self.reduced {
                scroll.snap();
            }
            scroll.due(crate::pose::seconds(cx.styles.frame.scroll_rest_ms))
        });
        let moved = F::scroll(&mut state).map(|scroll| (scroll.at(), scroll.target())) != was || F::scroll_x(&mut state).copied() != across;
        let (drills, intents): (Vec<Intent>, Vec<Intent>) = intents.into_iter().partition(|intent| matches!(intent, Intent::Drill(_)));
        let intents = if intents.iter().any(|intent| matches!(intent, Intent::OpenDetail(open) if open.source.is_none())) {
            let source = match &input {
                Input::Press { over: Some(hit), .. } | Input::Release { over: Some(hit), .. } => Some(hit.rect),
                _ => F::pointed(model, &self.state, layout).and_then(|target| self.posed(&target)),
            };
            intents
                .into_iter()
                .map(|intent| match (intent, source) {
                    (Intent::OpenDetail(open), Some(rect)) if open.source.is_none() => Intent::OpenDetail(open.from(rect)),
                    (intent, _) => intent,
                })
                .collect()
        } else {
            intents
        };
        if let Some(due) = scroll_due {
            self.scroll_due = due;
        }
        self.scrolled |= moved;
        if state != self.state {
            self.state = state;
            self.dirty = true;
        }
        for drill in drills {
            if let Intent::Drill(into) = drill
                && !self.frame.pane
            {
                self.drilling.drill(into);
                self.dirty = true;
            }
        }
        intents
    }

    fn back_to(&mut self, depth: usize) -> Vec<Intent> {
        if !self.drilling.steps.is_empty() {
            let shown = self.model.as_deref().and_then(F::drillable);
            self.dirty |= self.drilling.back_to(shown, depth);
            return Vec::new();
        }
        let steps = self.drill().map_or(0, |d| d.path.len().saturating_sub(depth));
        for _ in 0..steps {
            let _ = self.went_back();
        }
        Vec::new()
    }

    fn act(&mut self, action: crate::body::Action) -> Vec<Intent> {
        match action {
            crate::body::Action::Back(_) => self.went_back(),
            action => vec![Intent::State(action)],
        }
    }

    fn went_back(&mut self) -> Vec<Intent> {
        if !self.drilling.steps.is_empty() {
            let shown = self.model.as_deref().and_then(F::drillable);
            self.drilling.back(shown);
            self.dirty = true;
            return Vec::new();
        }
        let state = F::leave(&self.state);
        if state != self.state {
            self.state = state;
            self.dirty = true;
        } else if let Some(pick) = &self.back_pick {
            return vec![Intent::State(crate::body::Action::Pick(pick.clone()))];
        }
        Vec::new()
    }

    pub fn set_opened(&mut self, opened: Option<FrameControl>) {
        if self.opened != opened {
            self.opened = opened;
            self.dirty = true;
        }
    }

    fn lifted(&self) -> Option<FrameControl> {
        let keyed = match self.keyed {
            Some(KeyStop::Control(control)) => Some(control),
            _ => None,
        };
        self.hover.or(self.opened).or(keyed)
    }

    fn set_hover(&mut self, hover: Option<FrameControl>) {
        if self.hover != hover {
            self.hover = hover;
            self.dirty = true;
        }
    }

    fn relight(&mut self) {
        let lit = match &self.under {
            Some(Target::Action(action)) => {
                let pressed = self.pressed.primary.as_ref().is_some_and(|p| !p.lost && p.target.as_ref() == self.under.as_ref());
                Some(states::Lit { action: action.clone(), pressed })
            }
            _ => None,
        };
        if self.out.lit != lit {
            self.out.lit = lit;
            self.dirty = true;
        }
        let held = match (&self.under, self.pressed.primary.as_ref().filter(|p| !p.lost)) {
            (Some(Target::Frame(control)), Some(press)) if press.target == Some(Target::Frame(*control)) => Some(*control),
            _ => None,
        };
        if self.frame_held != held {
            self.frame_held = held;
            self.dirty = true;
        }
    }

    fn lit(&self) -> bool {
        self.pointer.is_some() || self.focused
    }

    fn point_at(&mut self, over: Option<&Hit<Target<F::Target>>>) -> bool {
        let under = over.map(|h| h.target.clone());
        let refresh = self.picked.is_none() || self.under != under;
        self.picked = Some(self.scene.pick_epoch());
        self.under = under;
        self.set_hover(match &self.under {
            Some(Target::Frame(c)) => Some(*c),
            _ => None,
        });
        self.relight();
        refresh
    }

    fn vertical_scroll(&mut self) -> Option<&mut crate::Scroll> {
        match &mut self.picker {
            Some(picker) => Some(&mut picker.list.scroll),
            None => F::scroll(&mut self.state),
        }
    }

    fn drag_rail(&mut self, drag: crate::list::RailDrag, at: Point) {
        let offset = drag.offset(at);
        if drag.across {
            let Some(x) = F::scroll_x(&mut self.state) else { return };
            if *x == offset {
                return;
            }
            *x = offset;
        } else {
            let Some(scroll) = self.vertical_scroll() else { return };
            if !scroll.follow(offset, offset) {
                return;
            }
        }
        self.scrolled = true;
        self.dirty = true;
    }

    pub fn pointer_move(&mut self, cx: &Ctx<'_>, at: Point) -> Vec<Intent> {
        if let Some(drag) = self.rail_drag {
            self.drag_rail(drag, at);
            return Vec::new();
        }
        self.dirty |= self.pointer.is_none();
        let over = self.pick(at);
        if self.hushed.as_ref().is_some_and(|(from, on)| *from != at && *on != over.as_ref().map(|hit| hit.target.clone())) {
            self.hushed = None;
        }
        self.pointer = Some(at);
        let refresh = self.point_at(over.as_ref());
        let over = over.and_then(body);
        if !refresh {
            return self.body_input(cx, Input::Move { at, over });
        }
        let intents = self.body_input(cx, Input::Move { at, over: over.clone() });
        self.click = self.click_does(cx, at, over);
        intents
    }

    fn click_does(&self, cx: &Ctx<'_>, at: Point, over: Option<Hit<F::Target>>) -> Option<crate::tooltip::Click> {
        let body_cx = bodied(self.zoomed.as_ref(), (self.scale(), self.names), cx);
        let (model, layout) = self.shown()?;
        let (pressed, _) = F::reduce(model, layout, &self.state, &Input::Press { at, over: over.clone(), button: Button::Primary }, &body_cx);
        let (released, intents) = F::reduce(model, layout, &pressed, &Input::Release { at, over, button: Button::Primary }, &body_cx);
        let drilled = F::back(Some(model), &released).filter(|drill| F::back(Some(model), &self.state).as_ref() != Some(drill)).map(|_| crate::tooltip::Click::Drill);
        intents.iter().filter(|intent| !(self.frame.pane && matches!(intent, Intent::Drill(_)))).find_map(crate::tooltip::Click::of).or(drilled)
    }

    pub fn pointer_leave(&mut self, cx: &Ctx<'_>) -> Vec<Intent> {
        self.rail_drag = None;
        self.dirty |= self.pointer.is_some();
        self.set_hover(None);
        self.pressed = Presses::NONE;
        self.pointer = None;
        self.under = None;
        self.click = None;
        self.hushed = None;
        self.relight();
        self.body_input(cx, Input::Leave)
    }

    pub fn press(&mut self, cx: &Ctx<'_>, at: Point, button: Button) -> Vec<Intent> {
        self.set_keyed(None);
        if button == Button::Primary
            && let Some(rail) = self.out.rails.iter().find(|rail| rail.hit(cx.styles.frame.click_slop).contains(at))
        {
            let drag = rail.grab(at);
            let _ = self.pointer_leave(cx);
            self.rail_drag = Some(drag);
            self.scroll_due = None;
            self.drag_rail(drag, at);
            return Vec::new();
        }
        let over = self.pick(at);
        *self.pressed.of(button) = Some(Press { target: over.as_ref().map(|h| h.target.clone()), lost: false });
        if button == Button::Primary {
            self.hushed = Some((at, over.as_ref().map(|h| h.target.clone())));
        }
        self.relight();
        match over {
            Some(Hit { target: Target::Body(_), .. }) | None => self.body_input(cx, Input::Press { at, over: over.and_then(body), button }),
            Some(_) => Vec::new(),
        }
    }

    pub fn release(&mut self, cx: &Ctx<'_>, at: Point, button: Button) -> Vec<Intent> {
        if button == Button::Primary && let Some(drag) = self.rail_drag.take() {
            self.drag_rail(drag, at);
            return self.pointer_move(cx, at);
        }
        let over = self.pick(at);
        let pressed = self.pressed.of(button).take().filter(|p| !p.lost).and_then(|p| p.target);
        self.relight();
        let primary = button == Button::Primary;
        let secondary = button == Button::Secondary;
        let intents = self.released(cx, at, button, over.clone(), pressed, (primary, secondary));
        self.click = self.click_does(cx, at, over.and_then(body));
        intents
    }

    fn released(&mut self, cx: &Ctx<'_>, at: Point, button: Button, over: Option<Hit<Target<F::Target>>>, pressed: Option<Target<F::Target>>, (primary, secondary): (bool, bool)) -> Vec<Intent> {
        match over.as_ref().map(|h| &h.target) {
            Some(Target::Frame(FrameControl::Icon)) if secondary && pressed == Some(Target::Frame(FrameControl::Icon)) => {
                vec![Intent::IconMenu { at: (at.x.round() as i32, at.y.round() as i32) }]
            }
            Some(Target::Frame(FrameControl::Back)) if primary && pressed == Some(Target::Frame(FrameControl::Back)) => self.went_back(),
            Some(Target::Frame(FrameControl::Crumb(n))) if primary && pressed == Some(Target::Frame(FrameControl::Crumb(*n))) => self.back_to(usize::from(*n)),
            Some(Target::Frame(c)) if primary && pressed == Some(Target::Frame(*c)) => vec![Intent::Control(*c)],
            Some(Target::Action(a)) if primary && pressed.as_ref() == Some(&Target::Action(a.clone())) => {
                let a = a.clone();
                self.act(a)
            }
            Some(t @ Target::Body(_)) if pressed.as_ref() == Some(t) => self.body_input(cx, Input::Release { at, over: over.and_then(body), button }),
            _ => self.body_input(cx, Input::Release { at, over: None, button }),
        }
    }

    pub fn wheels(&self, at: Point) -> bool {
        self.picker.as_ref().is_some_and(|picker| picker.wheels(at)) || self.shown().is_some_and(|(_, layout)| F::wheels(layout, at))
    }

    pub fn pick_focus(&self) -> Option<&crate::body::Set> {
        self.picker.as_ref()?.list.focus.as_ref()
    }

    pub fn wheel(&mut self, cx: &Ctx<'_>, at: Point, delta: Point, step: Step) -> Vec<Intent> {
        self.body_input(cx, Input::Wheel { at, delta, step })
    }

    pub fn key(&mut self, cx: &Ctx<'_>, nav: Nav, mods: Mods, time_ms: u64) -> Vec<Intent> {
        if let Some(KeyStop::Body(at)) = self.keyed {
            return match nav {
                Nav::Activate if !mods.ctrl && !mods.alt => self.body_stops().get(usize::from(at)).map_or_else(Vec::new, |&(_, rect)| self.click_at(cx, rect.centre())),
                Nav::Escape => {
                    self.set_keyed(Some(KeyStop::Panel));
                    Vec::new()
                }
                _ => Vec::new(),
            };
        }
        if let Some(KeyStop::Control(control)) = self.keyed {
            return match nav {
                Nav::Activate if !mods.ctrl && !mods.alt => match control {
                    FrameControl::Back => self.went_back(),
                    control => vec![Intent::Control(control)],
                },
                Nav::Escape => {
                    self.set_keyed(Some(KeyStop::Panel));
                    Vec::new()
                }
                _ => Vec::new(),
            };
        }
        if nav == Nav::Escape && (!self.drilling.steps.is_empty() || self.back_pick.is_some() && self.body.shows_picture()) {
            return self.went_back();
        }
        if self.picker.is_none() && self.shown().is_none() {
            if nav == Nav::Activate && !mods.ctrl && !mods.alt {
                let state_body = self.body();
                if !state_body.shows_picture() {
                    let text = state_body.text(&self.subject);
                    if let Some(action) = text.actions.iter().find(|a| a.primary()).or_else(|| text.actions.first()) {
                        return self.act(action.clone());
                    }
                }
            }
            return Vec::new();
        }
        self.body_input(cx, Input::Key { nav, mods, time_ms })
    }

    pub fn activate(&mut self, cx: &Ctx<'_>, key: Key) -> Vec<Intent> {
        if let Some(target) = self.out.picture().target(key) {
            return match target {
                Target::Frame(FrameControl::Back) => self.went_back(),
                Target::Frame(FrameControl::Crumb(n)) => self.back_to(usize::from(n)),
                Target::Frame(other) => vec![Intent::Control(other)],
                Target::Action(action) => self.act(action),
                Target::Body(_) => {
                    let Some(rect) = self.scene.extent(key) else { return Vec::new() };
                    self.click_at(cx, rect.centre())
                }
            };
        }
        let Some(rect) = self.scene.semantics().into_iter().find(|node| node.key == key && !node.bounds.is_empty()).map(|node| node.bounds) else {
            return Vec::new();
        };
        self.click_at(cx, rect.centre())
    }

    fn click_at(&mut self, cx: &Ctx<'_>, at: Point) -> Vec<Intent> {
        let mut intents = self.press(cx, at, Button::Primary);
        intents.extend(self.release(cx, at, Button::Primary));
        intents
    }

    fn body_stops(&self) -> Vec<(F::Target, Rect)> {
        match (self.model.as_deref(), self.laid.as_ref()) {
            (Some(model), Some(laid)) => F::stops(model, &laid.layout),
            _ => Vec::new(),
        }
    }

    pub fn tab(&mut self, back: bool) -> bool {
        let mut stops = self.frame_layout.as_ref().map_or_else(|| vec![KeyStop::Panel], key_stops);
        stops.extend((0..self.body_stops().len()).filter_map(|at| u8::try_from(at).ok()).map(KeyStop::Body));
        let at = self.keyed.and_then(|stop| stops.iter().position(|held| *held == stop));
        let next = match (at, back) {
            (None, false) => Some(0),
            (None, true) => stops.len().checked_sub(1),
            (Some(at), false) => Some(at + 1).filter(|next| *next < stops.len()),
            (Some(at), true) => at.checked_sub(1),
        };
        self.set_keyed(next.map(|at| stops[at]));
        next.is_some()
    }

    pub fn keyed(&self) -> Option<KeyStop> {
        self.keyed
    }

    fn set_keyed(&mut self, keyed: Option<KeyStop>) {
        if self.keyed != keyed {
            self.keyed = keyed;
            self.dirty = true;
        }
    }

    pub fn focus(&mut self, cx: &Ctx<'_>, on: bool) -> Vec<Intent> {
        self.dirty |= self.focused != on;
        self.focused = on;
        if !on {
            self.keyed = None;
            self.pressed = Presses::NONE;
            self.rail_drag = None;
            self.relight();
        }
        self.body_input(cx, Input::Focus { on })
    }

    pub(crate) fn body_rect(&self) -> Option<Rect> {
        self.frame_layout.as_ref().map(|l| l.body)
    }

    pub fn picture_rect(&self) -> Option<Rect> {
        self.body_rect().map(|body| Rect::new(body.x0, body.y0, body.x1, body.y1 - self.foot_height))
    }
}

pub trait PanelView {
    fn set_back_pick(&mut self, pick: Option<crate::body::Pick>);
    fn frame(&self) -> &FrameContent;
    fn body(&self) -> &Body;
    fn plate(&self, room: crate::natural::Room) -> Option<crate::natural::Plate>;
    fn set_plate(&mut self, plate: Option<crate::natural::Plate>);
    fn set_below(&mut self, below: f32);
    fn rows_in(&self) -> Option<u32>;
    fn scene(&self) -> &Scene;
    fn scene_mut(&mut self) -> &mut Scene;
    fn reset_gpu(&mut self);
    fn style_stale(&self, cx: &Ctx<'_>) -> bool;
    fn probe(&mut self, probe: &Ctx<'_>, live: &Ctx<'_>) -> Vec<scene_marks::Painted>;
    fn due(&self) -> Option<f32>;
    fn scrolling(&self) -> bool;
    fn patch(&mut self) -> Patch;
    fn semantics(&self) -> Vec<Node>;
    fn drawn(&self) -> Vec<crate::fact::Drawn>;
    fn moved(&self) -> Option<&str>;
    fn set_offering(&mut self, offering: bool);
    fn drilled(&self) -> Option<(Vec<String>, String)>;
}

impl<F: Family> PanelView for Panel<F> {
    fn set_back_pick(&mut self, pick: Option<crate::body::Pick>) {
        self.dirty |= self.back_pick != pick;
        self.back_pick = pick;
    }

    fn frame(&self) -> &FrameContent {
        &self.frame
    }

    fn body(&self) -> &Body {
        self.fault.as_ref().unwrap_or(&self.body)
    }

    fn plate(&self, room: crate::natural::Room) -> Option<crate::natural::Plate> {
        let whole = self.whole.filter(|_| !self.loading())?;
        let natural = self.natural.filter(|_| self.model.is_some() && self.laid.is_some()).map(|natural| self.base.unwrap_or_else(|| natural.at(1.0 / self.grow)));
        let width = self.frame_inputs.as_ref().and_then(|inputs| inputs.column).unwrap_or(self.size.0);
        Some(crate::natural::plate(natural, (width - whole.width(), self.size.1 - whole.height()), room))
    }

    fn set_plate(&mut self, plate: Option<crate::natural::Plate>) {
        if self.plate != plate {
            F::expanded(&mut self.state, self.frame.expand == Some(crate::Expand::Restore) || plate.is_some());
            self.plate = plate;
            self.resized = true;
            self.dirty = true;
        }
    }

    fn set_below(&mut self, below: f32) {
        let below = below.max(0.0);
        if self.below != below {
            self.below = below;
            self.relaid();
            self.dirty = true;
        }
    }

    fn rows_in(&self) -> Option<u32> {
        let (model, layout) = self.shown()?;
        let whole = self.whole?;
        let narrowed = self.frame_inputs.as_ref().and_then(|inputs| inputs.column).map_or(0.0, |column| self.size.0 - column);
        F::rows_in(model, layout, Rect::new(whole.x0, whole.y0, whole.x1 + narrowed, whole.y1))
    }

    fn scene(&self) -> &Scene {
        &self.scene
    }

    fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }

    fn reset_gpu(&mut self) {
        self.scene.reset_sent();
        self.out.forget();
        self.env = None;
        self.dirty = true;
    }

    fn style_stale(&self, cx: &Ctx<'_>) -> bool {
        self.scene.mark_count() > 0 && self.env.is_none_or(|held| held.revision != cx.revision || held.art_reset != cx.art.invalidation_revision())
    }

    fn probe(&mut self, probe: &Ctx<'_>, live: &Ctx<'_>) -> Vec<scene_marks::Painted> {
        let (held, pending, env, scrolled) = (self.scene.clone(), self.dirty, self.env, self.scrolled);
        self.rebuild(probe, Fades::NONE);
        let painted = self.scene.painted();
        self.rebuild(live, Fades::NONE);
        self.scene = held;
        self.dirty = pending || env != self.env;
        self.scrolled = scrolled;
        painted
    }

    fn due(&self) -> Option<f32> {
        self.pose.due().into_iter().chain(self.scroll_due).reduce(f32::min)
    }

    fn scrolling(&self) -> bool {
        self.scroll_due.is_some()
    }

    fn patch(&mut self) -> Patch {
        self.scene.patch()
    }

    fn semantics(&self) -> Vec<Node> {
        self.scene.semantics()
    }

    fn drawn(&self) -> Vec<crate::fact::Drawn> {
        let drawn = self.out.shown_art();
        let shown = |art: &crate::Art| drawn.contains(&*art.handle);
        let mut d = self.shown().map_or_else(Vec::new, |(model, layout)| [F::drawn(model, layout), F::unshown(model, layout, &shown)].concat());
        d.sort();
        d
    }

    fn moved(&self) -> Option<&str> {
        self.model.as_deref().and_then(F::moved)
    }

    fn set_offering(&mut self, offering: bool) {
        if self.offering != offering {
            self.offering = offering;
            self.dirty = true;
        }
    }

    fn drilled(&self) -> Option<(Vec<String>, String)> {
        let drill = self.drill()?;
        let root = if self.drilling.steps.is_empty() { F::root_of(self.model.as_deref(), &self.state) } else { self.drilling.root_of(self.drillable()) };
        Some((root, drill.title(&self.frame.title)))
    }
}


fn counted(so_far: f32, on: bool, dt: f32) -> f32 {
    if !on {
        0.0
    } else if so_far == 0.0 {
        scene_style::first_step(f64::from(dt)) as f32
    } else {
        so_far + dt
    }
}

fn key_stops(l: &FrameLayout) -> Vec<KeyStop> {
    let placed = l.measure.iter().chain(&l.controls).map(|placed| (placed.rect.x0, placed.control));
    let mut controls: Vec<(f32, FrameControl)> = l.back_rect().map(|rect| (rect.x0, FrameControl::Back)).into_iter().chain(placed).filter(|(_, control)| KEYED.contains(control)).collect();
    controls.sort_by(|a, b| a.0.total_cmp(&b.0));
    std::iter::once(KeyStop::Panel).chain(controls.into_iter().map(|(_, control)| KeyStop::Control(control))).collect()
}

const KEYED: &[FrameControl] = &[FrameControl::Back, FrameControl::Measure, FrameControl::Country, FrameControl::ViewMenu, FrameControl::Time, FrameControl::Expand, FrameControl::Menu];

fn lay_frame<'a>(
    (layout, inputs, stamp): (&'a mut Option<FrameLayout>, &mut Option<FrameInputs>, &mut Stamp),
    content: &FrameContent,
    (size, column, spans, shows): ((f32, f32), Option<f32>, bool, bool),
    (hover, keyed, lit, reduced): (Option<FrameControl>, Option<KeyStop>, bool, bool),
    cx: &Ctx<'_>,
) -> &'a FrameLayout {
    let unchanged = inputs.as_ref().is_some_and(|f| f.content == *content && f.size == size && f.column == column && f.spans == spans && f.shows == shows && f.hover == hover && f.keyed == keyed && f.lit == lit && f.reduced == reduced);
    if !unchanged || layout.is_none() {
        *layout = Some(if spans { frame::layout_spanning(content, size, shows, column, cx) } else { frame::layout_in(content, size, shows, column, cx) });
        *inputs = Some(FrameInputs { content: content.clone(), size, column, spans, shows, hover, keyed, lit, reduced });
        *stamp = Stamp::fresh();
    }
    layout.as_ref().expect("frame layout")
}

fn presented<'a>(frame: &'a FrameContent, steady: Option<TimeChip>, playing: bool, held: HeldLook, drawn: Option<&frame::ViewDrawn>) -> std::borrow::Cow<'a, FrameContent> {
    let views = frame.views.as_ref().zip(drawn).map(|(views, drawn)| views.drawing(drawn)).filter(|views| Some(views) != frame.views.as_ref());
    let country = frame.country.as_ref().zip(drawn.and_then(|drawn| drawn.shown)).filter(|(chip, shown)| chip.count.is_some_and(|chosen| chosen != *shown)).map(|(chip, shown)| chip.drawing(shown));
    let time = frame.time.filter(|chip| matches!(chip.unwrapped(), TimeChip::Held { .. })).map(|chip| {
        let steady = steady.unwrap_or(TimeChip::Live { playing });
        if chip.is_static() { steady.as_static() } else { steady }
    });
    if views.is_none() && time.is_none() && country.is_none() {
        return std::borrow::Cow::Borrowed(frame);
    }
    let busy = if time.is_some() { held.spinner } else { frame.busy };
    std::borrow::Cow::Owned(FrameContent { time: time.or(frame.time), busy, views: views.or_else(|| frame.views.clone()), country: country.or_else(|| frame.country.clone()), ..frame.clone() })
}

fn foot_content<'a>(frame: &'a FrameContent, foot: &'a frame::Foot, share: Option<&'a str>, shows: bool, cx: &Ctx<'_>) -> frame::FootContent<'a> {
    frame::FootContent {
        title: &frame.title,
        path: frame.back.as_ref().filter(|d| shows && !d.path.is_empty() && cx.offers(frame::FOOT_PATH)),
        share,
        scope: foot.scope.as_ref(),
        total: foot.total.as_ref().filter(|t| t.shown() && cx.offers(frame::FOOT_TOTAL)),
        all: foot.all,
    }
}

fn parted(foot: frame::Foot, counted: Option<&frame::Scope>, header: &[String]) -> frame::Foot {
    let unit = foot.total.as_ref().filter(|total| total.shown()).and_then(|total| total.unit.as_deref());
    frame::Foot { scope: frame::said_once(frame::counted_scope(foot.scope.as_ref(), counted), header, unit), ..foot }
}

fn backed(frame: std::borrow::Cow<'_, FrameContent>, back: Option<crate::frame::Drill>) -> std::borrow::Cow<'_, FrameContent> {
    match back {
        Some(back) => std::borrow::Cow::Owned(FrameContent { back: Some(back), ..frame.into_owned() }),
        None => frame,
    }
}

fn body<T>(hit: Hit<Target<T>>) -> Option<Hit<T>> {
    match hit.target {
        Target::Body(target) => Some(Hit { target, rect: hit.rect, local: hit.local }),
        _ => None,
    }
}
