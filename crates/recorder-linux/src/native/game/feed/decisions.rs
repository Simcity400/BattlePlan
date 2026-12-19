use super::{
    Change, Choice, Country, Decisions, Event, Game, Identity, Result, Row, World, state_change,
    store,
};
use crate::native::game::pointer_value;
use engine_decisions::{cdecision_status as status, decision_runtime as runtime};
use replay_data::event_feed_rows::decisions::{
    DecisionChange, IGNORED, Operation, PERMANENT, REMOVE_REQUESTED, TAKEN, TARGETED,
};
use std::{collections::HashMap, sync::MutexGuard};

const PERMANENT_FLAG: usize = 0x948;
pub(super) const IGNORED_TOKENS: usize = 0x14b8;
pub(super) const IGNORED_STRIDE: usize = 40;

struct Member {
    owner: u32,
    definition: usize,
    container: u8,
    id: u32,
}

#[derive(Default)]
pub(in crate::native) struct Labels {
    last: u32,
    members: HashMap<usize, Member>,
}

impl Game {
    pub(super) fn decision_ids(&self) -> MutexGuard<'_, Labels> {
        self.labels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn permanent(&self, definition: usize) -> Result<u8> {
        match self.field::<u8>(definition, PERMANENT_FLAG)? {
            0 => Ok(0),
            1 => Ok(PERMANENT),
            _ => Err("native decision permanent flag invalid"),
        }
    }
}

impl Labels {
    pub(super) fn baseline(&self) -> Self {
        Self {
            last: self.last,
            members: HashMap::with_capacity(self.members.len()),
        }
    }

    pub(super) fn fresh(&mut self) -> Result<u32> {
        self.last = self
            .last
            .checked_add(1)
            .ok_or("native decision identity overflow")?;
        Ok(self.last)
    }

    pub(super) fn member(&self, owner: u32, object: usize, definition: usize) -> Result<(u8, u32)> {
        self.members
            .get(&object)
            .filter(|member| member.owner == owner && member.definition == definition)
            .map(|member| (member.container, member.id))
            .ok_or("native decision instance is not retained")
    }

    pub(super) fn assign(
        &mut self,
        previous: Option<&Self>,
        owner: u32,
        object: usize,
        definition: usize,
        container: u8,
    ) -> Result<u32> {
        if self.members.contains_key(&object) {
            return Err("duplicate native decision instance");
        }
        let id = match previous.and_then(|labels| labels.member(owner, object, definition).ok()) {
            Some((_, id)) => id,
            None => self.fresh()?,
        };
        self.members.insert(
            object,
            Member {
                owner,
                definition,
                container,
                id,
            },
        );
        Ok(id)
    }

    #[cfg(target_arch = "x86_64")]
    pub(super) fn owner(&self, object: usize) -> Result<u32> {
        self.members
            .get(&object)
            .map(|member| member.owner)
            .ok_or("native decision instance has no retained owner")
    }

    #[cfg(target_arch = "x86_64")]
    pub(super) fn invalidate(&mut self, owner: u32) {
        self.members.retain(|_, member| member.owner != owner);
    }

    #[cfg(target_arch = "x86_64")]
    pub(super) fn retire(
        &mut self,
        owner: u32,
        object: usize,
        definition: usize,
    ) -> Result<(u8, u32)> {
        let result = self.member(owner, object, definition)?;
        self.members.remove(&object);
        Ok(result)
    }

    #[cfg(target_arch = "x86_64")]
    pub(super) fn reenable(&mut self, owner: u32, object: usize, definition: usize) -> Result<u32> {
        use replay_data::event_feed_rows::decisions::{REENABLE, REMOVAL};
        let (container, id) = self.member(owner, object, definition)?;
        if container != REMOVAL {
            return Err("native cooldown did not originate from a removal");
        }
        self.members.get_mut(&object).unwrap().container = REENABLE;
        Ok(id)
    }
}

fn event(hour: i32, actor: Identity, change: DecisionChange) -> Event {
    let mut event = state_change(hour, Identity::default(), Change::Decision(change));
    event.actor = actor;
    event
}

pub(super) fn marker(hour: i32, actor: Identity, change: DecisionChange) -> Choice {
    Choice::plain(event(hour, actor, change))
}

pub(super) fn refuse(row: &mut Row, actor: Identity, reason: &'static str) -> Result<()> {
    let entry = event(
        row.read_hour,
        actor,
        DecisionChange::new(Operation::Refused, 0),
    );
    store(row, entry, entry.script.unwrap(), reason.as_bytes(), &[])
}

