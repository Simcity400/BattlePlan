use super::{Batch, Family, Game, MapEventPayload, PROVINCE_CONTROLLER, Result};
use crate::native::game::{equipment::FOG_OF_WAR, supply::rail::DEFINITION};
use engine_events::{
    map_event_sites,
    nuclear_strike_sites::{ARMY_CLASS, RAILWAY_GUN_CLASS},
};
use engine_native::{ccountry::MovementRelation, cgame_state};
use engine_sites::{Rva, linux::RAILWAY_GUN_OVERRUN};
use engine_visibility::unit_viewer_entry;
use replay_data::rows::{MapEventGeneralCapture, MapEventIntelEntry, MapEventUnitIntel};

impl Batch {
    pub(super) fn capture(&mut self, game: &Game, regs: &libc::user_regs_struct, state: usize) {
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

    pub(super) fn unit(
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
    let layout = map_event_sites::ProvinceLayout {
        definition: DEFINITION,
        controller: PROVINCE_CONTROLLER,
    };
    let visibility_province = map_event_sites::unit_province_with(
        game,
        state,
        unit,
        layout,
        |province| game.province_id(province, provinces),
        |controller, owner| {
            let links = game.array(state, cgame_state::COUNTRY_LINKS, 4)?;
            Ok(controller != 0
                && game.movement_relation(state, links, controller, owner)?
                    == MovementRelation::Enemy)
        },
    )?;
    let anchor_province = match anchor {
        Some(target) => game.province_id(target, provinces)?,
        None => visibility_province,
    };
    let viewers = map_event_sites::intel(game, unit)?;
    let mut intel = Vec::new();
    unit_viewer_entry::visit_entries(game, handle, viewers, None, |row| {
        intel.push(MapEventIntelEntry {
            country: row.viewer,
            level: row.level,
        });
        Ok(())
    })?;
    let unit = MapEventUnitIntel {
        owner: map_event_sites::unit_owner(game, unit)?,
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
