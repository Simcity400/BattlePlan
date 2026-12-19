#[cfg(target_arch = "x86_64")]
mod candidates;
mod choices;
pub(in crate::native) mod decisions;
#[cfg(target_arch = "x86_64")]
mod dispatch;
#[cfg(target_arch = "x86_64")]
mod effects;
#[cfg(target_arch = "x86_64")]
mod lifecycle;
pub(super) mod registries;
#[cfg(target_arch = "x86_64")]
mod territory;
#[cfg(target_arch = "x86_64")]
mod war;
pub(super) use choices::Choice;
pub(in crate::native) use choices::Choices;
pub(in crate::native) use registries::Timers;

use super::politics::decisions::Decisions;
use super::{Array, COUNTRY, CaptureHour, Country, Game, Result, Rva, Snapshot};
use engine_events::cevent_scope as scope;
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

const EVENT: Rva = Rva(0x446ee00);
const EVENT_TOKEN: usize = 0x18;
const OPTIONS: usize = 0x360;
const SCOPE: Rva = Rva(0x446f0e0);
const REGION: Rva = Rva(0x43a6f80);
const REGION_ID: usize = 0x48;

#[cfg(target_arch = "x86_64")]
#[derive(Default)]
pub(super) struct Observer {
    candidates: candidates::Observer,
    dispatch: dispatch::Observer,
    effects: effects::Observer,
    lifecycle: lifecycle::Observer,
    registries: registries::Observer,
    territory: territory::Observer,
    war: war::Observer,
    produced: u64,
}

#[cfg(target_arch = "x86_64")]
impl Observer {
    pub(super) fn hit(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> Result<Vec<Choice>> {
        use engine_sites::linux as sites;
        let mut choices = if sites::windows::SITES.contains(&site) {
            self.dispatch.hit(game, state, regs, site, self.war.inside())?
        } else if sites::war::SITES.contains(&site) {
            self.war.hit(game, state, regs, site)?
        } else if sites::territory::SITES.contains(&site) {
            self.territory.hit(game, state, regs, site, &mut self.war)?
        } else if sites::registries::SITES.contains(&site) {
            self.registries.hit(game, state, regs, site)?
        } else if sites::candidates::SITES.contains(&site) {
            self.candidates.hit(game, state, regs, site)?
        } else {
            let mut decisions = if sites::effects::SITES.contains(&site) {
                self.effects.hit(game, state, regs, site)?
            } else {
                self.lifecycle.hit(game, state, regs, site)?
            };
            self.war.attribute(site, &mut decisions);
            decisions
        };
        self.dispatch.interleave(&mut choices);
        self.produced = self.produced.checked_add(choices.len() as u64)
            .ok_or("native event observation count overflow")?;
        Ok(choices)
    }

    pub(super) fn finish(&mut self) -> (u64, Result<()>, Vec<replay_data::event_feed_rows::EventPresentation>) {
        let produced = std::mem::take(&mut self.produced);
        let presentations = self.dispatch.take_presentations();
        let status = if self.dispatch.settled()
            && self.candidates.settled()
            && self.effects.settled()
            && self.lifecycle.settled()
            && self.registries.settled()
            && self.war.settled()
            && self.territory.settled()
        {
            Ok(())
        } else {
            *self = Self::default();
            Err("native event observation did not settle before the hour ended")
        };
        (produced, status, presentations)
    }
}

pub(super) struct World<'a> {
    game: &'a Game,
    countries: ccountry::Reader<'a, Game>,
}

