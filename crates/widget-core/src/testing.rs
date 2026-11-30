use scene_marks::record::{Record, SlotRecord};
use scene_marks::{Fades, GlyphId, PlacedGlyph, Point, Presented, ReconcileStats, ShapedText, TextMeasure};
use scene_style::TypeStyle;

use crate::body::{Body, Subject};
use crate::ctx::Ctx;
use crate::family::{Button, Family, Mods, Nav};
use crate::frame::FrameContent;
use crate::panel::Panel;
use crate::pose::Clock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonoMeasure {
    pub em: f32,
}

impl TextMeasure for MonoMeasure {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        let advance = style.size * self.em;
        let mut glyphs = Vec::new();
        let mut width = 0.0;
        let mut truncated = false;
        for c in text.chars() {
            if max_width.is_some_and(|m| width + advance > m) {
                truncated = true;
                break;
            }
            glyphs.push(PlacedGlyph { id: GlyphId(u32::from(c)), x: width.round() as i32, y: 0 });
            width += advance;
        }
        ShapedText { glyphs, width, ascent: style.size * self.em, descent: style.size * self.em * self.em, truncated }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Poke {
    Key(Nav),
    Move(Point),
    Leave,
    Wheel(Point),
    WheelAt(Point, Point),
    Click(Point),
}

#[derive(Clone, Debug)]
pub struct Step<M> {
    pub model: Option<(M, Option<M>)>,
    pub revision: u64,
    pub size: (f32, f32),
    pub pokes: Vec<Poke>,
}

pub struct KeptKit<'a, F: Family> {
    pub cx: Ctx<'a>,
    pub frame: FrameContent,
    pub subject: Subject,
    pub grid: (u32, u32),
    pub fractions: &'a [f32],
    pub layout: &'a dyn Fn(&F::Layout) -> String,
}

pub fn draw_words(list: Vec<(Record, SlotRecord)>, keep_slot: bool) -> Vec<u32> {
    let mut out = Vec::new();
    for (r, s) in list {
        out.extend(r.a.iter().chain(&r.f).chain(&r.b).map(|v| v.to_bits()));
        let slot = if keep_slot { r.slot } else { 0 };
        out.extend([r.color, r.color2, u32::from(r.kind), u32::from(r.flags), u32::from(slot), u32::from(r.clip), u32::from(r.widget)]);
        out.extend(s.translate.iter().chain(&s.scale).chain(&s.pad).map(|v| v.to_bits()));
        out.push(s.opacity.to_bits());
    }
    out
}

fn poke<F: Family>(p: &mut Panel<F>, cx: &Ctx<'_>, poke: &Poke, time_ms: u64) {
    match poke {
        Poke::Key(nav) => {
            p.key(cx, *nav, Mods::default(), time_ms);
        }
        Poke::Move(at) => {
            p.pointer_move(cx, *at);
        }
        Poke::Leave => {
            p.pointer_leave(cx);
        }
        Poke::Wheel(delta) => {
            p.wheel(cx, Point::new(0.0, 0.0), *delta);
        }
        Poke::WheelAt(at, delta) => {
            p.wheel(cx, *at, *delta);
        }
        Poke::Click(at) => {
            p.press(cx, *at, Button::Primary);
            p.release(cx, *at, Button::Primary);
        }
    }
}

#[cfg(test)]
mod tests {
    use scene_marks::{Point, Rect};
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

    use super::{MonoMeasure, Poke, poke};
    use crate::body::{Body, Subject};
    use crate::ctx::Ctx;
    use crate::family::{Family, Input, Intent, Skeleton};
    use crate::frame::FrameContent;
    use crate::out::Out;
    use crate::panel::Panel;
    use crate::tooltip::Tooltip;

    struct Echo;

    impl Family for Echo {
        type Model = ();
        type State = Vec<String>;
        type Layout = ();
        type Target = u8;

        const SKELETON: Skeleton = Skeleton::Rows;

