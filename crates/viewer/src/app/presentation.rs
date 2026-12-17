use std::sync::OnceLock;
use std::time::Instant;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ShownStamp {
    ns: u128,
    branch: replay_data::BranchId,
    hour: replay_data::Hour,
}

impl std::fmt::Display for ShownStamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "shown_ns={} shown_branch={} shown_hour={}",
            self.ns, self.branch, self.hour
        )
    }
}

pub(super) fn shown_stamp(
    enabled: bool,
    shown: impl FnOnce() -> (replay_data::BranchId, replay_data::Hour),
) -> Option<ShownStamp> {
    shown_stamp_with(enabled, shown, || {
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        ORIGIN.get_or_init(Instant::now).elapsed().as_nanos()
    })
}

fn shown_stamp_with(
    enabled: bool,
    shown: impl FnOnce() -> (replay_data::BranchId, replay_data::Hour),
    clock: impl FnOnce() -> u128,
) -> Option<ShownStamp> {
    enabled.then(|| {
        let ns = clock();
        let (branch, hour) = shown();
        ShownStamp { ns, branch, hour }
    })
}
