mod choices;
pub(super) use choices::Choice;
pub(in crate::native) use choices::Choices;

use super::{Array, COUNTRY, Country, Game, ResearchHistory, Result, Rva, Snapshot};
use super::politics::decisions::Decisions;
use engine_events::{cevent_scope as scope, script_event_registry as registry};
use engine_native::{ccountry, cgame_state};
use replay_data::{
    event_feed_rows::{
        DECISION_FAMILY_REFUSALS, EventFeedCountry as Identity, EventFeedCoverage,
        EventFeedEvent as Event, EventFeedEventIdentity as Definition, EventFeedHistoryRow as Row,
        EventFeedScope as Scope, EventFeedScript as Script, EventFeedScriptChange as Change,
        EventFeedSource as Source, EventFeedText, EventWindows,
    },
    rows::{Recorded, TableRows},
};
use std::collections::HashMap;

const PENDING: usize = 0x558;
const FIRED: usize = 0x530;
const DELAYED: usize = 0x1258;
const DELAYED_EVENT: Rva = Rva(0x446eda0);
const EVENT: Rva = Rva(0x446ee00);
const EVENT_TOKEN: usize = 0x18;
const SCOPE: Rva = Rva(0x446f0e0);
const REGION: Rva = Rva(0x43a6f80);
const REGION_ID: usize = 0x48;

#[derive(Default)]
pub(super) struct History {
    timers: HashMap<usize, (u32, Definition, u32)>,
    last: u32,
}

struct World<'a> {
    game: &'a Game,
    countries: Array,
    links: Array,
}

impl Game {
    pub(super) fn feed(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        hour: i32,
        previous: Option<&ResearchHistory>,
        snapshot: &mut Snapshot,
    ) {
        // A baseline certifies the registries at this hour. Instantaneous
        // dispatches between samples need separate observation.
        let mut row = Row {
            read_hour: hour,
            coverage: EventFeedCoverage::Partial,
            script_refusals: DECISION_FAMILY_REFUSALS,
            windows: Recorded::Value(EventWindows::default()),
            ..Row::default()
        };
        let decisions = countries.iter().map(|&country| Decisions::read(self, links, country)).collect::<Vec<_>>();
        let history = &mut snapshot.research.feed;
        let result = self
            .array(state, cgame_state::COUNTRIES, 8)
            .and_then(|slots| {
                let world = World {
                    game: self,
                    countries: slots,
                    links,
                };
                world.registries(state, &mut row)?;
                let old = previous.map(|sample| &sample.feed);
                history.last = old.map_or(0, |old| old.last);
                for &country in countries {
                    let target = world.owner(country.pointer, country.id)?;
                    world.timers(country, target, old, history, &mut row)?;
                }
                Ok(())
            });
        if let Err(reason) = result {
            row.events.clear();
            row.script_scopes.clear();
            row.script_tokens.clear();
            row.failure = Some(reason.as_bytes().to_vec());
        }
        Decisions::publish(decisions, hour, previous.is_none(), snapshot);
        snapshot.tables.push(TableRows::EventFeedHistory(vec![row]));
    }
}

