use super::{Accepted, Actor, Control, Mode, Origin, SPEEDS, Update, classes::Step};
use replay_data::rows::{CombatLogEquipmentRow, PeaceSettlementRow, TableRows};
use replay_frame::frame::TableView;
use replay_recording::command_packet::{Batch, ClockAction, Event, Packet, Span};
use std::{collections::HashMap, io};

#[derive(Default)]
pub(in crate::native) struct Timing {
    ordinal: u64,
    batch: Batch,
    lost: u64,
    interrupted: bool,
    active: bool,
    previous: Option<Mode>,
    pending: Option<(ClockAction, Step)>,
    actors: HashMap<i32, Actor>,
    next_id: u64,
    pub(in crate::native) pruned_equipment: Option<super::Result<Vec<CombatLogEquipmentRow>>>,
    settlements: Vec<PeaceSettlementRow>,
    missed_settlements: u64,
    pub(in crate::native) production: crate::native::game::production::deliveries::Output,
    pub(in crate::native) fuel: crate::native::game::progress::awards::Output,
    pub(in crate::native) power: crate::native::game::politics::power::Output,
    pub(in crate::native) naval_results: crate::native::game::naval::sources::Output,
    pub(in crate::native) air_losses: crate::native::game::air::LossOutput,
    pub(in crate::native) choices: super::super::feed::Choices,
}

impl Timing {
    pub(in crate::native) fn active(&self) -> bool {
        self.active
    }

    pub(in crate::native) fn observe(
        &mut self,
        hour: i32,
        paused: Option<bool>,
        speed: i32,
        now: u64,
    ) {
        // The worker timestamps actual writes to both clock fields, which may
        // already be in flight when the recorder reads its hourly snapshot.
        if self.active
            && let Some(previous) = self.previous
        {
            self.mode(now, Mode { hour, ..previous });
            return;
        }
        let Some(paused) = paused.filter(|_| SPEEDS.contains(&speed)) else {
            self.interrupted = true;
            return;
        };
        self.mode(
            now,
            Mode {
                hour,
                paused,
                speed,
            },
        );
    }

    fn mode(&mut self, now: u64, mode: Mode) {
        if !self.interrupted
            && let Some(last) = self.batch.spans.last_mut()
        {
            last.to_qpc = now;
            if last.paused == mode.paused
                && last.speed == Some(mode.speed)
                && last.hour == mode.hour
            {
                return;
            }
        }
        self.previous = Some(mode);
        self.interrupted = false;
        self.batch.spans.push(Span {
            from_qpc: now,
            to_qpc: now,
            complete: self.active,
            hour: mode.hour,
            paused: mode.paused,
            speed: Some(mode.speed),
        });
    }

    fn roster(&mut self, now: u64, players: Vec<Actor>) {
        let mut previous = std::mem::take(&mut self.actors);
        for mut actor in players {
            if let Some(old) = previous.remove(&actor.player) {
                if (old.country, &old.tag, &old.name) == (actor.country, &actor.tag, &actor.name) {
                    self.actors.insert(actor.player, old);
                    continue;
                }
                actor.id = old.id;
                actor.since_qpc = old.since_qpc;
            } else {
                self.next_id += 1;
                actor.id = self.next_id;
                actor.since_qpc = now;
            }
            actor.at_qpc = now;
            self.batch.actors.push(actor.clone());
            self.actors.insert(actor.player, actor);
        }
        self.batch
            .departures
            .extend(previous.values().map(|actor| (actor.id, now)));
    }

    fn command(&mut self, now: u64, command: Accepted) {
        self.check_mode(now, command.mode);
        self.roster(now, command.roster);
        let actor = self.actors.get(&command.player).map_or(0, |actor| actor.id);
        if let Some(player) = command.removed
            && let Some(removed) = self.actors.remove(&player)
        {
            self.batch.departures.push((removed.id, now));
        }
        self.pending = command.clock.map(|(control, step)| {
            (
                ClockAction {
                    qpc: now,
                    actor,
                    control,
                    player: command.player,
                    kind: command.kind,
                },
                step,
            )
        });
        if command.capture && command.origin != Origin::AutonomousCountry {
            self.batch.events.push(Event {
                qpc: now,
                hour: command.mode.hour,
                actor,
                player: command.player,
                kind: command.kind,
                command_country: command.target,
                origin: command.origin,
                sequence: command.sequence,
                paused: command.mode.paused,
            });
        }
    }

