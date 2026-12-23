use app_state::layout::PlacementId;
use scene_style::{Motion as Curve, Motions};

pub use app_base::ui_types::Expansion;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tween {
    from: f32,
    to: f32,
    elapsed: f32,
    curve: Option<Curve>,
}

impl Tween {
    pub const fn at(value: f32) -> Self {
        Self { from: value, to: value, elapsed: 0.0, curve: None }
    }

    pub fn value(&self) -> f32 {
        match self.curve {
            Some(curve) => self.from + (self.to - self.from) * curve.progress(self.elapsed),
            None => self.to,
        }
    }

    pub fn goal(&self) -> f32 {
        self.to
    }

    pub fn moving(&self) -> bool {
        self.curve.is_some()
    }

    pub fn aim(&mut self, to: f32, curve: Curve, reduced: bool) {
        if reduced || curve.duration_ms == 0 {
            *self = Tween::at(to);
            return;
        }
        if (to - self.to).abs() <= f32::EPSILON {
            return;
        }
        *self = Tween { from: self.value(), to, elapsed: 0.0, curve: Some(curve) };
    }

    pub(crate) fn aim_after(&mut self, to: f32, curve: Curve, delay: f32, reduced: bool) {
        let started = (to - self.to).abs() > f32::EPSILON;
        self.aim(to, curve, reduced);
        if started && self.moving() {
            self.elapsed = -delay;
        }
    }

