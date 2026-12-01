use dataset::Instance;
use timeline::Span;

use crate::Opened;

#[derive(Clone, Debug)]
pub struct Plan {
    pub instances: Vec<Instance>,
    pub from: Option<i32>,
    pub through: Option<i32>,
    pub workers: usize,
    pub registered: Vec<dataset::Registration>,
}

pub fn chains() -> Vec<dataset::Registration> {
    dataset::datasets().map(dataset::Registration::Chain).collect()
}

pub fn instances_of(descriptor: &'static dataset::Descriptor) -> Vec<Instance> {
    let mut sets: Vec<Vec<(&'static str, &'static str)>> = vec![Vec::new()];
    for spec in descriptor.params {
        let choices = if spec.choices.is_empty() { std::slice::from_ref(&spec.default) } else { spec.choices };
        let mut next = Vec::with_capacity(sets.len() * choices.len());
        for chosen in &sets {
            for &choice in choices {
                let mut pair = chosen.clone();
                pair.push((spec.name, choice));
                next.push(pair);
            }
        }
        sets = next;
    }
    sets.into_iter().map(|pairs| descriptor.instance(descriptor.params(pairs).expect("declared parameter choices are valid"))).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub instance: usize,
    pub chunk: Span,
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

pub fn requested(span: Span, through: Option<i32>) -> Option<Span> {
    let chunks: Vec<Span> = dataset::chunks(span).into_iter().filter(|c| through.is_none_or(|t| c.first() <= t)).collect();
    Span::new(chunks.first()?.first(), chunks.last()?.last())
}

pub fn units_of(span: Span, plan: &Plan) -> Vec<Unit> {
    let chunks = requested(span, plan.through).map_or_else(Vec::new, dataset::chunks);
    let start = plan.from.and_then(|hour| dataset::chunk_of(&chunks, hour)).unwrap_or(0);
    let order = outward(chunks.len(), start);
    let mut out = Vec::new();
    for &chunk in &order {
        for (instance, held) in plan.instances.iter().enumerate().filter(|(at, held)| !plan.instances[..*at].contains(held)) {
            out.push(Unit { instance, chunk: chunks[chunk], label: held.to_string() });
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
