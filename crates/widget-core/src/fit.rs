use scene_style::TypeRole;

use crate::ctx::Ctx;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Primary,
    Secondary,
    Tertiary,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub min: f32,
    pub desired: f32,
    pub max: f32,
    pub priority: Priority,
    pub grow: bool,
}

pub fn longest_indices(lengths: &mut [(usize, usize)], sample: usize) -> &[(usize, usize)] {
    let keep = sample.min(lengths.len());
    if keep == 0 {
        return &[];
    }
    if keep < lengths.len() {
        lengths.select_nth_unstable_by(keep - 1, |a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    }
    &lengths[..keep]
}

pub fn sample_widest<'a, I>(items: I, sample: usize, role: TypeRole, cx: &Ctx<'_>) -> f32
where
    I: IntoIterator<Item = &'a str>,
{
    let list: Vec<&'a str> = items.into_iter().collect();
    let style = cx.ty(role);
    sample_widest_with(&list, sample, |s| s.len(), |s| cx.text.width(s, &style))
}

pub fn sample_widest_with<T>(
    items: &[T],
    sample: usize,
    mut key_len: impl FnMut(&T) -> usize,
    mut measure: impl FnMut(&T) -> f32,
) -> f32 {
    let mut lengths: Vec<(usize, usize)> = items.iter().enumerate().map(|(i, item)| (i, key_len(item))).collect();
    let mut widest = 0.0f32;
    for &(i, _) in longest_indices(&mut lengths, sample) {
        widest = widest.max(measure(&items[i]));
    }
    widest
}

pub fn label_beside(room: f32, wanted: f32, keep: f32) -> f32 {
    wanted.max(0.0).ceil().min((room - keep).max(0.0)).floor()
}

pub fn allocate(available: f32, slots: &[Slot]) -> Vec<f32> {
    if slots.is_empty() {
        return Vec::new();
    }
    let avail = available.max(0.0);
    let mut maxs = Vec::with_capacity(slots.len());
    let mut targets = Vec::with_capacity(slots.len());
    let mut out = Vec::with_capacity(slots.len());
    for s in slots {
        let max = s.max.max(0.0);
        let min = s.min.max(0.0).min(max);
        let target = s.desired.max(0.0).min(max);
        maxs.push(max);
        targets.push(target);
        out.push(min.min(target));
    }

    let sum: f32 = out.iter().sum();
    if sum > avail {
        let mut excess = sum - avail;
        for tier in [Priority::Tertiary, Priority::Secondary, Priority::Primary] {
            if excess <= 0.0 {
                break;
            }
            let tier_sum: f32 = slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.priority == tier)
                .map(|(i, _)| out[i])
                .sum();
            if tier_sum <= 0.0 {
                continue;
            }
            let take = excess.min(tier_sum);
            let keep_ratio = (1.0 - take / tier_sum).max(0.0);
            for (i, s) in slots.iter().enumerate() {
                if s.priority == tier {
                    out[i] *= keep_ratio;
                }
            }
            excess -= take;
        }
        return out;
    }

    let mut spare = avail - sum;
    for tier in [Priority::Primary, Priority::Secondary, Priority::Tertiary] {
        if spare <= 0.0 {
            break;
        }
        let tier_need: f32 = slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.priority == tier)
            .map(|(i, _)| (targets[i] - out[i]).max(0.0))
            .sum();
        if tier_need <= 0.0 {
            continue;
        }
        let give = spare.min(tier_need);
        let ratio = give / tier_need;
        for (i, s) in slots.iter().enumerate() {
            if s.priority == tier {
                let need = (targets[i] - out[i]).max(0.0);
                out[i] += need * ratio;
            }
        }
        spare -= give;
    }

    for tier in [Priority::Primary, Priority::Secondary, Priority::Tertiary] {
        if spare <= 0.0 {
            break;
        }
        let cap_sum: f32 = slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.priority == tier && s.grow)
            .map(|(i, _)| (maxs[i] - out[i]).max(0.0))
            .sum();
        if cap_sum <= 0.0 {
            continue;
        }
        let give = spare.min(cap_sum);
        let ratio = give / cap_sum;
        for (i, s) in slots.iter().enumerate() {
            if s.priority == tier && s.grow {
                let cap = (maxs[i] - out[i]).max(0.0);
                out[i] += cap * ratio;
            }
        }
        spare -= give;
    }

    out
}
