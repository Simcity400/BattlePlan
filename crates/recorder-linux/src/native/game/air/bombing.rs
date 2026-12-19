mod validation;
pub(in crate::native) use validation::DamageOutput;

use super::{Block, Game, Result, WING_POOL};
use crate::native::game::{
    BUILDING, BUILDING_TEMPLATE, CURRENT_DATE, CURRENT_GAME,
    buildings::{OWNER, TEMPLATE, TEMPLATE_ORDINAL, construction::Locations},
};
use engine_native::{cbuilding, cgame_state, cprovince::buildings, cstate};
use engine_native_parts::cbuilding_template;
use replay_data::rows::{BuildingBombingDamageCause as Cause, BuildingBombingDamageRow};

const PROVINCE_CONTROLLER: usize = 0x1a8;
const AIR_SOURCE: u32 = 1;
const SOURCE_WING: usize = 8;
type Body = Block<{ TEMPLATE + 8 }>;

#[derive(Default)]
pub(in crate::native) struct BuildingDamage {
    pending: Option<Pending>,
    events: Vec<BuildingBombingDamageRow>,
    failure: Option<&'static str>,
}

struct Pending {
    row: BuildingBombingDamageRow,
    state: usize,
    stack: u64,
    building: usize,
    source: usize,
    status: usize,
    template: usize,
    level: i16,
    before: i64,
}

fn health(level: i16, healthy: i16, partial: i64) -> Result<i64> {
    if level < 0 || healthy < 0 || healthy > level || partial < 0 {
        return Err("invalid native building health");
    }
    (i64::from(healthy) * cbuilding::PARTIAL_HEALTH_PER_LEVEL)
        .checked_add(partial)
        .ok_or("native building health overflow")
}

fn value(building: &Body) -> Result<i64> {
    health(
        building.field(cbuilding::LEVEL)?,
        building.field(cbuilding::HEALTHY_LEVEL)?,
        building.field(cbuilding::PARTIAL_HEALTH)?,
    )
}

impl BuildingDamage {
    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn before(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        state: usize,
    ) {
        if self.pending.is_some() {
            self.fail("nested native building damage call");
        }
        if self.failure.is_none() {
            match Pending::read(game, regs, state) {
                Ok(pending) => self.pending = Some(pending),
                Err(reason) => self.fail(reason),
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn after(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        if self.failure.is_some() {
            return;
        }
        let Some(pending) = self.pending.take() else {
            self.fail("native building damage has no entry");
            return;
        };
        match pending.finish(game, regs) {
            Ok(Some(event)) => self.events.push(event),
            Ok(None) => {}
            Err(reason) => self.fail(reason),
        }
    }
}

#[cfg(target_arch = "x86_64")]
impl Pending {
    fn read(game: &Game, regs: &libc::user_regs_struct, state: usize) -> Result<Self> {
        use engine_sites::linux::BUILDING_DAMAGE_RETURNS;
        let caller = game.image.which(game.pointer(regs.rsp as usize, 0)?);
        let cause = match BUILDING_DAMAGE_RETURNS
            .iter()
            .position(|&site| Some(site) == caller)
        {
            Some(0) => Cause::AirNaval,
            Some(1) => Cause::AirMission,
            Some(2..=4) => Cause::LandCombat,
            _ => return Err("unknown native building damage caller"),
        };
        let building = regs.rdi as usize;
        let source = regs.rcx as usize;
        let body = Body::read(game, building)?;
        if body.pointer(0)? != game.site(BUILDING)? {
            return Err("native damage building type mismatch");
        }
        let before = value(&body)?;
        let native_cause = if source != 0 && before != 0 {
            game.field(source, 0)?
        } else {
            0
        };
        Ok(Self {
            state,
            stack: regs.rsp,
            building,
            source,
            status: body.pointer(OWNER)?,
            template: body.pointer(TEMPLATE)?,
            level: body.field(cbuilding::LEVEL)?,
            before,
            row: BuildingBombingDamageRow {
                game_hour: game.field(state, CURRENT_DATE + 8)?,
                building_type: body.field(cbuilding::TYPE_ID)?,
                native_cause,
                cause,
                ..Default::default()
            },
        })
    }

    fn finish(
        mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
    ) -> Result<Option<BuildingBombingDamageRow>> {
        let body = Body::read(game, self.building)?;
        // The SysV writer has saved seven words and returns its own credited
        // amount in RAX. Health lost is measured separately on the building.
        if regs.rsp.checked_add(7 * 8) != Some(self.stack)
            || regs.rbx as usize != self.building
            || regs.r14 as usize != self.source
            || regs.r15 != regs.rax
            || game.pointer(game.site(CURRENT_GAME)?, 0)? != self.state
            || body.pointer(0)? != game.site(BUILDING)?
            || body.field::<u32>(cbuilding::TYPE_ID)? != self.row.building_type
            || body.pointer(OWNER)? != self.status
            || body.pointer(TEMPLATE)? != self.template
            || body.field::<i16>(cbuilding::LEVEL)? != self.level
        {
            return Err("native damage building changed during call");
        }
        self.row.credited_raw = regs.rax as i64;
        self.row.amount_raw = self
            .before
            .checked_sub(value(&body)?)
            .ok_or("native damage amount overflow")?;
        if self.row.amount_raw == 0 {
            return Ok(None);
        }
        self.target(game)?;
        if self.row.native_cause == AIR_SOURCE {
            let wing = game.pointer(self.source, SOURCE_WING)?;
            if wing != 0 {
                let header = Block::<{ WING_POOL + 8 }>::read(game, wing)?;
                game.wing_id(&header, header.pointer(WING_POOL)?)?;
                let country = game.wing_country(wing)?;
                self.row.attacker = (country != 0).then_some(country);
            }
        }
        Ok(Some(self.row))
    }

    fn target(&mut self, game: &Game) -> Result<()> {
        let map = Locations {
            states: game.array(self.state, cgame_state::STATES, 8)?,
            provinces: game.array(self.state, cgame_state::PROVINCES, 8)?,
        };
        let (identity, state) = map.target(game, self.status)?;
        self.row.state = state;
        let scope = identity.flags & (buildings::PROVINCE_FLAG | buildings::STATE_FLAG);
        let (locations, controller) = match scope {
            buildings::PROVINCE_FLAG => {
                self.row.province = Some(identity.location);
                (map.provinces, PROVINCE_CONTROLLER)
            }
            buildings::STATE_FLAG => (map.states, cstate::CONTROLLER),
            _ => return Err("invalid native building damage scope"),
        };
        let slot = locations
            .element(identity.location, 8)
            .ok_or("native damage location missing")?;
        self.row.victim = game.field(game.pointer(slot, 0)?, controller)?;
        game.check(
            self.template,
            BUILDING_TEMPLATE,
            "native damage building template mismatch",
        )?;
        let ordinal = game.field(self.template, TEMPLATE_ORDINAL)?;
        let indices = game.array(self.status, buildings::BUILDING_INDICES, 4)?;
        let index = indices
            .element(ordinal, 4)
            .ok_or("native damage building index missing")?;
        let buildings = game.array(self.status, buildings::BUILDINGS, 8)?;
        let position = buildings
            .element(game.field(index, 0)?, 8)
            .ok_or("native damage building missing")?;
        if game.pointer(position, 0)? != self.building
            || game.field::<u32>(self.template, cbuilding_template::TYPE_ID)?
                != self.row.building_type
        {
            return Err("native damage building membership mismatch");
        }
        Ok(())
    }
}
