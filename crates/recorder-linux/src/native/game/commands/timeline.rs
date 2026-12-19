use super::{
    Accepted, Actor, Mode, Origin, SPEEDS, Update,
    classes::{Shift, Step},
};
use replay_data::rows::{CombatLogEquipmentRow, PeaceSettlementRow, TableRows};
use replay_frame::frame::TableView;
use replay_recording::command_packet::{Batch, ClockAction, Event, Packet, Span};
use std::{collections::HashMap, io};

#[derive(Default)]
pub(in crate::native) struct Timing {
    ordinal: u64,
    batch: Batch,
    lost: u64,
    pub(in crate::native) interval_lost: bool,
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
    pub(in crate::native) experience: super::super::experience::Output,
    pub(in crate::native) operations: super::super::intel::completions::Output,
    pub(in crate::native) attrition: super::super::destruction::Output,
    pub(in crate::native) strikes: super::super::strikes::Output,
    pub(in crate::native) market: super::super::market::events::Output,
    pub(in crate::native) power: crate::native::game::politics::power::Output,
    pub(in crate::native) naval_results: crate::native::game::naval::sources::Output,
    pub(in crate::native) land_results: crate::native::game::land::Output,
    pub(in crate::native) air_losses: crate::native::game::air::LossOutput,
    pub(in crate::native) building_damage: crate::native::game::air::DamageOutput,
    pub(in crate::native) map_events: Option<super::Result<super::super::map_events::Batch>>,
    pub(in crate::native) choices: super::super::feed::Choices,
}

impl Timing {
    pub(in crate::native) fn active(&self) -> bool {
        self.active
    }

    pub(in crate::native) fn end_interval(&mut self) -> bool {
        let lost = std::mem::take(&mut self.interval_lost);
        self.active && !lost
    }

    pub(in crate::native) fn observe(
        &mut self,
        hour: i32,
        paused: Option<bool>,
        speed: i32,
        now: u64,
    ) {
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
        self.pending = command.clock.map(|clock| {
            (
                ClockAction {
                    qpc: now,
                    actor,
                    control: clock.control,
                    player: command.player,
                    kind: command.kind,
                },
                clock.step,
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
            let shift = Shift::between(previous.paused, previous.speed, mode.paused, mode.speed);
            if shift.fits(action.control, step) {
                action.qpc = now;
                self.batch.clock.push(action);
            }
        }
        self.mode(now, mode);
    }

    pub(super) fn apply(&mut self, now: u64, update: Update) {
        match update {
            Update::Begin(mode, kinds, roster) => {
                self.active = true;
                self.production.begin();
                self.power.begin();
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
            Update::EventBoundary {
                hour,
                at_entry,
                damage,
                produced,
                status,
                presentations,
            } => {
                self.building_damage.observe(hour, at_entry, *damage);
                self.market.boundary(hour);
                self.choices.boundary(hour, produced, status, presentations);
            }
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
            Update::Experience(reset) => self.experience.reset(reset),
            Update::Operations(operations) => self.operations.observe(*operations),
            Update::Attrition(batch) => self.attrition.observe(*batch),
            Update::CombatLosses(batch) => self.attrition.combat(*batch),
            Update::Supplemental(batch) => self.attrition.supplemental(*batch),
            Update::Strikes(batch) => self.strikes.observe(batch),
            Update::Market(batch) => self.market.observe(*batch),
            Update::MarketTick(tick) => self.market.tick(tick),
            Update::LeaseFuel(fuel) => self.market.fuel(fuel),
            Update::LeaseAction(result) => self.market.action(result),
            Update::Power(batch) => self.power.observe(*batch),
            Update::Government(change) => self.power.government(change),
            Update::Charge(change) => self.power.charge(change),
            Update::NavalResults(batch) => self.naval_results.observe(*batch),
            Update::LandResults(batch) => self.land_results.observe(*batch),
            Update::Engagements(batch) => self.land_results.engagements.observe(batch),
            Update::AirLosses(batch) => self.air_losses.observe(*batch),
            Update::MapEvents(batch) => {
                self.map_events = Some(if self.map_events.is_some() {
                    Err("multiple native map intervals before the next sample")
                } else {
                    Ok(batch)
                });
            }
            Update::Lost => {
                self.interval_lost = true;
                self.map_events = Some(Err("native map notification observation interrupted"));
                self.fuel = Default::default();
                self.experience.lost();
                self.operations.interrupt();
                self.attrition.interrupt();
                self.strikes.interrupt();
                self.market.interrupt();
                self.power.interrupt();
                self.lost += 1;
                self.pending = None;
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
        TableView::with_omissions(TableRows::PeaceSettlements(events), omitted)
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
        if self.lost != 0 {
            self.batch.mark_incomplete();
        }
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
