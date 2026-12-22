use std::collections::BTreeMap;
use std::io;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use content_reader_defines::defines::Defines;

use crate::gui_resources::GuiAssets;
use crate::sprites::Batch;

type TooltipHit<'a> = (&'a str, Option<&'a str>, Option<&'a str>, [f32; 4]);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TooltipDefines {
    pub offsets: [i32; 4],
    pub timing: [f32; 3],
}

impl TooltipDefines {
    pub fn read(defines: &Defines) -> io::Result<Self> {
        let offset = |name: &str| defines.int32("NInterface", name);
        let delay =
            |name: &str| -> io::Result<f32> { Ok(defines.number("NGraphics", name)? as f32) };
        Ok(Self {
            offsets: [
                offset("TOOLTIP_SCREEN_LEFT_OFFSET_X")?,
                offset("TOOLTIP_SCREEN_TOP_OFFSET_Y")?,
                offset("TOOLTIP_SCREEN_RIGHT_OFFSET_X")?,
                offset("TOOLTIP_SCREEN_BOTTOM_OFFSET_Y")?,
            ],
            timing: [
                delay("TOOLTIP_SHOW_DELAY")?,
                delay("TOOLTIP_DELAYED_DELAY")?,
                delay("TOOLTIP_HIDE_DELAY")?,
            ],
        })
    }
}