        fn layout(_: &(), _: Option<&()>, _: &Vec<String>, _: Rect, _: &Ctx<'_>) {}

        fn marks(_: &(), _: &(), _: &Vec<String>, _: &Ctx<'_>, _: &mut Out<u8>) {}

        fn reduce(_: &(), _: &(), state: &Vec<String>, input: &Input<u8>, _: &Ctx<'_>) -> (Vec<String>, Vec<Intent>) {
            let mut s = state.clone();
            s.push(match input {
                Input::Press { at, .. } => format!("press {} {}", at.x, at.y),
                Input::Release { at, .. } => format!("release {} {}", at.x, at.y),
                Input::Wheel { at, delta } => format!("wheel {} {} by {}", at.x, at.y, delta.y),
                other => format!("{other:?}"),
            });
            (s, Vec::new())
        }

        fn pointed(_: &(), _: &Vec<String>, _: &()) -> Option<u8> {
            None
        }

        fn tooltip(_: &(), _: &(), _: &u8) -> Option<Tooltip> {
            None
        }
    }

    #[test]
    fn a_click_presses_and_releases_and_a_placed_wheel_turns_where_it_is() {
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let subject = Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
        let mut panel: Panel<Echo> = Panel::new(FrameContent::default(), subject, (200.0, 100.0));
        panel.set_body(Body::Picture);
        panel.set_model((), None);
        panel.rebuild(&cx, scene_marks::Fades::NONE);
        poke(&mut panel, &cx, &Poke::Click(Point::new(40.0, 50.0)), 0);
        poke(&mut panel, &cx, &Poke::WheelAt(Point::new(60.0, 70.0), Point::new(0.0, -1.0)), 1);
        assert_eq!(panel.state(), &vec!["press 40 50".to_owned(), "release 40 50".to_owned(), "wheel 60 70 by -1".to_owned()]);
    }
}

pub fn kept_matches_full<F>(kit: &KeptKit<'_, F>, steps: &[Step<F::Model>]) -> Result<Vec<ReconcileStats>, String>
where
    F: Family,
    F::Model: Clone + PartialEq,
{
    let first = steps.first().map_or((0.0, 0.0), |s| s.size);
    let start = |size| {
        let mut p: Panel<F> = Panel::new(kit.frame.clone(), kit.subject.clone(), size);
        p.set_body(Body::Picture);
        p
    };
    let (mut kept, mut full) = (start(first), start(first));
    let mut shown = Presented::default();
    let mut last: Option<(&(F::Model, Option<F::Model>), u64, (f32, f32))> = None;
    let mut stats = Vec::with_capacity(steps.len());
    for (k, step) in steps.iter().enumerate() {
        let fail = |what: &str| Err(format!("step {k}: {what}"));
        let given = step.model.as_ref().or(last.map(|l| l.0));
        let quiet = step.pokes.is_empty() && last.is_some_and(|(m, r, s)| Some(m) == given && r == step.revision && s == step.size);
        kept.resize(step.size);
        full.resize(step.size);
        if let Some((m, n)) = &step.model {
            kept.set_model(m.clone(), n.clone());
            full.set_model(m.clone(), n.clone());
        }
        let kcx = Ctx { revision: step.revision, ..kit.cx };
        let fcx = Ctx { revision: u64::MAX - k as u64, ..kit.cx };
        for (i, p) in step.pokes.iter().enumerate() {
            poke(&mut kept, &kcx, p, (k + i) as u64);
            poke(&mut full, &fcx, p, (k + i) as u64);
        }
        let rebuilt = kept.rebuild(&kcx, Fades::NONE);
        full.rebuild(&fcx, Fades::NONE);
        if kept.scene().faults() + full.scene().faults() != 0 {
            return fail(&format!("a build counted {} and {} faults", kept.scene().faults(), full.scene().faults()));
        }
        stats.push(if rebuilt { kept.scene().last_reconcile() } else { ReconcileStats::default() });
        if quiet && rebuilt && step.model.is_some() {
            let r = kept.scene().last_reconcile();
            if r.groups_kept != r.groups || r.records_built != 0 {
                return fail(&format!("an unchanged step kept {} of {} groups and built {} records", r.groups_kept, r.groups, r.records_built));
            }
        }
        for &fraction in kit.fractions {
            kept.pose(&kcx, &Clock::still(fraction));
            full.pose(&fcx, &Clock::still(fraction));
            shown.apply(&kept.patch());
            let _ = full.patch();
            if draw_words(kept.scene().draw_list(), false) != draw_words(full.scene().draw_list(), false) {
                return fail(&format!("the kept scene differs from a full rebuild at fraction {fraction}"));
            }
            if draw_words(shown.draw_list(), true) != draw_words(kept.scene().draw_list(), true) {
                return fail(&format!("the presented copy differs from the scene at fraction {fraction}"));
            }
        }
        if kept.semantics() != full.semantics() {
            return fail("semantics differ");
        }
        if kept.layout().map(kit.layout) != full.layout().map(kit.layout) {
            return fail("layouts differ");
        }
        let (w, h) = step.size;
        let (gx, gy) = kit.grid;
        let half = f32::midpoint(0.0, 1.0);
        for y in 0..gy {
            for x in 0..gx {
                let at = Point::new(w * (x as f32 + half) / gx as f32, h * (y as f32 + half) / gy as f32);
                if kept.over(at) != full.over(at) {
                    return fail(&format!("hit at {at:?} differs"));
                }
            }
        }
        if let Some(m) = given {
            last = Some((m, step.revision, step.size));
        }
    }
    Ok(stats)
}
