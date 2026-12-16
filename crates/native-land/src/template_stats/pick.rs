use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub variant: u64,
    pub creator: u32,
    pub depth: i32,
    pub upgrade_rank: i32,
    pub plane: bool,
    pub valid: bool,
}

impl Candidate {
    fn id(&self) -> u32 {
        (self.variant >> 32) as u32
    }
}

struct Order<'a, F> {
    owner: u32,
    canonical: &'a F,
}

impl<F: Fn(u32) -> u32> Order<'_, F> {
    fn slot(&self, tag: u32) -> u32 {
        if tag == 0 { 0 } else { (self.canonical)(tag) }
    }

    fn same(&self, left: u32, right: u32) -> bool {
        left == right || (left != 0 && right != 0 && self.slot(left) == self.slot(right))
    }

    fn precedes(&self, left: &Candidate, right: &Candidate) -> bool {
        if left.depth != right.depth {
            return left.depth > right.depth;
        }
        if left.upgrade_rank != right.upgrade_rank {
            return left.upgrade_rank > right.upgrade_rank;
        }
        match (self.same(left.creator, self.owner), self.same(right.creator, self.owner)) {
            (true, false) => return true,
            (false, true) => return false,
            _ => {}
        }
        if self.same(left.creator, right.creator) {
            right.id() < left.id()
        } else {
            self.slot(left.creator) < self.slot(right.creator)
        }
    }

    fn compare(&self, left: &Candidate, right: &Candidate) -> Ordering {
        if self.precedes(left, right) {
            Ordering::Less
        } else if self.precedes(right, left) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    }
}

pub fn best<'a>(owner: u32, candidates: &[&'a Candidate], canonical: &impl Fn(u32) -> u32) -> Option<&'a Candidate> {
    let order = Order { owner, canonical };
    candidates.iter().copied().min_by(|left, right| order.compare(left, right))
}

pub fn pick<'a>(owner: u32, candidates: &[&'a Candidate], excluded: &[u64], canonical: &impl Fn(u32) -> u32) -> Option<&'a Candidate> {
    let order = Order { owner, canonical };
    let mut sorted = candidates.to_vec();
    sorted.sort_by(|left, right| order.compare(left, right));
    sorted.into_iter().find(|candidate| candidate.valid && !excluded.contains(&candidate.variant))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preference {
    pub variant: u64,
    pub depth: i32,
    pub level: i32,
    pub organisation: i32,
}

impl Preference {
    pub fn level(plane: bool, version: u8, upgrades: i32, module_priorities: i32, modules: i32) -> i32 {
        if plane { i32::from(version) } else { upgrades.wrapping_add(module_priorities).wrapping_add(modules) }
    }

    fn id(&self) -> u32 {
        (self.variant >> 32) as u32
    }

    fn outranks(&self, other: &Self) -> bool {
        if self.depth != other.depth {
            return self.depth > other.depth;
        }
        if self.level != other.level {
            return self.level > other.level;
        }
        if self.organisation != other.organisation {
            return self.organisation > other.organisation;
        }
        self.id() > other.id()
    }
}

pub fn preferred<'a>(candidates: &[&'a Preference]) -> Option<&'a Preference> {
    let mut chosen: Option<&Preference> = None;
    for &candidate in candidates {
        if chosen.is_none_or(|incumbent| incumbent.outranks(candidate)) {
            chosen = Some(candidate);
        }
    }
    chosen
}