impl World<'_> {
    pub(super) fn decision_baseline(
        &self,
        country: Country,
        actor: Identity,
        decisions: &Decisions,
        previous: &Labels,
        labels: &mut Labels,
        row: &mut Row,
    ) -> Result<()> {
        let game = self.game;
        row.events.push(event(
            row.read_hour,
            actor,
            DecisionChange::new(Operation::Baseline, 0),
        ));
        let taken = game.pointers(decisions.object, status::DECISIONS_TAKEN)?;
        for (ordinal, definition) in taken.into_iter().enumerate() {
            let token = game.decision_token(definition)?;
            let mut change = DecisionChange::new(Operation::Store, TAKEN);
            change.ordinal = ordinal as u32;
            change.flags = game.permanent(definition)?;
            let entry = event(row.read_hour, actor, change);
            let mut script = entry.script.unwrap();
            script.instance = Some(labels.fresh()?);
            script.days = Some(0);
            script.lifecycle = Some(0);
            store(row, entry, script, &token, &[])?;
        }
        for member in &decisions.records {
            let record = &member.row;
            let mut change = DecisionChange::new(Operation::Store, record.container + 1);
            change.ordinal = record.ordinal;
            change.flags = game.permanent(member.definition)?
                | (record.ignore * IGNORED)
                | (u8::from(member.remove_requested) * REMOVE_REQUESTED);
            let mut entry = event(row.read_hour, actor, change);
            let mut script = entry.script.unwrap();
            script.instance = Some(labels.assign(
                Some(previous),
                actor.id,
                member.pointer,
                member.definition,
                change.container,
            )?);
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
            let entry = event(row.read_hour, actor, change);
            let mut script = entry.script.unwrap();
            script.days = Some(item.count);
            store(row, entry, script, &item.token, &[])?;
        }
        self.walk_candidates(decisions.object, actor, row.read_hour, |choice| {
            store(
                row,
                choice.event,
                choice.event.script.unwrap(),
                &choice.token,
                &[],
            )
        })?;
        let ignored = game.array(country.pointer, IGNORED_TOKENS, IGNORED_STRIDE)?;
        for ordinal in 0..ignored.count {
            let pointer = ignored
                .element(ordinal, IGNORED_STRIDE)
                .ok_or("native ignored decision missing")?;
            let token = game.text(pointer)?;
            let mut change = DecisionChange::new(Operation::Ignore, 0);
            change.flags = IGNORED;
            let entry = event(row.read_hour, actor, change);
            store(row, entry, entry.script.unwrap(), &token, &[])?;
        }
        if game.array(country.pointer, IGNORED_TOKENS, IGNORED_STRIDE)? != ignored {
            return Err("native ignored decisions changed during capture");
        }
        row.events.push(event(
            row.read_hour,
            actor,
            DecisionChange::new(Operation::Ready, 0),
        ));
        Ok(())
    }

    #[cfg(target_arch = "x86_64")]
    pub(super) fn candidate_choices(
        &self,
        status: usize,
        actor: Identity,
        hour: i32,
    ) -> Result<Vec<Choice>> {
        let mut choices = Vec::new();
        self.walk_candidates(status, actor, hour, |choice| {
            choices.push(choice);
            Ok(())
        })?;
        Ok(choices)
    }

    fn walk_candidates(
        &self,
        status: usize,
        actor: Identity,
        hour: i32,
        mut visit: impl FnMut(Choice) -> Result<()>,
    ) -> Result<()> {
        for (kind, offset) in runtime::CANDIDATE_HEADERS.into_iter().enumerate() {
            let candidates = self.game.array(status, offset, runtime::CANDIDATE_STRIDE)?;
            runtime::walk_candidates::<64>(
                self.game,
                candidates,
                |at| Ok(runtime::Candidate::decode(&self.game.field(at, 0)?)),
                |candidate| {
                    let token = self
                        .game
                        .decision_token(pointer_value(candidate.definition)?)?;
                    self.country(candidate.root)?;
                    let change = DecisionChange::candidate(kind as u8, candidate.target);
                    let mut choice = marker(hour, actor, change);
                    if let Some(reference) = change.candidate_country() {
                        choice.event.target = self.country(reference)?.0;
                    }
                    choice.event.script.as_mut().unwrap().country_target = Some(candidate.root);
                    choice.token = token;
                    visit(choice)
                },
            )?;
            if self.game.array(status, offset, runtime::CANDIDATE_STRIDE)? != candidates {
                return Err("native decision candidates changed during capture");
            }
        }
        Ok(())
    }
}
