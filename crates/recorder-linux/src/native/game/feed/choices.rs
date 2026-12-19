use super::{
    Event, Game, OPTIONS, Recorded, Result, Scope, Script, Snapshot, Source, TableRows, World,
    store,
};
use engine_native::creference_registry::resolve_linux;
use replay_data::event_feed_rows::random::{scope_counter, scope_seed, scoped_draw};
use replay_data::event_feed_rows::{EventPresentation, VerdictEntry, WindowVerdict};
use std::io;

const DECISION_ACTOR: usize = 0x24;
const DECISION_DEFINITION: usize = 0x28;
const TARGET_COUNTRY: usize = 0x28;
const NUMERIC_TARGET: usize = 0x2c;
const TARGETED_DEFINITION: usize = 0x30;
const OPTION_INSTANCE: usize = 0x24;
const OPTION_DEFINITION: usize = 0x28;
const OPTION_ACTOR: usize = 0x30;
const OPTION_SCOPE: usize = 0x38;
const OPTION_ORDINAL: usize = 0xe8;

pub(in crate::native::game) struct Choice {
    pub(super) event: Event,
    pub(super) token: Vec<u8>,
    pub(super) scopes: Vec<Scope>,
    pub(super) verdict: Option<Result<WindowVerdict>>,
    pub(super) presentation: Option<Result<Box<EventPresentation>>>,
}

impl Choice {
    pub(in crate::native::game) fn read(
        game: &Game,
        state: usize,
        command: usize,
        class: &str,
        hour: i32,
    ) -> Option<Result<Self>> {
        let world = || World::read(game, state);
        Some(match class {
            "CSelectDecisionCommand" => {
                world().and_then(|world| world.decision(command, hour, false))
            }
            "CSelectTargetedDecisionCommand" => {
                world().and_then(|world| world.decision(command, hour, true))
            }
            "CSelectEventOptionCommand" => {
                world().and_then(|world| world.event_option(command, hour))
            }
            _ => return None,
        })
    }
}

impl World<'_> {
    fn decision(&self, command: usize, hour: i32, targeted: bool) -> Result<Choice> {
        let game = self.game;
        let actor = self.country(game.field(command, DECISION_ACTOR)?)?.0;
        let offset = if targeted {
            TARGETED_DEFINITION
        } else {
            DECISION_DEFINITION
        };
        let definition = game.pointer(command, offset)?;
        let token = game.decision_token(definition)?;
        let mut script = Script::default();
        let mut target = self.country(0)?.0;
        if targeted {
            let reference: u32 = game.field(command, TARGET_COUNTRY)?;
            script.country_target = Some(reference);
            if reference as i32 > 0 {
                target = self.country(reference)?.0;
            } else {
                script.numeric_target = Some(game.field(command, NUMERIC_TARGET)?);
            }
        }
        Ok(Choice {
            event: Event {
                sequence: 0,
                generation: 0,
                hour,
                source: Source::DecisionSelected,
                actor,
                target,
                cause: Recorded::NotRecorded,
                script: Some(script),
            },
            token,
            scopes: Vec::new(),
            verdict: None,
            presentation: None,
        })
    }

    fn event_option(&self, command: usize, hour: i32) -> Result<Choice> {
        let game = self.game;
        let handle: u64 = game.field(command, OPTION_DEFINITION)?;
        let object =
            resolve_linux(game, &game.image, handle)?.ok_or("native option event missing")?;
        let (definition, token) = self.definition(object)?;
        if definition.kind != handle as u32 || definition.id != (handle >> 32) as u32 {
            return Err("native option event handle mismatch");
        }
        let option: i32 = game.field(command, OPTION_ORDINAL)?;
        let options = game.array(object, OPTIONS, 8)?;
        if options.count == 0 || option >= options.count as i32 {
            return Err("native option outside event roster");
        }
        let actor = self.country(game.field(command, OPTION_ACTOR)?)?.0;
        let mut scopes = self.scopes(command + OPTION_SCOPE)?;
        let target = self.country(scopes[0].country)?.0;
        let [seed, counter] = scopes[0].random;
        let draw = scoped_draw(seed, counter) as u32;
        scopes[0].random = [scope_seed(draw), scope_counter(draw)];
        Ok(Choice {
            event: Event {
                sequence: 0,
                generation: 0,
                hour,
                source: Source::EventOption,
                actor,
                target,
                cause: Recorded::NotRecorded,
                script: Some(Script {
                    native_event: Some(definition),
                    instance: Some(game.field(command, OPTION_INSTANCE)?),
                    option: Some(option),
                    ..Script::default()
                }),
            },
            token,
            scopes,
            verdict: None,
            presentation: None,
        })
    }
}

