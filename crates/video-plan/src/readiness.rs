use std::sync::Arc;

use crate::frame_plan::{Absence, PlacementKey};

#[derive(Clone, Debug, PartialEq)]
pub enum Readiness<P> {
    Ready(P),
    Waiting(Vec<Waiting>),
    Failed(Vec<Failed>),
    Cancelled,
}

impl<P> Readiness<P> {
    pub fn is_ready(&self) -> bool {
        matches!(self, Readiness::Ready(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub placement: PlacementKey,
    pub on: Wait,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    Answer { hour: i32 },
    Side { hour: i32 },
    NextPose { hour: i32 },
    Picture { hour: i32 },
    Draw { name: Arc<str>, hour: i32 },
    Art(Arc<str>),
    Layer { name: Arc<str>, hour: i32 },
    Overlay { hour: i32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub placement: Option<PlacementKey>,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missing {
    pub placement: PlacementKey,
    pub hour: i32,
    pub absence: Absence,
}
