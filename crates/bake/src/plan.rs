use dataset::Instance;
use timeline::Span;

use crate::Opened;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pass {
    Coarse,
    Fine,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub instances: Vec<Instance>,
    pub from: Option<i32>,
    pub through: Option<i32>,
    pub workers: usize,
    pub coarse: bool,
    pub fine: bool,
    pub registered: Vec<dataset::Registration>,
}

pub fn chains() -> Vec<dataset::Registration> {
    dataset::datasets().map(dataset::Registration::Chain).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub instance: usize,
    pub chunk: Span,
    pub pass: Pass,
    pub label: String,
}

pub fn outward(count: usize, start: usize) -> Vec<usize> {
    let mut out = Vec::with_capacity(count);
    let start = start.min(count.saturating_sub(1));
    for step in 0..count {
        let ahead = start + step;
        if ahead < count {
            out.push(ahead);
        }
        if step > 0 && let Some(behind) = start.checked_sub(step) {
            out.push(behind);
        }
        if out.len() >= count {
            break;
        }
    }
    out
}

pub fn units(opened: &Opened, plan: &Plan) -> Vec<Unit> {
    units_of(opened.span, plan)
}

pub fn units_of(span: Span, plan: &Plan) -> Vec<Unit> {
    let chunks: Vec<Span> = dataset::chunks(span).into_iter().filter(|c| plan.through.is_none_or(|t| c.first() <= t)).collect();
    let start = plan.from.and_then(|hour| dataset::chunk_of(&chunks, hour)).unwrap_or(0);
    let order = outward(chunks.len(), start);
    let mut out = Vec::new();
    let pass = if plan.fine { Pass::Fine } else { Pass::Coarse };
    if plan.coarse || plan.fine {
        for &chunk in &order {
            for (instance, held) in plan.instances.iter().enumerate() {
                out.push(Unit { instance, chunk: chunks[chunk], pass, label: held.to_string() });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::outward;

    #[test]
    fn outward_starts_at_the_asked_chunk_and_alternates_ahead_then_behind() {
        assert_eq!(outward(5, 2), [2, 3, 1, 4, 0]);
        assert_eq!(outward(4, 0), [0, 1, 2, 3]);
        assert_eq!(outward(4, 3), [3, 2, 1, 0]);
        assert_eq!(outward(1, 9), [0]);
        assert!(outward(0, 0).is_empty());
    }
}
