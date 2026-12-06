use dataset::Instance;
use dataset::level::{LEVELS, bucket_of, bucket_start};
use timeline::Span;
use views::Scope;

use crate::core::{Delivery, Progress, Request};

pub trait Read {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery;

    fn progress(&mut self, instance: &Instance) -> Progress;
}

pub fn shift_for(hours: i64, px: u32) -> u32 {
    if px == 0 {
        return 0;
    }
    let per = hours.max(1) as f64 / f64::from(px);
    let ideal = (0..31).find(|&s| (1u64 << s) as f64 >= per).unwrap_or(31);
    if LEVELS.contains(&(ideal + 1)) { ideal + 1 } else { ideal }
}

pub fn window_at(branch: Span, scope: &Scope, hour: i32) -> (i32, u32) {
    let hour = hour.clamp(branch.first(), branch.last());
    if let Some((a, z)) = scope.zoom {
        let (a, z) = (a.clamp(branch.first(), hour), z.clamp(branch.first(), hour));
        let shift = shift_for(i64::from(z) - i64::from(a.min(z)) + 1, scope.px);
        return (i32::try_from(bucket_start(bucket_of(a.min(z), shift), shift)).unwrap_or(a).max(branch.first()), shift);
    }
    let first = scope.trailing.map_or(branch.first(), |hours| i32::try_from(i64::from(hour) - i64::from(hours) + 1).unwrap_or(i32::MIN).max(branch.first()));
    let shift = shift_for(i64::from(hour) - i64::from(first) + 1, scope.px);
    let first = if scope.trailing.is_some() { i32::try_from(bucket_start(bucket_of(first, shift), shift)).unwrap_or(first).max(branch.first()) } else { first };
    (first, shift)
}

fn last_at(scope: &Scope, hour: i32) -> i32 {
    scope.zoom.map_or(hour, |(_, z)| hour.min(z))
}

pub(crate) fn reach(branch: Span, scope: &Scope, hour: i32) -> (i32, i32) {
    let last = last_at(scope, hour).clamp(branch.first(), branch.last());
    (window_at(branch, scope, last).0, last)
}