impl World<'_> {
    fn owner(&self, pointer: usize, reference: u32) -> Result<Identity> {
        self.game
            .check(pointer, COUNTRY, "native event country type mismatch")?;
        Ok(Identity {
            reference,
            id: self.game.field(pointer, ccountry::ID)?,
            instance: self.game.field(pointer, ccountry::SURRENDER_TARGET)?,
        })
    }

    fn country(&self, reference: u32) -> Result<(Identity, usize)> {
        let slot = |id| {
            self.game.field::<u32>(
                self.links
                    .element(id, 4)
                    .ok_or("native event country link missing")?,
                0,
            )
        };
        let canonical = if reference == 0 { 0 } else { slot(reference)? };
        let entry = self
            .countries
            .element(canonical, 8)
            .ok_or("native event country outside roster")?;
        let pointer = self.game.pointer(entry, 0)?;
        let identity = self.owner(pointer, reference)?;
        if canonical == 0 && (reference != 0 || identity.id != 0)
            || canonical != 0 && (slot(identity.id)? != canonical || slot(canonical)? != canonical)
        {
            return Err("native event country alias mismatch");
        }
        Ok((identity, pointer))
    }

    fn operand(&self, reference: u32) -> Result<Identity> {
        if (reference as i32) < 0 {
            Ok(Identity {
                reference,
                ..Identity::default()
            })
        } else {
            Ok(self.country(reference)?.0)
        }
    }

    fn names(&self, pointer: usize) -> Option<[EventFeedText; 3]> {
        let name = |offset| EventFeedText::new(&self.game.text(pointer + offset).ok()?);
        Some([
            name(ccountry::NAME)?,
            name(ccountry::DEFINITE_NAME)?,
            name(ccountry::ADJECTIVE)?,
        ])
    }

    fn scopes(&self, root: usize) -> Result<Vec<Scope>> {
        let layout = scope::Layout {
            scope: Some(self.game.site(SCOPE)?),
            region: Some(self.game.site(REGION)?),
            region_id: REGION_ID,
        };
        let mut nodes = vec![scope::Node::default(); 4];
        loop {
            let mut index = vec![scope::IndexSlot::default(); nodes.len() * 2];
            let graph = scope::copy_graph_with(self.game, layout, root, &mut nodes, &mut index);
            if graph.required > nodes.len() {
                nodes.resize(nodes.len() * 2, scope::Node::default());
                continue;
            }
            if let Some(reason) = graph.failure {
                return Err(reason);
            }
            return Ok(nodes[..graph.len]
                .iter()
                .map(|node| {
                    let value = node.operands;
                    let country = if value.country as i32 > 0 {
                        self.country(value.country).ok()
                    } else {
                        None
                    };
                    Scope {
                        country: value.country,
                        random: value.random,
                        bindings: value.bindings,
                        state: value.state,
                        references: value.references,
                        strategic_region: value.strategic_region,
                        combat_context_unrecorded: value.combat_context_unrecorded,
                        target_storage_unrecorded: value.target_storage_unrecorded,
                        tooltip_storage_unrecorded: value.tooltip_storage_unrecorded,
                        country_attempted: true,
                        country_id: country.map(|(identity, _)| identity.id),
                        country_names: country.and_then(|(_, object)| self.names(object)),
                    }
                })
                .collect());
        }
    }

    fn definition(&self, pointer: usize) -> Result<(Definition, Vec<u8>)> {
        self.game
            .check(pointer, EVENT, "native event type mismatch")?;
        let handle: u64 = self
            .game
            .field(pointer, engine_decisions::cevent::REFERENCE)?;
        let id = Definition {
            kind: handle as u32,
            id: (handle >> 32) as u32,
        };
        Ok((id, self.game.text(pointer + EVENT_TOKEN)?))
    }

    fn registries(&self, state: usize, row: &mut Row) -> Result<()> {
        let absent = Identity::default();
        marker(row, absent, Change::PendingBaseline);
        registry::walk_pending_array(self.game, state + PENDING, |pending| {
            let (definition, token) = self.definition(pending.definition)?;
            let scopes = self.scopes(pending.scope)?;
            let target = self.operand(scopes[0].country)?;
            let actor = self.operand(pending.originator)?;
            let change = Change::PendingStored {
                due_hour: pending.due_hour,
            };
            let mut event = state_event(row, target, change);
            event.actor = actor;
            let mut script = event.script.unwrap();
            script.native_event = Some(definition);
            script.instance = Some(pending.instance);
            store(row, event, script, &token, &scopes)
        })?;
        marker(row, absent, Change::PendingReady);
        marker(row, absent, Change::FiredBaseline);
        registry::walk_fired_set(self.game, state + FIRED, |pointer| {
            let (definition, token) = self.definition(pointer)?;
            let event = state_event(row, absent, Change::FiredMember);
            let mut script = event.script.unwrap();
            script.native_event = Some(definition);
            store(row, event, script, &token, &[])
        })?;
        marker(row, absent, Change::FiredReady);
        Ok(())
    }

    fn timers(
        &self,
        country: Country,
        target: Identity,
        previous: Option<&History>,
        history: &mut History,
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
            let (definition, token) = self.definition(timer.definition)?;
            let instance = match previous.and_then(|old| old.timers.get(&timer.pointer)) {
                Some(&(owner, old, id)) if owner == country.id && old == definition => id,
                _ => {
                    history.last = history
                        .last
                        .checked_add(1)
                        .ok_or("native timer identity overflow")?;
                    history.last
                }
            };
            if history
                .timers
                .insert(timer.pointer, (country.id, definition, instance))
                .is_some()
            {
                return Err("duplicate native event timer");
            }
            let scopes = self.scopes(timer.scope)?;
            let change = Change::DelayedStored {
                remaining: timer.remaining,
            };
            let mut event = state_event(row, target, change);
            event.actor = self.operand(timer.originator)?;
            let mut script = event.script.unwrap();
            script.native_event = Some(definition);
            script.instance = Some(instance);
            store(row, event, script, &token, &scopes)?;
        }
        if self.game.array(country.pointer, DELAYED, 8)? != array {
            return Err("native delayed event roster changed");
        }
        marker(row, target, Change::DelayedReady);
        Ok(())
    }
}

fn state_event(row: &Row, target: Identity, change: Change) -> Event {
    Event {
        sequence: 0,
        generation: 0,
        hour: row.read_hour,
        source: Source::ScriptState,
        actor: Identity::default(),
        target,
        cause: Recorded::Value(Default::default()),
        script: Some(Script {
            change: Some(change),
            ..Script::default()
        }),
    }
}

fn marker(row: &mut Row, target: Identity, change: Change) {
    row.events.push(state_event(row, target, change));
}

fn store(
    row: &mut Row,
    mut event: Event,
    mut script: Script,
    token: &[u8],
    scopes: &[Scope],
) -> Result<()> {
    let index = |size| u32::try_from(size).map_err(|_| "native event arena overflow");
    script.token_start = index(row.script_tokens.len())?;
    script.token_len = index(token.len())?;
    script.scope_start = index(row.script_scopes.len())?;
    script.scope_len = index(scopes.len())?;
    event.script = Some(script);
    row.script_tokens.extend_from_slice(token);
    row.script_scopes.extend_from_slice(scopes);
    row.events.push(event);
    Ok(())
}
