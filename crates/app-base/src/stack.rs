use app_state::layout::{Placement, PlacementId, STACK_WEIGHT, Stacked};
use scene_marks::Rect;

pub const PREVIEWS: u32 = 1 << 12;
const PANES: u32 = 1 << 30;
const SLOTS: u32 = 16;

pub fn pane(owner: PlacementId, at: usize) -> PlacementId {
    let at = u32::try_from(at).unwrap_or(SLOTS - 1).min(SLOTS - 1);
    PlacementId(PANES.saturating_add(owner.0.saturating_mul(SLOTS)).saturating_add(at))
}

pub fn owner_of(placement: PlacementId) -> Option<(PlacementId, usize)> {
    let inside = placement.0 >= PANES && placement.0 <= u32::MAX - PREVIEWS;
    inside.then(|| (PlacementId((placement.0 - PANES) / SLOTS), ((placement.0 - PANES) % SLOTS) as usize))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub view: String,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    pub parts: Vec<Part>,
}

impl Laid {
    pub fn below(&self) -> f32 {
        match (self.parts.first(), self.parts.last()) {
            (Some(top), Some(last)) => (last.rect.y1 - top.rect.y1).max(0.0),
            _ => 0.0,
        }
    }

    pub fn dividers(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        self.parts.windows(2).enumerate().map(|(at, pair)| (at, pair[0].rect.y1))
    }

    fn heights(&self) -> Vec<f32> {
        self.parts.iter().map(|part| part.rect.height()).collect()
    }
}

pub fn lay(stack: &[Stacked], rect: Rect, least: f32) -> Option<Laid> {
    if stack.len() < 2 {
        return None;
    }
    let total: f32 = stack.iter().map(|part| f32::from(part.weight.max(1))).sum();
    let room = rect.height().max(0.0);
    let floor = floor(room, stack.len(), least);
    let spare = room - floor * stack.len() as f32;
    let mut parts = Vec::with_capacity(stack.len());
    let mut y = rect.y0;
    for (at, part) in stack.iter().enumerate() {
        let share = floor + spare * f32::from(part.weight.max(1)) / total;
        let y1 = if at + 1 == stack.len() { rect.y1 } else { (y + share).round().min(rect.y1) };
        parts.push(Part { view: part.view.clone(), rect: Rect::new(rect.x0, y, rect.x1, y1) });
        y = y1;
    }
    Some(Laid { parts })
}

fn floor(room: f32, count: usize, least: f32) -> f32 {
    least.max(0.0).min(room / count.max(1) as f32)
}

fn weights(spares: &[f32]) -> Vec<u16> {
    let total: f32 = spares.iter().sum();
    let count = spares.len().max(1) as f32;
    spares.iter().map(|spare| if total > 0.0 { (spare / total * f32::from(STACK_WEIGHT) * count).round().clamp(1.0, f32::from(u16::MAX)) as u16 } else { STACK_WEIGHT }).collect()
}

pub fn resized(laid: &Laid, divider: usize, to: f32, least: f32) -> Option<Vec<Stacked>> {
    let (above, below) = (laid.parts.get(divider)?, laid.parts.get(divider + 1)?);
    let room = match (laid.parts.first(), laid.parts.last()) {
        (Some(first), Some(last)) => last.rect.y1 - first.rect.y0,
        _ => return None,
    };
    let least = floor(room, laid.parts.len(), least);
    if room - least * laid.parts.len() as f32 <= 0.0 {
        return None;
    }
    let at = to.clamp(above.rect.y0 + least, (below.rect.y1 - least).max(above.rect.y0 + least));
    let mut bodies = laid.heights();
    let moved = at - above.rect.y1;
    bodies[divider] = (bodies[divider] + moved).max(least);
    bodies[divider + 1] = (bodies[divider + 1] - moved).max(least);
    let spares: Vec<f32> = bodies.iter().map(|body| (body - least).max(0.0)).collect();
    Some(laid.parts.iter().zip(weights(&spares)).map(|(part, weight)| Stacked { view: part.view.clone(), weight }).collect())
}

pub fn toggled(placement: &Placement, view: &str) -> Vec<Stacked> {
    let mut stack = placement.stacked();
    match stack.iter().position(|part| part.view == view) {
        Some(at) if stack.len() > 1 => {
            stack.remove(at);
        }
        Some(_) => {}
        None => {
            let weight = (stack.iter().map(|part| u32::from(part.weight)).sum::<u32>() / stack.len().max(1) as u32).clamp(1, u32::from(u16::MAX));
            stack.push(Stacked { view: view.to_owned(), weight: u16::try_from(weight).unwrap_or(STACK_WEIGHT) });
        }
    }
    stack
}

pub fn moved(placement: &Placement, from: usize, to: usize) -> Vec<Stacked> {
    let mut stack = placement.stacked();
    if from < stack.len() && to < stack.len() {
        let part = stack.remove(from);
        stack.insert(to, part);
    }
    stack
}
