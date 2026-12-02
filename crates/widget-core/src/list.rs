use scene_marks::Point;

use crate::ctx::Ctx;
use crate::family::{Button, Input, Nav};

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
    Menu { target: Option<T>, at: Option<Point> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListState<T> {
    pub hover: Option<T>,
    pub focus: Option<T>,
    pub pinned: Option<T>,
    pub scroll: f32,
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
            pinned: None,
            scroll: 0.0,
            keyboard: false,
            focused: false,
            press: None,
            typed: String::new(),
            typed_until: 0,
        }
    }
}

pub fn clamp_scroll<T>(scroll: f32, rows: &impl Rows<T>) -> f32 {
    scroll.clamp(0.0, (rows.extent() - rows.viewport()).max(0.0))
}

impl<T: Clone + PartialEq> ListState<T> {
    pub fn pointed(&self, rows: &impl Rows<T>) -> Option<T> {
        let held = |t: &Option<T>| t.clone().filter(|t| rows.position(t).is_some());
        held(&self.pinned).or_else(|| held(&self.hover)).or_else(|| if self.keyboard { held(&self.focus) } else { None })
    }

    fn reconcile(&mut self, rows: &impl Rows<T>) {
        for slot in [&mut self.hover, &mut self.focus, &mut self.pinned] {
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
        s.scroll = clamp_scroll(s.scroll, rows);
        s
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
                            s.focus.clone_from(&over);
                        }
                        events.push(ListEvent::Menu { target: over, at: Some(*at) });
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
            Input::Wheel { delta, .. } => {
                s.scroll = clamp_scroll(s.scroll + delta.y, rows);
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
        let at_or_after = |j: usize| (j..n).find(|&i| data(i)).or_else(|| (0..j.min(n)).rev().find(|&i| data(i)));
        let at_or_before = |j: usize| (0..=j.min(n.saturating_sub(1))).rev().find(|&i| data(i)).or_else(|| (j..n).find(|&i| data(i)));
        let moved = match nav {
            Nav::Down if n > 0 => at.map_or(first, |i| (i + 1..n).find(|&j| data(j)).or(Some(i))),
            Nav::Up if n > 0 => at.map_or(first, |i| (0..i).rev().find(|&j| data(j)).or(Some(i))),
            Nav::Home if n > 0 => first,
            Nav::End if n > 0 => last,
            Nav::PageDown if n > 0 => at.map_or(first, |i| at_or_after(page(i, true))),
            Nav::PageUp if n > 0 => at.map_or(first, |i| at_or_before(page(i, false))),
            Nav::Activate => {
                if let Some(f) = &self.focus {
                    events.push(ListEvent::Activate(f.clone()));
                }
                None
            }
            Nav::Menu => {
                events.push(ListEvent::Menu { target: self.focus.clone(), at: None });
                None
            }
            Nav::Pin => {
                self.pinned = if self.pinned.is_some() { None } else { self.focus.clone() };
                None
            }
            Nav::Escape => {
                if self.pinned.is_some() {
                    self.pinned = None;
                } else {
                    self.focus = None;
                }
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
        if let Some(i) = moved {
            self.keyboard = true;
            self.focus = Some(rows.target(i));
            let (top, h) = rows.span(i);
            if top < self.scroll {
                self.scroll = top;
            } else if top + h > self.scroll + rows.viewport() {
                self.scroll = top + h - rows.viewport();
            }
            self.scroll = clamp_scroll(self.scroll, rows);
        }
    }
}