#[derive(Default)]
pub struct HoverState {
    province: Option<u32>,
    target: Option<[f32; 4]>,
    entered: Option<Instant>,
    delayed_pending: bool,
    clock: Option<Instant>,
    show_deadline: f32,
    hide_deadline: f32,
    showing: bool,
    hiding: bool,
    visible: bool,
    text: String,
    candidate: String,
    point: [f32; 2],
    pub anchor: Option<TooltipPosition>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TooltipPosition {
    pub point: [f32; 2],
    pub anchor: Option<Explicit>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Explicit {
    NavalWindow([f32; 4]),
    At { at: [f32; 2], below: bool },
}

const POINTER_OFFSET: [f32; 2] = [21.0, 24.0];
const FLIP_GAP: f32 = 20.0;
const NAVAL_SHIP_DROP: f32 = 250.0;

impl TooltipPosition {
    pub fn placed(self, size: [f32; 2], extent: [f32; 2], offsets: [i32; 4], wrap_width: f32) -> [f32; 2] {
        let (mut at, below) = match self.anchor {
            None => return at_pointer(self.point, size, extent, offsets),
            Some(Explicit::NavalWindow(window)) => (naval_ship_anchor(window, self.point[0], wrap_width, extent[0]), true),
            Some(Explicit::At { at, below }) => (at, below),
        };
        if !below {
            at[1] -= size[1];
        }
        let [left, top, right, bottom] = offsets.map(|offset| offset as f32);
        for (axis, (low, high)) in [(left, right), (top, bottom)].into_iter().enumerate() {
            at[axis] = at[axis].max(low);
            if at[axis] > extent[axis] - size[axis] - high {
                at[axis] -= size[axis] + FLIP_GAP;
            }
            at[axis] = at[axis].max(0.0);
        }
        at
    }
}

fn at_pointer(point: [f32; 2], size: [f32; 2], extent: [f32; 2], offsets: [i32; 4]) -> [f32; 2] {
    let [left, top, right, bottom] = offsets.map(|offset| offset as f32);
    let [px, py] = point.map(f32::trunc);
    let mut x = (px + POINTER_OFFSET[0]).max(left);
    let mut y = (py + POINTER_OFFSET[1]).max(top);
    if x > extent[0] - size[0] - right {
        x = px - size[0] - FLIP_GAP;
    }
    if y > extent[1] - size[1] - bottom {
        y = py - size[1] - FLIP_GAP;
    }
    [x.max(0.0), y.max(0.0)]
}

fn naval_ship_anchor(window: [f32; 4], pointer_x: f32, width: f32, screen_width: f32) -> [f32; 2] {
    let [x, y, w, _] = window.map(f32::trunc);
    let left = x - width;
    let right = x + w;
    let use_left = (pointer_x.trunc() < x + (w / 2.0).trunc() || screen_width <= right + width) && left > 0.0;
    [if use_left { left } else { right }.max(0.0), (y + NAVAL_SHIP_DROP).max(0.0)]
}

impl HoverState {
    pub fn bind_province(&mut self, province: Option<u32>) {
        if self.province != province {
            self.province = province;
            self.target = None;
            self.entered = None;
        }
    }

    pub fn whole(&self) -> bool {
        self.visible && !self.delayed_pending
    }

    pub fn waits(&self) -> bool {
        self.showing || self.delayed_pending
    }

    pub fn shown(
        &mut self,
        hit: Option<TooltipHit<'_>>,
        point: Option<[f32; 2]>,
        now: Instant,
        timing: [f32; 3],
    ) -> Option<(&str, [f32; 2])> {
        let clock = *self.clock.get_or_insert(now);
        let seconds = now.saturating_duration_since(clock).as_secs_f32();
        if let Some(point) = point {
            self.point = point;
        }
        let hit = point.and(hit).filter(|(text, delayed, shortcut, _)| {
            !text.is_empty()
                || delayed.is_some_and(|s| !s.is_empty())
                || shortcut.is_some_and(|s| !s.is_empty())
        });
        let mut candidate = std::mem::take(&mut self.candidate);
        candidate.clear();
        if let Some((text, delayed, shortcut, rect)) = hit {
            if self.target != Some(rect) {
                self.target = Some(rect);
                self.entered = Some(now);
            }
            candidate.push_str(text);
            let delayed = delayed.filter(|text| !text.is_empty());
            self.delayed_pending = delayed.is_some() && !past(self.entered, now, timing[1]);
            if !self.delayed_pending
                && let Some(delayed) = delayed
            {
                if !candidate.is_empty() {
                    candidate.push_str("\n--------------\n");
                }
                candidate.push_str(delayed);
            }
            if let Some(shortcut) = shortcut.filter(|text| !text.is_empty()) {
                if !candidate.is_empty() {
                    candidate.push_str("\n--------------\n");
                }
                candidate.push_str(shortcut);
            }
        } else {
            self.target = None;
            self.entered = None;
            self.delayed_pending = false;
        }
        if candidate.is_empty() {
            self.show_deadline = 0.0;
            self.showing = false;
            self.hiding = self.visible;
            if self.visible {
                if self.hide_deadline <= 0.0 {
                    self.hide_deadline = seconds + timing[2];
                }
                if 0.0 < self.hide_deadline && self.hide_deadline < seconds {
                    self.visible = false;
                    self.hiding = false;
                    self.hide_deadline = 0.0;
                    self.text.clear();
                }
            }
            self.candidate = candidate;
        } else {
            self.hide_deadline = 0.0;
            self.hiding = false;
            self.candidate = std::mem::replace(&mut self.text, candidate);
            if !self.visible {
                self.showing = true;
                if self.show_deadline <= 0.0 {
                    self.show_deadline = seconds + timing[0];
                }
                if shows(self.show_deadline, seconds) {
                    self.visible = true;
                    self.showing = false;
                    self.show_deadline = 0.0;
                }
            }
        }
        self.visible.then_some((self.text.as_str(), self.point))
    }

    pub fn next_change(&self, now: Instant, timing: [f32; 3]) -> Option<Duration> {
        let seconds = self.clock.map_or(0.0, |clock| {
            now.saturating_duration_since(clock).as_secs_f32()
        });
        let deadline = |pending: bool, deadline: f32, delay: f32| {
            pending.then(|| {
                if deadline > 0.0 {
                    deadline - seconds
                } else {
                    -delay - seconds
                }
            })
        };
        [
            deadline(self.showing, self.show_deadline, timing[0]),
            self.entered
                .filter(|_| self.delayed_pending)
                .map(|start| timing[1] - now.saturating_duration_since(start).as_secs_f32()),
            deadline(self.hiding, self.hide_deadline, timing[2]),
        ]
        .into_iter()
        .flatten()
        .filter_map(|left| {
            if !left.is_finite() {
                return None;
            }
            Duration::try_from_secs_f32(left.max(0.0))
                .ok()?
                .checked_add(Duration::from_nanos(1))
        })
        .min()
    }
}

fn past(start: Option<Instant>, now: Instant, delay: f32) -> bool {
    start.is_some_and(|start| delay < now.saturating_duration_since(start).as_secs_f32())
}

fn shows(deadline: f32, now: f32) -> bool {
    use std::cmp::Ordering::{Equal, Less};
    !matches!(deadline.partial_cmp(&0.0), Some(Less | Equal))
        && !matches!(now.partial_cmp(&deadline), Some(Less | Equal))
}

pub type DrawTooltipFn = fn(
    &GuiAssets<'_>,
    &mut Batch,
    &str,
    TooltipPosition,
    [f32; 2],
    &TooltipDefines,
    f32,
) -> BTreeMap<String, usize>;

static PAINTER: OnceLock<DrawTooltipFn> = OnceLock::new();

pub fn register_painter(painter: DrawTooltipFn) {
    let _ = PAINTER.set(painter);
}

pub fn draw_registered(
    resources: &GuiAssets<'_>,
    batch: &mut Batch,
    value: &str,
    point: TooltipPosition,
    extent: [f32; 2],
    defines: &TooltipDefines,
    time: f32,
) -> BTreeMap<String, usize> {
    if let Some(painter) = PAINTER.get() {
        painter(resources, batch, value, point, extent, defines, time)
    } else {
        let mut refused = BTreeMap::new();
        refused.insert("ToolTip: tooltip painter was not installed".to_owned(), 1);
        refused
    }
}
