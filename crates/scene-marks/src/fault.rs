use std::fmt;
use std::ops::Deref;

use crate::Key;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum FaultKind {
    DuplicateMark,
    DuplicateGroup,
    DuplicateNode,
    SlotLimit,
    UndeclaredSlot,
    ClipLimit,
    OutsideSelection,
    JoinOffSlot,
    MovingBaseline,
    CrossedBand,
    ParentCycle,
}

impl FaultKind {
    pub fn name(self) -> &'static str {
        match self {
            FaultKind::DuplicateMark => "duplicate mark key",
            FaultKind::DuplicateGroup => "duplicate group key",
            FaultKind::DuplicateNode => "duplicate node key",
            FaultKind::SlotLimit => "slot beyond the widget limit",
            FaultKind::UndeclaredSlot => "a slot selected by a key this build did not declare",
            FaultKind::ClipLimit => "clip beyond the widget limit",
            FaultKind::OutsideSelection => "a group body used a handle from outside it",
            FaultKind::JoinOffSlot => "a join member off its join's slot",
            FaultKind::MovingBaseline => "an area tween whose baseline moves",
            FaultKind::CrossedBand => "a band whose two edges cross between its ends",
            FaultKind::ParentCycle => "a parent cycle, cut at the named node, which keeps everything but its parent",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Fault {
    pub kind: FaultKind,
    pub key: Key,
    pub dropped: Option<Key>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Faults(pub(crate) Vec<Fault>);

impl Deref for Faults {
    type Target = [Fault];

    fn deref(&self) -> &[Fault] {
        &self.0
    }
}

impl fmt::Display for Faults {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.len())?;
        for (i, fault) in self.0.iter().enumerate() {
            write!(f, "{} {} {:?}", if i == 0 { ":" } else { "," }, fault.kind.name(), fault.key)?;
            if let Some(d) = fault.dropped {
                write!(f, " dropping {d:?}")?;
            }
        }
        Ok(())
    }
}