#[derive(Default)]
pub(in crate::native) struct Choices {
    pub(in crate::native::game) watched_hour: Option<i32>,
    pending: Vec<Result<Choice>>,
    sequence: u64,
}

impl Choices {
    pub(in crate::native::game) fn observe(&mut self, choice: Result<Choice>) {
        self.pending.push(choice);
    }

    pub(in crate::native) fn assemble(
        &mut self,
        snapshot: &mut Snapshot,
        branch: u64,
        continuous: bool,
    ) -> io::Result<()> {
        let row = snapshot
            .tables
            .iter_mut()
            .find_map(|table| match table {
                TableRows::EventFeedHistory(rows) => rows.first_mut(),
                _ => None,
            })
            .ok_or_else(|| io::Error::other("native event baseline missing"))?;
        let baseline = row.events.len();
        let mut verdicts = Vec::new();
        let mut withheld = None;
        let mut presentations = Vec::new();
        let mut presentation_failure = None;
        let ready = self
            .pending
            .iter()
            .take_while(|choice| !matches!(choice, Ok(value) if value.event.hour > row.read_hour))
            .count();
        for choice in self.pending.drain(..ready) {
            match choice {
                Ok(choice) => {
                    let event = choice.event;
                    match choice.presentation {
                        Some(Ok(presentation)) => presentations.push(*presentation),
                        Some(Err(reason)) => {
                            presentation_failure.get_or_insert(reason);
                        }
                        None => {}
                    }
                    if let Some(verdict) = choice.verdict {
                        match verdict {
                            Ok(value) => verdicts.push((row.events.len() - baseline, value)),
                            Err(reason) => {
                                withheld.get_or_insert(reason);
                            }
                        }
                    }
                    store(
                        row,
                        event,
                        event.script.unwrap(),
                        &choice.token,
                        &choice.scopes,
                    )
                    .map_err(io::Error::other)?;
                }
                Err(reason) => {
                    row.failure
                        .get_or_insert_with(|| reason.as_bytes().to_vec());
                }
            }
        }
        row.events.rotate_left(baseline);
        row.generation = branch;
        for event in &mut row.events {
            self.sequence = self
                .sequence
                .checked_add(1)
                .ok_or_else(|| io::Error::other("native event sequence overflow"))?;
            event.generation = branch;
            event.sequence = self.sequence;
        }
        let watched = self.watched_hour.take() == Some(row.read_hour) && continuous;
        let observed_pass = watched && row.failure.is_none() && withheld.is_none();
        if let Recorded::Value(windows) = &mut row.windows {
            if watched || !presentations.is_empty() || presentation_failure.is_some() {
                let reason = presentation_failure.unwrap_or(
                    "Native window capture covers synchronous requests during observed script passes only",
                );
                windows.presentations = presentations;
                windows.presentations_unrecorded = Some(reason.as_bytes().to_vec());
            }
            if !verdicts.is_empty() || observed_pass {
                if let Some(reason) = withheld {
                    eprintln!(
                        "Native event window decision unavailable at hour {}: {reason}",
                        row.read_hour
                    );
                }
                windows.verdicts = Ok(verdicts
                    .into_iter()
                    .map(|(index, verdict)| VerdictEntry {
                        sequence: row.events[index].sequence,
                        verdict,
                    })
                    .collect());
            } else if let Some(reason) = withheld {
                windows.verdicts = Err(reason.as_bytes().to_vec());
            }
        }
        row.intern_tokens()
    }
}
