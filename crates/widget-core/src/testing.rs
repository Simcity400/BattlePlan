use scene_marks::record::{Record, SlotRecord};
use scene_marks::{Fades, GlyphId, PlacedGlyph, Point, Presented, ReconcileStats, Rect, ShapedText, TextMeasure};
use scene_style::TypeStyle;

use crate::body::{Body, Subject};
use crate::model::{Codec, CodecError, DeltaError, Model, Refusal, Valid};
use crate::ctx::Ctx;
use crate::family::{Button, Family, Intent, Mods, Nav};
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
    Press(Point),
    Release(Point),
}

#[derive(Clone, Debug)]
pub struct Step<M> {
    pub model: Option<(Valid<M>, Option<Valid<M>>)>,
    pub revision: u64,
    pub size: (f32, f32),
    pub pokes: Vec<Poke>,
}

pub struct KeptKit<'a, F: Family> {
    pub cx: Ctx<'a>,
    pub frame: FrameContent,
    pub subject: Subject,
    pub fractions: &'a [f32],
    pub layout: &'a dyn Fn(&F::Layout) -> String,
    pub targets: &'a dyn Fn(&F::Layout) -> Vec<Rect>,
    pub acted: &'a dyn Fn(&F::State, &F::State) -> Option<String>,
    pub refused: &'a [Refused<F::Model>],
    pub seed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Names {
    pub row: Option<&'static str>,
    pub column: Option<&'static str>,
    pub rule: &'static str,
}

pub enum Refused<M: Model> {
    Bytes { bytes: Vec<u8>, names: Names },
    Delta { from: Valid<M>, delta: M::Delta, names: Names },
}

fn names(what: &str, r: &Refusal, n: &Names) -> Result<(), String> {
    let row = r.row.as_ref().map(|k| k.as_str());
    if row == n.row && r.column.as_deref() == n.column && r.rule.contains(n.rule) {
        Ok(())
    } else {
        Err(format!("{what} is refused as {r:?}, not by row {:?}, column {:?} and rule {:?}", n.row, n.column, n.rule))
    }
}

fn refusals<M>(refused: &[Refused<M>]) -> Result<(), String>
where
    M: Model + Codec + Clone + PartialEq,
    M::Delta: Codec,
{
    for (i, r) in refused.iter().enumerate() {
        match r {
            Refused::Bytes { bytes, names: n } => match Valid::<M>::read(bytes) {
                Err(CodecError::Refused(r)) => names(&format!("refused bytes {i}"), &r, n)?,
                Err(e) => return Err(format!("refused bytes {i} fail as {e}, not by name")),
                Ok(_) => return Err(format!("refused bytes {i} are read as a valid model")),
            },
            Refused::Delta { from, delta, names: n } => {
                let sent = M::Delta::from_bytes(&delta.to_bytes()).map_err(|e| format!("refused delta {i} does not decode: {e}"))?;
                if sent != *delta {
                    return Err(format!("refused delta {i} does not survive its codec"));
                }
                let mut to = from.clone();
                match to.apply(&sent) {
                    Err(DeltaError::Refused(r)) => names(&format!("refused delta {i}"), &r, n)?,
                    Err(e) => return Err(format!("refused delta {i} fails as {e}, not by name")),
                    Ok(()) => return Err(format!("refused delta {i} is applied")),
                }
                if to != *from {
                    return Err(format!("refused delta {i} changed the model"));
                }
            }
        }
    }
    Ok(())
}

pub fn acts_through_intents<S>(before: &S, after: &S) -> Option<String> {
    let _ = (before, after);
    None
}

pub struct Expected<'a, F: Family> {
    pub name: &'a str,
    pub steps: Vec<Step<F::Model>>,
    pub holds: &'a dyn Fn(&Panel<F>) -> Result<(), String>,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub stats: ReconcileStats,
    pub input: Vec<Poke>,
    pub cleared: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Unchanged,
    Still,
    Environment,
    Resize,
    Input,
    Clear,
    Next,
}

