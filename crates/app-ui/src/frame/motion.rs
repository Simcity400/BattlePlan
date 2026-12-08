use scene_style::{Motion as Curve, Motions};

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
        if (to - self.to).abs() <= f32::EPSILON {
            return;
        }
        if reduced || curve.duration_ms == 0 {
            *self = Tween::at(to);
            return;
        }
        *self = Tween { from: self.value(), to, elapsed: 0.0, curve: Some(curve) };
    }

    fn step(&mut self, dt: f32) {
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
    pub actions_was: Option<super::PageActions>,
    actions: Option<super::PageActions>,
    surface: Option<u8>,
    seek: Option<(f64, f64, Tween)>,
    shown_speed: Option<String>,
    position: Option<f64>,
    started: bool,
}

impl Motion {
    pub fn aim(&mut self, goals: &Goals, m: &Motions, reduced: bool) {
        let snap = reduced || !self.started;
        self.started = true;
        self.side.aim(goals.side, m.layout, snap);
        let over = if goals.over > self.over.goal() { m.enter } else { m.exit };
        self.over.aim(goals.over, over, snap);
        match (goals.page, self.tint.as_mut()) {
            (Some(page), Some(tint)) => tint.aim(page as f32, m.page, snap),
            (Some(page), None) => self.tint = Some(Tween::at(page as f32)),
            (None, _) => self.tint = None,
        }
        self.play.aim(if goals.playing { 1.0 } else { 0.0 }, m.digit, snap);
        if self.shown_speed.as_ref() != Some(&goals.speed) {
            if let Some(was) = self.shown_speed.replace(goals.speed.clone()).filter(|_| !snap) {
                let mut fade = Tween::at(1.0);
                fade.aim(0.0, m.digit, false);
                self.speed = Some((was, fade));
            }
        }
        if snap {
            self.speed = None;
        }
        self.edit.aim(if goals.editing { 1.0 } else { 0.0 }, m.settle, snap);
        let was = self.actions.replace(goals.actions).filter(|was| was.arranging() != goals.actions.arranging() && *was != super::PageActions::None && goals.actions != super::PageActions::None);
        if snap {
            self.actions_was = None;
        } else if was.is_some() {
            self.actions_was = was;
        }
        let switched = self.surface.replace(goals.surface).is_some_and(|was| was != goals.surface);
        self.level.aim(goals.level, if switched { m.page } else { m.hover }, snap);
        let was = std::mem::replace(&mut self.position, goals.position);
        if snap || goals.follow {
            self.seek = None;
        } else if let (Some(was), Some(now)) = (was, goals.position)
            && (now - was).abs() >= 1.0
        {
            let mut glide = Tween::at(0.0);
            glide.aim(1.0, m.settle, false);
            self.seek = Some((self.drawn(was), now, glide));
        }
    }

    pub fn drawn(&self, position: f64) -> f64 {
        match self.seek {
            Some((from, to, glide)) if (to - position).abs() < f64::EPSILON => from + (to - from) * f64::from(glide.value()),
            _ => position,
        }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        for tween in [&mut self.side, &mut self.over, &mut self.play, &mut self.edit, &mut self.level] {
            tween.step(dt);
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
        self.side.moving() || self.over.moving() || self.play.moving() || self.edit.moving() || self.level.moving() || self.tint.is_some_and(|tint| tint.moving()) || self.speed.is_some() || self.seek.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motions() -> Motions {
        scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Light), scene_style::Scale::ONE).motion
    }

    fn goals() -> Goals {
        Goals { side: 1.0, over: 0.0, page: Some(0), playing: false, speed: "1 h/s".into(), position: Some(100.0), follow: false, editing: false, level: 1.0, surface: 0, actions: crate::frame::PageActions::View { narrow: false } }
    }

