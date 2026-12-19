mod validation;
pub(in crate::native) use validation::DamageOutput;

use super::{Block, Game, Result, WING_POOL};
use crate::native::game::{
    BUILDING, BUILDING_TEMPLATE, CURRENT_DATE, CURRENT_GAME,
    buildings::{OWNER, TEMPLATE, TEMPLATE_ORDINAL, construction::Locations},
};
use engine_events::building_damage_sites::{
    AIR_SOURCE_KIND, SOURCE_WING, damage_delta, health_raw as health,
};
use engine_native::{cbuilding, cgame_state, cprovince::buildings, cstate};
use engine_native_parts::cbuilding_template;
use replay_data::rows::BuildingBombingDamageRow;

pub(in crate::native::game) const PROVINCE_CONTROLLER: usize = 0x1a8;
pub(in crate::native::game) type Body = Block<{ TEMPLATE + 8 }>;

#[derive(Default)]
pub(in crate::native) struct BuildingDamage {
    pending: Option<Pending>,
    changes: validation::HealthChanges,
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

pub(in crate::native::game) fn value(building: &Body) -> Result<i64> {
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
        let caller = game
            .image
            .which(game.pointer(regs.rsp as usize, 0)?)
            .ok_or("unknown native building damage caller")?;
        let enclosing = if caller == engine_sites::linux::DISMANTLE_DAMAGE_RETURN {
            game.image.which(game.pointer(regs.rbp as usize, 8)?)
        } else {
            None
        };
        let cause = engine_events::building_damage_sites::linux_cause(caller, enclosing)?;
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
                cause: cause.into(),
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
        if regs.rsp.checked_add(7 * 8) != Some(self.stack)
            || regs.rbx as usize != self.building
            || regs.r14 as usize != self.source
            || regs.r15 != regs.rax
            || game.pointer(game.site(CURRENT_GAME)?, 0)? != self.state
            || body.pointer(0)? != game.site(BUILDING)?
            || body.field::<u32>(cbuilding::TYPE_ID)? != self.row.building_type
            || body.pointer(OWNER)? != self.status
            || body.pointer(TEMPLATE)? != self.template
        {
            return Err("native damage building changed during call");
        }
        self.row.credited_raw = regs.rax as i64;
        self.row.amount_raw = damage_delta(
            (self.level, self.before),
            (body.field(cbuilding::LEVEL)?, value(&body)?),
        )?;
        if self.row.amount_raw == 0 {
            return Ok(None);
        }
        self.target(game)?;
        if self.row.native_cause == AIR_SOURCE_KIND {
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