impl Game {
    pub(super) fn feed(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        capture: CaptureHour<'_>,
        snapshot: &mut Snapshot,
    ) {
        let CaptureHour { hour, full, .. } = capture;
        let mut row = Row {
            read_hour: hour,
            coverage: EventFeedCoverage::Partial,
            windows: Recorded::Value(EventWindows::default()),
            ..Row::default()
        };
        let decisions = countries
            .iter()
            .map(|&country| Decisions::read(self, country))
            .collect::<Vec<_>>();
        let mut timers = self.timer_ids();
        let mut current = self.decision_ids();
        if capture.previous.is_none() {
            *timers = Timers::default();
            *current = Default::default();
        }
        let result = self
            .array(state, cgame_state::COUNTRIES, 8)
            .and_then(|slots| {
                let world = World {
                    game: self,
                    countries: self.country_reader(slots, links)?,
                };
                world.registries(state, &mut row)?;
                let mut baseline = timers.baseline();
                let mut labels = current.baseline();
                for (&country, status) in countries.iter().zip(&decisions) {
                    let target = world.owner(country.pointer, country.id)?;
                    let begin = Position::of(&row);
                    if let Err(reason) =
                        world.timers(country, target, &timers, &mut baseline, &mut row)
                    {
                        begin.restore(&mut row);
                        let event = state_event(&row, target, Change::DelayedRefused);
                        store(
                            &mut row,
                            event,
                            event.script.unwrap(),
                            reason.as_bytes(),
                            &[],
                        )?;
                    }
                    let begin = Position::of(&row);
                    let result = status
                        .as_ref()
                        .map_err(|&reason| reason)
                        .and_then(|status| {
                            world.decision_baseline(
                                country,
                                target,
                                status,
                                &current,
                                &mut labels,
                                &mut row,
                            )
                        });
                    if let Err(reason) = result {
                        begin.restore(&mut row);
                        decisions::refuse(&mut row, target, reason)?;
                    }
                }
                *timers = baseline;
                *current = labels;
                Ok(())
            });
        drop(timers);
        drop(current);
        if let Err(reason) = result {
            row.events.clear();
            row.script_scopes.clear();
            row.script_tokens.clear();
            row.failure = Some(reason.as_bytes().to_vec());
            row.script_refusals = DECISION_FAMILY_REFUSALS;
        }
        Decisions::publish(self, state, links, decisions, hour, full, snapshot);
        snapshot.tables.push(TableRows::EventFeedHistory(vec![row]));
    }
}

struct Position {
    events: usize,
    tokens: usize,
    scopes: usize,
}

impl Position {
    fn of(row: &Row) -> Self {
        Self {
            events: row.events.len(),
            tokens: row.script_tokens.len(),
            scopes: row.script_scopes.len(),
        }
    }

    fn restore(self, row: &mut Row) {
        row.events.truncate(self.events);
        row.script_tokens.truncate(self.tokens);
        row.script_scopes.truncate(self.scopes);
    }
}

impl<'a> World<'a> {
    pub(super) fn read(game: &'a Game, state: usize) -> Result<Self> {
        Ok(Self {
            game,
            countries: game.country_reader(
                game.array(state, cgame_state::COUNTRIES, 8)?,
                game.array(state, cgame_state::COUNTRY_LINKS, 4)?,
            )?,
        })
    }

    fn owner(&self, pointer: usize, reference: u32) -> Result<Identity> {
        self.game
            .check(pointer, COUNTRY, "native event country type mismatch")?;
        Ok(Identity {
            reference,
            id: self.game.field(pointer, ccountry::ID)?,
            instance: self.game.field(pointer, ccountry::SURRENDER_TARGET)?,
        })
    }

    pub(super) fn country(&self, reference: u32) -> Result<(Identity, usize)> {
        let country = if reference == 0 {
            self.countries.reserved()?
        } else {
            self.countries.resolve(reference)?
        };
        let identity = self.owner(country.pointer, reference)?;
        if identity.id != country.id {
            return Err("native event country changed during capture");
        }
        Ok((identity, country.pointer))
    }

    #[cfg(target_arch = "x86_64")]
    fn country_object(&self, object: usize) -> Result<Identity> {
        let (identity, canonical) = self.country(self.game.field(object, ccountry::ID)?)?;
        if canonical != object {
            return Err("native event country differs from its canonical object");
        }
        Ok(identity)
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
            scope: SCOPE,
            region: REGION,
            region_id: REGION_ID,
        };
        let mut nodes = vec![scope::Node::default(); 4];
        loop {
            let mut index = vec![scope::IndexSlot::default(); nodes.len() * 2];
            let graph = scope::copy_graph_with(
                self.game,
                layout,
                |key| self.game.image.at(key),
                root,
                &mut nodes,
                &mut index,
            );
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
                    Scope::capture(node.operands, |reference| {
                        let (identity, object) = self.country(reference).ok()?;
                        Some((identity.id, self.names(object)))
                    })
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
}

fn state_event(row: &Row, target: Identity, change: Change) -> Event {
    state_change(row.read_hour, target, change)
}

fn state_change(hour: i32, target: Identity, change: Change) -> Event {
    Event {
        sequence: 0,
        generation: 0,
        hour,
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