const ACTS: &[Act] = &[Act::Unchanged, Act::Still, Act::Environment, Act::Resize, Act::Input, Act::Clear, Act::Next];

fn another<'s, M: PartialEq>(steps: &'s [Step<M>], k: usize, shown: Option<&(Valid<M>, Option<Valid<M>>)>) -> Option<&'s Valid<M>> {
    let (m, n) = shown?;
    let order = steps.iter().skip(k + 1).chain(steps.iter().take(k + 1));
    order.filter_map(|s| s.model.as_ref().map(|(o, _)| o)).find(|o| *o != m && Some(*o) != n.as_ref())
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

fn resolved_words(shown: &Presented) -> Vec<u32> {
    let mut out = Vec::new();
    for (r, s) in shown.draw_list() {
        out.extend(r.a.iter().chain(&r.f).chain(&r.b).map(|v| v.to_bits()));
        out.extend([r.color, r.color2, u32::from(r.kind), u32::from(r.flags), u32::from(r.widget)]);
        let unclipped = Rect::new(f32::NAN, f32::NAN, f32::NAN, f32::NAN);
        let c = usize::from(r.clip).checked_sub(1).and_then(|i| shown.clips.get(i)).copied().unwrap_or(unclipped);
        let clip = [c.x0, c.y0, c.x1, c.y1];
        out.extend(clip.iter().map(|v| v.to_bits()));
        out.extend(s.translate.iter().chain(&s.scale).chain(&s.pad).map(|v| v.to_bits()));
        out.push(s.opacity.to_bits());
    }
    out.extend([shown.fraction.to_bits(), shown.opacity.to_bits()]);
    out
}

fn poke<F: Family>(p: &mut Panel<F>, cx: &Ctx<'_>, poke: &Poke, time_ms: u64) -> Vec<Intent> {
    match poke {
        Poke::Key(nav) => p.key(cx, *nav, Mods::default(), time_ms),
        Poke::Move(at) => p.pointer_move(cx, *at),
        Poke::Leave => p.pointer_leave(cx),
        Poke::Wheel(delta) => p.wheel(cx, Point::new(0.0, 0.0), *delta),
        Poke::WheelAt(at, delta) => p.wheel(cx, *at, *delta),
        Poke::Click(at) => {
            let mut i = p.press(cx, *at, Button::Primary);
            i.extend(p.release(cx, *at, Button::Primary));
            i
        }
        Poke::Press(at) => p.press(cx, *at, Button::Primary),
        Poke::Release(at) => p.release(cx, *at, Button::Primary),
    }
}

fn probes(r: Rect) -> Vec<Point> {
    let half = f32::midpoint(0.0, 1.0);
    let (w, h) = (r.width(), r.height());
    if !(w.is_finite() && h.is_finite()) || w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let (ix, iy) = ((w * half).min(1.0), (h * half).min(1.0));
    let c = r.centre();
    vec![c, Point::new(r.x0 + ix, c.y), Point::new(r.x1 - ix, c.y), Point::new(c.x, r.y0 + iy), Point::new(c.x, r.y1 - iy)]
}

fn inside(mark: Rect, hit: Rect) -> bool {
    let slack = f32::midpoint(0.0, 1.0);
    mark.x0 >= hit.x0 - slack && mark.y0 >= hit.y0 - slack && mark.x1 <= hit.x1 + slack && mark.y1 <= hit.y1 + slack
}

fn probe_points() -> Vec<(f32, f32)> {
    let half = f32::midpoint(0.0, 1.0);
    let near = half * half * half;
    vec![(half, half), (near, half), (1.0 - near, half), (half, near), (half, 1.0 - near)]
}

struct Held {
    mark: usize,
    drawn: Rect,
    holders: Vec<(usize, scene_marks::Key, Rect, Vec<usize>)>,
    spans: Vec<scene_marks::Key>,
}

fn overlap(a: Rect, b: Rect) -> f32 {
    let (w, h) = ((a.x1.min(b.x1) - a.x0.max(b.x0)).max(0.0), (a.y1.min(b.y1) - a.y0.max(b.y0)).max(0.0));
    let shared = w * h;
    shared / (a.width() * a.height() + b.width() * b.height() - shared)
}