    fn check_mode(&mut self, now: u64, mode: Mode) {
        if self
            .previous
            .is_some_and(|last| last.paused != mode.paused || last.speed != mode.speed)
        {
            self.apply(now, Update::Lost);
        }
        self.mode(now, mode);
    }

    fn transition(&mut self, now: u64, mode: Mode) {
        if let Some(previous) = self.previous
            && let Some((mut action, step)) = self.pending.take()
        {
            let matches = match action.control {
                Control::Pause => previous.paused != mode.paused,
                Control::Speed => {
                    previous.speed != mode.speed
                        && step.fits(if mode.speed > previous.speed {
                            Step::Up
                        } else {
                            Step::Down
                        })
                }
            };
            if matches {
                action.qpc = now;
                self.batch.clock.push(action);
            }
        }
        self.mode(now, mode);
    }

    pub(super) fn apply(&mut self, now: u64, update: Update) {
        match update {
            Update::Begin(mode, kinds, roster, daily) => {
                self.active = true;
                self.production.begin(daily);
                self.power.begin(daily);
                if self.ordinal == 0 {
                    self.batch.spans.clear();
                }
                self.batch.kinds = kinds;
                self.roster(now, roster);
                self.mode(now, mode);
            }
            Update::Mode(mode) => self.transition(now, mode),
            Update::Check(mode) => self.check_mode(now, mode),
            Update::Command(command) => self.command(now, command),
            Update::Choice(choice) => self.choices.observe(choice),
            Update::Executed(mode, players) => {
                self.check_mode(now, mode);
                if let Some(players) = players {
                    self.roster(now, players);
                }
                self.pending = None;
            }
            Update::PrunedEquipment(rows) => {
                self.pruned_equipment = Some(if self.pruned_equipment.is_some() {
                    Err("multiple native combat log prunes before the next sample")
                } else {
                    rows
                });
            }
            Update::Settlement(Ok(row)) => {
                self.missed_settlements = self.missed_settlements.saturating_add(row.omitted);
                self.settlements.push(*row);
            }
            Update::Settlement(Err(reason)) => {
                self.missed_settlements = self.missed_settlements.saturating_add(1);
                eprintln!("Native peace settlement unavailable: {reason}");
            }
            Update::Production(batch) => self.production.observe(*batch),
            Update::Fuel(batch) => self.fuel.observe(*batch),
            Update::Power(batch) => self.power.observe(*batch),
            Update::NavalResults(batch) => self.naval_results.observe(*batch),
            Update::AirLosses(batch) => self.air_losses.observe(*batch),
            Update::Lost => {
                self.fuel = Default::default();
                self.power.interrupt();
                self.lost += 1;
                self.pending = None;
                if let Some(last) = self.batch.spans.last_mut() {
                    last.complete = false;
                }
            }
            Update::End => {
                if self.active
                    && let Some(last) = self.batch.spans.last_mut()
                {
                    last.to_qpc = now;
                }
                self.interrupted = true;
                self.active = false;
                self.pending = None;
            }
        }
    }

    pub(in crate::native) fn settlements(&mut self, continuous: bool) -> TableView {
        let mut events = std::mem::take(&mut self.settlements);
        let mut omitted = std::mem::take(&mut self.missed_settlements);
        if !continuous {
            omitted = omitted.saturating_add(events.len() as u64);
            events.clear();
        }
        if !self.active || (!continuous && omitted == 0) {
            return TableView::Unavailable {
                reason: "The native peace finalizer was not observed continuously during this hour"
                    .into(),
            };
        }
        let rows = TableRows::PeaceSettlements(events);
        if omitted == 0 {
            TableView::Complete(rows)
        } else {
            TableView::Truncated {
                rows,
                missing: omitted.min(u64::from(u32::MAX)) as u32,
            }
        }
    }

    pub(in crate::native) fn packet(
        &mut self,
        session: u64,
        branch: u64,
        until: Option<u64>,
    ) -> io::Result<Option<Packet>> {
        let Some(last) = self.batch.spans.last_mut() else {
            return Ok(None);
        };
        if !self.interrupted
            && let Some(end) = until
        {
            last.to_qpc = end;
        }
        let end = last.to_qpc;
        let start = self.batch.spans[0].from_qpc;
        let packet = Packet::pack(
            branch,
            session,
            branch,
            self.ordinal,
            start,
            end,
            self.lost,
            &self.batch,
        )?;
        self.batch = Batch::default();
        self.lost = 0;
        self.ordinal += 1;
        Ok(Some(packet))
    }
}
