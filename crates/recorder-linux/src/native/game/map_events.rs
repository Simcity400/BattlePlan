#[cfg(target_arch = "x86_64")]
mod units;

use super::Result;
#[cfg(target_arch = "x86_64")]
use super::{CURRENT_DATE, CURRENT_GAME, Game, air::PROVINCE_CONTROLLER};
#[cfg(target_arch = "x86_64")]
use replay_data::rows::MapEventPayload;
use replay_data::rows::{
    MapEvent, MapEventFamily as Family, MapEventFamilyHealth, MapEventFault as Fault,
    MapEventFaults, MapEventsRow, TableId, TableRows,
};
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};

#[derive(Default)]
pub(in crate::native) struct Batch {
    events: Vec<MapEvent>,
    missed: [u64; Family::COUNT],
    pub(super) air_observed: bool,
    pub(super) combat_observed: bool,
    pub(super) occupation_observed: bool,
    pub(super) weekly_observed: bool,
    no_scripted_modes: bool,
}

#[cfg(target_arch = "x86_64")]
impl Game {
    fn scripted_modes_empty(&self) -> Result<bool> {
        use engine_sites::Rva;

        const DATABASE: Rva = Rva(0x454ede0);
        const DATABASE_TYPE: Rva = Rva(0x4490418);
        const MODES: usize = 0x28;

        let database = self.pointer(self.site(DATABASE)?, 0)?;
        self.check(
            database,
            DATABASE_TYPE,
            "native scripted map mode database type mismatch",
        )?;
        Ok(self.array(database, MODES, 8)?.count == 0)
    }
}

#[cfg(target_arch = "x86_64")]
impl Batch {
    pub(super) fn begin(&mut self, game: &Game) {
        self.no_scripted_modes = game.scripted_modes_empty() == Ok(true);
    }

    pub(super) fn finish(&mut self, game: &Game) {
        self.no_scripted_modes &= game.scripted_modes_empty() == Ok(true);
    }

    pub(super) fn resistance(&mut self, game: &Game, regs: &libc::user_regs_struct, state: usize) {
        use super::{STATE, cores::STATE_PROVINCES, feed::World};
        use engine_events::map_event_sites::RESISTANCE_STATE;
        use engine_native::{cgame_state, cstate};
        use engine_native_parts::cdiplomacy_status_layout::OVERLORD;
        use engine_sites::Rva;
        use replay_data::rows::MapEventResistance;

        const RESISTANCE: Rva = Rva(0x4485bb8);
        const ACTIVITY: Rva = Rva(0x4485d20);
        const ACTIVITY_MAP_TEXT: usize = 0x358;
        const BEST_PROVINCE: usize = 0x80c;

        self.record(game, state, Family::ResistanceActivity, || {
            let resistance = regs.rdi as usize;
            let activity = regs.rsi as usize;
            game.check(resistance, RESISTANCE, "native resistance type mismatch")?;
            game.check(
                activity,
                ACTIVITY,
                "native resistance activity type mismatch",
            )?;
            let region = game.pointer(resistance, RESISTANCE_STATE)?;
            game.check(region, STATE, "native resistance state type mismatch")?;
            if region.checked_add(cstate::RESISTANCE) != Some(resistance) {
                return Err("native resistance state mismatch");
            }
            let index = game.field::<i32>(region, BEST_PROVINCE)?.max(0) as u32;
            let locations = game.array(region, STATE_PROVINCES, 8)?;
            let slot = locations
                .element(index, 8)
                .ok_or("native resistance province missing")?;
            let provinces = game.array(state, cgame_state::PROVINCES, 8)?;
            let owner = game.field(region, cstate::OWNER)?;
            let (_, country) = World::read(game, state)?.country(owner)?;
            let row = MapEventResistance {
                province: game.province_id(game.pointer(slot, 0)?, provinces)?,
                controller: game.field(region, cstate::CONTROLLER)?,
                overlord: game.field(game.diplomacy(country)?, OVERLORD)?,
                key: game.text(activity + ACTIVITY_MAP_TEXT)?,
            };
            Ok(Some(MapEventPayload::ResistanceActivity(row)))
        });
    }

    pub(super) fn landing(&mut self, game: &Game, regs: &libc::user_regs_struct, state: usize) {
        use replay_data::rows::MapEventParadrop;
        self.record(game, state, Family::ParadropLanding, || {
            let provinces = game.array(state, engine_native::cgame_state::PROVINCES, 8)?;
            let landing = MapEventParadrop {
                province: game.province_id(regs.rdi as usize, provinces)?,
                country: engine_events::map_event_sites::reference(game, regs.rsi as usize)?,
                lost: regs.rdx as u8 != 0,
                fog: game.field::<u8>(game.site(super::equipment::FOG_OF_WAR)?, 0)? != 0,
            };
            Ok(Some(MapEventPayload::ParadropLanding(landing)))
        });
    }

