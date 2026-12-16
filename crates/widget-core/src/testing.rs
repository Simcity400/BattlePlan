use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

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
        if truncated && let Some(m) = max_width {
            while !glyphs.is_empty() && width + advance > m {
                glyphs.pop();
                width = glyphs.len() as f32 * advance;
            }
            if width + advance <= m {
                glyphs.push(PlacedGlyph { id: GlyphId(u32::from('\u{2026}')), x: width.round() as i32, y: 0 });
                width += advance;
            }
        }
        ShapedText { glyphs, width, ascent: style.size * self.em, descent: style.size * self.em * self.em, truncated, ..ShapedText::default() }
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

fn refusals_once<M>(refused: &[Refused<M>]) -> Result<(), String>
where
    M: Model + Codec + Clone + PartialEq,
    M::Delta: Codec,
{
    static VERIFIED: OnceLock<Mutex<HashSet<(&'static str, u64)>>> = OnceLock::new();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    refused.len().hash(&mut hasher);
    for r in refused {
        match r {
            Refused::Bytes { bytes, names: n } => {
                0u8.hash(&mut hasher);
                (n.row, n.column, n.rule).hash(&mut hasher);
                bytes.hash(&mut hasher);
            }
            Refused::Delta { from, delta, names: n } => {
                1u8.hash(&mut hasher);
                (n.row, n.column, n.rule).hash(&mut hasher);
                from.to_bytes().hash(&mut hasher);
                delta.to_bytes().hash(&mut hasher);
            }
        }
    }
    let key = (std::any::type_name::<M>(), hasher.finish());
    let set = VERIFIED.get_or_init(|| Mutex::new(HashSet::new()));
    if set.lock().unwrap().contains(&key) {
        return Ok(());
    }
    refusals(refused)?;
    set.lock().unwrap().insert(key);
    Ok(())
}
pub fn beside_flag(shown: &str, whole: &str) -> bool {
    shown == whole || shown.strip_suffix('\u{2026}').is_some_and(|kept| !kept.is_empty() && whole.strip_prefix(kept).is_some_and(|rest| rest.starts_with([' ', '-'])))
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
    pub layouts: (Option<String>, Option<String>),
    pub feet: (crate::frame::Foot, crate::frame::Foot),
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

#[derive(Clone, Copy)]
enum Seq {
    Drag,
    Click,
    Arrows,
    Wheel,
    Keys,
    Activate,
    Home,
}

const SEQS: &[Seq] = &[Seq::Drag, Seq::Click, Seq::Arrows, Seq::Wheel, Seq::Keys, Seq::Activate, Seq::Home];

fn another<'s, M: PartialEq>(steps: &'s [Step<M>], k: usize, shown: Option<&(Valid<M>, Option<Valid<M>>)>) -> Option<&'s Valid<M>> {
    let (m, n) = shown?;
    let order = steps.iter().skip(k + 1).chain(steps.iter().take(k + 1));
    order.filter_map(|s| s.model.as_ref().map(|(o, _)| o)).find(|o| *o != m && Some(*o) != n.as_ref())
}

pub fn draw_words(list: impl IntoIterator<Item = (Record, SlotRecord)>, keep_slot: bool) -> Vec<u32> {
    let mut out = Vec::new();
    for (r, s) in list {
        out.extend(r.a.iter().chain(&r.f).chain(&r.b).map(|v| v.to_bits()));
        let slot = if keep_slot { r.slot } else { 0 };
        out.extend([r.color, r.color2, u32::from(r.kind), u32::from(r.flags), u32::from(slot), u32::from(r.clip), u32::from(r.widget)]);
        out.extend(s.translate.iter().chain(&s.scale).chain(&s.wave).chain([&s.phase]).map(|v| v.to_bits()));
        out.push(s.opacity.to_bits());
    }
    out
}

fn same_slot(a: &SlotRecord, b: &SlotRecord) -> bool {
    a.translate.map(f32::to_bits) == b.translate.map(f32::to_bits)
        && a.scale.map(f32::to_bits) == b.scale.map(f32::to_bits)
        && a.wave.map(f32::to_bits) == b.wave.map(f32::to_bits)
        && a.phase.to_bits() == b.phase.to_bits()
        && a.opacity.to_bits() == b.opacity.to_bits()
}

fn same_record(a: &Record, b: &Record, keep_slot: bool, check_clip: bool) -> bool {
    a.a.map(f32::to_bits) == b.a.map(f32::to_bits)
        && a.f.map(f32::to_bits) == b.f.map(f32::to_bits)
        && a.b.map(f32::to_bits) == b.b.map(f32::to_bits)
        && a.color == b.color
        && a.color2 == b.color2
        && a.kind == b.kind
        && a.flags == b.flags
        && (!keep_slot || a.slot == b.slot)
        && (!check_clip || a.clip == b.clip)
        && a.widget == b.widget
}

