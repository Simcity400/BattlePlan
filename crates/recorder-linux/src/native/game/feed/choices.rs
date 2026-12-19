use super::{Event, Recorded, Result, Scope, Snapshot, Source, TableRows, store};
#[cfg(target_arch = "x86_64")]
use super::{OPTIONS, Script, World};
use replay_data::event_feed_rows::{
    EventFeedCounts, EventPresentation, VerdictEntry, WindowVerdict,
};
use std::io;

pub(in crate::native::game) struct Choice {
    pub(super) event: Event,
    pub(super) token: Vec<u8>,
    pub(super) scopes: Vec<Scope>,
    pub(super) verdict: Option<WindowVerdict>,
}

impl Choice {
    pub(super) fn plain(event: Event) -> Self {
        Self {
            event,
            token: Vec::new(),
            scopes: Vec::new(),
            verdict: None,
        }
    }
}

#[cfg(target_arch = "x86_64")]
impl World<'_> {
    pub(super) fn executing_option(
        &self,
        regs: &libc::user_regs_struct,
        hour: i32,
    ) -> Result<Choice> {
        const OPTION_INSTANCE: usize = 0x24;
        const OPTION_DEFINITION: usize = 0x28;
        const OPTION_ACTOR: usize = 0x30;
        const OPTION_SCOPE: usize = 0x38;
        const OPTION_ORDINAL: usize = 0xe8;
        const OPTION_COMMAND: engine_sites::Rva = engine_sites::Rva(0x44d4ba0);
        let command = regs.r15 as usize;
        self.game.check(
            command,
            OPTION_COMMAND,
            "native event option command type mismatch",
        )?;
        if command.checked_add(OPTION_SCOPE) != Some(regs.rbx as usize) {
            return Err("native event option scope mismatch");
        }
        let game = self.game;
        let handle: u64 = game.field(command, OPTION_DEFINITION)?;
        let object = regs.r14 as usize;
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
        let scopes = self.scopes(command + OPTION_SCOPE)?;
        let target = self.country(scopes[0].country)?.0;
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
        })
    }
}

struct Boundary {
    hour: i32,
    through: usize,
    status: Result<()>,
    presentations: Vec<EventPresentation>,
}

impl Boundary {
    fn verify(&self, hour: i32, ready: usize) -> Result<()> {
        self.status?;
        if self.hour != hour || self.through != ready {
            return Err("native event boundary differs from the sampled hour");
        }
        if self
            .presentations
            .iter()
            .any(|window| window.native_hour.is_some_and(|at| at > hour))
        {
            return Err("native event presentation is later than its supplying hour");
        }
        Ok(())
    }
}

#[derive(Default)]
pub(in crate::native) struct Choices {
    pending: Vec<Result<Choice>>,
    boundary: Option<Boundary>,
    counts: EventFeedCounts,
}

fn count(total: &mut u64, amount: usize) -> io::Result<()> {
    *total = total
        .checked_add(amount as u64)
        .ok_or_else(|| io::Error::other("native event count overflow"))?;
    Ok(())
}

impl Choices {
    pub(in crate::native::game) fn observe(&mut self, choice: Result<Choice>) {
        self.pending.push(choice);
    }

    pub(in crate::native::game) fn boundary(
        &mut self,
        hour: i32,
        produced: u64,
        status: Result<()>,
        presentations: Vec<EventPresentation>,
    ) {
        let boundary = self.boundary.get_or_insert_with(|| Boundary {
            hour,
            through: 0,
            status: Ok(()),
            presentations: Vec::new(),
        });
        let delivered = self.pending[boundary.through..]
            .iter()
            .filter(|choice| choice.is_ok())
            .count();
        let delivery = if boundary.hour != hour {
            Err("native event observation crossed an unsampled hour")
        } else if produced != delivered as u64 {
            Err("native event delivery count differs from collector")
        } else {
            Ok(())
        };
        boundary.status = boundary.status.and(status).and(delivery);
        boundary.through = self.pending.len();
        boundary.presentations.extend(presentations);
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
        let ready = self
            .pending
            .iter()
            .take_while(|choice| !matches!(choice, Ok(value) if value.event.hour > row.read_hour))
            .count();
        let collected = self.boundary.is_some();
        let mut presentations = Vec::new();
        if let Some(boundary) = self.boundary.take() {
            if let Err(reason) = boundary.verify(row.read_hour, ready) {
                row.failure
                    .get_or_insert_with(|| reason.as_bytes().to_vec());
            }
            presentations = boundary.presentations;
        }
        let mut rejected = 0;
        for choice in self.pending.drain(..ready) {
            match choice {
                Ok(choice) => {
                    let event = choice.event;
                    if let Some(verdict) = choice.verdict {
                        verdicts.push((row.events.len() - baseline, verdict));
                    } else if matches!(event.source, Source::ScriptEvent | Source::NewsEvent) {
                        row.failure.get_or_insert_with(|| {
                            b"native event window decision missing".to_vec()
                        });
                    }
                    if let Some(script) = event.script {
                        store(row, event, script, &choice.token, &choice.scopes)
                            .map_err(io::Error::other)?;
                    } else {
                        row.events.push(event);
                    }
                }
                Err(reason) => {
                    rejected += 1;
                    row.failure
                        .get_or_insert_with(|| reason.as_bytes().to_vec());
                }
            }
        }
        count(&mut self.counts.rejected, rejected)?;
        count(&mut self.counts.acquired, baseline)?;
        count(&mut self.counts.acquired, ready - rejected)?;
        row.events.rotate_left(baseline);
        row.generation = branch;
        for event in &mut row.events {
            count(&mut self.counts.settled, 1)?;
            event.generation = branch;
            event.sequence = self.counts.settled;
        }
        row.counts = Some(self.counts);
        if self.counts.settled != self.counts.acquired {
            return Err(io::Error::other("native event publication count differs"));
        }
        let complete = collected && continuous && row.failure.is_none();
        if complete {
            row.coverage = super::EventFeedCoverage::Complete;
        }
        if let Recorded::Value(windows) = &mut row.windows {
            if collected {
                windows.presentations = presentations;
                let reason = row
                    .failure
                    .as_deref()
                    .unwrap_or(b"native event observation interrupted");
                windows.presentations_unrecorded = (!complete).then(|| reason.to_vec());
            }
            if !verdicts.is_empty() || complete {
                windows.verdicts = Ok(verdicts
                    .into_iter()
                    .map(|(index, verdict)| VerdictEntry {
                        sequence: row.events[index].sequence,
                        verdict,
                    })
                    .collect());
            } else if collected && let Some(reason) = &windows.presentations_unrecorded {
                windows.verdicts = Err(reason.clone());
            }
        }
        row.intern_tokens()
    }
}
