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
        if (to - self.to).abs() <= f32::EPSILON {
            return;
        }
        if reduced || curve.duration_ms == 0 {
            *self = Tween::at(to);
            return;
        }
        *self = Tween { from: self.value(), to, elapsed: 0.0, curve: Some(curve) };
    }

    pub fn aim_after(&mut self, to: f32, curve: Curve, delay: f32, reduced: bool) {
        let started = (to - self.to).abs() > f32::EPSILON;
        self.aim(to, curve, reduced);
        if started && self.moving() {
            self.elapsed = -delay;
        }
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
        self.side.aim(goals.side, m.layout, snap);
        let over = if goals.over > self.over.goal() { m.enter } else { m.exit };
        self.over.aim(goals.over, over, snap);
        let turned = matches!((goals.page, self.tint.as_ref()), (Some(page), Some(tint)) if (tint.goal() - page as f32).abs() > f32::EPSILON);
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
            glide.aim(1.0, m.settle, false);
            self.seek = Some((self.drawn(was), now, glide));
        }
    }

    fn aim_expanded(&mut self, goal: Option<PlacementId>, return_delay: f32, m: &Motions, quick: bool) {
        match (goal, self.expanded) {
            (Some(id), Some(held)) if id == held => {}
            (Some(id), held) => {
                if held.is_some() {
                    self.grow = Tween::at(0.0);
                }
                self.expanded = Some(id);
            }
            (None, Some(_)) => {
                self.grow.aim(0.0, m.layout, quick);
                self.others.aim_after(1.0, m.enter, return_delay, quick);
                return;
            }
            (None, None) => {
                if !self.others.moving() {
                    self.others = Tween::at(1.0);
                }
                return;
            }
        }
        self.grow.aim(1.0, m.layout, quick);
        self.others.aim(0.0, m.exit, quick);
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

    pub fn layout_moving(&self) -> bool {
        self.side.moving() || self.over.moving() || self.play.moving() || self.edit.moving() || self.level.moving() || self.grow.moving() || self.others.moving() || self.speed.is_some() || self.seek.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motions() -> Motions {
        scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Light), scene_style::Scale::ONE).motion
    }

    fn goals() -> Goals {
        Goals { side: 1.0, over: 0.0, page: Some(0), playing: false, speed: "1 h/s".into(), position: Some(100.0), follow: false, editing: false, level: 1.0, surface: 0, actions: crate::frame::PageActions::View, expanded: None, return_delay: std::time::Duration::from_millis(u64::from(scene_style::FamilyStyles::at(scene_style::Scale::ONE).chrome.widget_return_delay_ms)).as_secs_f32() }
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
            ("map to page switch", Goals { page: Some(3), position: Some(900.0), speed: "4 h/s".into(), level: 2.0, surface: 1, ..base.clone() }),
            ("widget expand", Goals { page: Some(3), position: Some(900.0), speed: "4 h/s".into(), level: 2.0, surface: 1, expanded: Some(PlacementId(4)), ..base.clone() }),
            ("widget restore", Goals { page: Some(3), position: Some(900.0), speed: "4 h/s".into(), level: 2.0, surface: 1, expanded: None, ..base }),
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
        for name in ["sidebar hide", "sidebar show", "sidebar over the page opens", "sidebar over the page closes", "page switch", "seek", "play", "speed change", "edit enter", "edit leave", "speed level change", "map to page switch", "widget expand", "widget restore"] {
            assert!(eased.contains(&name), "{name} eases without reduced motion: {eased:?}");
        }
    }

    #[test]
    fn a_widget_grows_from_its_tile_while_the_others_fade_out_and_lies_back_with_the_others_returning_a_beat_later() {
        let motions = motions();
        let mut motion = Motion::default();
        motion.aim(&goals(), &motions, false);
        assert_eq!(motion.expansion(), None, "nothing is expanded at rest");
        let expanded = Goals { expanded: Some(PlacementId(4)), ..goals() };
        motion.aim(&expanded, &motions, false);
        motion.step(0.08);
        let mid = motion.expansion().expect("the widget is growing");
        assert!(mid.placement == PlacementId(4) && mid.grow > 0.0 && mid.grow < 1.0 && mid.others > 0.0 && mid.others < 1.0, "a third of the way in, the widget grows and the others fade: {mid:?}");
        for _ in 0..30 {
            motion.aim(&expanded, &motions, false);
            motion.step(1.0 / 60.0);
        }
        assert_eq!(motion.expansion(), Some(Expansion { placement: PlacementId(4), grow: 1.0, others: 0.0 }), "at rest it fills the area and the others are gone");
        motion.aim(&goals(), &motions, false);
        motion.step(0.010);
        let back = motion.expansion().expect("the widget is lying back");
        assert!(back.grow < 1.0 && back.others == 0.0, "the others wait a beat before they return: {back:?}");
        for _ in 0..6 {
            motion.aim(&goals(), &motions, false);
            motion.step(1.0 / 60.0);
        }
        let returning = motion.expansion().expect("the widget is still lying back");
        assert!(returning.others > 0.0, "a beat later the others are fading back in, however often the goal is aimed again: {returning:?}");
        for _ in 0..30 {
            motion.aim(&goals(), &motions, false);
            motion.step(1.0 / 60.0);
        }
        assert_eq!((motion.expansion(), motion.others.value(), motion.moving()), (None, 1.0, false), "on its tile again the expansion is over and every widget is shown");
        motion.aim(&expanded, &motions, true);
        assert_eq!(motion.expansion(), Some(Expansion { placement: PlacementId(4), grow: 1.0, others: 0.0 }), "reduced motion expands at once");
        motion.aim(&goals(), &motions, true);
        motion.step(0.0);
        assert_eq!(motion.expansion(), None, "and restores at once");
    }

    #[test]
    fn a_motion_asked_for_on_the_first_frame_after_a_long_rest_starts_there_rather_than_finishing_in_the_gap() {
        let motions = motions();
        let mut motion = Motion::default();
        motion.frame(&goals(), &motions, false, 1.0 / 60.0);
        motion.frame(&Goals { expanded: Some(PlacementId(4)), side: 0.0, ..goals() }, &motions, false, 5.0);
        assert_eq!(motion.expansion().map(|e| e.grow), Some(0.0), "five idle seconds do not count towards a motion asked for after them");
        assert!(motion.side.moving());
        motion.frame(&Goals { expanded: Some(PlacementId(4)), side: 0.0, ..goals() }, &motions, false, 1.0 / 60.0);
        let grow = motion.expansion().map_or(0.0, |e| e.grow);
        assert!(grow > 0.0 && grow < 1.0 && motion.side.moving(), "the widget grows and the sidebar hides over the frames that follow: {grow}");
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
