mod damage;
mod units;

use super::{Batch, NuclearStrikeRow, Result};
use crate::native::game::{
    COUNTRY, CURRENT_DATE, CURRENT_GAME, Game, STATE,
    air::PROVINCE_CONTROLLER,
    feed::World,
    politics::WAR_SUPPORT,
    progress::{COUNTRY_NUKES, NUKE},
};
use damage::{Building, Wing};
use engine_events::cnuke;
use engine_native::{ccountry, cgame_state, cstate};
use engine_sites::{
    Rva,
    linux::{
        NUCLEAR_BUILDING, NUCLEAR_BUILDING_END, NUCLEAR_IMPACT, NUCLEAR_SUPPORT,
        NUCLEAR_SUPPORT_END, NUCLEAR_UNITS, NUCLEAR_UNITS_END, NUCLEAR_WING, NUCLEAR_WING_END,
        NUCLEAR_WINGS_END,
    },
};
use libc::user_regs_struct as Registers;
use replay_data::rows::{
    NuclearEquipmentLoss, NuclearStrikePart as Part, NuclearStrikeRefusal, NuclearWarSupport,
};
use std::collections::BTreeMap;
use units::Units;

const PROVINCE_STATE: usize = 0xe0;
const STATE_ID: usize = 0x48;

pub(super) struct Impact {
    row: NuclearStrikeRow,
    nuke: usize,
    province: usize,
    state: usize,
    stack: u64,
    phase: Phase,
    equipment: BTreeMap<(u32, bool, u64), i64>,
}

enum Phase {
    Support,
    SupportEnd(Result<(usize, NuclearWarSupport)>),
    Targets,
    UnitsEnd(Result<Units>),
    Wings,
    WingEnd(Result<Option<Wing>>),
    BuildingEnd(Result<Building>),
}

impl Phase {
    fn sites(&self) -> [Rva; 2] {
        match self {
            Self::Support => [NUCLEAR_SUPPORT, NUCLEAR_BUILDING],
            Self::SupportEnd(_) => [NUCLEAR_SUPPORT_END, NUCLEAR_BUILDING],
            Self::Targets => [NUCLEAR_UNITS, NUCLEAR_BUILDING],
            Self::UnitsEnd(_) => [NUCLEAR_UNITS_END, NUCLEAR_BUILDING],
            Self::Wings => [NUCLEAR_WINGS_END, NUCLEAR_WING],
            Self::WingEnd(_) => [NUCLEAR_WINGS_END, NUCLEAR_WING_END],
            Self::BuildingEnd(_) => [NUCLEAR_UNITS, NUCLEAR_BUILDING_END],
        }
    }
}

impl Batch {
    pub(in crate::native) fn hit(
        &mut self,
        game: &Game,
        regs: &Registers,
        state: usize,
        site: Rva,
    ) -> [Rva; 2] {
        if self.failure.is_none() {
            let result = if site == NUCLEAR_IMPACT && self.impact.is_none() {
                Impact::read(game, regs, state).map(|impact| self.impact = Some(impact))
            } else if let Some(impact) = &mut self.impact {
                impact.observe(game, regs, site)
            } else {
                Err("native nuclear damage outside a strike")
            };
            if let Err(reason) = result {
                self.failure = Some(reason);
            }
        }
        self.impact
            .as_ref()
            .map_or_else(|| Phase::Targets.sites(), |impact| impact.phase.sites())
    }

    pub(in crate::native) fn notify(&mut self, game: &Game, regs: &Registers) {
        let result = self
            .impact
            .take()
            .ok_or("native strike notification without impact")
            .and_then(|impact| impact.finish(game, regs));
        match result {
            Ok(row) => self.rows.push(row),
            Err(reason) => {
                self.failure.get_or_insert(reason);
            }
        }
    }
}

impl Impact {
    fn read(game: &Game, regs: &Registers, state: usize) -> Result<Self> {
        let nuke = regs.rdi as usize;
        let province = regs.rsi as usize;
        let world = World::read(game, state)?;
        let country = game.pointer(nuke, cnuke::COUNTRY)?;
        let (launcher, pointer) = world.country(game.field(country, ccountry::ID)?)?;
        let roster = game.array(country, COUNTRY_NUKES, cnuke::STRIDE)?;
        let nuke_type = game.field(nuke, cnuke::TYPE)?;
        if pointer != country
            || roster.element(nuke_type, cnuke::STRIDE) != Some(nuke)
            || nuke as u64 != regs.r14
            || game.pointer(game.site(CURRENT_GAME)?, 0)? != state
        {
            return Err("native nuclear strike launcher mismatch");
        }
        cnuke::decode_row(
            &game.field::<[u8; cnuke::STRIDE]>(nuke, 0)?,
            game.site(NUKE)? as u64,
            country,
            launcher.id,
            nuke_type,
        )?;
        let provinces = game.array(state, cgame_state::PROVINCES, 8)?;
        let province_id = game.province_id(province, provinces)?;
        let target = game.pointer(province, PROVINCE_STATE)?;
        let (target_id, owner) = if target == 0 {
            (0, 0)
        } else {
            game.check(target, STATE, "native nuclear strike target state mismatch")?;
            let id = game.field(target, STATE_ID)?;
            let states = game.array(state, cgame_state::STATES, 8)?;
            let slot = states
                .element(id, 8)
                .ok_or("native strike state outside roster")?;
            if game.pointer(slot, 0)? != target {
                return Err("native nuclear strike state identity mismatch");
            }
            (id, game.field(target, cstate::OWNER)?)
        };
        Ok(Self {
            row: NuclearStrikeRow {
                hour: game.field(state, CURRENT_DATE + 8)?,
                launcher,
                nuke_type,
                province: province_id,
                state: target_id,
                owner: world.country(owner)?.0,
                controller: game.field(province, PROVINCE_CONTROLLER)?,
                ..Default::default()
            },
            nuke,
            province,
            state,
            stack: regs.rsp,
            phase: Phase::Support,
            equipment: BTreeMap::new(),
        })
    }