fn same_draw(
    mut a: impl Iterator<Item = (Record, SlotRecord)>,
    mut b: impl Iterator<Item = (Record, SlotRecord)>,
    keep_slot: bool,
) -> bool {
    loop {
        match (a.next(), b.next()) {
            (Some((ra, sa)), Some((rb, sb))) => {
                if !same_record(&ra, &rb, keep_slot, true) || !same_slot(&sa, &sb) {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

fn clip_bits(shown: &Presented, clip: u16) -> (u32, u32, u32, u32) {
    let unclipped = Rect::new(f32::NAN, f32::NAN, f32::NAN, f32::NAN);
    let c = usize::from(clip).checked_sub(1).and_then(|i| shown.clips.get(i)).copied().unwrap_or(unclipped);
    (c.x0.to_bits(), c.y0.to_bits(), c.x1.to_bits(), c.y1.to_bits())
}

fn same_resolved(a: &Presented, b: &Presented) -> bool {
    if a.fraction.to_bits() != b.fraction.to_bits() || a.opacity.to_bits() != b.opacity.to_bits() {
        return false;
    }
    let (mut ia, mut ib) = (a.draw_iter(), b.draw_iter());
    loop {
        match (ia.next(), ib.next()) {
            (Some((ra, sa)), Some((rb, sb))) => {
                if !same_record(&ra, &rb, false, false) || !same_slot(&sa, &sb) || clip_bits(a, ra.clip) != clip_bits(b, rb.clip) {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

fn poke<F: Family>(p: &mut Panel<F>, cx: &Ctx<'_>, poke: &Poke, time_ms: u64) -> Vec<Intent> {
    match poke {
        Poke::Key(nav) => p.key(cx, *nav, Mods::default(), time_ms),
        Poke::Move(at) => p.pointer_move(cx, *at),
        Poke::Leave => p.pointer_leave(cx),
        Poke::Wheel(delta) => p.wheel(cx, Point::new(0.0, 0.0), *delta, crate::family::Step::Free),
        Poke::WheelAt(at, delta) => p.wheel(cx, *at, *delta, crate::family::Step::Free),
        Poke::Click(at) => {
            let mut i = p.press(cx, *at, Button::Primary);
            i.extend(p.release(cx, *at, Button::Primary));
            i
        }
        Poke::Press(at) => p.press(cx, *at, Button::Primary),
        Poke::Release(at) => p.release(cx, *at, Button::Primary),
    }
}

fn probes(r: Rect) -> impl Iterator<Item = Point> {
    let half = f32::midpoint(0.0, 1.0);
    let (w, h) = (r.width(), r.height());
    let valid = w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0;
    let (ix, iy) = ((w * half).min(1.0), (h * half).min(1.0));
    let c = r.centre();
    valid
        .then(|| [c, Point::new(r.x0 + ix, c.y), Point::new(r.x1 - ix, c.y), Point::new(c.x, r.y0 + iy), Point::new(c.x, r.y1 - iy)])
        .into_iter()
        .flatten()
}

fn owned_picks<F: Family>(p: &Panel<F>) -> Result<(), String> {
    let scene = p.scene();
    for (at, key) in scene.owned_points() {
        let got = scene.pick(at).map(|h| h.key);
        if got != Some(key) {
            let name = |k: Option<scene_marks::Key>| k.map(|k| p.picture().target(k));
            return Err(format!("the point {at:?} lies inside a mark owned by {:?} and under no later owned mark, and the pointer there picks {:?}", name(Some(key)), name(got)));
        }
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
        let bits = |v: f32| if v == 0.0 { 0u32 } else { v.to_bits() };
        let mut by_y0: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut by_x0: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, r) in rects.iter().enumerate() {
            by_y0.entry(bits(r.y0)).or_default().push(i);
            by_x0.entry(bits(r.x0)).or_default().push(i);
        }
        let mut pairs = Vec::new();
        for a in rects {
            if let Some(bs) = by_y0.get(&bits(a.y1)) {
                for &bi in bs {
                    let b = &rects[bi];
                    if a.y1 == b.y0 && a.x0.max(b.x0) < a.x1.min(b.x1) {
                        let x = f32::midpoint(a.x0.max(b.x0), a.x1.min(b.x1));
                        pairs.push((Point::new(x, a.y1 - inside), Point::new(x, b.y0 + inside)));
                    }
                }
            }
            if let Some(bs) = by_x0.get(&bits(a.x1)) {
                for &bi in bs {
                    let b = &rects[bi];
                    if a.x1 == b.x0 && a.y0.max(b.y0) < a.y1.min(b.y1) {
                        let y = f32::midpoint(a.y0.max(b.y0), a.y1.min(b.y1));
                        pairs.push((Point::new(a.x1 - inside, y), Point::new(b.x0 + inside, y)));
                    }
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

    fn sequence(&self, k: usize) -> Vec<Poke> {
        let kind = SEQS[k % SEQS.len()];
        let (w, h) = self.kept.size();
        let turn = Point::new(0.0, if k & 1 == 0 { h } else { -h });
        match kind {
            Seq::Arrows => return vec![Poke::Key(Nav::Down), Poke::Key(Nav::Down), Poke::Key(Nav::Up)],
            Seq::Keys => return vec![Poke::Key(Nav::End), Poke::Key(Nav::Escape), Poke::Leave],
            _ => {}
        }
        let rects: Vec<Rect> = self.kept.semantics().iter().map(|n| n.bounds).chain(self.kept.layout().map(self.kit.targets).unwrap_or_default()).filter(|r| r.width() > 0.0 && r.height() > 0.0).collect();
        let at = rects.get(k % rects.len().max(1)).map_or(Point::new(f32::midpoint(0.0, w), f32::midpoint(0.0, h)), Rect::centre);
        let edge = rects.get(k % rects.len().max(1)).map_or(at, |r| Point::new(r.x1 - 1.0, at.y));
        match kind {
            Seq::Drag => {
                let (from, to) = self.across(&rects, k).unwrap_or((at, edge));
                vec![Poke::Move(from), Poke::Press(from), Poke::Release(to)]
            }
            Seq::Click => vec![Poke::Move(at), Poke::Click(at)],
            Seq::Wheel => vec![Poke::WheelAt(at, turn), Poke::Move(edge)],
            Seq::Activate => vec![Poke::Move(edge), Poke::Key(Nav::Activate), Poke::Key(Nav::Escape)],
            Seq::Home => vec![Poke::Click(edge), Poke::Key(Nav::Home), Poke::Wheel(turn)],
            Seq::Arrows | Seq::Keys => unreachable!(),
        }
    }

    fn pose_checked(&mut self, what: &str, fraction: f32, must_stay_clean: bool) -> Result<(), String> {
        let (kcx, fcx) = (self.kcx(), self.fcx());
        for (name, panel, cx) in [("kept", &mut self.kept, &kcx), ("rebuilt", &mut self.full, &fcx)] {
            let before = panel.picked_epoch();
            panel.pose(cx, &Clock::still(fraction));
            if panel.picked_epoch() != before
                && let Some(at) = panel.pointer()
            {
                if let Some((after_rest, settled)) = panel.unsettled() {
                    return Err(format!(
                        "{what}, fraction {fraction}, resting at {at:?}: after a pose that delivers a rest, settling the {name} panel again changes its state: after rest {after_rest:?}, settled {settled:?}"
                    ));
                }
                if must_stay_clean && panel.needs_rebuild(cx) {
                    return Err(format!(
                        "{what}, fraction {fraction}, resting at {at:?}: after a pose that delivers a rest, the {name} panel still asks for another rebuild"
                    ));
                }
            } else if must_stay_clean && panel.needs_rebuild(cx) {
                return Err(format!(
                    "{what}, fraction {fraction}: the {name} panel still asks for another rebuild after settling at rest"
                ));
            }
        }
        Ok(())
    }

    fn compare(&mut self, what: &str) -> Result<(), String> {
        for (name, panel) in [("kept", &self.kept), ("rebuilt", &self.full)] {
            if let Some((settled, again)) = panel.unsettled() {
                return Err(format!("{what}: settling the {name} panel again changes its state, so what it shows depends on how often it rebuilt: settled {settled:?}, settled again {again:?}"));
            }
        }
        let silent = self.kept.model().is_some() && matches!(self.kept.body(), Body::Picture) && self.kept.drawn().is_empty();
        let drawn = self.kept.layout().map(self.kit.targets).unwrap_or_default().into_iter().find(|r| r.width() > 0.0 && r.height() > 0.0);
        if silent && let Some(r) = drawn {
            return Err(format!("{what}: the body draws a model, with a target at {r:?}, and its reading is empty"));
        }
        let (kept_faults, full_faults) = (self.kept.scene().faults(), self.full.scene().faults());
        if !kept_faults.is_empty() || !full_faults.is_empty() {
            return Err(format!("{what}: a build had faults: kept {kept_faults}, full {full_faults}"));
        }
        {
            let (a, b) = (self.kept.picture(), self.full.picture());
            let fail = |e: String| format!("{what}: {e}");
            same("wants", &a.wants, &b.wants).map_err(fail)?;
            same("moving declarations", &a.moving, &b.moving).map_err(fail)?;
            same("axes", &a.axes, &b.axes).map_err(fail)?;
            same("pulses", &a.pulses, &b.pulses).map_err(fail)?;
            same("domains", &a.domains, &b.domains).map_err(fail)?;
            same("projections", &a.projections, &b.projections).map_err(fail)?;
            same("stacks", &a.stacks, &b.stacks).map_err(fail)?;
        }
        let between = f32::midpoint(f32::midpoint(0.0, 1.0), 1.0);
        let mut checked_between = false;
        for &fraction in self.kit.fractions {
            let fail = |e: String| format!("{what}, fraction {fraction}: {e}");
            self.pose_checked(what, fraction, false)?;
            self.kept_shown.apply(&self.kept.patch());
            self.full_shown.apply(&self.full.patch());
            if !same_draw(self.kept.scene().draw_iter(), self.full.scene().draw_iter(), false) {
                let (k, f) = (self.kept.scene().draw_list(), self.full.scene().draw_list());
                let at = k.iter().zip(&f).position(|(a, b)| draw_words([*a], false) != draw_words([*b], false)).unwrap_or(k.len().min(f.len()));
                return Err(fail(format!("the kept scene differs from a full rebuild: {} against {} records, first at {at}: kept {:?} full {:?}; kept before {:?}", k.len(), f.len(), k.get(at).map(|r| r.0), f.get(at).map(|r| r.0), at.checked_sub(1).and_then(|i| k.get(i)).map(|r| r.0))));
            }
            if !same_draw(self.kept_shown.draw_iter(), self.kept.scene().draw_iter(), true) {
                return Err(fail("the presented copy differs from the scene".into()));
            }
            if !same_resolved(&self.kept_shown, &self.full_shown) {
                return Err(fail("the presented copies differ in a resolved clip, the fraction or the opacity".into()));
            }
            if self.kept_shown.fraction != fraction {
                return Err(fail(format!("the presented fraction is {}", self.kept_shown.fraction)));
            }
            let kept_sem = self.kept.semantics();
            if kept_sem != self.full.semantics() {
                return Err(fail("semantics differ".into()));
            }
            if fraction == 0.0 || fraction == 1.0 || fraction == between {
                self.hits_agree(&kept_sem).map_err(fail)?;
            }
            if fraction == between {
                owned_picks(&self.kept).map_err(|e| format!("{what}, posed at {fraction}, kept panel: {e}"))?;
                checked_between = true;
            }
        }
        if !checked_between {
            self.pose_checked(what, between, false)?;
            let kept_sem = self.kept.semantics();
            self.hits_agree(&kept_sem).map_err(|e| format!("{what}, posed at {between}: {e}"))?;
            owned_picks(&self.kept).map_err(|e| format!("{what}, posed at {between}, kept panel: {e}"))?;
        }
        same(&format!("{what}: tooltips posed at {between}"), &self.kept.tooltip(), &self.full.tooltip())?;
        same(&format!("{what}: layouts"), &self.kept.layout().map(self.kit.layout), &self.full.layout().map(self.kit.layout))?;
        same(&format!("{what}: state"), self.kept.state(), self.full.state())?;
        same(&format!("{what}: what is drawn"), &self.kept.drawn(), &self.full.drawn())?;
        same(&format!("{what}: bodies"), self.kept.body(), self.full.body())?;
        self.rebuild();
        self.pose_checked(what, between, true)?;
        Ok(())
    }

    fn hits_agree(&self, kept_sem: &[scene_marks::Node]) -> Result<(), String> {
        let targets = [&self.kept, &self.full].into_iter().flat_map(|panel| panel.layout().map(self.kit.targets).unwrap_or_default());
        let rects = kept_sem.iter().map(|n| n.bounds).chain(targets);
        let mut points: Vec<Point> = rects.flat_map(probes).collect();
        points.sort_by(|a, b| (a.x.to_bits(), a.y.to_bits()).cmp(&(b.x.to_bits(), b.y.to_bits())));
        points.dedup();
        let picked = |panel: &Panel<F>, p: Point| panel.scene().pick(p).map(|h| (h.key, panel.picture().target(h.key), h.rect, h.local));
        for &p in &points {
            let hit = picked(&self.kept, p);
            same(&format!("the hit at {p:?}"), &hit, &picked(&self.full, p))?;
            if let Some((_, Some(_), rect, _)) = hit
                && !rect.inset(-1.0).contains(p)
            {
                return Err(format!("the target at {p:?} reports its posed extent as {rect:?}, which does not hold the point"));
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
        let (mut acts, mut inputs) = (0u32, 0u32);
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
                inputs |= 1 << ((seed + k) % SEQS.len());
                for p in self.sequence(seed + k) {
                    self.poke_both(&p).map_err(|e| format!("step {k}, input before its rebuild: {e}"))?;
                }
            }
            let quiet = step.pokes.is_empty() && !injected && step.model.is_some() && previous.is_some_and(|(m, r, s)| m == step.model.as_ref() && r == step.revision && s == step.size);
            let before = self.kept.layout().map(self.kit.layout);
            let foot_before = self.kept.foot().clone();
            let (rebuilt, stats) = self.rebuild();
            let layouts = (before, self.kept.layout().map(self.kit.layout));
            let feet = (foot_before, self.kept.foot().clone());
            if quiet && rebuilt && (stats.groups_kept != stats.groups || stats.records_built != 0) {
                return Err(format!("step {k}: an unchanged step kept {} of {} groups and built {} records", stats.groups_kept, stats.groups, stats.records_built));
            }
            self.compare(&format!("step {k}"))?;
            previous = Some((shown, step.revision, step.size));
            reports.push(Report { stats, input: std::mem::take(&mut self.input), cleared, layouts, feet });
            cleared &= step.model.is_none();
            if scheduled {
                let act = ACTS[(seed + k) % ACTS.len()];
                acts |= 1 << ((seed + k) % ACTS.len());
                if act == Act::Input {
                    inputs |= 1 << (k % SEQS.len());
                }
                if self.act(act, k, shown, another(steps, k, shown), k + 1 < steps.len())? {
                    shown = None;
                    previous = None;
                    cleared = true;
                }
            }
        }
        if scheduled {
            let after = steps.len().next_multiple_of(SEQS.len());
            for (i, &act) in ACTS.iter().enumerate().filter(|&(i, &a)| acts & (1 << i) == 0 && a != Act::Input) {
                let _ = self.act(act, after + i, shown, another(steps, steps.len(), shown), false)?;
            }
            for kind in (0..SEQS.len()).filter(|&kind| inputs & (1 << kind) == 0) {
                let _ = self.act(Act::Input, after + kind, shown, another(steps, steps.len(), shown), false)?;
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
    refusals_once(kit.refused)?;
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
    use crate::family::{Family, Input, Intent};
    use crate::frame::{FrameContent, FrameImpl, FrameLayout};
    use crate::out::Out;
    use crate::panel::Panel;
    use crate::tooltip::Tooltip;

    fn bare_frame() {
        fn layout(_: &FrameContent, width: f32, height: f32, _: bool, _: &Ctx<'_>) -> FrameLayout {
            let body = Rect::new(0.0, 0.0, width, height);
            FrameLayout { width, height, stage: 0, body, grip: None, icon: None, back: None, title: None, measure: None, summary: None, controls: Vec::new(), folded: Vec::new() }
        }
        crate::frame::register(FrameImpl { layout, marks: |_, _, _, _, _, _, _| {}, ring: |_, _, _, _, _| {}, tag: |_, _, _, _, _| {}, foot_word: |_, _, _, _, _| {}, rail: |_, _, _, _| {} });
    }

    struct Echo;

    impl Family for Echo {
        type Model = ();
        type State = Vec<String>;
        type Layout = ();
        type Target = u8;
        type Hover = ();

        fn layout(_: &(), _: Option<&()>, _: &Vec<String>, _: Rect, _: &Ctx<'_>) {}

        fn marks(_: &(), _: &(), _: &Vec<String>, _: &Ctx<'_>, _: &mut Out<u8>) {}

        fn reduce(_: &(), _: &(), state: &Vec<String>, input: &Input<u8>, _: &Ctx<'_>) -> (Vec<String>, Vec<Intent>) {
            let mut s = state.clone();
            s.push(match input {
                Input::Press { at, .. } => format!("press {} {}", at.x, at.y),
                Input::Release { at, .. } => format!("release {} {}", at.x, at.y),
                Input::Wheel { at, delta, .. } => format!("wheel {} {} by {}", at.x, at.y, delta.y),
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
        bare_frame();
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

    thread_local! {
        static LAID: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static DRIFT: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
        static WRAP: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
        static TYPE: std::cell::Cell<(f32, f32, f32)> = const { std::cell::Cell::new((0.0, 0.0, 0.0)) };
        static BODY: std::cell::Cell<Rect> = const { std::cell::Cell::new(Rect::new(0.0, 0.0, 0.0, 0.0)) };
        static SPACE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
        static SCROLLS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    struct Sized;

    impl Family for Sized {
        type Model = ();
        type State = u32;
        type Layout = f32;
        type Target = u8;
        type Hover = ();

        fn layout(_: &(), _: Option<&()>, _: &u32, body: Rect, cx: &Ctx<'_>) -> f32 {
            LAID.with(|laid| laid.set(laid.get() + 1));
            BODY.with(|laid| laid.set(body));
            TYPE.with(|ty| ty.set((cx.ty(scene_style::TypeRole::Body).size, cx.ty(scene_style::TypeRole::FigureLarge).size, cx.ty(scene_style::TypeRole::FigureHero).size)));
            SPACE.with(|space| space.set(cx.styles.bars.row_height));
            cx.tokens.scale.factor()
        }

        fn marks(_: &(), _: &f32, _: &u32, _: &Ctx<'_>, _: &mut Out<u8>) {}

        fn natural(_: &(), scale: &f32, rows: &u32) -> Option<crate::natural::Natural> {
            let drift = DRIFT.with(std::cell::Cell::get) * (scale - 1.0);
            let wrapped = WRAP.with(std::cell::Cell::get).filter(|(above, _)| *scale > *above).map_or(0.0, |(_, line)| line);
            (*rows > 0).then(|| crate::natural::Natural::size(300.0 * scale - drift, (20.0 * *rows as f32 + wrapped) * scale).scrolling(SCROLLS.with(std::cell::Cell::get)))
        }

        fn rows_in(_: &(), _: &f32, room: Rect) -> Option<u32> {
            Some(room.width() as u32)
        }

        fn reduce(_: &(), _: &f32, state: &u32, _: &Input<u8>, _: &Ctx<'_>) -> (u32, Vec<Intent>) {
            (*state, Vec::new())
        }

        fn pointed(_: &(), _: &u32, _: &f32) -> Option<u8> {
            None
        }

        fn tooltip(_: &(), _: &f32, _: &u8, _: Option<Rect>) -> Option<Tooltip> {
            None
        }

        fn drawn(_: &(), _: &f32) -> Vec<crate::fact::Drawn> {
            Vec::new()
        }
    }

    #[test]
    fn a_frame_far_wider_than_its_content_lays_its_header_body_and_foot_in_a_centred_column_and_a_filling_body_keeps_the_width() {
        bare_frame();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 90_005);
        let column = styles.frame.column_max_width;
        let body_of = |width: f32, rows: u32| {
            let mut panel: Panel<Sized> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (width, 400.0));
            panel.set_body(Body::Picture);
            panel.set_state(rows);
            panel.set_model(crate::model::Valid::new(()).unwrap(), None);
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            panel.body_rect().expect("a laid body")
        };
        let wide = body_of(4876.0, 5);
        assert!((wide.width() - column).abs() < 1.0 && (wide.centre().x - 2438.0).abs() < 1.0, "content with a width of its own sits in a centred column of {column}: {wide:?}");
        let tile = body_of(1600.0, 5);
        assert!(tile.width() > 1500.0, "a frame no wider than the column keeps its width: {tile:?}");
        let mut fills: Panel<Echo> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (4876.0, 400.0));
        fills.set_body(Body::Picture);
        fills.set_model(crate::model::Valid::new(()).unwrap(), None);
        fills.rebuild(&cx, scene_marks::Fades::NONE);
        fills.rebuild(&cx, scene_marks::Fades::NONE);
        assert!(fills.body_rect().is_some_and(|b| b.width() > 4800.0), "a body that fills its frame keeps the whole width");
        use crate::natural::{Plate, Room};
        let room = Room { details: None, ..Room::of((1600.0, 860.0), 12.0, &styles) };
        let mut expanded: Panel<Sized> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (1600.0, 860.0));
        expanded.set_body(Body::Picture);
        expanded.set_state(5);
        expanded.set_model(crate::model::Valid::new(()).unwrap(), None);
        expanded.rebuild(&cx, scene_marks::Fades::NONE);
        expanded.rebuild(&cx, scene_marks::Fades::NONE);
        let Some(plate @ Plate::Column(width)) = expanded.plate(room) else { panic!("an expanded body with a width of its own and nothing beside it lies in a column: {:?}", expanded.plate(room)) };
        expanded.set_plate(Some(plate));
        expanded.rebuild(&cx, scene_marks::Fades::NONE);
        expanded.rebuild(&cx, scene_marks::Fades::NONE);
        let body = expanded.body_rect().expect("a laid body");
        assert!((body.centre().x - 800.0).abs() < 1.0 && body.width() <= width, "by default the column sits centred across the plate under its header: {body:?}");
        let left = Tokens::resolve(&Theme::built_in(Mode::Dark).clone().with_centred(false), Scale::ONE);
        let left_cx = Ctx::new(&left, &styles, &text, 90_006);
        let mut aligned: Panel<Sized> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (1600.0, 860.0));
        aligned.set_body(Body::Picture);
        aligned.set_state(5);
        aligned.set_model(crate::model::Valid::new(()).unwrap(), None);
        aligned.set_plate(Some(plate));
        for _ in 0..3 {
            aligned.rebuild(&left_cx, scene_marks::Fades::NONE);
        }
        let at_left = aligned.body_rect().expect("a laid body");
        assert!((at_left.x0 - tile.x0).abs() < 1.0 && at_left.width() <= width, "set to Top Left, the column starts at the plate's left edge instead: {at_left:?} {tile:?}");
        assert_eq!(expanded.plate(room), Some(plate), "laid in its column it measures the same plate again, so it never flips");
        assert_eq!(expanded.rows_in(), Some(1600), "a program that cuts its rows to the room is offered the plate's room, not its column's, so a matrix can still grow");
        expanded.set_state(0);
        expanded.rebuild(&cx, scene_marks::Fades::NONE);
        expanded.rebuild(&cx, scene_marks::Fades::NONE);
        assert_eq!(expanded.plate(room), Some(Plate::Whole), "a body that says nothing fills the plate");
    }

    #[test]
    fn expanded_short_content_keeps_to_the_top_of_its_plate_and_a_grow_lowered_for_overflow_holds() {
        use crate::natural::Plate;
        bare_frame();
        let (tokens, styles) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), FamilyStyles::at(Scale::ONE));
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 90_007);
        let expanded = |rows: u32| {
            let mut panel: Panel<Sized> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (1600.0, 860.0));
            panel.set_body(Body::Picture);
            panel.set_state(rows);
            panel.set_model(crate::model::Valid::new(()).unwrap(), None);
            panel.set_plate(Some(Plate::Whole));
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            panel
        };
        let whole = expanded(2).body_rect().expect("a laid frame");
        let laid = BODY.with(std::cell::Cell::get);
        assert!((laid.y0 - whole.y0).abs() < 1.0 && (laid.height() - whole.height()).abs() < 1.0, "two rows keep to the top of the plate under its header, laid in a body as tall as the plate's, never lifted into its middle: {laid:?} in {whole:?}");
        let rows = (whole.height() / 20.0).floor() as u32 + 1;
        WRAP.with(|wrap| wrap.set(Some((1.2, -25.0))));
        let mut flipping = expanded(rows);
        let held = *flipping.layout().expect("laid");
        flipping.rebuild(&cx, scene_marks::Fades::NONE);
        WRAP.with(|wrap| wrap.set(None));
        assert_eq!(held, 1.0, "rows that overflow at their own size but fit once grown and rewrapped settle at their own size instead of flipping without end");
        assert_eq!(*flipping.layout().expect("laid"), held, "and stay there");
    }

    #[test]
    fn an_expanded_list_that_lengthens_during_playback_lowers_its_growth_to_what_its_new_rows_need() {
        use crate::natural::Plate;
        bare_frame();
        let (tokens, styles) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), FamilyStyles::at(Scale::ONE));
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 90_017);
        SCROLLS.with(|scrolls| scrolls.set(true));
        let mut panel: Panel<Sized> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (1600.0, 860.0));
        panel.set_body(Body::Picture);
        panel.set_state(2);
        panel.set_model(crate::model::Valid::new(()).unwrap(), None);
        panel.set_plate(Some(Plate::Whole));
        for _ in 0..3 {
            panel.rebuild(&cx, scene_marks::Fades::NONE);
        }
        let short = panel.grown();
        panel.set_state(30);
        for _ in 0..3 {
            panel.rebuild(&cx, scene_marks::Fades::NONE);
        }
        SCROLLS.with(|scrolls| scrolls.set(false));
        assert!(short > styles.frame.grow_list_ratio && panel.grown() < short, "a list that grew while short gives up that growth once its rows lengthen, as it would expanded fresh at the later hour: {short} then {}", panel.grown());
    }

    #[test]
    fn expanded_short_content_grows_its_rows_and_marks_past_the_cap_its_text_stops_at() {
        use crate::natural::Plate;
        bare_frame();
        let (tokens, styles) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), FamilyStyles::at(Scale::ONE));
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 90_013);
        let mut panel: Panel<Sized> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (1600.0, 860.0));
        panel.set_body(Body::Picture);
        panel.set_state(2);
        panel.set_model(crate::model::Valid::new(()).unwrap(), None);
        panel.set_plate(Some(Plate::Whole));
        panel.rebuild(&cx, scene_marks::Fades::NONE);
        panel.rebuild(&cx, scene_marks::Fades::NONE);
        let (most, ty) = (styles.frame.grow_most_ratio, styles.frame.grow_type_ratio);
        assert!(most > ty, "the case needs the space cap past the type cap");
        let body = cx.ty(scene_style::TypeRole::Body).size;
        let drawn = TYPE.with(std::cell::Cell::get).0;
        assert!((drawn - body * ty).abs() < 0.5, "text grows to its own cap and no further: {drawn} of {body} at {ty}");
        let space = SPACE.with(std::cell::Cell::get);
        assert!(space > styles.bars.row_height * ty + 0.5, "while the rows, gaps and marks grow on toward the plate: {space} of {}", styles.bars.row_height);
    }

    struct Charted;

    impl Family for Charted {
        type Model = ();
        type State = ();
        type Layout = Rect;
        type Target = u8;
        type Hover = ();

        fn layout(_: &(), _: Option<&()>, _: &(), body: Rect, _: &Ctx<'_>) -> Rect {
            body
        }

        fn marks(_: &(), _: &Rect, _: &(), _: &Ctx<'_>, _: &mut Out<u8>) {}

        fn natural(_: &(), _: &Rect, _: &()) -> Option<crate::natural::Natural> {
            Some(crate::natural::Natural::chart(0.5))
        }

        fn reduce(_: &(), _: &Rect, _: &(), _: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
            ((), Vec::new())
        }

        fn pointed(_: &(), _: &(), _: &Rect) -> Option<u8> {
            None
        }

        fn tooltip(_: &(), _: &Rect, _: &u8, _: Option<Rect>) -> Option<Tooltip> {
            None
        }

        fn drawn(_: &(), _: &Rect) -> Vec<crate::fact::Drawn> {
            Vec::new()
        }
    }

    #[test]
    fn a_stacked_views_chart_fills_the_share_the_player_gave_it_and_the_top_view_keeps_above_the_band_it_reserves() {
        bare_frame();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 90_005);
        let laid = |pane: bool, below: f32| {
            let mut panel: Panel<Charted> = Panel::new(FrameContent { pane, ..FrameContent::default() }, Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (1600.0, 2400.0));
            panel.set_body(Body::Picture);
            panel.set_below(below);
            panel.set_model(crate::model::Valid::new(()).unwrap(), None);
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            *panel.layout().expect("a laid body")
        };
        let (tile, pane) = (laid(false, 0.0), laid(true, 0.0));
        assert!(tile.height() > 2000.0 && (pane.height() - tile.height()).abs() < 1.0, "a stacked view's chart fills the height the player gave it, as a tile does: {pane:?} beside {tile:?}");
        let top = laid(false, 1200.0);
        assert!(top.y1 <= 2400.0 - 1200.0 + 0.5 && top.height() > 900.0, "the top view of a stack lays its body above the band it keeps for the views under it: {top:?}");
    }

    struct Keyed;

    impl Family for Keyed {
        type Model = ();
        type State = ();
        type Layout = ();
        type Target = u8;
        type Hover = ();

        fn layout(_: &(), _: Option<&()>, _: &(), _: Rect, _: &Ctx<'_>) {}

        fn marks(_: &(), _: &(), _: &(), _: &Ctx<'_>, _: &mut Out<u8>) {}

        fn reduce(_: &(), _: &(), _: &(), _: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
            ((), Vec::new())
        }

        fn pointed(_: &(), _: &(), _: &()) -> Option<u8> {
            None
        }

        fn tooltip(_: &(), _: &(), target: &u8, at: Option<Rect>) -> Option<Tooltip> {
            Some(Tooltip::new(format!("+{target} More: Bombers, Fighters"), None, Vec::new(), at.unwrap_or_default()))
        }

        fn stops(_: &(), _: &()) -> Vec<(u8, Rect)> {
            vec![(2, Rect::new(10.0, 40.0, 60.0, 56.0))]
        }

        fn drawn(_: &(), _: &()) -> Vec<crate::fact::Drawn> {
            Vec::new()
        }
    }

    #[test]
    fn a_body_stop_reached_by_tab_shows_its_hover_so_folded_keys_are_named_without_a_pointer() {
        bare_frame();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let mut panel: Panel<Keyed> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (400.0, 200.0));
        panel.set_body(Body::Picture);
        panel.set_model(crate::model::Valid::new(()).unwrap(), None);
        panel.rebuild(&cx, scene_marks::Fades::NONE);
        assert!(panel.tooltip().is_none(), "nothing is pointed or reached yet");
        while panel.keyed() != Some(crate::frame::KeyStop::Body(0)) {
            assert!(panel.tab(false), "Tab reaches the body's stop after the panel and its header");
        }
        let tip = panel.tooltip().expect("the reached stop shows its hover");
        assert_eq!(tip.title, "+2 More: Bombers, Fighters");
        assert_eq!(tip.anchor, Rect::new(10.0, 40.0, 60.0, 56.0), "anchored on the stop");
    }

    #[test]
    fn a_live_zoom_is_never_evicted_and_its_panels_share_one_token_set() {
        bare_frame();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 90_001);
        let make = |zoom: f32| {
            let mut panel: Panel<Sized> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (520.0, 300.0));
            panel.set_body(Body::Picture);
            panel.set_state(0);
            panel.set_zoom(zoom);
            panel.set_model(crate::model::Valid::new(()).unwrap(), None);
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            panel
        };

        let panels: Vec<Panel<Sized>> = (0..52).map(|i| make(0.55 + 0.025 * i as f32)).collect();
        let first_zoom = panels[0].zoom();
        let first_ptr = panels[0].zoomed_ptr().expect("zoomed panel holds a shared entry");

        let sibling = make(first_zoom);
        assert_eq!(sibling.zoomed_ptr(), Some(first_ptr), "the oldest live panel's zoom stays in the cache past 48 other zooms, and a sibling shares its token set");
    }

    #[test]
    fn measuring_reuses_the_panels_zoomed_arc_without_touching_the_cache() {
        bare_frame();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 90_002);
        let mut panel: Panel<Sized> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (520.0, 300.0));
        panel.set_body(Body::Picture);
        panel.set_state(5);
        panel.set_zoom(1.35);
        panel.set_model(crate::model::Valid::new(()).unwrap(), None);
        panel.rebuild(&cx, scene_marks::Fades::NONE);

        let measure = panel.measuring();
        let before = LAID.with(std::cell::Cell::get);
        crate::panel::with_zoom_cache_locked(|| measure.measure(&(), &cx));
        assert_eq!(LAID.with(std::cell::Cell::get) - before, 1, "settled Measure::measure lays out once using its held Arc<Zoomed> without locking ZOOM_CACHE");
    }

    #[test]
    fn concurrent_resolves_of_the_same_factor_converge_on_one_shared_entry() {
        bare_frame();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.5 };
        let barrier = std::sync::Barrier::new(4);
        let panels: Vec<Panel<Sized>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        let cx = Ctx::new(&tokens, &styles, &text, 90_003);
                        let mut panel: Panel<Sized> = Panel::new(FrameContent::default(), Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false }, (520.0, 300.0));
                        panel.set_body(Body::Picture);
                        panel.set_state(0);
                        panel.set_zoom(1.42);
                        panel.set_model(crate::model::Valid::new(()).unwrap(), None);
                        barrier.wait();
                        panel.rebuild(&cx, scene_marks::Fades::NONE);
                        panel
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let ptrs: Vec<usize> = panels.iter().map(|panel| panel.zoomed_ptr().expect("shared zoomed entry")).collect();
        assert!(ptrs.iter().all(|&p| p == ptrs[0]), "threads racing on the same factor take the entry already inserted: {ptrs:?}");
    }
}
