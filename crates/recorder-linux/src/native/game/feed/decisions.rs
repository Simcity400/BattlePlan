use super::{
    Change, Country, Decisions, Event, History, Identity, Result, Row, World, state_event, store,
};
use crate::native::game::Block;
use engine_decisions::{cdecision_status as status, decision_runtime as runtime};
use replay_data::event_feed_rows::decisions::{
    DecisionChange, IGNORED, Operation, PERMANENT, REMOVE_REQUESTED, TAKEN, TARGETED,
};
use std::collections::HashMap;

const PERMANENT_FLAG: usize = 0x948;
const IGNORED_TOKENS: usize = 0x14b8;
const IGNORED_STRIDE: usize = 40;

#[derive(Default)]
pub(super) struct Labels {
    last: u32,
    members: HashMap<(u32, usize, usize, u32), u32>,
}

impl Labels {
    pub(super) fn resume(&mut self, old: Option<&History>) {
        self.last = old.map_or(0, |old| old.decisions.last);
    }

    fn member(
        &mut self,
        old: Option<&History>,
        owner: u32,
        object: usize,
        definition: usize,
        ordinal: u32,
    ) -> Result<u32> {
        let key = (owner, object, definition, ordinal);
        let label = match old.and_then(|old| old.decisions.members.get(&key)) {
            Some(&label) => label,
            None => {
                self.last = self
                    .last
                    .checked_add(1)
                    .ok_or("native decision identity overflow")?;
                self.last
            }
        };
        if self.members.insert(key, label).is_some() {
            return Err("duplicate native decision instance");
        }
        Ok(label)
    }
}

fn event(row: &Row, actor: Identity, change: DecisionChange) -> Event {
    let mut event = state_event(row, Identity::default(), Change::Decision(change));
    event.actor = actor;
    event
}

pub(super) fn refuse(row: &mut Row, actor: Identity, reason: &'static str) -> Result<()> {
    let entry = event(row, actor, DecisionChange::new(Operation::Refused, 0));
    store(row, entry, entry.script.unwrap(), reason.as_bytes(), &[])
}

impl World<'_> {
    fn permanent(&self, definition: usize) -> Result<u8> {
        match self.game.field::<u8>(definition, PERMANENT_FLAG)? {
            0 => Ok(0),
            1 => Ok(PERMANENT),
            _ => Err("native decision permanent flag invalid"),
        }
    }

    pub(super) fn decision_baseline(
        &self,
        country: Country,
        actor: Identity,
        decisions: &Decisions,
        old: Option<&History>,
        labels: &mut Labels,
        row: &mut Row,
    ) -> Result<()> {
        let game = self.game;
        row.events.push(event(
            row,
            actor,
            DecisionChange::new(Operation::Baseline, 0),
        ));
        let taken = game.pointers(decisions.object, status::DECISIONS_TAKEN)?;
        for (ordinal, definition) in taken.into_iter().enumerate() {
            let token = game.decision_token(definition)?;
            let mut change = DecisionChange::new(Operation::Store, TAKEN);
            change.ordinal = ordinal as u32;
            change.flags = self.permanent(definition)?;
            let entry = event(row, actor, change);
            let mut script = entry.script.unwrap();
            script.instance =
                Some(labels.member(old, actor.id, definition, definition, change.ordinal)?);
            script.days = Some(0);
            script.lifecycle = Some(0);
            store(row, entry, script, &token, &[])?;
        }
        for member in &decisions.records {
            let record = &member.row;
            let mut change = DecisionChange::new(Operation::Store, record.container + 1);
            change.ordinal = record.ordinal;
            change.flags = self.permanent(member.definition)?
                | (record.ignore * IGNORED)
                | (u8::from(member.remove_requested) * REMOVE_REQUESTED);
            let mut entry = event(row, actor, change);
            let mut script = entry.script.unwrap();
            script.instance =
                Some(labels.member(old, actor.id, member.pointer, member.definition, 0)?);
            script.days = Some(record.days);
            script.lifecycle = Some(record.lifecycle);
            if change.container >= TARGETED {
                script.country_target = Some(record.country_target);
                script.numeric_target = Some(record.numeric_target as i32);
                if record.country_target as i32 > 0 {
                    entry.target = self.country(record.country_target)?.0;
                }
            }
            store(row, entry, script, &record.token, &[])?;
        }
        for item in &decisions.items {
            let mut change = DecisionChange::new(Operation::RandomSet, 0);
            change.ordinal = item.target;
            let entry = event(row, actor, change);
            let mut script = entry.script.unwrap();
            script.days = Some(item.count);
            store(row, entry, script, &item.token, &[])?;
        }
        self.candidates(decisions.object, actor, row)?;
        let ignored = game.array(country.pointer, IGNORED_TOKENS, IGNORED_STRIDE)?;
        for ordinal in 0..ignored.count {
            let pointer = ignored
                .element(ordinal, IGNORED_STRIDE)
                .ok_or("native ignored decision missing")?;
            let token = game.text(pointer)?;
            let mut change = DecisionChange::new(Operation::Ignore, 0);
            change.flags = IGNORED;
            let entry = event(row, actor, change);
            store(row, entry, entry.script.unwrap(), &token, &[])?;
        }
        if game.array(country.pointer, IGNORED_TOKENS, IGNORED_STRIDE)? != ignored {
            return Err("native ignored decisions changed during capture");
        }
        row.events
            .push(event(row, actor, DecisionChange::new(Operation::Ready, 0)));
        Ok(())
    }

    fn candidates(&self, status: usize, actor: Identity, row: &mut Row) -> Result<()> {
        for (kind, offset) in runtime::CANDIDATE_HEADERS.into_iter().enumerate() {
            let candidates = self.game.array(status, offset, runtime::CANDIDATE_STRIDE)?;
            for ordinal in 0..candidates.count {
                let at = candidates
                    .element(ordinal, runtime::CANDIDATE_STRIDE)
                    .ok_or("native decision candidate missing")?;
                let candidate = Block::<{ runtime::CANDIDATE_STRIDE }>::read(self.game, at)?;
                let token = self
                    .game
                    .decision_token(candidate.pointer(runtime::CANDIDATE_DEFINITION)?)?;
                let root = candidate.field(runtime::CANDIDATE_ROOT)?;
                self.country(root)?;
                let mut change = DecisionChange::new(Operation::Candidate, kind as u8);
                change.ordinal = candidate.field(0)?;
                let mut entry = event(row, actor, change);
                if matches!(kind, 0 | 2) {
                    entry.target = self.country(change.ordinal)?.0;
                }
                let mut script = entry.script.unwrap();
                script.country_target = Some(root);
                store(row, entry, script, &token, &[])?;
            }
            if self.game.array(status, offset, runtime::CANDIDATE_STRIDE)? != candidates {
                return Err("native decision candidates changed during capture");
            }
        }
        Ok(())
    }
}
