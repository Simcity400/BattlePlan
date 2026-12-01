use std::sync::atomic::{AtomicU64, Ordering};

static MEASURES: AtomicU64 = AtomicU64::new(1);

pub fn measuring() -> u64 {
    MEASURES.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accepted {
    last: Option<(u64, u64)>,
}

impl Accepted {
    pub fn newer(&mut self, generation: u64, measured: u64) -> bool {
        if self.last.is_some_and(|(seen, last)| seen == generation && measured < last) {
            return false;
        }
        self.last = Some((generation, measured));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_poll_cannot_replace_final_bake_progress() {
        let mut accepted = Accepted::default();
        let poll = measuring();
        let terminal = measuring();
        assert!(accepted.newer(7, terminal), "the terminal measurement is accepted");
        assert!(!accepted.newer(7, poll), "a poll measured before it is dropped");
        let later = measuring();
        assert!(accepted.newer(7, later), "a poll measured after it is accepted");
        assert!(accepted.newer(8, poll), "new content starts its own order");
    }
}
