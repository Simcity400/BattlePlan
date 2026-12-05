use super::{History, Pass, core, pass_tables, viewer_slot};
use crate::reader_frames::{Framed, Frames};
use replay_data::{BranchId, Hour, rows::{TableId, tables}};
use engagement_fold::fold::whole_core;
use replay_frame::frame::DecodedFrame;
use std::{sync::Arc, time::Instant};
use viewer_foundation::perspective::Country;
use viewer_layer_core::playhead_host::engaged_form::EngagedForm;

const FOLDED_PER_BATCH: Hour = 24;

pub enum Read {
    Frame(Box<DecodedFrame>, Option<Arc<History>>),
    Gap(String),
    Refused(String),
    NotReady,
}

pub struct Reading {
    frames: Arc<Frames>,
    tables: Vec<TableId>,
    campaign: Vec<u8>,
    held: Option<Held>,
    folded: u64,
    interest: Option<(BranchId, usize)>,
    form: Option<EngagedForm>,
}

struct Held {
    branch: BranchId,
    country: Country,
    first: Hour,
    last: Option<Hour>,
    pass: Pass,
}

impl Reading {
    pub fn new(frames: Arc<Frames>, tables: &[TableId], campaign: Vec<u8>) -> Self {
        let form = EngagedForm::of(frames.reader());
        let mut reading = Self { frames, tables: pass_tables(), campaign, held: None, folded: 0, interest: None, form };
        reading.declare(tables);
        reading
    }

    pub fn frames(&self) -> &Arc<Frames> {
        &self.frames
    }

    pub fn tables(&self) -> &[TableId] {
        &self.tables
    }

    pub fn folded(&self) -> u64 {
        self.folded
    }

    pub fn declare(&mut self, tables: &[TableId]) {
        self.tables.extend_from_slice(tables);
        self.tables.sort_unstable_by_key(|table| table.index());
        self.tables.dedup();
    }

    pub fn interest(&mut self, branch: BranchId) {
        let wanted = (branch, self.tables.len());
        if self.interest != Some(wanted) {
            self.frames.declare(branch, &self.tables);
            self.interest = Some(wanted);
        }
    }

    pub fn read(&mut self, branch: BranchId, hour: Hour, country: &Country, first: Option<Hour>, deadline: Option<Instant>) -> Read {
        let frame = match self.frames.at(branch, hour, &self.tables, deadline) {
            Framed::Frame(frame) => frame,
            Framed::Gap(why) => return Read::Gap(why),
            Framed::Refused(why) => return Read::Refused(why),
            Framed::NotReady => return Read::NotReady,
        };
        let Some(first) = first else {
            return Read::Frame(frame, None);
        };
        if let Some(form) = &self.form {
            let line = match self.frames.line(branch) {
                Ok(line) => line,
                Err(why) => return Read::Refused(why),
            };
            if form.fill(self.frames.reader(), &line, branch, hour, self.frames.generation(), deadline).is_err() {
                return Read::NotReady;
            }
            let links = whole_core::<tables::CountryLinks, DecodedFrame>(&frame).map(|links| links.iter().map(|link| (link.id, link.canonical_slot)).collect());
            if let Ok(slot) = links.and_then(|links| viewer_slot(frame.as_ref(), country, &links))
                && form.history().recording_player(branch, hour, slot)
            {
                return Read::Frame(frame, Some(Arc::clone(form.history())));
            }
        }
        match self.fold(branch, hour, country, first, deadline) {
            Ok(history) => Read::Frame(frame, Some(history)),
            Err(unread) => unread,
        }
    }

    fn fold(&mut self, branch: BranchId, hour: Hour, country: &Country, first: Hour, deadline: Option<Instant>) -> Result<Arc<History>, Read> {
        if self.held.as_ref().is_none_or(|held| held.branch != branch || held.country != *country || held.first != first) {
            self.held = Some(Held { branch, country: country.clone(), first, last: None, pass: Pass::new(Arc::default(), country.clone()) });
        }
        let line = self.frames.line(branch).map_err(Read::Refused)?;
        let runs = &self.frames.reader().branches().runs;
        let held = self.held.as_mut().expect("made above");
        let history = Arc::clone(&held.pass.shared);
        let passed = pass_tables();
        let mut from = held.last.map_or(first.saturating_sub(1), |last| last + 1);
        while from <= hour {
            let through = hour.min(from.saturating_add(FOLDED_PER_BATCH - 1));
            for (between, framed) in self.frames.hours(branch, from..=through, &passed, deadline) {
                let frame = match framed {
                    Framed::NotReady => return Err(Read::NotReady),
                    Framed::Frame(frame) => Some(frame).filter(|frame| core::<tables::Campaign>(frame).is_ok_and(|rows| rows.len() == 1 && rows[0].id == self.campaign)),
                    Framed::Gap(_) | Framed::Refused(_) => None,
                };
                let (load, restart) = starts(&line, runs, between);
                held.pass.fold_hour(branch, between, frame.as_deref(), load, restart);
                held.last = Some(between);
                self.folded += 1;
            }
            from = through + 1;
        }
        Ok(history)
    }
}

fn starts(line: &recording::Line, runs: &[recording::Run], hour: Hour) -> (Option<Hour>, bool) {
    let Some((at, stretch)) = line.stretches.iter().enumerate().find(|(_, stretch)| (stretch.first..=stretch.last).contains(&hour)) else {
        return (None, false);
    };
    let load = runs.iter().any(|run| run.id == stretch.run && run.first == hour && run.loaded == Some(hour)).then_some(hour);
    (load, at > 0 && stretch.first == hour && load.is_none())
}

#[cfg(test)]
mod tests;