fn holdings<F: Family>(p: &Panel<F>) -> Vec<Held> {
    let scene = p.scene();
    let mut held = Vec::new();
    for (mark, drawn) in scene.drawn_regions(&probe_points()).into_iter().enumerate() {
        let Some(drawn) = drawn else { continue };
        let fit = |hit: Rect| if inside(drawn.extent, hit) { overlap(drawn.extent, hit) } else { 0.0 };
        let best = |under: &[Vec<(usize, scene_marks::Key, Rect)>]| under.iter().filter_map(|regions| regions.first()).map(|&(_, _, hit)| fit(hit)).fold(0.0, f32::max);
        let all: Vec<Vec<(usize, scene_marks::Key, Rect)>> = drawn.points.iter().map(|at| at.map_or_else(Vec::new, |at| scene.regions_at(at).collect())).collect();
        if best(&all) <= f32::midpoint(0.0, 1.0) {
            continue;
        }
        let under: Vec<Vec<(usize, scene_marks::Key, Rect)>> = drawn.points.iter().zip(all).map(|(at, regions)| if at.is_some_and(|at| scene.painted_over(mark, at)) { Vec::new() } else { regions }).collect();
        let best = best(&under);
        if best <= f32::midpoint(0.0, 1.0) {
            continue;
        }
        let mut holders: Vec<(usize, scene_marks::Key, Rect, Vec<usize>)> = Vec::new();
        for (point, regions) in under.iter().enumerate() {
            for &(region, key, hit) in regions.iter().filter(|&&(_, _, hit)| fit(hit) >= best) {
                match holders.iter_mut().find(|h| h.0 == region) {
                    Some(h) => h.3.push(point),
                    None => holders.push((region, key, hit, vec![point])),
                }
            }
        }
        let spans = under.iter().filter_map(|regions| regions.first().map(|r| r.1)).collect();
        held.push(Held { mark, drawn: drawn.extent, holders, spans });
    }
    held
}

fn followed<F: Family>(p: &Panel<F>, held: &[Held]) -> Result<(), String> {
    let scene = p.scene();
    let marks = scene.drawn_regions(&probe_points());
    for h in held {
        let Some(Some(now)) = marks.get(h.mark) else { continue };
        if now.extent == h.drawn {
            continue;
        }
        let keeps = |key: scene_marks::Key, points: &[usize]| {
            points.iter().all(|&i| {
                now.points.get(i).copied().flatten().is_none_or(|at| {
                    let mut under = scene.regions_at(at);
                    let top = under.next();
                    top.is_some_and(|(_, k, _)| k == key || h.spans.contains(&k)) || under.any(|(_, k, _)| k == key) || scene.painted_over(h.mark, at)
                })
            })
        };
        if h.holders.iter().any(|(_, key, _, points)| keeps(*key, points)) {
            continue;
        }
        let Some((region, key, hit, _)) = h.holders.first() else { continue };
        let at = scene.hit_regions().nth(*region).and_then(|(_, r)| r);
        return Err(format!(
            "the mark drawn at {:?} was held by the hit for {:?} at {hit:?} at the start of the tween (a hit picked at a point the mark paints, fitting it best); it has moved to {:?} and that hit, now at {at:?}, no longer holds the points of the mark it held, so what is under the pointer is not what is on the screen",
            h.drawn,
            p.picture().target(*key),
            now.extent
        ));
    }
    Ok(())
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, a: &T, b: &T) -> Result<(), String> {
    if a == b { Ok(()) } else { Err(format!("{what} differ: kept {a:?}, rebuilt {b:?}")) }
}

struct Pair<'k, 'a, F: Family> {
    kit: &'k KeptKit<'a, F>,
    kept: Panel<F>,
    full: Panel<F>,
    kept_shown: Presented,
    full_shown: Presented,
    revision: u64,
    environment: u64,
    rebuilds: u64,
    time: u64,
    input: Vec<Poke>,
    pressed: Option<(Option<crate::out::Target<F::Target>>, F::State)>,
}