    fn refuse(&mut self, part: Part, reason: &'static str) -> Result<()> {
        if let Some(refusal) = self
            .row
            .refusals
            .iter_mut()
            .find(|r| r.part == part && r.reason == reason.as_bytes())
        {
            refusal.count = refusal
                .count
                .checked_add(1)
                .ok_or("native strike refusal count overflow")?;
        } else {
            self.row.refusals.push(NuclearStrikeRefusal {
                part,
                reason: reason.as_bytes().to_vec(),
                count: 1,
            });
        }
        Ok(())
    }

    fn observe(&mut self, game: &Game, regs: &Registers, site: Rva) -> Result<()> {
        let phase = std::mem::replace(&mut self.phase, Phase::Targets);
        self.phase = match (phase, site) {
            (Phase::Support, NUCLEAR_SUPPORT) => {
                let country = regs.rdi as usize;
                Phase::SupportEnd(support(game, country).map(|row| (country, row)))
            }
            (Phase::SupportEnd(before), NUCLEAR_SUPPORT_END) => {
                let result = before.and_then(|(country, mut row)| {
                    if country != regs.rbx as usize
                        || game.field::<u32>(country, ccountry::ID)? != row.country
                    {
                        return Err("native strike support target changed");
                    }
                    row.after_raw = game.field(country, WAR_SUPPORT)?;
                    Ok(row)
                });
                match result {
                    Ok(row) => self.row.war_support.push(row),
                    Err(reason) => self.refuse(Part::WarSupport, reason)?,
                }
                Phase::Targets
            }
            (Phase::Targets, NUCLEAR_UNITS) if regs.rdi as usize == self.nuke => {
                Phase::UnitsEnd(Units::read(game, regs))
            }
            (Phase::UnitsEnd(before), NUCLEAR_UNITS_END) => {
                if let Err(reason) = before.and_then(|units| units.finish(game, regs, self)) {
                    self.refuse(Part::Units, reason)?;
                    self.refuse(Part::Equipment, reason)?;
                }
                Phase::Wings
            }
            (Phase::Wings, NUCLEAR_WING) => Phase::WingEnd(Wing::read(game, regs)),
            (Phase::WingEnd(before), NUCLEAR_WING_END) => {
                if let Err(reason) = before.and_then(|wing| {
                    if let Some(wing) = wing {
                        wing.finish(game, regs, self)?;
                    }
                    Ok(())
                }) {
                    self.refuse(Part::Equipment, reason)?;
                }
                Phase::Wings
            }
            (Phase::Wings, NUCLEAR_WINGS_END) => Phase::Targets,
            (Phase::Targets, NUCLEAR_BUILDING) => Phase::BuildingEnd(Building::read(game, regs)),
            (Phase::BuildingEnd(before), NUCLEAR_BUILDING_END) => {
                match before.and_then(|building| building.finish(game, regs, self.state)) {
                    Ok(Some(row)) => self.row.buildings.push(row),
                    Ok(None) => {}
                    Err(reason) => self.refuse(Part::Buildings, reason)?,
                }
                Phase::Targets
            }
            _ => return Err("native nuclear strike writers executed out of order"),
        };
        Ok(())
    }

    fn finish(mut self, game: &Game, regs: &Registers) -> Result<NuclearStrikeRow> {
        if !matches!(self.phase, Phase::Targets)
            || regs.rbp.checked_add(16) != Some(self.stack)
            || regs.rdi as usize != self.nuke
            || regs.rsi as usize != self.province
            || game.pointer(game.site(CURRENT_GAME)?, 0)? != self.state
            || game.field::<i32>(self.state, CURRENT_DATE + 8)? != self.row.hour
        {
            return Err("incomplete native nuclear strike observation");
        }
        for ((country, wing, variant), amount_raw) in self.equipment {
            if amount_raw != 0 {
                self.row.equipment.push(NuclearEquipmentLoss {
                    country,
                    wing,
                    variant,
                    amount_raw,
                });
            }
        }
        Ok(self.row)
    }
}

fn support(game: &Game, country: usize) -> Result<NuclearWarSupport> {
    game.check(
        country,
        COUNTRY,
        "native strike war support target mismatch",
    )?;
    Ok(NuclearWarSupport {
        country: game.field(country, ccountry::ID)?,
        before_raw: game.field(country, WAR_SUPPORT)?,
        ..Default::default()
    })
}
