use scene_marks::{Point, Rect};
use scene_style::Motion;

use crate::ctx::Ctx;
use crate::family::{Button, Input, Nav, Step};

fn above(a: f32, b: f32) -> bool {
    (a - b).round() > 0.0
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs().round() == 0.0
}

pub trait Rows<T> {
    fn len(&self) -> usize;
    fn target(&self, index: usize) -> T;
    fn position(&self, target: &T) -> Option<usize>;
    fn span(&self, index: usize) -> (f32, f32);
    fn name(&self, index: usize) -> &str;
    fn viewport(&self) -> f32;
    fn extent(&self) -> f32;

    fn is_heading(&self, index: usize) -> bool {
        let _ = index;
        false
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn band(&self, y: f32) -> (f32, f32) {
        band_of(self.len(), |i| self.span(i).0, self.extent(), y)
    }
}

pub fn band_of(len: usize, top: impl Fn(usize) -> f32, extent: f32, y: f32) -> (f32, f32) {
    if !(extent > 0.0) {
        return (0.0, 0.0);
    }
    let y = if y.is_finite() { y.clamp(0.0, extent) } else { 0.0 };
    if y >= extent {
        return (extent, 0.0);
    }
    let (mut lo, mut hi) = (0usize, len);
    while lo < hi {
        let mid = usize::midpoint(lo, hi);
        if top(mid) <= y {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let from = if lo == 0 { 0.0 } else { top(lo - 1).clamp(0.0, y) };
    let to = if lo < len { top(lo).min(extent) } else { extent };
    if to > from { (from, to - from) } else { (from, extent - from) }
}

pub struct Track<B> {
    extent: f32,
    viewport: f32,
    band: B,
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

impl<B: Fn(f32) -> (f32, f32)> Track<B> {
    pub fn new(extent: f32, viewport: f32, band: B) -> Self {
        Self { extent: finite(extent), viewport: finite(viewport), band }
    }

    pub fn viewport(&self) -> f32 {
        self.viewport
    }

    pub fn end(&self) -> f32 {
        if self.extent <= self.viewport {
            return 0.0;
        }
        let y = self.extent - self.viewport;
        let (top, h) = (self.band)(y);
        if above(y, top) && h <= self.viewport { self.edge_after(top, h) } else { top }
    }

    pub fn clamp(&self, y: f32) -> f32 {
        if y.is_finite() { y.clamp(0.0, self.end()) } else { 0.0 }
    }

    pub fn nearest(&self, y: f32) -> f32 {
        let y = self.clamp(y);
        let (top, h) = (self.band)(y);
        let edge = if y - top < f32::midpoint(h, 0.0) { top } else { self.edge_after(top, h) };
        self.clamp(edge)
    }

    pub fn fit(&self, edge: f32) -> f32 {
        let whole = self.whole(edge);
        if whole > 0.0 { whole } else { (self.extent - edge).clamp(0.0, self.viewport) }
    }

    fn after(&self, y: f32) -> Option<f32> {
        let mut probe = y;
        while probe < self.extent {
            let (top, h) = (self.band)(probe);
            let next = top + h;
            if h <= 0.0 {
                return None;
            }
            if above(next, y) {
                return Some(next);
            }
            probe = if next > probe { next } else { probe.next_up() };
        }
        None
    }

    fn whole(&self, edge: f32) -> f32 {
        let mut reach = edge;
        while let Some(next) = self.after(reach) {
            if above(next - edge, self.viewport) {
                break;
            }
            reach = next;
        }
        reach - edge
    }

    pub fn window(&self, y: f32) -> f32 {
        let y = self.clamp(y);
        let (top, h) = (self.band)(y);
        let from = self.fit(top);
        if h <= 0.0 || y <= top {
            return from;
        }
        let k = ((y - top) / h).clamp(0.0, 1.0);
        from + (self.fit(top + h) - from) * k
    }

    pub fn tighten(&self, from: f32, most: f32) -> f32 {
        let room = self.viewport - from;
        if !(most > 0.0) || room <= 0.0 || !above(self.extent - from, room) {
            return 0.0;
        }
        let (mut reach, mut rows) = (from, 0u32);
        while let Some(next) = self.after(reach) {
            rows += 1;
            if above(next - from, room) {
                let trim = ((next - from - room) / rows as f32).ceil();
                return if trim <= most { trim } else { 0.0 };
            }
            reach = next;
        }
        0.0
    }

    fn before(&self, edge: f32) -> f32 {
        if edge <= 0.0 { 0.0 } else { (self.band)(edge.next_down()).0 }
    }

    pub fn step(&self, from: f32, rows: i32) -> f32 {
        let end = self.end();
        let mut at = self.clamp(from);
        for _ in 0..rows.unsigned_abs() {
            if rows > 0 {
                match self.after(at) {
                    Some(next) if at < end => at = next,
                    _ => break,
                }
            } else {
                if at <= 0.0 {
                    break;
                }
                let (top, _) = (self.band)(at);
                at = if above(at, top) { top } else { self.before(at) };
            }
        }
        self.clamp(at)
    }

    pub fn page(&self, from: f32, pages: i32) -> f32 {
        let mut at = self.clamp(from);
        for _ in 0..pages.unsigned_abs() {
            let next = if pages > 0 {
                let edge = (self.band)(at).0;
                edge + self.whole(edge)
            } else {
                let edge = self.ceiling(at);
                let mut back = edge;
                while back > 0.0 {
                    let up = self.before(back);
                    if above(edge - up, self.viewport) {
                        break;
                    }
                    back = up;
                }
                back
            };
            let next = self.clamp(next);
            at = if same(next, at) { self.step(at, pages.signum()) } else { next };
        }
        at
    }

    fn ceiling(&self, y: f32) -> f32 {
        let (top, h) = (self.band)(y);
        if above(y, top) { self.edge_after(top, h) } else { top }
    }

    fn edge_after(&self, top: f32, h: f32) -> f32 {
        let edge = top + h;
        let (next, _) = (self.band)(edge);
        if same(next, edge) { next } else { edge }
    }

    pub fn reveal(&self, from: f32, (top, h): (f32, f32)) -> f32 {
        let from = self.clamp(from);
        if above(from, top) {
            return self.clamp((self.band)(top).0);
        }
        if !above(top + h, from + self.fit((self.band)(from).0)) {
            return from;
        }
        let y = top + h - self.viewport;
        let (t, bh) = (self.band)(y);
        let mut at = if above(y, t) { t + bh } else { t };
        while at < top && above(top + h, at + self.fit(at)) {
            match self.after(at) {
                Some(next) => at = next,
                None => break,
            }
        }
        self.clamp(at.min(top))
    }
}

pub fn whole(v: f32) -> f32 {
    v.round()
}

pub fn stack(tops: &mut [(f32, f32)], extent: f32, viewport: f32, most: f32) -> (f32, f32) {
    let Some(&(origin, _)) = tops.first() else { return (extent, 0.0) };
    let (mut was, mut now) = (origin, origin);
    for (top, h) in tops.iter_mut() {
        now += whole(*top - was);
        was = *top;
        (*top, *h) = (now, whole(*h));
    }
    let extent = now + whole(extent - was);
    let trim = spans(tops, extent, viewport).tighten(origin, most);
    (extent - tightened(tops, trim), trim)
}

pub(crate) fn tightened(tops: &mut [(f32, f32)], trim: f32) -> f32 {
    if trim == 0.0 || !trim.is_finite() {
        return 0.0;
    }
    let mut shift = 0.0;
    let mut open: Option<(f32, bool)> = None;
    for (top, h) in tops.iter_mut() {
        open = match open {
            Some((band, held)) if *top > band => {
                if held {
                    shift += trim;
                }
                Some((*top, *h > 0.0))
            }
            Some((band, held)) => Some((band, held || *h > 0.0)),
            None => Some((*top, *h > 0.0)),
        };
        *top -= shift;
        if *h > 0.0 {
            *h = (*h - trim).max(0.0);
        }
    }
    shift + if open.is_some_and(|(_, held)| held) { trim } else { 0.0 }
}

fn thumb(room: f32, (scroll, window, extent): (f32, f32, f32), f: &scene_style::FrameStyle) -> Option<(f32, f32, f32)> {
    let window = window.min(room);
    if extent <= window || window <= 0.0 {
        return None;
    }
    let min_travel = f.rail_width.min(f32::midpoint(window, 0.0));
    let length = (window * window / extent).max(f.rail_min_length).min(window - min_travel);
    let travel = (scroll / (extent - window)).clamp(0.0, 1.0) * (window - length);
    Some((window, travel, length))
}

pub fn rail(rows: Rect, view: (f32, f32, f32), f: &scene_style::FrameStyle) -> Option<(Rect, Rect)> {
    let (window, travel, length) = thumb(rows.height(), view, f)?;
    let x0 = (rows.x1 + f.rail_gap).round();
    let track = Rect::new(x0, rows.y0, x0 + f.rail_width, rows.y0 + window);
    Some((track, Rect::new(track.x0, (track.y0 + travel).round(), track.x1, (track.y0 + travel + length).round())))
}

pub fn rail_across(columns: Rect, view: (f32, f32, f32), f: &scene_style::FrameStyle) -> Option<(Rect, Rect)> {
    let (window, travel, length) = thumb(columns.width(), view, f)?;
    let y0 = (columns.y1 + f.rail_gap).round();
    let track = Rect::new(columns.x0, y0, columns.x0 + window, y0 + f.rail_width);
    Some((track, Rect::new((track.x0 + travel).round(), track.y0, (track.x0 + travel + length).round(), track.y1)))
}

#[derive(Clone, Copy, Debug)]
pub struct Rail {
    pub track: Rect,
    pub thumb: Rect,
    pub across: bool,
    offset: f32,
    end: f32,
}

impl Rail {
    pub fn inset_down(body: Rect, offset: f32, height: f32, styles: &scene_style::FamilyStyles) -> Option<Self> {
        let f = &styles.frame;
        let inner = body.inset(f.rail_gap);
        let rows = inner.with_x(inner.x0, inner.x1 - f.rail_width - f.rail_gap);
        Self::down(rows, offset, height - body.height(), f)
    }

    pub fn down(rows: Rect, offset: f32, end: f32, f: &scene_style::FrameStyle) -> Option<Self> {
        let (track, thumb) = rail(rows, (offset, rows.height(), rows.height() + end), f)?;
        Some(Self { track, thumb, across: false, offset, end })
    }

    pub fn across(columns: Rect, offset: f32, end: f32, f: &scene_style::FrameStyle) -> Option<Self> {
        let (track, thumb) = rail_across(columns, (offset, columns.width(), columns.width() + end), f)?;
        Some(Self { track, thumb, across: true, offset, end })
    }

    pub fn hit(&self, pad: f32) -> Rect {
        if self.across {
            self.track.with_y(self.track.y0 - pad, self.track.y1 + pad)
        } else {
            self.track.with_x(self.track.x0 - pad, self.track.x1 + pad)
        }
    }

    pub fn grab(&self, at: Point) -> RailDrag {
        let (start, span, grip, length, pointer) = if self.across {
            (self.track.x0, self.track.width(), self.thumb.x0, self.thumb.width(), at.x)
        } else {
            (self.track.y0, self.track.height(), self.thumb.y0, self.thumb.height(), at.y)
        };
        let travel = (span - length).max(1.0);
        let scale = self.end / travel;
        let offset = if pointer >= grip && pointer < grip + length {
            self.offset
        } else {
            (pointer - start - f32::midpoint(length, 0.0)) * scale
        };
        RailDrag { across: self.across, from: pointer, offset, scale, end: self.end }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RailDrag {
    pub across: bool,
    from: f32,
    offset: f32,
    scale: f32,
    end: f32,
}

impl RailDrag {
    pub fn offset(&self, at: Point) -> f32 {
        let pointer = if self.across { at.x } else { at.y };
        (self.offset + (pointer - self.from) * self.scale).clamp(0.0, self.end)
    }
}

pub fn kept_in_sight(row: usize, height: f32, seen: std::ops::Range<usize>, span: impl Fn(usize) -> (f32, f32), (scroll, window): (f32, f32)) -> Option<(usize, f32)> {
    if seen.is_empty() {
        return None;
    }
    let (top, h) = span(row);
    if seen.contains(&row) && !above(scroll, top) && !above(top + h, scroll + window) {
        return None;
    }
    if row < seen.start || above(scroll, top) {
        return Some((seen.start, span(seen.start).0.max(scroll)));
    }
    let at = seen.end - 1;
    let (top, h) = span(at);
    Some((at, ((top + h).min(scroll + window) - height).max(scroll)))
}

pub fn beside_held(held: Option<(f32, f32)>, (top, bottom): (f32, f32)) -> (f32, f32) {
    match held {
        Some((y, h)) if !above(y, top) => ((y + h).clamp(top, bottom), bottom),
        Some((y, _)) => (top, y.clamp(top, bottom)),
        None => (top, bottom),
    }
}

pub fn spans(tops: &[(f32, f32)], extent: f32, viewport: f32) -> Track<impl Fn(f32) -> (f32, f32) + '_> {
    Track::new(extent, viewport, move |y| band_of(tops.len(), |i| tops[i].0, extent, y))
}

pub fn pitch_band(pitch: f32, extent: f32, y: f32) -> (f32, f32) {
    let extent = finite(extent);
    if !(pitch > 0.0) || !(extent > 0.0) {
        return (0.0, extent);
    }
    let y = if y.is_finite() { y.clamp(0.0, extent) } else { 0.0 };
    let top = ((y / pitch).floor() * pitch).min(extent);
    (top, pitch.min(extent - top))
}

pub fn pitch(pitch: f32, extent: f32, viewport: f32) -> Track<impl Fn(f32) -> (f32, f32)> {
    Track::new(extent, viewport, move |y| pitch_band(pitch, extent, y))
}

pub fn track<T>(rows: &impl Rows<T>) -> Track<impl Fn(f32) -> (f32, f32) + '_> {
    Track::new(rows.extent(), rows.viewport(), move |y| rows.band(y))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SmoothScroll {
    pub current: f32,
    pub target: f32,
    pub started: bool,
}

impl SmoothScroll {
    pub fn new(at: f32) -> Self {
        Self { current: at, target: at, started: false }
    }

    pub fn moving(&self) -> bool {
        (self.target - self.current).abs() > 0.0
    }

    pub fn jump(&mut self, to: f32, max: f32) {
        let clamped = to.clamp(0.0, max.max(0.0));
        self.current = clamped;
        self.target = clamped;
        self.started = false;
    }

    pub fn clamp(&mut self, max: f32) {
        let limit = max.max(0.0);
        self.current = self.current.clamp(0.0, limit);
        self.target = self.target.clamp(0.0, limit);
        if !self.moving() {
            self.started = false;
        }
    }

    pub fn add_direct(&mut self, delta: f32, max: f32) {
        if !delta.is_finite() {
            return;
        }
        let next = (self.current + delta).clamp(0.0, max.max(0.0));
        self.current = next;
        self.target = next;
        self.started = false;
    }

    pub fn add_smooth(&mut self, delta: f32, max: f32) {
        if !delta.is_finite() || delta == 0.0 {
            return;
        }
        let was_moving = self.moving();
        let limit = max.max(0.0);
        let remaining = self.target - self.current;
        let base = if remaining != 0.0 && remaining.signum() != delta.signum() {
            self.current
        } else {
            self.target
        };
        self.target = (base + delta).clamp(0.0, limit);
        if !was_moving || !self.moving() {
            self.started = false;
        }
    }

    pub fn glide_to(&mut self, to: f32, max: f32) {
        if !to.is_finite() {
            return;
        }
        let was_moving = self.moving();
        self.target = to.clamp(0.0, max.max(0.0));
        if !was_moving || !self.moving() {
            self.started = false;
        }
    }

    pub fn tick(&mut self, dt: f32, max: f32, reduced: bool, eps: f32) -> bool {
        let before = self.current;
        let limit = max.max(0.0);
        self.current = self.current.clamp(0.0, limit);
        self.target = self.target.clamp(0.0, limit);
        let diff = self.target - self.current;
        if diff == 0.0 {
            self.started = false;
            return self.current != before;
        }
        if reduced || diff.abs() <= eps {
            self.current = self.target;
            self.started = false;
            return self.current != before;
        }
        if dt > 0.0 {
            let launching = !self.started;
            self.started = true;
            self.current = scene_style::glide_step(self.current, self.target, dt, scene_style::scroll_tau(), eps, launching);
            if !self.moving() {
                self.started = false;
            }
        }
        self.current != before
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Drift {
    #[default]
    Rest,
    Glide { from: f32, to: f32, age: f32, started: bool },
    Loose { to: f32, idle: f32, started: bool },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    at: f32,
    drift: Drift,
}

impl Scroll {
    pub fn new(at: f32) -> Self {
        Self { at, drift: Drift::Rest }
    }

    pub fn at(&self) -> f32 {
        self.at
    }

    pub fn target(&self) -> f32 {
        match self.drift {
            Drift::Glide { to, .. } | Drift::Loose { to, .. } => to,
            Drift::Rest => self.at,
        }
    }

    pub fn is_resting(&self) -> bool {
        self.drift == Drift::Rest
    }

    pub fn glide(&mut self, to: f32) {
        if matches!(self.drift, Drift::Glide { to: was, .. } if was == to) {
            return;
        }
        let already_gliding = matches!(self.drift, Drift::Glide { started: true, .. });
        self.drift = if same(to, self.at) {
            self.at = to;
            Drift::Rest
        } else {
            Drift::Glide { from: self.at, to, age: 0.0, started: already_gliding }
        };
    }

    pub fn free<B: Fn(f32) -> (f32, f32)>(&mut self, by: f32, track: &Track<B>) {
        let at = track.clamp(self.at + by);
        self.follow(at, track.nearest(at));
    }

    pub(crate) fn follow(&mut self, at: f32, rest: f32) -> bool {
        if at == self.at && !matches!(self.drift, Drift::Glide { .. }) {
            return false;
        }
        self.at = at;
        self.drift = Drift::Loose { to: rest, idle: 0.0, started: false };
        true
    }

    pub fn shift(&mut self, by: f32) {
        self.at += by;
        match &mut self.drift {
            Drift::Glide { from, to, .. } => {
                *from += by;
                *to += by;
            }
            Drift::Loose { to, .. } => *to += by,
            Drift::Rest => {}
        }
    }

    pub fn snap(&mut self) {
        if let Drift::Glide { to, .. } = self.drift {
            self.at = to;
            self.drift = Drift::Rest;
        }
    }

    pub fn tick(&mut self, dt: f32, motion: Motion, rest_after: f32, reduced: bool) -> bool {
        let before = self.at;
        match &mut self.drift {
            Drift::Rest => {}
            Drift::Glide { to, age, started, .. } => {
                let was_started = *started;
                *started = true;
                let to = *to;
                if reduced {
                    self.at = to;
                    self.drift = Drift::Rest;
                } else if was_started {
                    let (next, step_dt) = scene_style::list_glide_step(self.at, to, dt, motion);
                    *age += step_dt;
                    if step_dt > 0.0 {
                        self.at = next;
                        if next == to {
                            self.drift = Drift::Rest;
                        }
                    }
                }
            }
            Drift::Loose { to, idle, started } => {
                if *started {
                    *idle += dt.max(0.0);
                }
                *started = true;
                if *idle >= rest_after {
                    let to = *to;
                    self.glide(to);
                    if reduced {
                        self.snap();
                    }
                }
            }
        }
        self.at != before
    }

    pub fn due(&self, rest_after: f32) -> Option<f32> {
        match self.drift {
            Drift::Rest => None,
            Drift::Glide { .. } => Some(0.0),
            Drift::Loose { idle, .. } => Some((rest_after - idle).max(0.0)),
        }
    }

    pub fn settled<B: Fn(f32) -> (f32, f32)>(&self, track: &Track<B>) -> Self {
        let mut s = *self;
        match &mut s.drift {
            Drift::Rest => s.at = track.nearest(s.at),
            Drift::Glide { from, to, .. } => {
                *from = track.clamp(*from);
                *to = track.nearest(*to);
                s.at = track.clamp(s.at);
                if same(s.at, *to) {
                    s.at = *to;
                    s.drift = Drift::Rest;
                }
            }
            Drift::Loose { to, .. } => {
                s.at = track.clamp(s.at);
                *to = track.nearest(s.at);
            }
        }
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListRules {
    pub click_slop: f32,
    pub typeahead_ms: u64,
}

impl ListRules {
    pub fn of(cx: &Ctx<'_>) -> Self {
        let f = &cx.styles.frame;
        Self { click_slop: f.click_slop, typeahead_ms: u64::from(f.typeahead_reset_ms) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ListEvent<T> {
    Activate(T),
    Menu,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListState<T> {
    pub hover: Option<T>,
    pub focus: Option<T>,
    pub scroll: Scroll,
    pub keyboard: bool,
    pub focused: bool,
    press: Option<(Point, Option<T>)>,
    typed: String,
    typed_until: u64,
}

impl<T> Default for ListState<T> {
    fn default() -> Self {
        Self {
            hover: None,
            focus: None,
            scroll: Scroll::default(),
            keyboard: false,
            focused: false,
            press: None,
            typed: String::new(),
            typed_until: 0,
        }
    }
}

impl<T: PartialEq> ListState<T> {
    pub fn draws_as(&self, other: &Self) -> bool {
        self.hover == other.hover && self.focus == other.focus && self.scroll.at == other.scroll.at && self.keyboard == other.keyboard && self.focused == other.focused && self.press == other.press
    }
}

impl<T: Clone + PartialEq> ListState<T> {
    pub fn pointed(&self, rows: &impl Rows<T>) -> Option<T> {
        let held = |t: &Option<T>| t.clone().filter(|t| rows.position(t).is_some());
        held(&self.hover).or_else(|| if self.keyboard { held(&self.focus) } else { None })
    }

    fn reconcile(&mut self, rows: &impl Rows<T>) {
        for slot in [&mut self.hover, &mut self.focus] {
            if slot.as_ref().is_some_and(|t| rows.position(t).is_none()) {
                *slot = None;
            }
        }
    }

    pub fn settled(&self, rows: &impl Rows<T>) -> Self {
        let mut s = self.clone();
        s.reconcile(rows);
        if s.press.as_ref().is_some_and(|(_, t)| t.as_ref().is_some_and(|t| rows.position(t).is_none())) {
            s.press = None;
        }
        s.scroll = s.scroll.settled(&track(rows));
        s
    }

    pub fn same_but_scroll(&self, other: &Self) -> bool {
        self.hover == other.hover
            && self.focus == other.focus
            && self.keyboard == other.keyboard
            && self.focused == other.focused
            && self.press == other.press
            && self.typed == other.typed
            && self.typed_until == other.typed_until
    }

    pub fn reveal(&mut self, index: usize, rows: &impl Rows<T>) {
        let track = track(rows);
        self.scroll.glide(track.reveal(self.scroll.target(), rows.span(index)));
    }

    pub fn paged(&mut self, pages: i32, rows: &impl Rows<T>) {
        let track = track(rows);
        self.scroll.glide(track.page(self.scroll.target(), pages));
    }

    pub fn reduce(&self, input: &Input<T>, rows: &impl Rows<T>, rules: &ListRules) -> (Self, Vec<ListEvent<T>>) {
        let mut s = self.clone();
        s.reconcile(rows);
        let mut events = Vec::new();
        match input {
            Input::Move { at, over } => {
                s.hover = over.as_ref().map(|h| h.target.clone());
                if let Some((from, _)) = &s.press
                    && (at.x - from.x).hypot(at.y - from.y) > rules.click_slop
                {
                    s.press = None;
                }
            }
            Input::Leave => {
                s.hover = None;
                s.press = None;
            }
            Input::Press { at, over, button } => {
                let over = over.as_ref().map(|h| h.target.clone());
                s.keyboard = false;
                match button {
                    Button::Primary => s.press = Some((*at, over)),
                    Button::Secondary => {
                        if over.is_some() {
                            s.focus = over;
                        }
                        events.push(ListEvent::Menu);
                    }
                }
            }
            Input::Release { at, over, button: Button::Primary } => {
                let over = over.as_ref().map(|h| h.target.clone());
                if let Some((from, pressed)) = s.press.take()
                    && (at.x - from.x).hypot(at.y - from.y) <= rules.click_slop
                    && pressed == over
                    && let Some(target) = over
                {
                    s.focus = Some(target.clone());
                    events.push(ListEvent::Activate(target));
                }
            }
            Input::Release { .. } => {}
            Input::Wheel { delta, step, .. } => {
                let track = track(rows);
                match *step {
                    Step::Free if delta.y != 0.0 => s.scroll.free(delta.y, &track),
                    Step::Free => {}
                    Step::Notches(n) => {
                        let base = if (n > 0 && s.scroll.target() < s.scroll.at()) || (n < 0 && s.scroll.target() > s.scroll.at()) {
                            s.scroll.at()
                        } else {
                            s.scroll.target()
                        };
                        let edge = track.step(base, n);
                        s.scroll.glide(edge);
                    }
                    Step::Pages(n) => {
                        let base = if (n > 0 && s.scroll.target() < s.scroll.at()) || (n < 0 && s.scroll.target() > s.scroll.at()) {
                            s.scroll.at()
                        } else {
                            s.scroll.target()
                        };
                        let edge = track.page(base, n);
                        s.scroll.glide(edge);
                    }
                }
            }
            Input::Focus { on } => {
                s.focused = *on;
                if !on {
                    s.keyboard = false;
                    s.press = None;
                }
            }
            Input::Key { nav: Nav::Char(_), mods, .. } if mods.ctrl || mods.alt => {}
            Input::Key { nav, time_ms, .. } => s.key(*nav, *time_ms, rows, rules, &mut events),
        }
        (s, events)
    }

    fn key(&mut self, nav: Nav, time_ms: u64, rows: &impl Rows<T>, rules: &ListRules, events: &mut Vec<ListEvent<T>>) {
        let n = rows.len();
        let at = self.focus.as_ref().and_then(|f| rows.position(f));
        let page = |at: usize, down: bool| -> usize {
            let (top, h) = rows.span(at);
            let reach = if down { top + h + rows.viewport() } else { top - rows.viewport() };
            let mut i = at;
            if down {
                while i + 1 < n && rows.span(i + 1).0 + rows.span(i + 1).1 <= reach {
                    i += 1;
                }
                i.max((at + 1).min(n.saturating_sub(1)))
            } else {
                while i > 0 && rows.span(i - 1).0 >= reach {
                    i -= 1;
                }
                i.min(at.saturating_sub(1))
            }
        };
        let data = |i: usize| !rows.is_heading(i);
        let first = (0..n).find(|&i| data(i));
        let last = (0..n).rev().find(|&i| data(i));
        let target = self.scroll.target();
        let seen = (0..n).find(|&i| data(i) && !above(target, rows.span(i).0)).or(last);
        let at_or_after = |j: usize| (j..n).find(|&i| data(i)).or_else(|| (0..j.min(n)).rev().find(|&i| data(i)));
        let at_or_before = |j: usize| (0..=j.min(n.saturating_sub(1))).rev().find(|&i| data(i)).or_else(|| (j..n).find(|&i| data(i)));
        let moved = match nav {
            Nav::Down if n > 0 => at.map_or(seen, |i| (i + 1..n).find(|&j| data(j)).or(Some(i))),
            Nav::Up if n > 0 => at.map_or(seen, |i| (0..i).rev().find(|&j| data(j)).or(Some(i))),
            Nav::Home if n > 0 => first,
            Nav::End if n > 0 => last,
            Nav::PageDown if n > 0 => at.map_or(seen, |i| at_or_after(page(i, true))),
            Nav::PageUp if n > 0 => at.map_or(seen, |i| at_or_before(page(i, false))),
            Nav::Activate => {
                if let Some(f) = &self.focus {
                    events.push(ListEvent::Activate(f.clone()));
                }
                None
            }
            Nav::Menu => {
                events.push(ListEvent::Menu);
                None
            }
            Nav::Escape => {
                self.focus = None;
                None
            }
            Nav::Char(c) if !c.is_control() && n > 0 => {
                let query = if time_ms <= self.typed_until { format!("{}{}", self.typed, c.to_lowercase()) } else { c.to_lowercase().collect() };
                self.typed_until = time_ms + rules.typeahead_ms;
                let start = at.map_or(0, |i| if query.chars().count() > 1 { i } else { i + 1 });
                let found = (0..n).map(|k| (start + k) % n).find(|&i| data(i) && rows.name(i).to_lowercase().starts_with(&query));
                self.typed = query;
                found
            }
            _ => None,
        };
        let Some(i) = moved else { return };
        self.keyboard = true;
        self.focus = Some(rows.target(i));
        match nav {
            Nav::Home => self.scroll.glide(0.0),
            Nav::End => self.scroll.glide(track(rows).end()),
            Nav::PageDown | Nav::PageUp => self.paged(if nav == Nav::PageDown { 1 } else { -1 }, rows),
            _ => {}
        }
        self.reveal(i, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: f32 = 20.0;

    fn even(count: usize) -> Vec<(f32, f32)> {
        (0..count).map(|i| (i as f32 * ROW, ROW)).collect()
    }

    fn settle() -> Motion {
        scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Light), scene_style::Scale::ONE).motion.settle
    }

    #[test]
    fn a_height_shows_whole_rows_and_leaves_the_rest_as_foot_room() {
        let tops = even(30);
        let t = spans(&tops, 600.0, 210.0);
        assert_eq!(t.window(0.0), 200.0);
        assert_eq!(t.window(60.0), 200.0);
        assert_eq!(t.window(70.0), 200.0);
        let short = even(4);
        let s = spans(&short, 80.0, 210.0);
        assert_eq!((s.end(), s.window(0.0)), (0.0, 80.0));
        let tall = pitch(250.0, 1_000.0, 210.0);
        assert_eq!(tall.window(0.0), 210.0);
    }

    #[test]
    fn mixed_heights_fit_whole_rows_and_blend_between_edges() {
        let tops = vec![(0.0, 30.0), (30.0, 20.0), (50.0, 20.0), (70.0, 30.0), (100.0, 20.0), (120.0, 20.0)];
        let t = spans(&tops, 140.0, 55.0);
        assert_eq!((t.fit(0.0), t.fit(30.0), t.fit(50.0)), (50.0, 40.0, 50.0));
        assert_eq!((t.window(15.0), t.window(40.0)), (45.0, 45.0));
        assert_eq!((t.end(), t.window(t.end())), (100.0, 40.0));
    }

    #[test]
    fn the_ends_rest_flush_with_no_gap_past_the_foot_room() {
        let tops = even(30);
        let t = spans(&tops, 600.0, 210.0);
        assert_eq!(t.end(), 400.0);
        assert_eq!(t.clamp(10_000.0), 400.0);
        assert_eq!(t.clamp(-5.0), 0.0);
        assert_eq!(t.end() + t.window(t.end()), 600.0);
        let empty = spans(&[], 0.0, 210.0);
        assert_eq!((empty.end(), empty.window(0.0), empty.nearest(30.0)), (0.0, 0.0, 0.0));
    }

    #[test]
    fn a_free_offset_settles_on_the_nearest_row_edge() {
        let tops = even(30);
        let t = spans(&tops, 600.0, 210.0);
        assert_eq!(t.nearest(49.0), 40.0);
        assert_eq!(t.nearest(51.0), 60.0);
        assert_eq!(t.nearest(399.0), 400.0);
        assert_eq!(t.nearest(590.0), 400.0);
    }

    #[test]
    fn notches_and_pages_step_whole_rows_from_any_offset() {
        let tops = even(30);
        let t = spans(&tops, 600.0, 210.0);
        assert_eq!(t.step(0.0, 1), 20.0);
        assert_eq!(t.step(0.0, 3), 60.0);
        assert_eq!(t.step(45.0, 1), 60.0);
        assert_eq!(t.step(45.0, -1), 40.0);
        assert_eq!(t.step(40.0, -1), 20.0);
        assert_eq!(t.step(0.0, -1), 0.0);
        assert_eq!(t.step(380.0, 5), 400.0);
        assert_eq!(t.page(0.0, 1), 200.0);
        assert_eq!(t.page(200.0, 1), 400.0);
        assert_eq!(t.page(400.0, -1), 200.0);
        assert_eq!(t.page(40.0, -1), 0.0);
        let tall = pitch(250.0, 1_000.0, 210.0);
        assert_eq!((tall.end(), tall.page(0.0, 1), tall.page(750.0, -1)), (750.0, 250.0, 500.0));
    }

    #[test]
    fn rows_tighten_to_show_one_more_only_within_the_tolerance_and_never_stretch() {
        let tops = even(30);
        let just = spans(&tops, 600.0, 198.0);
        assert_eq!(just.tighten(0.0, 1.0), 1.0, "ten rows overflow 2 px and each gives up a whole pixel, so rows placed on whole pixels never overlap");
        let short = spans(&tops, 600.0, 185.0);
        assert_eq!(short.tighten(0.0, 1.0), 0.0, "ten rows would need 1.5 px each, past the tolerance, so nine stay whole");
        assert_eq!(short.tighten(0.0, 1.5), 0.0, "a share of 1.5 px rounds up to 2 px, past the tolerance");
        let roomy = spans(&tops, 600.0, 210.0);
        assert_eq!(roomy.tighten(0.0, 1.0), 1.0, "an eleventh row fits by trimming each of eleven a whole pixel");
        assert_eq!((roomy.tighten(0.0, 0.5), roomy.window(0.0)), (0.0, 200.0), "past a smaller tolerance ten rows stay whole and the room is not stretched into");
        let fits = spans(&tops[..4], 80.0, 210.0);
        assert_eq!(fits.tighten(0.0, 1.0), 0.0, "a list that fits keeps its rows");
        let headed = spans(&tops, 600.0, 238.0);
        assert_eq!(headed.tighten(40.0, 1.0), 1.0, "rows below a head count from where they start");
        assert_eq!(just.tighten(0.0, 0.0), 0.0);
        let mut chips = vec![(0.0, 20.0), (0.0, 20.0), (20.0, 0.0), (20.0, 20.0), (40.0, 30.0)];
        assert_eq!(tightened(&mut chips, 0.5), 1.5);
        assert_eq!(chips, vec![(0.0, 19.5), (0.0, 19.5), (19.5, 0.0), (19.5, 19.5), (39.0, 29.5)]);
    }

    #[test]
    fn edges_that_drift_by_a_float_step_still_count_every_row() {
        let tops: Vec<(f32, f32)> = (0..18).scan(0.0f32, |y, i| {
            let h = if i % 3 == 0 { 25.666_666 } else { 37.666_668 };
            let span = (*y, h);
            *y += h;
            Some(span)
        }).collect();
        let extent = tops.last().map_or(0.0, |(t, h)| t + h);
        let t = spans(&tops, extent, 202.0);
        assert_eq!(t.window(0.0).round(), 202.0, "six trimmed rows fill the room though their summed edges drift");
        assert_eq!(t.step(0.0, 3).round(), 101.0);
    }

    #[test]
    fn rows_stack_on_whole_pixels_at_a_fractional_scale() {
        let mut tops = vec![(12.25, 37.5), (49.75, 25.0), (74.75, 37.5), (74.75, 37.5), (112.25, 0.0), (112.25, 37.5)];
        assert_eq!(stack(&mut tops, 154.75, 1_000.0, 1.0), (156.25, 0.0));
        assert_eq!(tops, vec![(12.25, 38.0), (50.25, 25.0), (75.25, 38.0), (75.25, 38.0), (113.25, 0.0), (113.25, 38.0)], "heights and the steps between tops round alike, so rows that touched still touch and rows on one line stay on it");
        let pitch = 25.0f32 * 1.1;
        let mut drifting: Vec<(f32, f32)> = (0..400).scan(0.0f32, |y, _| {
            let span = (*y, pitch);
            *y += pitch;
            Some(span)
        }).collect();
        let end = drifting.last().map_or(0.0, |(t, h)| t + h);
        let (extent, _) = stack(&mut drifting, end, 300.0, 1.0);
        assert!(drifting.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0 && w[0].1.fract() == 0.0), "a float step at a half pixel never splits a row from the next");
        assert_eq!(extent, drifting.last().map_or(0.0, |(t, h)| t + h));
    }

    #[test]
    fn revealing_a_row_moves_the_fewest_whole_rows() {
        let tops = even(30);
        let t = spans(&tops, 600.0, 210.0);
        assert_eq!(t.reveal(0.0, (180.0, ROW)), 0.0);
        assert_eq!(t.reveal(0.0, (200.0, ROW)), 20.0);
        assert_eq!(t.reveal(0.0, (260.0, ROW)), 80.0);
        assert_eq!(t.reveal(100.0, (60.0, ROW)), 60.0);
    }

    #[test]
    fn a_glide_eases_to_its_row_and_rests_there() {
        let mut s = Scroll::default();
        s.glide(20.0);
        assert_eq!(s.due(0.12), Some(0.0));
        assert!(!s.tick(5.0, settle(), 0.12, false), "the first frame after the input starts the glide where it is");
        assert!(s.tick(0.04, settle(), 0.12, false));
        assert!(s.at() > 0.0 && s.at() < 20.0);
        s.glide(s.target() + 20.0);
        assert_eq!(s.target(), 40.0);
        for _ in 0..20 {
            s.tick(0.016, settle(), 0.12, false);
        }
        assert_eq!((s.at(), s.is_resting(), s.due(0.12)), (40.0, true, None));
    }

    #[test]
    fn smooth_scroll_glides_across_frames_reverses_immediately_and_snaps_on_direct_or_reduced() {
        let mut s = SmoothScroll::default();
        s.add_smooth(120.0, 1000.0);
        assert!(s.tick(5.0, 1000.0, false, 0.25));
        assert!(s.current > 0.0 && s.current < 40.0, "idle dt should launch smoothly, got {}", s.current);
        assert!(s.moving());
        s.add_smooth(120.0, 1000.0);
        assert_eq!(s.target, 240.0);
        assert!(s.tick(0.0083, 1000.0, false, 0.25));
        let before_rev = s.current;
        s.add_smooth(-60.0, 1000.0);
        assert!(s.target < before_rev);
        for _ in 0..80 {
            s.tick(0.0083, 1000.0, false, 0.25);
        }
        assert!(!s.moving());
        assert_eq!(s.current, s.target);
        s.add_direct(45.0, 1000.0);
        assert!(!s.moving());
        assert_eq!(s.current, s.target);
        s.add_smooth(100.0, 1000.0);
        assert!(s.tick(0.0083, 1000.0, true, 0.25));
        let mut large = SmoothScroll::new(2_400_000.0);
        large.add_smooth(30.0, 3_000_000.0);
        for _ in 0..80 {
            large.tick(1.0 / 120.0, 3_000_000.0, false, 0.25);
        }
        assert!(!large.moving());
        assert_eq!(large.current, 2_400_030.0);
        let mut slow = SmoothScroll::default();
        slow.add_smooth(120.0, 1000.0);
        assert!(slow.tick(5.0, 1000.0, false, 0.25));
        assert!(slow.current < 40.0, "first frame launches gently after idle");
        for _ in 0..10 {
            slow.tick(0.055, 1000.0, false, 0.25);
        }
        assert!(!slow.moving(), "sustained slow frames settle within half a second");
        assert_eq!(slow.current, 120.0);
    }

    #[test]
    fn a_followed_row_is_held_at_the_nearer_edge_until_it_is_wholly_in_sight() {
        let span = |i: usize| (i as f32 * ROW, ROW);
        let window = 5.0 * ROW;
        let seen = |scroll: f32| {
            let shown: Vec<usize> = (0..30).filter(|&i| span(i).0 < scroll + window && span(i).0 + ROW > scroll).collect();
            shown[0]..shown[shown.len() - 1] + 1
        };
        let kept = |row: usize, scroll: f32| super::kept_in_sight(row, ROW, seen(scroll), span, (scroll, window));
        assert_eq!(kept(3, 10.0), None, "a row wholly in sight keeps its own place");
        assert_eq!(kept(5, 10.0), Some((5, 10.0 + 4.0 * ROW)), "a row cut by the foot is held whole at the foot while it scrolls in");
        assert_eq!(kept(0, 10.0), Some((0, 10.0)), "a row cut by the top is held whole at the top while it scrolls out");
        assert_eq!(kept(5, 20.0), None, "once it is wholly in sight it is in its own place, which is where it was held");
        assert_eq!(kept(20, 10.0), Some((5, 10.0 + 4.0 * ROW)), "a row far below takes the foot");
    }

    #[test]
    fn rows_beside_a_held_row_show_only_on_its_open_side() {
        assert_eq!(super::beside_held(None, (100.0, 200.0)), (100.0, 200.0));
        assert_eq!(super::beside_held(Some((180.0, 20.0)), (100.0, 200.0)), (100.0, 180.0), "held at the foot, the rest show above it");
        assert_eq!(super::beside_held(Some((100.0, 20.0)), (100.0, 200.0)), (120.0, 200.0), "held at the top, the rest show below it");
    }

    #[test]
    fn reduced_motion_snaps_every_glide() {
        let mut s = Scroll::default();
        s.glide(60.0);
        assert!(s.tick(0.0, settle(), 0.12, true));
        assert_eq!((s.at(), s.is_resting()), (60.0, true));
        let tops = even(30);
        let t = spans(&tops, 600.0, 210.0);
        s.free(13.0, &t);
        s.tick(0.0, settle(), 0.12, true);
        s.tick(0.2, settle(), 0.12, true);
        assert_eq!((s.at(), s.is_resting()), (80.0, true));
    }

    #[test]
    fn free_scrolling_follows_the_pointer_then_settles_once_input_stops() {
        let tops = even(30);
        let t = spans(&tops, 600.0, 210.0);
        let mut s = Scroll::default();
        s.free(27.0, &t);
        assert_eq!((s.at(), s.target()), (27.0, 20.0));
        s.tick(1.0, settle(), 0.12, false);
        s.tick(0.05, settle(), 0.12, false);
        assert_eq!(s.at(), 27.0);
        s.free(6.0, &t);
        assert_eq!((s.at(), s.target(), s.due(0.12)), (33.0, 40.0, Some(0.12)));
        s.tick(0.0, settle(), 0.12, false);
        s.tick(0.13, settle(), 0.12, false);
        for _ in 0..20 {
            s.tick(0.016, settle(), 0.12, false);
        }
        assert_eq!((s.at(), s.is_resting()), (40.0, true));
        s.free(10_000.0, &t);
        assert_eq!(s.at(), 400.0);
    }

    #[test]
    fn a_content_change_or_resize_realigns_the_offset() {
        let tops = even(30);
        let t = spans(&tops, 600.0, 210.0);
        let mut s = Scroll::default();
        s.glide(100.0);
        s.tick(0.0, settle(), 0.12, true);
        let taller: Vec<(f32, f32)> = (0..30).map(|i| (i as f32 * 24.0, 24.0)).collect();
        let grown = spans(&taller, 720.0, 210.0);
        assert_eq!(s.settled(&grown).at(), 96.0);
        let fewer = even(12);
        let shrunk = spans(&fewer, 240.0, 210.0);
        assert_eq!(s.settled(&shrunk).at(), 40.0);
        let resized = spans(&tops, 600.0, 520.0);
        assert_eq!((s.settled(&resized).at(), resized.window(80.0)), (80.0, 520.0));
        let mut gliding = Scroll::default();
        gliding.glide(380.0);
        let moved = gliding.settled(&shrunk);
        assert_eq!((moved.at(), moved.target()), (0.0, 40.0));
        assert_eq!(moved.settled(&shrunk), moved);
        let mut back = Scroll::new(380.0);
        back.glide(0.0);
        let mut held = back.settled(&shrunk);
        held.tick(0.0, settle(), 0.12, false);
        assert_eq!(held.settled(&shrunk), held, "a glide begun past the new end starts from the end, not from where it began");
        assert_eq!(s.settled(&t).settled(&t), s.settled(&t));
        let mut past = s;
        past.glide(20.0);
        let mut held = past.settled(&shrunk);
        assert!(!held.tick(0.0, settle(), 0.12, false), "a glide that began past a shrunk end starts from where it was settled");
        assert_eq!((held.at(), held.settled(&shrunk)), (40.0, held));
    }

    struct Even(Vec<(f32, f32)>);

    impl Rows<usize> for Even {
        fn len(&self) -> usize {
            self.0.len()
        }
        fn target(&self, index: usize) -> usize {
            index
        }
        fn position(&self, target: &usize) -> Option<usize> {
            (*target < self.0.len()).then_some(*target)
        }
        fn span(&self, index: usize) -> (f32, f32) {
            self.0[index]
        }
        fn name(&self, _: usize) -> &str {
            ""
        }
        fn viewport(&self) -> f32 {
            210.0
        }
        fn extent(&self) -> f32 {
            self.0.len() as f32 * ROW
        }
    }

    fn input(state: &ListState<usize>, rows: &Even, input: Input<usize>) -> ListState<usize> {
        let rules = ListRules { click_slop: 4.0, typeahead_ms: 700 };
        let (mut s, _) = state.reduce(&input, rows, &rules);
        s.scroll.snap();
        s
    }

    fn wheel(step: Step, y: f32) -> Input<usize> {
        Input::Wheel { at: Point::new(0.0, 0.0), delta: Point::new(0.0, y), step }
    }

    fn key(nav: Nav) -> Input<usize> {
        Input::Key { nav, mods: crate::family::Mods::default(), time_ms: 0 }
    }

    #[test]
    fn wheel_notches_glide_whole_rows_smoothly_and_keys_glide_by_row_page_and_end() {
        let rows = Even(even(30));
        let rules = ListRules { click_slop: 4.0, typeahead_ms: 700 };
        let (one, _) = ListState::default().reduce(&wheel(Step::Notches(1), 36.0), &rows, &rules);
        let (mut two, _) = one.reduce(&wheel(Step::Notches(1), 36.0), &rows, &rules);
        assert_eq!((one.scroll.target(), two.scroll.target()), (20.0, 40.0), "a burst of turns accumulates on the target even when each frame brings another turn");
        assert_eq!(two.scroll.due(0.12), Some(0.0), "a wheel glide requests frames immediately while suppressing hover cards");
        two.scroll.tick(0.0, settle(), 0.12, false);
        assert!(two.scroll.tick(0.016, settle(), 0.12, false));
        assert!(two.scroll.at() > 0.0 && two.scroll.at() < 40.0, "gliding advances smoothly toward the target");
        let (mut back, _) = two.reduce(&wheel(Step::Notches(-1), -36.0), &rows, &rules);
        assert_eq!(back.scroll.target(), 0.0, "reversing mid-glide rebases from the current position instead of fighting stale forward target");
        for _ in 0..40 {
            back.scroll.tick(0.016, settle(), 0.12, false);
        }
        assert_eq!((back.scroll.at(), back.scroll.is_resting()), (0.0, true));
        let s = input(&ListState::default(), &rows, wheel(Step::Notches(-2), -72.0));
        assert_eq!(s.scroll.at(), 0.0);
        let s = input(&ListState::default(), &rows, wheel(Step::Pages(1), 210.0));
        assert_eq!(s.scroll.at(), 200.0);
        let s = input(&ListState::default(), &rows, key(Nav::End));
        assert_eq!((s.focus, s.scroll.at()), (Some(29), 400.0));
        let s = input(&s, &rows, key(Nav::Home));
        assert_eq!((s.focus, s.scroll.at()), (Some(0), 0.0));
        let mut s = s;
        for _ in 0..10 {
            s = input(&s, &rows, key(Nav::Down));
        }
        assert_eq!((s.focus, s.scroll.at()), (Some(10), 20.0));
        let s = input(&s, &rows, key(Nav::PageDown));
        assert_eq!(s.scroll.at(), 220.0);
        assert!(s.focus.is_some_and(|f| f as f32 * ROW >= 220.0 && (f as f32 + 1.0) * ROW <= 420.0));
        let s = input(&s, &rows, key(Nav::PageUp));
        assert_eq!(s.scroll.at(), 20.0);
        let s = input(&ListState::default(), &rows, wheel(Step::Free, 31.0));
        assert_eq!((s.scroll.at(), s.scroll.target()), (31.0, 40.0));
        let s = input(&s, &rows, key(Nav::Down));
        assert_eq!((s.focus, s.scroll.at()), (Some(2), 40.0));
    }
}