fn reached<M>(k: usize, m: &Valid<M>, previous: Option<&Valid<M>>) -> Result<(), String>
where
    M: Model + Codec + Clone + PartialEq,
    M::Delta: Codec,
{
    let back = Valid::<M>::read(&m.to_bytes()).map_err(|e| format!("step {k}: the model does not decode back: {e}"))?;
    if back != *m {
        return Err(format!("step {k}: the model decodes to a different model"));
    }
    if let Some(p) = previous {
        let delta = p.diff(m);
        let sent = M::Delta::from_bytes(&delta.to_bytes()).map_err(|e| format!("step {k}: the delta does not decode: {e}"))?;
        if sent != delta {
            return Err(format!("step {k}: the delta does not survive its codec"));
        }
        let mut q = p.clone();
        q.apply(&sent).map_err(|e| format!("step {k}: the delta from the previous model is refused: {e}"))?;
        if q != *m {
            return Err(format!("step {k}: the delta reaches a different model"));
        }
    }
    Ok(())
}

impl<'k, 'a, F> Pair<'k, 'a, F>
where
    F: Family,
    F::Model: Clone + PartialEq + Model + Codec,
{
    fn new(kit: &'k KeptKit<'a, F>, size: (f32, f32)) -> Self {
        let start = || {
            let mut p: Panel<F> = Panel::new(kit.frame.clone(), kit.subject.clone(), size);
            p.set_body(Body::Picture);
            p
        };
        Pair { kit, kept: start(), full: start(), kept_shown: Presented::default(), full_shown: Presented::default(), revision: 0, environment: 0, rebuilds: 0, time: 0, input: Vec::new(), pressed: None }
    }

    fn kcx(&self) -> Ctx<'a> {
        Ctx { revision: self.revision.wrapping_add(self.environment.rotate_left(u32::BITS)), ..self.kit.cx }
    }

    fn fcx(&self) -> Ctx<'a> {
        Ctx { revision: u64::MAX - self.rebuilds, ..self.kit.cx }
    }

    fn poke_both(&mut self, p: &Poke) -> Result<(), String> {
        self.time += 1;
        let (kcx, fcx) = (self.kcx(), self.fcx());
        if let Poke::Press(at) = p {
            self.pressed = Some((self.kept.over(*at), self.kept.state().clone()));
        }
        let a = poke(&mut self.kept, &kcx, p, self.time);
        let b = poke(&mut self.full, &fcx, p, self.time);
        self.input.push(p.clone());
        same(&format!("intents after {p:?}"), &a, &b)?;
        same(&format!("state after {p:?}"), self.kept.state(), self.full.state())?;
        if let Poke::Release(at) = p
            && let Some((from, before)) = self.pressed.take()
        {
            let to = self.kept.over(*at);
            if from.is_some() && to.is_some() && from != to {
                if !a.is_empty() {
                    return Err(format!("a press on {from:?} released on {to:?} acted: {a:?}"));
                }
                if let Some(e) = (self.kit.acted)(&before, self.kept.state()) {
                    return Err(format!("a press on {from:?} released on {to:?} acted: {e}"));
                }
            }
        }
        Ok(())
    }

    fn across(&self, rects: &[Rect], k: usize) -> Option<(Point, Point)> {
        let inside = 1.0 + f32::midpoint(0.0, 1.0);
        let mut pairs = Vec::new();
        for a in rects {
            for b in rects {
                if a.y1 == b.y0 && a.x0.max(b.x0) < a.x1.min(b.x1) {
                    let x = f32::midpoint(a.x0.max(b.x0), a.x1.min(b.x1));
                    pairs.push((Point::new(x, a.y1 - inside), Point::new(x, b.y0 + inside)));
                }
                if a.x1 == b.x0 && a.y0.max(b.y0) < a.y1.min(b.y1) {
                    let y = f32::midpoint(a.y0.max(b.y0), a.y1.min(b.y1));
                    pairs.push((Point::new(a.x1 - inside, y), Point::new(b.x0 + inside, y)));
                }
            }
        }
        let body = |t: &Option<crate::out::Target<F::Target>>| matches!(t, Some(crate::out::Target::Body(_)));
        let apart: Vec<_> = pairs
            .into_iter()
            .map(|(p, q)| (p, q, self.kept.over(p), self.kept.over(q)))
            .filter(|(_, _, a, b)| a.is_some() && b.is_some() && a != b)
            .collect();
        let bodies: Vec<_> = apart.iter().filter(|(_, _, a, b)| body(a) && body(b)).collect();
        let pick: Vec<_> = if bodies.is_empty() { apart.iter().collect() } else { bodies };
        let turn = usize::try_from(self.kit.seed % u64::from(u32::MAX)).unwrap_or(0).wrapping_add(k);
        let &(p, q, ..) = *pick.get(turn % pick.len().max(1))?;
        Some(if (turn / pick.len()) & 1 == 0 { (p, q) } else { (q, p) })
    }

    fn rebuild(&mut self) -> (bool, ReconcileStats) {
        self.rebuilds += 1;
        let (kcx, fcx) = (self.kcx(), self.fcx());
        let rebuilt = self.kept.rebuild(&kcx, Fades::NONE);
        self.full.rebuild(&fcx, Fades::NONE);
        (rebuilt, if rebuilt { self.kept.scene().last_reconcile() } else { ReconcileStats::default() })
    }

    fn sequences(&self, k: usize) -> Vec<Vec<Poke>> {
        let rects: Vec<Rect> = self.kept.semantics().iter().map(|n| n.bounds).chain(self.kept.layout().map(self.kit.targets).unwrap_or_default()).filter(|r| r.width() > 0.0 && r.height() > 0.0).collect();
        let (w, h) = self.kept.size();
        let at = rects.get(k % rects.len().max(1)).map_or(Point::new(f32::midpoint(0.0, w), f32::midpoint(0.0, h)), Rect::centre);
        let edge = rects.get(k % rects.len().max(1)).map_or(at, |r| Point::new(r.x1 - 1.0, at.y));
        let turn = Point::new(0.0, if k & 1 == 0 { h } else { -h });
        let (from, to) = self.across(&rects, k).unwrap_or((at, edge));
        vec![
            vec![Poke::Move(from), Poke::Press(from), Poke::Release(to)],
            vec![Poke::Move(at), Poke::Click(at)],
            vec![Poke::Key(Nav::Down), Poke::Key(Nav::Down), Poke::Key(Nav::Up)],
            vec![Poke::WheelAt(at, turn), Poke::Move(edge)],
            vec![Poke::Key(Nav::End), Poke::Key(Nav::Pin), Poke::Leave],
            vec![Poke::Move(edge), Poke::Key(Nav::Activate), Poke::Key(Nav::Escape)],
            vec![Poke::Click(edge), Poke::Key(Nav::Home), Poke::Wheel(turn)],
        ]
    }

    fn sequence(&self, k: usize) -> Vec<Poke> {
        let mut all = self.sequences(k);
        let n = all.len();
        all.swap_remove(k % n)
    }

    fn compare(&mut self, what: &str) -> Result<(), String> {
        let (kcx, fcx) = (self.kcx(), self.fcx());
        let silent = self.kept.model().is_some() && matches!(self.kept.body(), Body::Picture) && self.kept.drawn().is_empty();
        let drawn = self.kept.layout().map(self.kit.targets).unwrap_or_default().into_iter().find(|r| r.width() > 0.0 && r.height() > 0.0);
        for &fraction in self.kit.fractions {
            let fail = |e: String| format!("{what}, fraction {fraction}: {e}");
            self.kept.pose(&kcx, &Clock::still(fraction));
            self.full.pose(&fcx, &Clock::still(fraction));
            self.kept_shown.apply(&self.kept.patch());
            self.full_shown.apply(&self.full.patch());
            let (kept, full) = (self.kept.scene().faults(), self.full.scene().faults());
            if !kept.is_empty() || !full.is_empty() {
                return Err(fail(format!("a build had faults: kept {kept}, full {full}")));
            }
            if draw_words(self.kept.scene().draw_list(), false) != draw_words(self.full.scene().draw_list(), false) {
                return Err(fail("the kept scene differs from a full rebuild".into()));
            }
            if draw_words(self.kept_shown.draw_list(), true) != draw_words(self.kept.scene().draw_list(), true) {
                return Err(fail("the presented copy differs from the scene".into()));
            }
            if resolved_words(&self.kept_shown) != resolved_words(&self.full_shown) {
                return Err(fail("the presented copies differ in a resolved clip, the fraction or the opacity".into()));
            }
            if self.kept_shown.fraction != fraction {
                return Err(fail(format!("the presented fraction is {}", self.kept_shown.fraction)));
            }
            let (a, b) = (self.kept.picture(), self.full.picture());
            same("wants", &a.wants, &b.wants).map_err(fail)?;
            same("moving declarations", &a.moving, &b.moving).map_err(fail)?;
            same("axes", &a.axes, &b.axes).map_err(fail)?;
            same("pulses", &a.pulses, &b.pulses).map_err(fail)?;
            same("domains", &a.domains, &b.domains).map_err(fail)?;
            same("projections", &a.projections, &b.projections).map_err(fail)?;
            same("stacks", &a.stacks, &b.stacks).map_err(fail)?;
            if self.kept.semantics() != self.full.semantics() {
                return Err(fail("semantics differ".into()));
            }
            if silent && let Some(r) = drawn {
                return Err(fail(format!("the body draws a model, with a target at {r:?}, and its reading is empty")));
            }
            self.hits_agree().map_err(fail)?;
        }
        let between = f32::midpoint(f32::midpoint(0.0, 1.0), 1.0);
        self.kept.pose(&kcx, &Clock::still(0.0));
        self.full.pose(&fcx, &Clock::still(0.0));
        let held = (holdings(&self.kept), holdings(&self.full));
        self.kept.pose(&kcx, &Clock::still(between));
        self.full.pose(&fcx, &Clock::still(between));
        self.hits_agree().map_err(|e| format!("{what}, posed at {between}: {e}"))?;
        followed(&self.kept, &held.0).map_err(|e| format!("{what}, posed at {between}, kept panel: {e}"))?;
        followed(&self.full, &held.1).map_err(|e| format!("{what}, posed at {between}, rebuilt panel: {e}"))?;
        same(&format!("{what}: tooltips posed at {between}"), &self.kept.tooltip(), &self.full.tooltip())?;
        same(&format!("{what}: layouts"), &self.kept.layout().map(self.kit.layout), &self.full.layout().map(self.kit.layout))?;
        same(&format!("{what}: state"), self.kept.state(), self.full.state())?;
        same(&format!("{what}: tooltips"), &self.kept.tooltip(), &self.full.tooltip())?;
        same(&format!("{what}: what is drawn"), &self.kept.drawn(), &self.full.drawn())?;
        same(&format!("{what}: bodies"), self.kept.body(), self.full.body())?;
        self.rebuild();
        let (kcx, fcx) = (self.kcx(), self.fcx());
        self.kept.pose(&kcx, &Clock::still(between));
        self.full.pose(&fcx, &Clock::still(between));
        Ok(())
    }

    fn hits_agree(&self) -> Result<(), String> {
        let rects = [&self.kept, &self.full].into_iter().flat_map(|panel| panel.semantics().into_iter().map(|n| n.bounds).chain(panel.layout().map(self.kit.targets).unwrap_or_default()));
        let mut points: Vec<Point> = rects.flat_map(probes).collect();
        points.sort_by(|a, b| (a.x.to_bits(), a.y.to_bits()).cmp(&(b.x.to_bits(), b.y.to_bits())));
        points.dedup();
        for &p in &points {
            let hit = self.kept.pick(p);
            same(&format!("the target at {p:?}"), &hit, &self.full.pick(p))?;
            same(&format!("the hit key at {p:?}"), &self.kept.scene().hit(p), &self.full.scene().hit(p))?;
            if let Some(h) = hit
                && !h.rect.inset(-1.0).contains(p)
            {
                return Err(format!("the target at {p:?} reports its posed extent as {:?}, which does not hold the point", h.rect));
            }
        }
        Ok(())
    }

    fn act(&mut self, act: Act, k: usize, shown: Option<&(Valid<F::Model>, Option<Valid<F::Model>>)>, other: Option<&Valid<F::Model>>, ahead: bool) -> Result<bool, String> {
        let what = format!("{act:?} after step {k}");
        match act {
            Act::Unchanged => {
                let Some((m, n)) = shown else { return Ok(false) };
                self.kept.set_model(m.clone(), n.clone());
                self.full.set_model(m.clone(), n.clone());
                let (rebuilt, r) = self.rebuild();
                if rebuilt && (r.groups_kept != r.groups || r.records_built != 0) {
                    return Err(format!("{what}: an unchanged step kept {} of {} groups and built {} records", r.groups_kept, r.groups, r.records_built));
                }
            }
            Act::Still => {
                let (rebuilt, r) = self.rebuild();
                if rebuilt {
                    return Err(format!("{what}: a step with nothing new rebuilt and built {} records", r.records_built));
                }
            }
            Act::Environment => {
                self.environment += 1;
                self.rebuild();
            }
            Act::Resize => {
                let (w, h) = self.kept.size();
                let quarter = f32::midpoint(0.0, f32::midpoint(0.0, 1.0));
                self.kept.resize((w - w * quarter, h - h * quarter));
                self.full.resize((w - w * quarter, h - h * quarter));
                self.rebuild();
                self.compare(&what)?;
                self.kept.resize((w, h));
                self.full.resize((w, h));
                self.rebuild();
            }
            Act::Input => {
                for p in self.sequence(k) {
                    self.poke_both(&p)?;
                }
                self.rebuild();
            }
            Act::Clear => {
                if let Some((m, n)) = shown {
                    self.kept.set_model(m.clone(), n.clone());
                    self.full.set_model(m.clone(), n.clone());
                }
                if self.kept.clear_model() != self.full.clear_model() {
                    return Err(format!("{what}: the panels hand back different pending models"));
                }
                if self.kept.recycle() != self.full.recycle() {
                    return Err(format!("{what}: the panels hand back different models"));
                }
                if ahead {
                    return Ok(true);
                }
                self.rebuild();
                self.compare(&what)?;
                if let Some((m, n)) = shown {
                    self.kept.set_model(m.clone(), n.clone());
                    self.full.set_model(m.clone(), n.clone());
                    self.rebuild();
                }
            }
            Act::Next => {
                if let (Some((m, n)), Some(o)) = (shown, other) {
                    self.kept.set_model(m.clone(), Some(o.clone()));
                    self.full.set_model(m.clone(), Some(o.clone()));
                    self.rebuild();
                    self.compare(&format!("{what}, offered another next reading"))?;
                    self.kept.set_model(m.clone(), n.clone());
                    self.full.set_model(m.clone(), n.clone());
                    self.rebuild();
                }
            }
        }
        self.compare(&what).map(|()| false)
    }

    fn drive(&mut self, steps: &'k [Step<F::Model>], scheduled: bool) -> Result<Vec<Report>, String> {
        let mut reports = Vec::with_capacity(steps.len());
        let mut shown: Option<&(Valid<F::Model>, Option<Valid<F::Model>>)> = None;
        let mut previous: Option<(Option<&(Valid<F::Model>, Option<Valid<F::Model>>)>, u64, (f32, f32))> = None;
        let mut cleared = false;
        let mut given: Option<&Valid<F::Model>> = None;
        let seed = usize::try_from(self.kit.seed % u64::from(u32::MAX)).unwrap_or(0);
        for (k, step) in steps.iter().enumerate() {
            if let Some((m, n)) = &step.model {
                reached(k, m, given)?;
                if let Some(n) = n {
                    reached(k, n, Some(m))?;
                }
                given = Some(m);
            }
            self.revision = step.revision;
            self.kept.resize(step.size);
            self.full.resize(step.size);
            if let Some((m, n)) = &step.model {
                self.kept.set_model(m.clone(), n.clone());
                self.full.set_model(m.clone(), n.clone());
                shown = step.model.as_ref();
            }
            for p in &step.pokes {
                self.poke_both(p).map_err(|e| format!("step {k}: {e}"))?;
            }
            let injected = scheduled && k > 0 && step.model.is_some() && (seed + k) & 1 == 0;
            if injected {
                for p in self.sequence(seed + k) {
                    self.poke_both(&p).map_err(|e| format!("step {k}, input before its rebuild: {e}"))?;
                }
            }
            let quiet = step.pokes.is_empty() && !injected && step.model.is_some() && previous.is_some_and(|(m, r, s)| m == step.model.as_ref() && r == step.revision && s == step.size);
            let (rebuilt, stats) = self.rebuild();
            if quiet && rebuilt && (stats.groups_kept != stats.groups || stats.records_built != 0) {
                return Err(format!("step {k}: an unchanged step kept {} of {} groups and built {} records", stats.groups_kept, stats.groups, stats.records_built));
            }
            self.compare(&format!("step {k}"))?;
            previous = Some((shown, step.revision, step.size));
            reports.push(Report { stats, input: std::mem::take(&mut self.input), cleared });
            cleared &= step.model.is_none();
            if scheduled {
                let act = ACTS[(seed + k) % ACTS.len()];
                if self.act(act, k, shown, another(steps, k, shown), k + 1 < steps.len())? {
                    shown = None;
                    previous = None;
                    cleared = true;
                }
            }
        }
        if scheduled {
            for &act in ACTS {
                let times = if act == Act::Input { self.sequences(0).len() } else { 1 };
                for j in 0..times {
                    let _ = self.act(act, steps.len() + j, shown, another(steps, steps.len(), shown), false)?;
                }
            }
        }
        Ok(reports)
    }
}

