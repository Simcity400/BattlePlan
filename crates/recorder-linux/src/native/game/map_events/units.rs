use super::{Batch, Family, Game, MapEventPayload, PROVINCE_CONTROLLER, Result};
use crate::native::game::equipment::FOG_OF_WAR;
use engine_events::{
    map_event_sites,
    nuclear_strike_sites::{ARMY_CLASS, RAILWAY_GUN_CLASS},
};
use engine_native::{ccountry::MovementRelation, cgame_state, cprovince::definition, cunit};
use engine_native_memory::cpdx_array::Array;
use engine_sites::{Rva, linux::RAILWAY_GUN_OVERRUN};
use engine_visibility::unit_viewer_entry;
use replay_data::rows::{MapEventGeneralCapture, MapEventIntelEntry, MapEventUnitIntel};

impl Batch {
    pub(in crate::native::game) fn capture(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        state: usize,
    ) {
        if regs.rdx == 0 {
            return;
        }
        self.record(game, state, Family::GeneralCaptured, || {
            let leader = regs.rdi as usize;
            game.commander_handle(leader)?;
            let provinces = game.array(state, cgame_state::PROVINCES, 8)?;
            let capture = MapEventGeneralCapture {
                owner: map_event_sites::general_owner(game, leader)?,
                captor: map_event_sites::reference(game, regs.rsi as usize)?,
                province: game.province_id(regs.rdx as usize, provinces)?,
            };
            Ok(Some(MapEventPayload::GeneralCaptured(capture)))
        });
    }

    pub(in crate::native::game) fn unit(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        state: usize,
        site: Rva,
    ) {
        let (family, anchor) = if site == RAILWAY_GUN_OVERRUN {
            (Family::RailwayGunOverrun, Some(regs.rdx as usize))
        } else {
            (Family::FakeDivisionRevealed, None)
        };
        self.record(game, state, family, || {
            event(game, state, regs.rdi as usize, anchor).map(Some)
        });
    }
}

fn event(game: &Game, state: usize, unit: usize, anchor: Option<usize>) -> Result<MapEventPayload> {
    let (handle, class) = game.unit(unit)?;
    let expected = if anchor.is_some() {
        RAILWAY_GUN_CLASS
    } else {
        ARMY_CLASS
    };
    if class != expected {
        return Err("native map event unit class mismatch");
    }
    let provinces = game.array(state, cgame_state::PROVINCES, 8)?;
    let current = game.pointer(unit, cunit::LOCATION)?;
    let current_id = game.province_id(current, provinces)?;
    let (anchor_province, visibility_province) = match anchor {
        Some(target) => (game.province_id(target, provinces)?, current_id),
        None => {
            let province = reveal_province(game, state, unit, provinces, current, current_id)?;
            (province, province)
        }
    };
    let viewers = game.array(unit, cunit::VIEWER_DATA, unit_viewer_entry::STRIDE)?;
    let mut intel = Vec::new();
    unit_viewer_entry::visit_entries(game, handle, viewers, None, |row| {
        intel.push(MapEventIntelEntry {
            country: row.viewer,
            level: row.level,
        });
        Ok(())
    })?;
    let unit = MapEventUnitIntel {
        owner: game.field(unit, cunit::ROSTER_OWNER)?,
        anchor_province,
        visibility_province,
        fog: game.field::<u8>(game.site(FOG_OF_WAR)?, 0)? != 0,
        intel,
    };
    Ok(if anchor.is_some() {
        MapEventPayload::RailwayGunOverrun(unit)
    } else {
        MapEventPayload::FakeDivisionRevealed(unit)
    })
}

fn reveal_province(
    game: &Game,
    state: usize,
    unit: usize,
    provinces: Array,
    current: usize,
    current_id: u32,
) -> Result<u32> {
    const PROVINCE_DEFINITION: usize = 0xd8;
    let terrain = |province| -> Result<u8> {
        let definition = game.pointer(province, PROVINCE_DEFINITION)?;
        game.field(definition, definition::TERRAIN_FLAGS)
    };
    let route = game.array(unit, cunit::ORDINARY_ROUTE_DATA, 4)?;
    if route.count == 0 || terrain(current)? & (definition::LAND_FLAG | definition::LAKE_FLAG) != 0
    {
        return Ok(current_id);
    }
    let id = game.field(route.data, 0)?;
    let slot = provinces
        .element(id, 8)
        .ok_or("native map reveal target outside province roster")?;
    let target = game.pointer(slot, 0)?;
    if target == 0 || terrain(target)? & definition::LAND_FLAG == 0 {
        return Ok(current_id);
    }
    let controller = game.field(target, PROVINCE_CONTROLLER)?;
    let owner = game.field(unit, cunit::LOGICAL_OWNER)?;
    let links = game.array(state, cgame_state::COUNTRY_LINKS, 4)?;
    if controller != 0
        && game.movement_relation(state, links, controller, owner)? == MovementRelation::Enemy
    {
        game.province_id(target, provinces)
    } else {
        Ok(current_id)
    }
}
