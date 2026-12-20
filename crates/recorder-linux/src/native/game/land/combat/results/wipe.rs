use super::{
    BORDER_SIDE, CURRENT_DATE, Game, IS_ATTACKER, LAND_SIDE, LandResults, Result, cgame_state,
    combat, cunit, edges, side,
};
use crate::native::game::land::PROVINCE_CONTROLLER;
use engine_land_inputs::land_wipe;
use replay_data::rows::DestroyedDivisionsRow;

#[cfg(target_arch = "x86_64")]
impl LandResults {
    pub(in crate::native) fn wipe(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        self.death(wipe(game, self.state, regs.rdi as usize, regs.rsi as usize));
    }

    pub(in crate::native) fn overrun(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        state: usize,
    ) {
        self.death(overrun(game, state, regs));
    }

    fn death(&mut self, result: Result<DestroyedDivisionsRow>) {
        match result {
            Ok(row) => {
                self.hits.destroyed(row.division);
                self.destroyed.push(row);
            }
            Err(reason) => {
                self.wipe_failure.get_or_insert(reason);
                self.lost = self.lost.saturating_add(1);
            }
        }
    }
}

fn wipe(game: &Game, state: usize, losing: usize, army: usize) -> Result<DestroyedDivisionsRow> {
    let mut row = victim(game, state, army, game.pointer(army, cunit::LOCATION)?)?;
    let battle = game.pointer(losing, side::COMBAT)?;
    let (trigger, class) = game.battle(battle)?;
    if !matches!(class, LAND_SIDE | BORDER_SIDE) {
        return Err("native combat wipe class unsupported");
    }
    game.check(losing, class, "native combat wipe losing side mismatch")?;
    let opposite = land_wipe::opposite_side(game, battle, losing, IS_ATTACKER)?;
    game.check(opposite, class, "native combat wipe opposite side mismatch")?;
    if row.combats.contains(&trigger.combat) {
        return Err("native combat wipe triggering reference still present");
    }
    let provinces = game.array(state, cgame_state::PROVINCES, 8)?;
    row.killer_country = land_wipe::killer_country(game, state, opposite)?;
    row.triggering_combat = Some(trigger.combat);
    row.combat_province =
        Some(game.province_id(game.pointer(battle, combat::PROVINCE)?, provinces)?);
    Ok(row)
}

#[cfg(target_arch = "x86_64")]
fn overrun(
    game: &Game,
    state: usize,
    regs: &libc::user_regs_struct,
) -> Result<DestroyedDivisionsRow> {
    let army = regs.rdx as usize;
    let from = regs.rdi as usize;
    let to = regs.rsi as usize;
    if regs.r12 != regs.rdx || regs.r14 != regs.rsi || regs.rbx != regs.r8 {
        return Err("native overrun participants changed");
    }
    let mut row = victim(game, state, army, from)?;
    let provinces = game.array(state, cgame_state::PROVINCES, 8)?;
    row.destination = Some(game.province_id(to, provinces)?);
    row.killer_division = Some(if regs.r8 == 0 {
        0
    } else {
        edges::division(game, regs.r8 as usize).ok_or("native overrun killer missing")?
    });
    let country = regs
        .rbp
        .checked_sub(0x30)
        .ok_or("native overrun country slot missing")?;
    row.killer_country = game.field(country as usize, 0)?;
    if row.killer_country != game.field::<u32>(from, PROVINCE_CONTROLLER)?
        && row.killer_country != game.field::<u32>(to, PROVINCE_CONTROLLER)?
    {
        return Err("native overrun killer differs from province controllers");
    }
    Ok(row)
}

fn victim(
    game: &Game,
    state: usize,
    army: usize,
    province: usize,
) -> Result<DestroyedDivisionsRow> {
    let division = edges::division(game, army).ok_or("native destroyed division missing")?;
    let provinces = game.array(state, cgame_state::PROVINCES, 8)?;
    let mut combats = Vec::new();
    for reference in game.pointers(army, cunit::COMBAT_REFERENCE_DATA)? {
        let (entry, class) = game.battle(reference)?;
        if !matches!(class, LAND_SIDE | BORDER_SIDE) {
            return Err("native destroyed division combat class unsupported");
        }
        combats.push(entry.combat);
    }
    Ok(DestroyedDivisionsRow {
        division,
        owner: game.field(army, cunit::LOGICAL_OWNER)?,
        province: game.province_id(province, provinces)?,
        combats,
        hour: game.field(state, CURRENT_DATE + 8)?,
        ..Default::default()
    })
}