    pub(crate) fn step(&mut self, dt: f32) {
        let Some(curve) = self.curve else { return };
        self.elapsed += dt;
        if self.elapsed >= curve.seconds() {
            *self = Tween::at(self.to);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Goals {
    pub side: f32,
    pub over: f32,
    pub page: Option<usize>,
    pub playing: bool,
    pub speed: String,
    pub position: Option<f64>,
    pub follow: bool,
    pub editing: bool,
    pub level: f32,
    pub surface: u8,
    pub actions: super::PageActions,
    pub expanded: Option<PlacementId>,
    pub return_delay: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Motion {
    pub side: Tween,
    pub over: Tween,
    pub tint: Option<Tween>,
    pub play: Tween,
    pub speed: Option<(String, Tween)>,
    pub edit: Tween,
    pub level: Tween,
    pub grow: Tween,
    pub others: Tween,
    expanded: Option<PlacementId>,
    pub actions_was: Option<super::PageActions>,
    actions: Option<super::PageActions>,
    surface: Option<u8>,
    seek: Option<(f64, f64, Tween)>,
    shown_speed: Option<String>,
    position: Option<f64>,
    started: bool,
}

impl Motion {
    pub fn frame(&mut self, goals: &Goals, m: &Motions, reduced: bool, dt: f32) {
        self.step(dt);
        self.aim(goals, m, reduced);
    }

    pub fn aim(&mut self, goals: &Goals, m: &Motions, reduced: bool) {
        let snap = reduced || !self.started;
        self.started = true;
        self.side.aim(goals.side, m.sidebar, snap);
        self.over.aim(goals.over, m.sidebar, snap);
        let turned = matches!((goals.page, self.tint.as_ref()), (Some(page), Some(tint)) if (tint.goal() - page as f32).abs() > f32::EPSILON);
        match (goals.page, self.tint.as_mut()) {
            (Some(page), Some(tint)) => tint.aim(page as f32, m.page, snap),
            (Some(page), None) => self.tint = Some(Tween::at(page as f32)),
            (None, _) => self.tint = None,
        }
        self.play.aim(if goals.playing { 1.0 } else { 0.0 }, m.control, snap);
        if self.shown_speed.as_ref() != Some(&goals.speed) {
            if let Some(was) = self.shown_speed.replace(goals.speed.clone()).filter(|_| !snap) {
                let mut fade = Tween::at(1.0);
                fade.aim(0.0, m.control, false);
                self.speed = Some((was, fade));
            }
        }
        if snap {
            self.speed = None;
        }
        self.edit.aim(if goals.editing { 1.0 } else { 0.0 }, m.control, snap);
        let was = self.actions.replace(goals.actions).filter(|was| was.arranging() != goals.actions.arranging() && *was != super::PageActions::None && goals.actions != super::PageActions::None);
        if snap {
            self.actions_was = None;
        } else if was.is_some() {
            self.actions_was = was;
        }
        self.aim_expanded(goals.expanded, goals.return_delay, m, snap || turned);
        let switched = self.surface.replace(goals.surface).is_some_and(|was| was != goals.surface);
        self.level.aim(goals.level, if switched { m.page } else { m.hover }, snap);
        let was = std::mem::replace(&mut self.position, goals.position);
        if snap || goals.follow {
            self.seek = None;
        } else if let (Some(was), Some(now)) = (was, goals.position)
            && (now - was).abs() >= 1.0
        {
            let mut glide = Tween::at(0.0);
            glide.aim(1.0, m.control, false);
            self.seek = Some((self.drawn(was), now, glide));
        }
    }

    fn aim_expanded(&mut self, goal: Option<PlacementId>, return_delay: f32, m: &Motions, quick: bool) {
        if quick {
            self.expanded = goal;
            self.grow = Tween::at(if goal.is_some() { 1.0 } else { 0.0 });
            self.others = Tween::at(1.0 - self.grow.value());
            return;
        }
        match (goal, self.expanded) {
            (Some(id), Some(held)) if id == held => {}
            (Some(id), held) => {
                if held.is_some() {
                    self.grow = Tween::at(0.0);
                }
                self.expanded = Some(id);
            }
            (None, Some(_)) => {
                self.grow.aim(0.0, m.layout, false);
                self.others.aim_after(1.0, m.overlay_in, return_delay, false);
                return;
            }
            (None, None) => {
                if !self.others.moving() {
                    self.others = Tween::at(1.0);
                }
                return;
            }
        }
        self.grow.aim(1.0, m.layout, false);
        self.others.aim(0.0, m.overlay_out, false);
    }

    pub fn expansion(&self) -> Option<Expansion> {
        self.expanded.map(|placement| Expansion { placement, grow: self.grow.value().clamp(0.0, 1.0), others: self.others.value().clamp(0.0, 1.0) })
    }

    pub fn drawn(&self, position: f64) -> f64 {
        match self.seek {
            Some((from, to, glide)) if (to - position).abs() < f64::EPSILON => from + (to - from) * f64::from(glide.value()),
            _ => position,
        }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        for tween in [&mut self.side, &mut self.over, &mut self.play, &mut self.edit, &mut self.level, &mut self.grow, &mut self.others] {
            tween.step(dt);
        }
        if self.grow.goal() <= 0.0 && !self.grow.moving() {
            self.expanded = None;
        }
        if let Some(tint) = self.tint.as_mut() {
            tint.step(dt);
        }
        if !self.edit.moving() {
            self.actions_was = None;
        }
        if let Some((_, fade)) = self.speed.as_mut() {
            fade.step(dt);
        }
        if self.speed.as_ref().is_some_and(|(_, fade)| !fade.moving()) {
            self.speed = None;
        }
        if let Some((.., glide)) = self.seek.as_mut() {
            glide.step(dt);
        }
        if self.seek.as_ref().is_some_and(|(.., glide)| !glide.moving()) {
            self.seek = None;
        }
        self.moving()
    }

    pub fn moving(&self) -> bool {
        self.side.moving() || self.over.moving() || self.play.moving() || self.edit.moving() || self.level.moving() || self.grow.moving() || self.others.moving() || self.tint.is_some_and(|tint| tint.moving()) || self.speed.is_some() || self.seek.is_some()
    }

    pub(crate) fn layout_moving(&self) -> bool {
        self.side.moving() || self.over.moving() || self.play.moving() || self.edit.moving() || self.level.moving() || self.grow.moving() || self.others.moving() || self.speed.is_some() || self.seek.is_some()
    }
}