    fn changes() -> Vec<(&'static str, Goals)> {
        let base = goals();
        vec![
            ("sidebar hide", Goals { side: 0.0, ..base.clone() }),
            ("sidebar show", Goals { side: 1.0, ..base.clone() }),
            ("sidebar over the page opens", Goals { over: 1.0, ..base.clone() }),
            ("sidebar over the page closes", Goals { over: 0.0, ..base.clone() }),
            ("page switch", Goals { page: Some(3), ..base.clone() }),
            ("seek", Goals { page: Some(3), position: Some(900.0), ..base.clone() }),
            ("play", Goals { page: Some(3), position: Some(900.0), playing: true, ..base.clone() }),
            ("speed change", Goals { page: Some(3), position: Some(900.0), speed: "4 h/s".into(), ..base.clone() }),
            ("edit enter", Goals { page: Some(3), position: Some(900.0), speed: "4 h/s".into(), editing: true, actions: crate::frame::PageActions::Arranging { reset: false, dirty: false }, ..base.clone() }),
            ("edit leave", Goals { page: Some(3), position: Some(900.0), speed: "4 h/s".into(), ..base.clone() }),
            ("speed level change", Goals { page: Some(3), position: Some(900.0), speed: "4 h/s".into(), level: 4.0, ..base.clone() }),
            ("map to page switch", Goals { page: Some(3), position: Some(900.0), speed: "4 h/s".into(), level: 2.0, surface: 1, ..base }),
        ]
    }

    fn moving_after_one_frame(reduced: bool) -> Vec<&'static str> {
        let motions = motions();
        let mut motion = Motion::default();
        motion.aim(&goals(), &motions, reduced);
        motion.step(1.0 / 60.0);
        let mut moving = Vec::new();
        for (name, goal) in changes() {
            motion.aim(&goal, &motions, reduced);
            if motion.step(1.0 / 60.0) {
                moving.push(name);
            }
            for _ in 0..60 {
                motion.step(1.0 / 60.0);
            }
        }
        moving
    }

    #[test]
    fn every_shell_motion_finishes_in_one_frame_under_reduced_motion_and_eases_without_it() {
        assert!(moving_after_one_frame(true).is_empty(), "sidebar, overlay, page switch, seek, play, speed and edit all snap under reduced motion");
        let eased = moving_after_one_frame(false);
        for name in ["sidebar hide", "sidebar show", "sidebar over the page opens", "sidebar over the page closes", "page switch", "seek", "play", "speed change", "edit enter", "edit leave", "speed level change", "map to page switch"] {
            assert!(eased.contains(&name), "{name} eases without reduced motion: {eased:?}");
        }
    }

    #[test]
    fn a_seek_glides_the_drawn_playhead_while_following_playback_draws_the_hour_itself() {
        let motions = motions();
        let mut motion = Motion::default();
        motion.aim(&goals(), &motions, false);
        motion.aim(&Goals { position: Some(500.0), ..goals() }, &motions, false);
        motion.step(1.0 / 120.0);
        let drawn = motion.drawn(500.0);
        assert!(drawn > 100.0 && drawn < 500.0, "the playhead is on its way: {drawn}");
        motion.aim(&Goals { position: Some(501.0), follow: true, ..goals() }, &motions, false);
        assert_eq!(motion.drawn(501.0), 501.0, "while playing the playhead is the data");
    }

    #[test]
    fn the_page_actions_left_behind_by_an_edit_switch_are_held_only_while_the_edit_tween_runs() {
        let motions = motions();
        let arranging = Goals { editing: true, actions: crate::frame::PageActions::Arranging { reset: false, dirty: true }, ..goals() };
        for reduced in [false, true] {
            let mut motion = Motion::default();
            motion.aim(&goals(), &motions, reduced);
            motion.aim(&arranging, &motions, reduced);
            motion.step(1.0 / 60.0);
            let held = if reduced { None } else { Some(goals().actions) };
            assert_eq!(motion.actions_was, held, "entering edit fades the view set out over the arranging set, and reduced motion swaps them");
            motion.aim(&Goals { actions: crate::frame::PageActions::Arranging { reset: true, dirty: true }, ..arranging.clone() }, &motions, reduced);
            assert_eq!(motion.actions_was, held, "a change within the arranging set starts no new fade");
            for _ in 0..60 {
                motion.step(1.0 / 60.0);
            }
            assert_eq!(motion.actions_was, None, "the old set is let go once the switch settles");
            motion.aim(&goals(), &motions, reduced);
            motion.step(1.0 / 60.0);
            let left = if reduced { None } else { Some(crate::frame::PageActions::Arranging { reset: true, dirty: true }) };
            assert_eq!(motion.actions_was, left, "leaving edit fades the arranging set out as it was");
        }
    }
}
