#[cfg(target_arch = "x86_64")]
mod observe;
#[cfg(target_arch = "x86_64")]
pub(in crate::native::game) use observe::Observer;

use super::{
    Change, Choice, Country, Definition, Game, Identity, Result, Row, Rva, World, marker,
    state_change, store,
};
use engine_events::script_event_registry as registry;
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::MutexGuard,
};

const PENDING: usize = 0x558;
const FIRED: usize = 0x530;
const DELAYED: usize = 0x1258;
const DELAYED_EVENT: Rva = Rva(0x446eda0);

struct Timer {
    owner: u32,
    definition: Definition,
    instance: u32,
}

#[derive(Default)]
pub(in crate::native) struct Timers {
    live: HashMap<usize, Timer>,
    last: u32,
}

impl Game {
    pub(super) fn timer_ids(&self) -> MutexGuard<'_, Timers> {
        self.timers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Timers {
    pub(super) fn baseline(&self) -> Self {
        Self {
            live: HashMap::with_capacity(self.live.len()),
            last: self.last,
        }
    }

    fn assign(
        &mut self,
        pointer: usize,
        owner: u32,
        definition: Definition,
        previous: Option<&Self>,
    ) -> Result<u32> {
        let Entry::Vacant(slot) = self.live.entry(pointer) else {
            return Err("duplicate native event timer");
        };
        let instance = match previous.and_then(|old| old.live.get(&pointer)) {
            Some(timer) if timer.owner == owner && timer.definition == definition => timer.instance,
            _ => {
                self.last = self
                    .last
                    .checked_add(1)
                    .ok_or("native timer identity overflow")?;
                self.last
            }
        };
        slot.insert(Timer {
            owner,
            definition,
            instance,
        });
        Ok(instance)
    }
}

impl Choice {
    fn registry(hour: i32, target: Identity, change: Change, instance: Option<u32>) -> Self {
        let mut event = state_change(hour, target, change);
        event.script.as_mut().unwrap().instance = instance;
        Self::plain(event)
    }

    fn baseline(self, row: &mut Row) -> Result<()> {
        store(
            row,
            self.event,
            self.event.script.unwrap(),
            &self.token,
            &self.scopes,
        )
    }
}

impl World<'_> {
    pub(super) fn registries(&self, state: usize, row: &mut Row) -> Result<()> {
        let absent = Identity::default();
        marker(row, absent, Change::PendingBaseline);
        registry::walk_pending_array(self.game, state + PENDING, |pending| {
            self.pending(row.read_hour, pending)?.baseline(row)
        })?;
        marker(row, absent, Change::PendingReady);
        marker(row, absent, Change::FiredBaseline);
        registry::walk_fired_set(self.game, state + FIRED, |pointer| {
            self.fired(row.read_hour, pointer, Change::FiredMember)?
                .baseline(row)
        })?;
        marker(row, absent, Change::FiredReady);
        Ok(())
    }

    fn pending(&self, hour: i32, pending: registry::Pending) -> Result<Choice> {
        let (definition, token) = self.definition(pending.definition)?;
        let scopes = self.scopes(pending.scope)?;
        let target = self.operand(scopes[0].country)?;
        let change = Change::PendingStored {
            due_hour: pending.due_hour,
        };
        let mut choice = Choice::registry(hour, target, change, Some(pending.instance));
        choice.event.actor = self.operand(pending.originator)?;
        choice.event.script.as_mut().unwrap().native_event = Some(definition);
        choice.token = token;
        choice.scopes = scopes;
        Ok(choice)
    }

    fn fired(&self, hour: i32, pointer: usize, change: Change) -> Result<Choice> {
        let (definition, token) = self.definition(pointer)?;
        let mut choice = Choice::registry(hour, Identity::default(), change, None);
        choice.event.script.as_mut().unwrap().native_event = Some(definition);
        choice.token = token;
        Ok(choice)
    }

    pub(super) fn timers(
        &self,
        country: Country,
        target: Identity,
        previous: &Timers,
        baseline: &mut Timers,
        row: &mut Row,
    ) -> Result<()> {
        let array = self.game.array(country.pointer, DELAYED, 8)?;
        if array.count == 0 {
            marker(row, target, Change::DelayedEmpty);
            return Ok(());
        }
        marker(row, target, Change::DelayedBaseline);
        let vtable = self.game.site(DELAYED_EVENT)?;
        for ordinal in 0..array.count {
            let timer = registry::delayed_entry(self.game, array, ordinal, vtable)?;
            self.delayed(row.read_hour, target, timer, baseline, Some(previous))?
                .baseline(row)?;
        }
        if self.game.array(country.pointer, DELAYED, 8)? != array {
            return Err("native delayed event roster changed");
        }
        marker(row, target, Change::DelayedReady);
        Ok(())
    }

    fn delayed(
        &self,
        hour: i32,
        target: Identity,
        timer: registry::Delayed,
        ids: &mut Timers,
        previous: Option<&Timers>,
    ) -> Result<Choice> {
        let (definition, token) = self.definition(timer.definition)?;
        let instance = ids.assign(timer.pointer, target.id, definition, previous)?;
        let change = Change::DelayedStored {
            remaining: timer.remaining,
        };
        let mut choice = Choice::registry(hour, target, change, Some(instance));
        choice.event.actor = self.operand(timer.originator)?;
        choice.event.script.as_mut().unwrap().native_event = Some(definition);
        choice.token = token;
        choice.scopes = self.scopes(timer.scope)?;
        Ok(choice)
    }
}
