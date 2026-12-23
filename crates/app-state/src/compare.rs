use std::collections::BTreeMap;

use playback_clock::Extent;
use serde::{Deserialize, Serialize};

use crate::layout::TimeMode;
use crate::session::{Branch, Role};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Alignment {
    #[default]
    Calendar,
    Anchors(BTreeMap<Role, u32>),
}

impl Alignment {
    pub(crate) fn is_calendar(&self) -> bool {
        *self == Alignment::Calendar
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Hour(i32),
    Gap(Extent),
    Outside,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Track {
    offset: Option<i32>,
    extent: Extent,
    gaps: Vec<Extent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compare {
    reference: Role,
    tracks: BTreeMap<Role, Track>,
}

fn origin(alignment: &Alignment, role: Role, branch: &Branch) -> Option<i64> {
    match alignment {
        Alignment::Calendar => Some(0),
        Alignment::Anchors(anchors) => {
            let at = i64::from(branch.extent.first) + i64::from(*anchors.get(&role)?);
            (at <= i64::from(branch.extent.last)).then_some(at)
        }
    }
}

impl Compare {
    pub fn new<'a>(alignment: &Alignment, reference: (Role, &'a Branch), compared: impl IntoIterator<Item = (Role, &'a Branch)>) -> Compare {
        let (shown, branch) = reference;
        let base = match alignment {
            Alignment::Calendar => 0,
            Alignment::Anchors(_) => origin(alignment, shown, branch).unwrap_or(i64::from(branch.extent.first)),
        };
        let track = |offset: Option<i32>, branch: &Branch| Track { offset, extent: branch.extent, gaps: branch.gaps.clone() };
        let mut tracks = BTreeMap::from([(shown, track(Some(0), branch))]);
        for (role, branch) in compared {
            if role == shown {
                continue;
            }
            let offset = origin(alignment, role, branch).and_then(|at| i32::try_from(at - base).ok());
            tracks.insert(role, track(offset, branch));
        }
        Compare { reference: shown, tracks }
    }

    pub fn reference(&self) -> Role {
        self.reference
    }

    pub fn roles(&self) -> impl Iterator<Item = Role> + '_ {
        self.tracks.keys().copied()
    }

    pub fn offset(&self, role: Role) -> Option<i32> {
        self.tracks.get(&role).and_then(|track| track.offset)
    }

    pub fn extent(&self, role: Role) -> Option<Extent> {
        self.tracks.get(&role).map(|track| track.extent)
    }

    pub fn hour(&self, role: Role, position: f64) -> Option<i32> {
        let offset = self.offset(role)?;
        if !position.is_finite() {
            return None;
        }
        i32::try_from(position.floor() as i64 + i64::from(offset)).ok()
    }

    pub fn place(&self, role: Role, position: f64) -> Place {
        let (Some(track), Some(hour)) = (self.tracks.get(&role), self.hour(role, position)) else { return Place::Outside };
        if hour < track.extent.first || hour > track.extent.last {
            return Place::Outside;
        }
        match track.gaps.iter().find(|gap| gap.first <= hour && hour <= gap.last) {
            Some(gap) => Place::Gap(*gap),
            None => Place::Hour(hour),
        }
    }

    pub fn axis(&self) -> Extent {
        let reference = &self.tracks[&self.reference];
        self.tracks.values().filter_map(|track| Some((track, track.offset?))).fold(reference.extent, |axis, (track, offset)| Extent {
            first: axis.first.min(track.extent.first.saturating_sub(offset)),
            last: axis.last.max(track.extent.last.saturating_sub(offset)),
        })
    }

    pub fn carry(&self, from: Role, to: Role, time: TimeMode) -> Option<TimeMode> {
        if matches!(time, TimeMode::Follow | TimeMode::Campaign) {
            return Some(time);
        }
        let (from_offset, to_offset, extent) = (self.offset(from)?, self.offset(to)?, self.extent(to)?);
        let shift = |hour: i32| i32::try_from(i64::from(hour) - i64::from(from_offset) + i64::from(to_offset)).ok();
        match time {
            TimeMode::Pin(hour) => shift(hour).filter(|hour| (extent.first..=extent.last).contains(hour)).map(TimeMode::Pin),
            TimeMode::Range { from, to } => {
                let (from, to) = (shift(from)?.max(extent.first), shift(to)?.min(extent.last));
                (from <= to).then_some(TimeMode::Range { from, to })
            }
            TimeMode::Follow | TimeMode::Campaign => Some(time),
        }
    }
}
