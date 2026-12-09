use std::{io, sync::Arc};

use crate::{map_source::{Current, ReaderRosters, MapSource}, on_reader::OnReader};
use replay_data::{BranchId, Hour};
use replay_frame::frame::DecodedFrame;
use viewer_counter_products::map::province_tooltips::air_region::{RosterHistory, Sampler};

pub struct AirRosters(RosterHistory);

impl viewer_counters_naval::air_missions::AirPasses for AirRosters {
    fn visited(&self, branch: BranchId, pass: Hour, slot: u32) -> Result<bool, String> {
        self.0.visited(branch, pass, slot)
    }
}

pub struct Playback {
    recording: Arc<OnReader>,
    sampler: Arc<Sampler>,
    rosters: Arc<AirRosters>,
    branch: BranchId,
    hour: Hour,
    current: Current,
    map: MapSource,
}

impl Playback {
    pub fn reading(recording: Arc<OnReader>) -> io::Result<Self> {
        let branch = recording.main();
        let (hour, _) = recording.range(branch).ok_or_else(|| unknown_branch(branch))?;
        let map = MapSource::reading(recording.reader().clone(), recording.choices().clone());
        let sampler = Arc::new(Sampler::new(Box::new(ReaderRosters::new(recording.reader().clone(), recording.choices().clone()))));
        let rosters = Arc::new(AirRosters(RosterHistory::of(Arc::clone(&sampler))));
        Ok(Self { recording, sampler, rosters, branch, hour, current: Current::Gap { branch, hour, reason: "hour has not been decoded".into() }, map })
    }

    pub fn recording(&self) -> &Arc<OnReader> {
        &self.recording
    }

    pub fn air_rosters(&self) -> Arc<AirRosters> {
        Arc::clone(&self.rosters)
    }

    pub fn roster_sampler(&self) -> Arc<Sampler> {
        Arc::clone(&self.sampler)
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    pub fn hour(&self) -> Hour {
        self.hour
    }

    pub fn current(&self) -> &Current {
        &self.current
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn frame(&self) -> Option<&DecodedFrame> {
        match &self.current {
            Current::Frame(frame) => Some(frame),
            Current::Published | Current::Gap { .. } | Current::Refused { .. } => None,
        }
    }

    pub fn present(&mut self, branch: BranchId, hour: Hour, current: Current) -> Current {
        self.branch = branch;
        self.hour = hour;
        std::mem::replace(&mut self.current, current)
    }

    pub fn release_bootstrap_frame(&mut self) -> Option<Arc<DecodedFrame>> {
        match std::mem::replace(&mut self.current, Current::Published) {
            Current::Frame(frame) => Some(frame),
            current => {
                self.current = current;
                None
            }
        }
    }

    pub fn range(&self, branch: BranchId) -> Option<(Hour, Hour)> {
        self.recording.range(branch)
    }

    pub fn seek(&mut self, branch: BranchId, hour: Hour) -> io::Result<()> {
        let _cost = replay_frame::cpu::scope("viewer", Some("decode/hour-build"));
        if !self.recording.holds(branch) {
            return Err(unknown_branch(branch));
        }
        self.current = self.map.read(branch, hour)?;
        self.branch = branch;
        self.hour = hour;
        Ok(())
    }

    pub fn seek_flags_only(&mut self, branch: BranchId, hour: Hour) -> io::Result<Current> {
        if !self.recording.holds(branch) {
            return Err(unknown_branch(branch));
        }
        let flags = self.map.read_flag_tables(branch, hour)?;
        self.current = Current::Published;
        self.branch = branch;
        self.hour = hour;
        Ok(flags)
    }
}

fn unknown_branch(branch: BranchId) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("unknown branch {branch}"),
    )
}