    pub(super) fn interrupted(&mut self) {
        self.missed[Family::BuildingDamage.index()] += 1;
    }

    pub(super) fn bombardment(&mut self, game: &Game, regs: &libc::user_regs_struct, state: usize) {
        use engine_sites::linux::{BUILDING_DAMAGE_RETURNS, CRITICAL_BOMBARDMENT_RETURN};
        use replay_data::rows::MapEventCriticalBombardment;

        self.record(game, state, Family::CriticalShoreBombardment, || {
            let caller = game.pointer(regs.rsp as usize, 0)?;
            match game.image.which(caller) {
                Some(CRITICAL_BOMBARDMENT_RETURN) => {}
                Some(site) if BUILDING_DAMAGE_RETURNS.contains(&site) => return Ok(None),
                _ => return Err("unknown native bombardment caller"),
            }
            let provinces = game.array(state, engine_native::cgame_state::PROVINCES, 8)?;
            let province = game.province_id(regs.r15 as usize, provinces)?;
            Ok(Some(MapEventPayload::CriticalShoreBombardment(
                MapEventCriticalBombardment { province },
            )))
        });
    }

    pub(super) fn notification(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        state: usize,
    ) {
        self.record(game, state, Family::BuildingDamage, || {
            building(game, regs, state)
        });
    }

    fn record(
        &mut self,
        game: &Game,
        state: usize,
        family: Family,
        read: impl FnOnce() -> Result<Option<MapEventPayload>>,
    ) {
        let event = read().and_then(|payload| {
            if let Some(payload) = payload {
                if game.pointer(game.site(CURRENT_GAME)?, 0)? != state {
                    return Err("native map notification changed world");
                }
                self.events.push(MapEvent {
                    sequence: 0,
                    hour: game.field(state, CURRENT_DATE + 8)?,
                    payload,
                });
            }
            Ok(())
        });
        if event.is_err() {
            self.missed[family.index()] += 1;
        }
    }
}

#[cfg(target_arch = "x86_64")]
fn building(
    game: &Game,
    regs: &libc::user_regs_struct,
    state: usize,
) -> Result<Option<MapEventPayload>> {
    use super::{
        BUILDING,
        buildings::{OWNER, construction::Locations},
        cores::STATE_PROVINCES,
    };
    use engine_events::map_event_sites;
    use engine_native::{cbuilding, cgame_state, cprovince::buildings};
    use replay_data::rows::{MapEventBuildingDamage, MapEventBuildingReason};

    let building = regs.rdi as usize;
    let Some(reason) = map_event_sites::building_reason(
        game,
        building,
        regs.rsi as usize,
        regs.rdx as i16,
        regs.rcx as i64,
        regs.r8 as u8,
        regs.r9 as u8,
    )?
    else {
        return Ok(None);
    };
    game.check(
        building,
        BUILDING,
        "native map notification building type mismatch",
    )?;
    let map = Locations {
        states: game.array(state, cgame_state::STATES, 8)?,
        provinces: game.array(state, cgame_state::PROVINCES, 8)?,
    };
    let (target, _) = map.target(game, game.pointer(building, OWNER)?)?;
    let province = match target.flags & (buildings::PROVINCE_FLAG | buildings::STATE_FLAG) {
        buildings::STATE_FLAG => {
            let slot = map
                .states
                .element(target.location, 8)
                .ok_or("native map notification state missing")?;
            let provinces = game.array(game.pointer(slot, 0)?, STATE_PROVINCES, 8)?;
            provinces.element(0, 8)
        }
        buildings::PROVINCE_FLAG => map.provinces.element(target.location, 8),
        _ => return Err("native map notification building scope invalid"),
    };
    let province = game.pointer(
        province.ok_or("native map notification province missing")?,
        0,
    )?;
    let damage = MapEventBuildingDamage {
        province: game.province_id(province, map.provinces)?,
        controller: game.field(province, PROVINCE_CONTROLLER)?,
        building_type: game.field(building, cbuilding::TYPE_ID)?,
        reason: MapEventBuildingReason::from_native(reason)
            .ok_or("unknown native building notification reason")?,
    };
    Ok(Some(MapEventPayload::BuildingDamage(damage)))
}

#[derive(Default, Clone, Copy)]
struct Eligibility {
    no_fakes: bool,
    no_guns: bool,
    captures_unallocated: bool,
}

#[derive(Default)]
pub(in crate::native) struct Ledger {
    epoch: u64,
    sequence: u64,
    missed: [u64; Family::COUNT],
    previous: Option<i32>,
    eligibility: Eligibility,
}