pub fn kept_matches_full<F>(kit: &KeptKit<'_, F>, steps: &[Step<F::Model>]) -> Result<Vec<Report>, String>
where
    F: Family,
    F::Model: Clone + PartialEq + Model + Codec,
{
    refusals(kit.refused)?;
    let first = steps.first().map_or((0.0, 0.0), |s| s.size);
    Pair::new(kit, first).drive(steps, true)
}

pub fn expected_facts_hold<F>(kit: &KeptKit<'_, F>, expected: &[Expected<'_, F>]) -> Result<(), String>
where
    F: Family,
    F::Model: Clone + PartialEq + Model + Codec,
{
    for e in expected {
        let first = e.steps.first().map_or((0.0, 0.0), |s| s.size);
        let mut pair = Pair::new(kit, first);
        pair.drive(&e.steps, false).map_err(|x| format!("{}: {x}", e.name))?;
        (e.holds)(&pair.kept).map_err(|x| format!("{}, kept panel: {x}", e.name))?;
        (e.holds)(&pair.full).map_err(|x| format!("{}, rebuilt panel: {x}", e.name))?;
    }
    Ok(())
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

        fn tooltip(_: &(), _: &(), _: &u8, _: Option<Rect>) -> Option<Tooltip> {
            None
        }

        fn drawn(_: &(), _: &()) -> Vec<crate::fact::Drawn> {
            Vec::new()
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
        panel.set_model(crate::model::Valid::new(()).unwrap(), None);
        panel.rebuild(&cx, scene_marks::Fades::NONE);
        poke(&mut panel, &cx, &Poke::Click(Point::new(40.0, 50.0)), 0);
        poke(&mut panel, &cx, &Poke::WheelAt(Point::new(60.0, 70.0), Point::new(0.0, -1.0)), 1);
        assert_eq!(panel.state(), &vec!["press 40 50".to_owned(), "release 40 50".to_owned(), "wheel 60 70 by -1".to_owned()]);
    }
}


