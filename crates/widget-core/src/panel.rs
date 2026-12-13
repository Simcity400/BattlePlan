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

struct Zoomed {
    revision: u64,
    zoom: f32,
    factor: f32,
    base_scale: f32,
    tokens: scene_style::Tokens,
    styles: scene_style::FamilyStyles,
}

impl Zoomed {
    fn matches(&self, cx: &Ctx<'_>, zoom: f32, factor: f32) -> bool {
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
            && self.factor == factor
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

    fn lookup(&mut self, cx: &Ctx<'_>, zoom: f32, factor: f32) -> (Option<Arc<Zoomed>>, Vec<Arc<Zoomed>>) {
        let dropped = self.sync_revision(cx.revision);
        let mut found = None;
        self.live.retain(|weak| {
            if found.is_some() {
                return weak.strong_count() > 0;
            }
            match weak.upgrade() {
                Some(entry) => {
                    if entry.matches(cx, zoom, factor) {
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
        let (existing, mut dropped) = self.lookup(cx, entry.zoom, entry.factor);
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

fn shared_zoomed(cx: &Ctx<'_>, zoom: f32, factor: f32) -> Option<(Arc<Zoomed>, bool)> {
    if factor == 1.0 || !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    let (found, dropped) = {
        let mut cache = ZOOM_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        cache.lookup(cx, zoom, factor)
    };
    drop(dropped);
    if let Some(entry) = found {
        return Some((entry, false));
    }
    let (tokens, styles) = zoomed_pair(cx, zoom, factor)?;
    let created = Arc::new(Zoomed {
        revision: cx.revision,
        zoom,
        factor,
        base_scale: cx.tokens.scale.factor(),
        tokens,
        styles,
    });
    let kept = fit_rules(cx).kept;
    let (result, dropped) = {
        let mut cache = ZOOM_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        cache.insert_or_get(cx, created, kept)
    };
    drop(dropped);
    Some(result)
}

#[cfg(test)]
pub(crate) fn with_zoom_cache_locked<R>(f: impl FnOnce() -> R) -> R {
    let _guard = ZOOM_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    f()
}

fn bodied<'a>(zoomed: Option<&'a Arc<Zoomed>>, zoom: f32, factor: f32, cx: &Ctx<'a>) -> Ctx<'a> {
    match zoomed.filter(|z| z.factor == factor && z.zoom == zoom && z.revision == cx.revision) {
        Some(z) => Ctx { tokens: &z.tokens, styles: &z.styles, text: cx.text.restyled(&z.tokens), ..*cx },
        None => *cx,
    }
}

fn zoomed_pair(cx: &Ctx<'_>, zoom: f32, factor: f32) -> Option<(scene_style::Tokens, scene_style::FamilyStyles)> {
    if factor == 1.0 || !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    let base = cx.tokens.scale.factor();
    let scale = scene_style::Scale::new(base * factor).ok()?;
    let theme = scene_style::Theme::built_in(cx.tokens.mode).with_appearance(&cx.tokens.appearance);
    let mut tokens = scene_style::Tokens::resolve(&theme, scale).typed(cx.tokens.typography);
    if factor > zoom
        && let Ok(zoomed) = scene_style::Scale::new(base * zoom)
    {
        let rules = fit_rules(cx);
        tokens = tokens.type_capped(zoomed, rules.title, rules.type_title);
    }
    tokens.colour = cx.tokens.colour;
    tokens.marks = cx.tokens.marks;
    tokens.series = cx.tokens.series.clone();
    tokens.sequential = cx.tokens.sequential.clone();
    tokens.diverging = cx.tokens.diverging.clone();
    let styles = scene_style::FamilyStyles::at(scale);
    Some((tokens, styles))
}

fn fit_rules(cx: &Ctx<'_>) -> crate::natural::Rules {
    crate::natural::Rules::of(&cx.styles.frame).typed_by(&cx.tokens.type_scale)
}

fn within<'a>(zoomed: &'a Option<Arc<Zoomed>>, cx: &Ctx<'a>) -> Ctx<'a> {
    match zoomed {
        Some(z) => Ctx { tokens: &z.tokens, styles: &z.styles, text: cx.text.restyled(&z.tokens), ..*cx },
        None => *cx,
    }
}

pub struct Measure<F: Family> {
    frame: FrameContent,
    size: (f32, f32),
    state: F::State,
    zoom: f32,
    fit: f32,
    zoomed: Option<Arc<Zoomed>>,
    natural: Option<crate::natural::Natural>,
    rest: Option<crate::natural::Rest>,
}

impl<F: Family> Measure<F> {
    pub fn measure(&self, model: &F::Model, cx: &Ctx<'_>) {
        let at = |held: &mut Option<Arc<Zoomed>>, fit: f32| {
            let factor = self.zoom * fit;
            if factor == 1.0 {
                *held = None;
            } else if !held.as_ref().is_some_and(|z| z.matches(cx, self.zoom, factor)) {
                *held = if self.zoomed.as_ref().is_some_and(|z| z.matches(cx, self.zoom, factor)) {
                    self.zoomed.clone()
                } else {
                    shared_zoomed(cx, self.zoom, factor).map(|(entry, _)| entry)
                };
            }
        };
        let laid_frame = frame::layout_in(&self.frame, self.size, true, fit_rules(cx).column(self.size.0, self.natural), cx);
        let counted = frame::counted_scope(self.frame.counted.as_ref(), frame::dropped(&self.frame, &laid_frame).as_ref());
        let full = laid_frame.body;
        let mut zoomed = self.zoomed.clone();
        at(&mut zoomed, self.fit);
        let part = (F::part_not_recorded(model), F::not_recorded(model));
        let foot = parted(F::foot(model, &self.state, &within(&zoomed, cx)), &part, counted.as_ref());
        let share = foot.share.as_deref().or_else(|| F::drillable(model).and_then(|d| d.share.as_deref()));
        let content = foot_content(&self.frame, &foot, share, true, cx);
        let measured = frame::foot_height(&content, cx);
        let body = Rect::new(full.x0, full.y0, full.x1, full.y1 - measured.min(full.height()));
        let rules = fit_rules(cx);
        let mut solve = crate::natural::Solve::new(rules, (body.width(), body.height()), self.rest);
        let mut fit = self.natural.map_or(self.fit, |natural| solve.next(self.fit, natural));
        if fit != self.fit {
            at(&mut zoomed, fit);
        }
        let mut layout = F::layout(model, None, &self.state, body, &within(&zoomed, cx));
        for _ in 0..rules.kept {
            let natural = F::natural(model, &layout, &self.state).filter(|_| !F::empty(model, &layout)).map(|natural| natural.at(1.0 / fit));
            let solved = natural.map_or(1.0, |natural| solve.next(fit, natural));
            if solved == fit {
                break;
            }
            fit = solved;
            at(&mut zoomed, fit);
            layout = F::layout(model, None, &self.state, body, &within(&zoomed, cx));
        }
        let body_cx = within(&zoomed, cx);
        let mut out = Out::new();
        F::marks(model, &layout, &self.state, &body_cx, &mut out);
        let seen = F::in_view(model, &self.state, &layout).map(|seen| parted(seen, &part, counted.as_ref())).filter(|seen| frame::foot_height(&foot_content(&self.frame, seen, share, true, cx), cx) == measured);
        let content = seen.as_ref().map_or(content, |seen| foot_content(&self.frame, seen, share, true, cx));
        if !F::empty(model, &layout) {
            frame::foot(&mut out, &content, full, None, cx);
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
    factor: f32,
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
    fit: f32,
    natural: Option<crate::natural::Natural>,
    rest: Option<crate::natural::Rest>,
    zoomed: Option<Arc<Zoomed>>,
    solves: u64,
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
    pointer: Option<Point>,
    focused: bool,
    keyed: Option<KeyStop>,
    under: Option<Target<F::Target>>,
    picked: u64,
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
    part: (Option<std::sync::Arc<str>>, Option<std::sync::Arc<str>>),
    counted: Option<frame::Scope>,
    placed: frame::FootPlaced,
    foot_height: f32,
    drawn_view: Option<frame::ViewDrawn>,
    offering: bool,
    scroll_due: Option<f32>,
    reserve: Option<crate::natural::Reserve>,
    whole: Option<Rect>,
    band: Option<Rect>,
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
            fit: 1.0,
            natural: None,
            rest: None,
            zoomed: None,
            solves: 0,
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
            pointer: None,
            focused: false,
            keyed: None,
            under: None,
            picked: 0,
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
            part: (None, None),
            counted: None,
            placed: frame::FootPlaced::default(),
            foot_height: 0.0,
            drawn_view: None,
            offering: false,
            scroll_due: None,
            reserve: None,
            whole: None,
            band: None,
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
        self.part = (F::part_not_recorded(&model), F::not_recorded(&model));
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

    pub fn frame(&self) -> &FrameContent {
        &self.frame
    }

    pub fn body(&self) -> &Body {
        self.fault.as_ref().unwrap_or(&self.body)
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
            self.rest = None;
            self.zoom = zoom;
            self.relaid();
            self.dirty = true;
        }
    }

    pub fn fit(&self) -> f32 {
        self.fit
    }

    pub fn companion_room(&self, gap: f32) -> Option<crate::natural::Reserve> {
        let model = self.model.as_deref()?;
        let layout = self.laid.as_ref().map(|laid| &laid.layout)?;
        let natural = self.natural.filter(|_| !F::empty(model, layout))?;
        crate::natural::Reserve::for_companion(self.whole?, natural, self.fit, gap)
    }

    pub fn set_reserve(&mut self, reserve: Option<crate::natural::Reserve>) {
        if self.reserve != reserve {
            self.reserve = reserve;
            self.dirty = true;
        }
    }

    pub fn band(&self) -> Option<Rect> {
        self.band
    }

    pub fn solves(&self) -> u64 {
        self.solves
    }

    fn factor(&self) -> f32 {
        self.zoom * self.fit
    }

    fn relaid(&mut self) {
        if let Some(laid) = self.laid.take() {
            self.retire(laid.inputs);
        }
    }

    fn refit(&mut self, fit: f32, cx: &Ctx<'_>) -> bool {
        if fit == self.fit {
            return false;
        }
        self.fit = fit;
        self.solves += 1;
        self.ensure_zoom(cx);
        true
    }

    fn ensure_zoom(&mut self, cx: &Ctx<'_>) {
        let factor = self.factor();
        if factor == 1.0 {
            self.zoomed = None;
            return;
        }
        if self.zoomed.as_ref().is_some_and(|z| z.matches(cx, self.zoom, factor)) {
            return;
        }
        match shared_zoomed(cx, self.zoom, factor) {
            Some((entry, created)) => {
                if created {
                    self.solves += 1;
                }
                self.zoomed = Some(entry);
            }
            None => self.zoomed = None,
        }
    }

    pub fn set_subject(&mut self, subject: Subject) {
        if self.subject != subject {
            self.subject = subject;
            self.dirty = true;
        }
    }

    pub fn clear_model(&mut self) -> Option<Valid<F::Model>> {
        self.pressed = Presses::NONE;
        self.relight();
        self.fault = None;
        if self.model.is_none() && self.next.is_none() {
            return None;
        }
        self.part = (None, None);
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
            if !matches!((&self.body, &body), (Body::Held { .. }, Body::Held { .. })) {
                self.held_for = 0.0;
            }
            self.body = body;
            self.dirty = true;
        }
    }

    pub fn set_frame(&mut self, frame: FrameContent) {
        if let Some(chip) = frame.time.filter(|chip| !matches!(chip.unwrapped(), TimeChip::Held { .. })) {
            self.steady = Some(chip.unwrapped());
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
        Measure { frame: backed(std::borrow::Cow::Borrowed(&self.frame), self.drill()).into_owned(), size: self.size, state: self.state.clone(), zoom: self.zoom, fit: self.fit, zoomed: self.zoomed.clone(), natural: self.natural, rest: self.rest }
    }

    #[cfg(test)]
    pub(crate) fn zoomed_ptr(&self) -> Option<usize> {
        self.zoomed.as_ref().map(|entry| Arc::as_ptr(entry) as usize)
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

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    fn env_of(cx: &Ctx<'_>) -> Env {
        Env { revision: cx.revision, art_reset: cx.art.invalidation_revision(), art_load: cx.art.revision() }
    }

    fn env_stale(&self, env: Env) -> bool {
        match self.env {
            None => true,
            Some(held) => held.revision != env.revision || held.art_reset != env.art_reset || (held.art_load != env.art_load && !self.out.picture().wants.art.is_empty()),
        }
    }

    pub fn reset_gpu(&mut self) {
        self.scene.reset_sent();
        self.out.forget();
        self.env = None;
        self.dirty = true;
    }

    pub fn needs_rebuild(&self, cx: &Ctx<'_>) -> bool {
        self.dirty || self.env_stale(Self::env_of(cx))
    }

    pub fn probe(&mut self, probe: &Ctx<'_>, live: &Ctx<'_>) -> Vec<scene_marks::Painted> {
        let (held, pending, env) = (self.scene.clone(), self.dirty, self.env);
        self.rebuild(probe, Fades::NONE);
        let painted = self.scene.painted();
        self.rebuild(live, Fades::NONE);
        self.scene = held;
        self.dirty = pending || env != self.env;
        painted
    }

    pub fn rebuild(&mut self, cx: &Ctx<'_>, fades: Fades) -> bool {
        let env = Self::env_of(cx);
        let stale = self.env_stale(env);
        if !self.dirty && !stale {
            return false;
        }
        self.dirty = false;
        self.rested = None;
        self.fault = None;
        self.resized |= self.built_size.is_some_and(|built| built != self.size);
        self.built_size = Some(self.size);
        let _within = crate::missing::within(if self.frame.title.is_empty() { &self.subject.subject } else { &self.frame.title });
        if stale {
            let full_reset = self.env.is_none_or(|held| held.revision != env.revision || held.art_reset != env.art_reset);
            self.env = Some(env);
            self.out.forget();
            if full_reset {
                if let Some(laid) = self.laid.take() {
                    self.retire(laid.inputs);
                }
                self.frame_inputs = None;
            }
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
        let column = fit_rules(cx).column(self.size.0, self.natural);
        let (full, measured) = {
            let presented = backed(presented(&self.frame, self.steady, self.playing, held, self.drawn_view.as_ref()), self.drill());
            let looks = (self.lifted(), self.keyed, self.lit(), self.reduced);
            let fl = lay_frame((&mut self.frame_layout, &mut self.frame_inputs, &mut self.frame_stamp), &presented, (self.size, column, shows), looks, cx);
            let full = fl.body;
            self.counted = frame::counted_scope(self.frame.counted.as_ref(), frame::dropped(&presented, fl).as_ref());
            let body_cx = bodied(self.zoomed.as_ref(), self.zoom, self.factor(), cx);
            self.foot = match (&self.model, shows) {
                (Some(model), true) => parted(F::foot(model, &self.state, &body_cx), &self.part, self.counted.as_ref()),
                (None, _) if self.body == Body::Picture => frame::Foot { scope: self.counted.clone(), ..frame::Foot::default() },
                _ => frame::Foot::default(),
            };
            let share = self.foot.share.clone().or_else(|| self.drillable().and_then(|d| d.share.as_deref().map(str::to_owned)));
            let content = foot_content(&presented, &self.foot, share.as_deref(), shows, cx);
            (full, frame::foot_height(&content, cx))
        };
        let foot_h = if self.frame.pane { 0.0 } else { measured.min(full.height()) };
        self.foot_height = foot_h;
        let whole = Rect::new(full.x0, full.y0, full.x1, full.y1 - foot_h);
        let (body, band) = match self.reserve {
            Some(reserve) => {
                let (body, band) = reserve.split(whole);
                (body, Some(band))
            }
            None => (whole, None),
        };
        self.whole = Some(whole);
        self.band = band;
        let laid = self.fitted(shows, body, cx);
        let drawn_view = match (&laid, self.model.as_deref()) {
            (Some(layout), Some(model)) => F::drawn_view(model, layout).map(|mut drawn| {
                if self.offering {
                    let body_cx = bodied(self.zoomed.as_ref(), self.zoom, self.factor(), cx);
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
            let fl = lay_frame((&mut self.frame_layout, &mut self.frame_inputs, &mut self.frame_stamp), &presented, (self.size, column, shows), looks, cx);
            let counted = frame::counted_scope(self.frame.counted.as_ref(), frame::dropped(&presented, fl).as_ref());
            if counted != self.counted {
                self.counted = counted;
                self.dirty = true;
            }
            presented
        };
        let fl = self.frame_layout.as_ref().expect("frame layout");
        let (hover, keyed, lit, reduced) = (self.lifted(), self.keyed, self.lit(), self.reduced);
        self.out.group(Key::of("frame"), self.frame_stamp, |out| {
            frame::marks(&presented, fl, hover, lit, reduced, cx, out);
            if let Some(stop) = keyed {
                frame::ring(fl, stop, None, cx, out);
            }
        });
        let body_cx = bodied(self.zoomed.as_ref(), self.zoom, self.factor(), cx);
        let empty = match (&laid, self.model.as_deref()) {
            (Some(layout), Some(model)) => F::empty(model, layout),
            _ => false,
        };
        let share = self.foot.share.clone().or_else(|| self.drillable().and_then(|d| d.share.as_deref().map(str::to_owned)));
        if let (Some(layout), Some(model)) = (&laid, self.model.as_deref())
            && let Some(seen) = F::in_view(model, &self.state, layout).map(|seen| parted(seen, &self.part, self.counted.as_ref())).filter(|seen| frame::foot_height(&foot_content(&presented, seen, share.as_deref(), shows, cx), cx) == measured)
        {
            self.foot = seen;
        }
        if foot_h > 0.0 && !empty {
            let content = foot_content(&presented, &self.foot, share.as_deref(), shows, cx);
            let stamp = crate::paint::drawn_stamp((content, crate::paint::rect_bits(full), hover));
            let mut drawn = None;
            self.out.group(Key::of("crumbs"), stamp, |out| drawn = Some(frame::foot(out, &content, full, hover, cx).1));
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
                let text = state_body.text(&self.subject);
                states::marks(state_body, &text, body, &body_cx, &mut self.out);
                if let Some(laid) = self.laid.take() {
                    self.retired.extend(laid.inputs.map(|(m, _)| m));
                }
            }
        }
        self.scene.reconcile_from(&mut self.out.b, if self.playing && !F::FADES_IN_PLAY { Fades::NONE } else { fades });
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
            self.frame_inputs = Some(FrameInputs { content: self.frame.clone(), size: self.size, column: None, shows: false, hover: self.lifted(), keyed: self.keyed, lit: self.lit(), reduced: self.reduced });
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
            let live: std::collections::HashSet<Key> = self.scene.hit_keys().collect();
            self.out.retain_targets(|k| live.contains(k));
        }
        let column = fit_rules(cx).column(self.size.0, self.natural);
        if self.fault.is_none() && self.frame_inputs.as_ref().is_some_and(|f| f.column != column) {
            self.dirty = true;
            return self.rebuild(cx, fades);
        }
        true
    }

    fn fitted(&mut self, shows: bool, body: Rect, cx: &Ctx<'_>) -> Option<F::Layout> {
        let _held = self.zoomed.clone();
        let rules = fit_rules(cx);
        let mut solve = crate::natural::Solve::new(rules, (body.width(), body.height()), self.rest);
        let fitting = shows && self.model.is_some();
        let eased = match self.natural.filter(|_| fitting) {
            Some(natural) => solve.next(self.fit, natural),
            None if fitting => self.fit,
            None => 1.0,
        };
        let factor = self.factor();
        let mut origin = self.laid.take().map(|Laid { layout, state, body, inputs }| Origin { layout: Some(layout), state, body, inputs, factor });
        self.refit(eased, cx);
        let mut laid = self.lay(shows, body, cx, origin.as_mut());
        self.natural = self.natural_of(laid.as_ref());
        for _ in 0..rules.kept {
            let solved = self.natural.map_or(1.0, |natural| solve.next(self.fit, natural));
            if laid.is_none() || !self.refit(solved, cx) {
                break;
            }
            laid = self.lay(shows, body, cx, origin.as_mut());
            self.natural = self.natural_of(laid.as_ref());
        }
        self.rest = solve.rest(self.natural);
        if let Some(origin) = origin {
            self.retire(origin.inputs);
        }
        laid
    }

    fn lay(&mut self, shows: bool, body: Rect, cx: &Ctx<'_>, origin: Option<&mut Origin<F>>) -> Option<F::Layout> {
        let model: &F::Model = self.model.as_deref().filter(|_| shows)?;
        let factor = self.factor();
        let body_cx = bodied(self.zoomed.as_ref(), self.zoom, factor, cx);
        let layout = match origin {
            Some(origin) => {
                let (m, n) = match &origin.inputs {
                    Some((m, n)) => (&**m, n.as_deref()),
                    None => (model, self.next.as_deref()),
                };
                let at = match origin.layout.take() {
                    Some(layout) if origin.factor == factor => layout,
                    _ => F::layout(m, n, &origin.state, origin.body, &body_cx),
                };
                let previous = Previous { model: m, next: n, state: &origin.state, body: origin.body, layout: at };
                F::relayout(model, self.next.as_deref(), &self.state, body, &body_cx, previous)
            }
            None => F::layout(model, self.next.as_deref(), &self.state, body, &body_cx),
        };
        let settled = F::settle(model, &layout, &self.state);
        Some(if settled == self.state {
            layout
        } else {
            let before = std::mem::replace(&mut self.state, settled);
            let previous = Previous { model, next: self.next.as_deref(), state: &before, body, layout };
            F::relayout(model, self.next.as_deref(), &self.state, body, &body_cx, previous)
        })
    }

    fn natural_of(&self, laid: Option<&F::Layout>) -> Option<crate::natural::Natural> {
        let (layout, model) = (laid?, self.model.as_deref()?);
        F::natural(model, layout, &self.state).filter(|_| !F::empty(model, layout)).map(|natural| natural.at(1.0 / self.fit))
    }

    pub fn pose(&mut self, cx: &Ctx<'_>, clock: &Clock) -> bool {
        let clock = &Clock { reset: clock.reset || std::mem::take(&mut self.resized), ..*clock };
        let before = self.held(cx);
        self.held_for = if matches!(self.body, Body::Held { .. }) { self.held_for + clock.dt } else { 0.0 };
        self.playing = clock.playing;
        self.dirty |= self.held(cx) != before || self.reduced != clock.reduced;
        self.reduced = clock.reduced;
        let frame = &cx.styles.frame;
        self.loading_for = if self.loading() { self.loading_for + clock.dt } else { 0.0 };
        let said = self.loading_for >= crate::pose::seconds(frame.loading_label_delay_ms);
        self.dirty |= said != std::mem::replace(&mut self.said, said);
        let rest_after = crate::pose::seconds(frame.scroll_rest_ms);
        if let Some(scroll) = F::scroll(&mut self.state) {
            self.dirty |= scroll.tick(clock.dt, cx.tokens.motion.get(frame.scroll_motion), rest_after, clock.reduced);
            self.scroll_due = scroll.due(rest_after);
        }
        let rest = Rested { fraction: clock.fraction, interval: clock.interval, playing: clock.playing, reduced: clock.reduced };
        if !clock.reset && self.rested == Some(rest) && self.scene.is_settled() {
            return false;
        }
        self.scene.advance(clock.dt);
        let moved = self.pose.apply(self.out.picture(), clock, cx.tokens, &mut self.scene);
        self.dirty |= self.pose.take_reordered();
        self.rested = (clock.dt > 0.0 && !moved && self.scene.is_settled()).then_some(rest);
        let epoch = self.scene.pick_epoch();
        if epoch == self.picked {
            return true;
        }
        self.picked = epoch;
        let Some(at) = self.pointer else { return true };
        let over = self.pick(at);
        self.under = over.as_ref().map(|h| h.target.clone());
        self.set_hover(match over.as_ref().map(|h| &h.target) {
            Some(Target::Frame(c)) => Some(*c),
            _ => None,
        });
        self.relight();
        let Some((model, layout)) = self.shown() else { return true };
        let before = F::hover(&self.state);
        let hover = F::rest(model, layout, &before, &Rest { at, over: over.and_then(body) });
        if hover != before {
            self.state = F::hovered(&self.state, hover);
            self.dirty = true;
        }
        true
    }

    pub fn due(&self) -> Option<f32> {
        self.pose.due().into_iter().chain(self.scroll_due).reduce(f32::min)
    }

    pub fn waited_long(&self) -> bool {
        self.said
    }

    pub fn hour(&self) -> Option<i32> {
        self.out.picture().hour
    }

    pub fn patch(&mut self) -> Patch {
        self.scene.patch()
    }

    pub fn patch_into(&mut self, patch: &mut Patch) {
        self.scene.patch_into(patch);
    }

    pub fn recycle(&mut self) -> Option<Valid<F::Model>> {
        self.retired.pop_front()
    }

    pub fn semantics(&self) -> Vec<Node> {
        self.scene.semantics()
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

    pub(crate) fn unsettled(&self) -> Option<(F::State, F::State)> {
        let (model, layout) = self.shown()?;
        let again = F::settle(model, layout, &self.state);
        (again != self.state).then(|| (self.state.clone(), again))
    }

    pub(crate) fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    pub(crate) fn picked_epoch(&self) -> u64 {
        self.picked
    }

    pub fn drawn(&self) -> Vec<crate::fact::Drawn> {
        let mut d = self.shown().map_or_else(Vec::new, |(model, layout)| F::drawn(model, layout));
        d.sort();
        d
    }

    fn drillable(&self) -> Option<&crate::drill::Drillable> {
        self.model.as_deref().and_then(F::drillable)
    }

    pub fn drill(&self) -> Option<crate::frame::Drill> {
        F::back(self.model.as_deref(), &self.state).or_else(|| self.drilling.frame(self.drillable()))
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

    pub fn belongs_to(&self) -> Option<&str> {
        self.model.as_deref().and_then(F::moved)
    }

    pub fn root_title(&self) -> Option<String> {
        self.drilling.root_title(self.drillable())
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

    pub fn set_offering(&mut self, offering: bool) {
        if self.offering != offering {
            self.offering = offering;
            self.dirty = true;
        }
    }

    pub fn held_options(&self) -> Vec<crate::hold::HeldOption> {
        let mut held = self.model.as_deref().map(|model| F::held_options(model, &self.state)).unwrap_or_default();
        held.extend(self.drillable().into_iter().flat_map(|d| d.held.iter().cloned()));
        held
    }

    pub fn drilled_root(&self) -> Option<(Vec<String>, String)> {
        let drill = self.drill()?;
        let root = if self.drilling.steps.is_empty() { F::root_of(self.model.as_deref(), &self.state) } else { self.drilling.root_of(self.drillable()) };
        Some((root, drill.title(&self.frame.title)))
    }

    pub fn tooltip(&self) -> Option<Tooltip> {
        if self.hover == Some(FrameControl::Total)
            && let (Some(total), Some(anchor)) = (self.foot.total.as_ref(), self.placed.total)
        {
            return Some(frame::total_tooltip(total, anchor));
        }
        if self.hover == Some(FrameControl::Scope)
            && let (Some(scope), Some(anchor)) = (frame::said_scope(self.foot.scope.as_ref(), self.foot.dash.as_deref(), self.foot.part.as_deref(), self.foot.total.as_ref()), self.placed.scope)
        {
            return Some(Tooltip::new(scope.text, None, Vec::new(), anchor).note(scope.note));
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
            return Some(Tooltip::new(expand.label(), None, Vec::new(), anchor).keys(self.frame.expand_key.clone()).note(self.frame.expand_note.clone()));
        }
        if let Some(control @ (FrameControl::Back | FrameControl::Title)) = self.hover
            && let Some(d) = self.drill()
        {
            let anchor = self.frame_layout.as_ref().and_then(|l| if control == FrameControl::Back { l.back } else { l.title.as_ref().map(|(x, t)| Rect::new(*x, 0.0, x + t.width, l.body.y0)) })?;
            let title = if control == FrameControl::Back { d.back(&self.frame.title) } else { d.path(&self.frame.title) };
            return Some(Tooltip::new(title, None, Vec::new(), anchor));
        }
        if self.hover == Some(FrameControl::Title) {
            let anchor = self.frame_layout.as_ref().and_then(|l| l.title.as_ref().filter(|(_, t)| t.truncated).map(|(x, t)| Rect::new(*x, 0.0, x + t.width, l.body.y0)))?;
            return Some(Tooltip::new(self.frame.title.clone(), None, Vec::new(), anchor));
        }
        if let Some(Hit { target: Target::Note(note), rect, .. }) = self.pointer.and_then(|at| self.pick(at)) {
            return Some(Tooltip::new(note.to_string(), None, Vec::new(), rect));
        }
        let (model, layout) = self.shown()?;
        if let Some(KeyStop::Body(at)) = self.keyed
            && let Some((target, rect)) = F::stops(model, layout).into_iter().nth(usize::from(at))
        {
            return F::tooltip(model, layout, &target, Some(rect)).map(|tip| Tooltip { pinned: F::pinned(&self.state, &target), ..tip });
        }
        let target = F::pointed(model, &self.state, layout)?;
        let tip = F::tooltip(model, layout, &target, self.posed(&target))?;
        Some(Tooltip { pinned: F::pinned(&self.state, &target), ..tip })
    }

    fn body_input(&mut self, cx: &Ctx<'_>, input: Input<F::Target>) -> Vec<Intent> {
        self.ensure_zoom(cx);
        let body_cx = bodied(self.zoomed.as_ref(), self.zoom, self.factor(), cx);
        let Some((model, layout)) = self.shown() else { return Vec::new() };
        let (mut state, intents) = F::reduce(model, layout, &self.state, &input, &body_cx);
        let scroll_due = F::scroll(&mut state).map(|scroll| {
            if self.reduced {
                scroll.snap();
            }
            scroll.due(crate::pose::seconds(cx.styles.frame.scroll_rest_ms))
        });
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
        if state != self.state {
            self.state = state;
            self.dirty = true;
        }
        for drill in drills {
            if let Intent::Drill(into) = drill {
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
    }

    fn lit(&self) -> bool {
        self.pointer.is_some() || self.focused
    }

    pub fn pointer_move(&mut self, cx: &Ctx<'_>, at: Point) -> Vec<Intent> {
        self.dirty |= self.pointer.is_none();
        let over = self.pick(at);
        self.pointer = Some(at);
        self.picked = self.scene.pick_epoch();
        self.moved(cx, at, over)
    }

    fn moved(&mut self, cx: &Ctx<'_>, at: Point, over: Option<Hit<Target<F::Target>>>) -> Vec<Intent> {
        self.under = over.as_ref().map(|h| h.target.clone());
        self.set_hover(match over.as_ref().map(|h| &h.target) {
            Some(Target::Frame(c)) => Some(*c),
            _ => None,
        });
        self.relight();
        self.body_input(cx, Input::Move { at, over: over.and_then(body) })
    }

    pub fn pointer_leave(&mut self, cx: &Ctx<'_>) -> Vec<Intent> {
        self.dirty |= self.pointer.is_some();
        self.set_hover(None);
        self.pressed = Presses::NONE;
        self.pointer = None;
        self.under = None;
        self.relight();
        self.body_input(cx, Input::Leave)
    }

    pub fn press(&mut self, cx: &Ctx<'_>, at: Point, button: Button) -> Vec<Intent> {
        self.set_keyed(None);
        let over = self.pick(at);
        *self.pressed.of(button) = Some(Press { target: over.as_ref().map(|h| h.target.clone()), lost: false });
        self.relight();
        match over {
            Some(Hit { target: Target::Body(_), .. }) | None => self.body_input(cx, Input::Press { at, over: over.and_then(body), button }),
            Some(_) => Vec::new(),
        }
    }

    pub fn release(&mut self, cx: &Ctx<'_>, at: Point, button: Button) -> Vec<Intent> {
        let over = self.pick(at);
        let pressed = self.pressed.of(button).take().filter(|p| !p.lost).and_then(|p| p.target);
        self.relight();
        let primary = button == Button::Primary;
        let secondary = button == Button::Secondary;
        match over.as_ref().map(|h| &h.target) {
            Some(Target::Frame(FrameControl::Icon)) if secondary && pressed == Some(Target::Frame(FrameControl::Icon)) => vec![Intent::Menu {
                at: Some((at.x.round() as i32, at.y.round() as i32)),
                subject: Some(std::sync::Arc::from("icon")),
                hour: None,
            }],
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
        if nav == Nav::Escape && !self.drilling.steps.is_empty() {
            return self.went_back();
        }
        if self.shown().is_none() {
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
                Target::Note(_) => Vec::new(),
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
            self.relight();
        }
        self.body_input(cx, Input::Focus { on })
    }

    pub fn body_rect(&self) -> Option<Rect> {
        self.frame_layout.as_ref().map(|l| l.body)
    }

    pub fn picture_rect(&self) -> Option<Rect> {
        self.body_rect().map(|body| Rect::new(body.x0, body.y0, body.x1, body.y1 - self.foot_height))
    }
}


fn key_stops(l: &FrameLayout) -> Vec<KeyStop> {
    let placed = l.measure.iter().chain(&l.controls).map(|placed| (placed.rect.x0, placed.control));
    let mut controls: Vec<(f32, FrameControl)> = l.back.map(|rect| (rect.x0, FrameControl::Back)).into_iter().chain(placed).filter(|(_, control)| KEYED.contains(control)).collect();
    controls.sort_by(|a, b| a.0.total_cmp(&b.0));
    std::iter::once(KeyStop::Panel).chain(controls.into_iter().map(|(_, control)| KeyStop::Control(control))).collect()
}

const KEYED: &[FrameControl] = &[FrameControl::Back, FrameControl::Measure, FrameControl::Country, FrameControl::ViewMenu, FrameControl::Time, FrameControl::Expand, FrameControl::Menu];

fn lay_frame<'a>(
    (layout, inputs, stamp): (&'a mut Option<FrameLayout>, &mut Option<FrameInputs>, &mut Stamp),
    content: &FrameContent,
    (size, column, shows): ((f32, f32), Option<f32>, bool),
    (hover, keyed, lit, reduced): (Option<FrameControl>, Option<KeyStop>, bool, bool),
    cx: &Ctx<'_>,
) -> &'a FrameLayout {
    let unchanged = inputs.as_ref().is_some_and(|f| f.content == *content && f.size == size && f.column == column && f.shows == shows && f.hover == hover && f.keyed == keyed && f.lit == lit && f.reduced == reduced);
    if !unchanged || layout.is_none() {
        *layout = Some(frame::layout_in(content, size, shows, column, cx));
        *inputs = Some(FrameInputs { content: content.clone(), size, column, shows, hover, keyed, lit, reduced });
        *stamp = Stamp::fresh();
    }
    layout.as_ref().expect("frame layout")
}

fn presented<'a>(frame: &'a FrameContent, steady: Option<TimeChip>, playing: bool, held: HeldLook, drawn: Option<&frame::ViewDrawn>) -> std::borrow::Cow<'a, FrameContent> {
    let views = frame.views.as_ref().zip(drawn).map(|(views, drawn)| views.drawing(drawn)).filter(|views| Some(views) != frame.views.as_ref());
    let country = frame.country.as_ref().zip(drawn.and_then(|drawn| drawn.shown)).filter(|(chip, shown)| chip.count.is_some_and(|chosen| chosen < *shown)).map(|(chip, shown)| chip.drawing(shown));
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
        path: frame.back.as_ref().filter(|_| shows && cx.offers(frame::FOOT_PATH)),
        share,
        scope: foot.scope.as_ref(),
        total: foot.total.as_ref().filter(|_| cx.offers(frame::FOOT_TOTAL)),
        part: foot.part.as_deref(),
        dash: foot.dash.as_deref(),
    }
}

fn parted(foot: frame::Foot, (part, dash): &(Option<std::sync::Arc<str>>, Option<std::sync::Arc<str>>), counted: Option<&frame::Scope>) -> frame::Foot {
    let own: Vec<&str> = foot.scope.as_ref().map(|s| s.text.split(" \u{b7} ").collect()).unwrap_or_default();
    let unsaid = counted.and_then(|c| {
        let text = c.text.split(" \u{b7} ").filter(|piece| !own.contains(piece)).collect::<Vec<_>>().join(" \u{b7} ");
        (!text.is_empty()).then(|| frame::Scope { text, note: c.note.clone() })
    });
    let foot = frame::Foot { scope: frame::counted_scope(foot.scope.as_ref(), unsaid.as_ref()), ..foot };
    frame::Foot { part: foot.part.clone().or_else(|| part.clone()), dash: foot.dash.clone().or_else(|| dash.clone()), ..foot }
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