impl Ledger {
    pub(in crate::native) fn assemble(
        &mut self,
        frame: &mut FrameInput,
        continuous: bool,
        opening: bool,
        received: Option<Result<Batch>>,
        units_accounted: bool,
        captures_unallocated: bool,
    ) {
        let current = Eligibility {
            no_fakes: matches!(frame.sampled_rows(TableId::Divisions),
                Some(TableRows::Divisions(rows)) if rows.iter().all(|row| row.reveal_skip == 0)),
            no_guns: matches!(frame.sampled_rows(TableId::RailwayGunCounterInputs),
                Some(TableRows::RailwayGunCounterInputs(rows)) if rows.is_empty()),
            captures_unallocated,
        };
        let old = std::mem::replace(&mut self.eligibility, current);
        let absent = Eligibility {
            no_fakes: units_accounted && old.no_fakes && current.no_fakes,
            no_guns: units_accounted && old.no_guns && current.no_guns,
            captures_unallocated: old.captures_unallocated && current.captures_unallocated,
        };
        let previous = self.previous.take();
        let batch = if opening {
            received.unwrap_or_else(|| Ok(Batch::default()))
        } else if continuous {
            received.unwrap_or(Err("native map notifications were not observed"))
        } else {
            Err("native map notifications require a continuous observed hour")
        };
        let previous = previous.filter(|_| !opening);
        let result = batch.and_then(|batch| self.interval(frame, previous, batch, absent));
        let index = TableId::MapEvents.index();
        frame.tables[index] = TableInput::Sampled(match result {
            Ok(rows) => TableView::Complete(rows),
            Err(reason) => TableView::Unavailable {
                reason: reason.into(),
            },
        });
        frame.metrics.table_ns[index] = READ_TIME_NOT_RECORDED;
    }

    fn interval(
        &mut self,
        frame: &FrameInput,
        previous: Option<i32>,
        mut batch: Batch,
        absent: Eligibility,
    ) -> Result<TableRows> {
        let hour = frame.hour;
        let start = previous.and_then(|last| last.checked_add(1)) != Some(hour);
        if start {
            self.epoch = self
                .epoch
                .checked_add(1)
                .ok_or("native map event epoch overflow")?;
            self.missed = [0; Family::COUNT];
        }
        if batch.events.iter().any(|event| event.hour != hour) {
            return Err("native map notification belongs to another hour");
        }
        let first_sequence = self
            .sequence
            .checked_add(1)
            .ok_or("native map event id overflow")?;
        let next_sequence = first_sequence
            .checked_add(batch.events.len() as u64)
            .ok_or("native map event id overflow")?;
        for (sequence, event) in (first_sequence..next_sequence).zip(&mut batch.events) {
            event.sequence = sequence;
        }
        self.sequence = next_sequence - 1;
        self.previous = Some(hour);
        let health = Family::ALL.map(|family| {
            let mut faults = MapEventFaults::default();
            let empty = || {
                !batch
                    .events
                    .iter()
                    .any(|event| event.payload.family() == family)
            };
            let observed = match family {
                Family::CriticalShoreBombardment => batch.combat_observed,
                Family::ParadropLanding => batch.air_observed,
                Family::ResistanceActivity => hour.rem_euclid(24) != 0 || batch.occupation_observed,
                Family::BuildingDamage => {
                    batch.air_observed
                        && batch.combat_observed
                        && (hour.rem_euclid(24) != 0 || batch.weekly_observed)
                        && frame.sampled_rows(TableId::BuildingBombingDamage).is_some()
                }
                Family::ScriptedMapRefresh => batch.no_scripted_modes,
                Family::FakeDivisionRevealed => absent.no_fakes && empty(),
                Family::RailwayGunOverrun => absent.no_guns && empty(),
                Family::GeneralCaptured => absent.captures_unallocated && empty(),
            };
            if !observed {
                faults.insert(Fault::Unavailable);
            }
            let installed = observed
                || matches!(
                    family,
                    Family::BuildingDamage
                        | Family::GeneralCaptured
                        | Family::RailwayGunOverrun
                        | Family::FakeDivisionRevealed
                );
            let index = family.index();
            self.missed[index] = self.missed[index].saturating_add(batch.missed[index]);
            if batch.missed[index] != 0 {
                faults.insert(Fault::Read);
            }
            MapEventFamilyHealth::for_interval(
                installed,
                installed,
                start,
                faults,
                self.missed[index],
            )
        });
        Ok(TableRows::MapEvents(vec![MapEventsRow {
            epoch: self.epoch,
            from_hour: hour.saturating_sub(1),
            to_hour: hour,
            first_sequence,
            next_sequence,
            health,
            events: batch.events,
        }]))
    }
}
