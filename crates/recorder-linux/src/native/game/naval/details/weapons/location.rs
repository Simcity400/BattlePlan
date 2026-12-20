use super::super::{
    Block, REGION_TEMPLATE, STRATEGIC_REGION, TEMPLATE, TERRAIN_MODIFIER, TERRAIN_NAME, cgame_state,
};
use super::{Game, Result, SHIP_CLASS, Ship, Source, cunit, source, task, weights};
use crate::native::game::{
    diplomacy::{RELATION_STATUS, STATUS_OWNER},
    naval::SHIP,
};
use engine_native::{crelation::status, cship};
use engine_native_parts::cdiplomacy_status_layout as diplomacy;

const CONTROLLER: usize = 0x1a8;
pub(super) const TASK_MODIFIER: usize = 0x678;
const CLASS_ENTRIES: usize = 0x188;
const CLASS_INDEX: usize = 0x1a0;
const CLASS_STRIDE: usize = 0x100;
const CLASS_MODIFIER: usize = 0x28;
const CLASS_ADJUSTER: usize = 0xd8;
const DEFAULT_ADJUSTER: usize = 0x158;

pub(in crate::native::game::naval) struct Environment {
    pub(in crate::native::game::naval) terrain: usize,
    pub(in crate::native::game::naval) weather: usize,
    pub(super) night: i64,
    pub(super) clock: usize,
}

impl Game {
    pub(in crate::native::game::naval) fn ship_environment(
        &self,
        state: usize,
        province: usize,
        ocean: &mut Option<usize>,
    ) -> Result<Environment> {
        let game = self;
        let id = game.province_id(province, game.array(state, cgame_state::PROVINCES, 8)?)?;
        let region = game.pointer(province, STRATEGIC_REGION)?;
        let regions = game.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let region_id = game
            .mission_region(region, regions)?
            .ok_or("native battle ship outside strategic region")?;
        let template = game.pointer(region, TEMPLATE)?;
        game.check(
            template,
            REGION_TEMPLATE,
            "native battle ship region template mismatch",
        )?;
        let terrain = game.sea_terrain(template, ocean)?;
        let weather = game.weather_modifiers(game.weather_regions(state)?, region_id)?;
        let (night, clock) = game.raid_night(state, id)?;
        Ok(Environment {
            terrain,
            weather,
            night,
            clock,
        })
    }
}

impl Ship<'_, '_> {
    pub(super) fn location(&mut self, province: usize) -> Result<usize> {
        let game = self.capture.game;
        self.relation(province)?;
        let Environment {
            terrain,
            weather,
            night,
            clock,
        } = game.ship_environment(self.capture.state, province, &mut self.capture.ocean)?;
        self.row.terrain_name = game.text(terrain + TERRAIN_NAME)?;
        let selector = self.row.ship_class;
        let (modifier, adjuster) = game.naval_terrain_class(terrain, selector)?;
        self.modifier(source(5), modifier)?;
        self.row.sources.push(Source {
            selector,
            weights: weights(game, adjuster)?,
            movement: game.field(adjuster, 0x20)?,
            ..source(20)
        });
        if (selector as i32) < 0 {
            for (index, ship) in game
                .pointers(self.task, task::SHIPS)?
                .into_iter()
                .enumerate()
            {
                let reference = game.reference(ship, SHIP, cship::HANDLE_TYPE)?;
                let class = game.field(ship, SHIP_CLASS)?;
                let (_, adjuster) = game.naval_terrain_class(terrain, class)?;
                self.row.sources.push(Source {
                    index: index as u32,
                    selector: class,
                    reference,
                    weights: weights(game, adjuster)?,
                    movement: game.field(adjuster, 0x20)?,
                    ..source(25)
                });
            }
        }
        self.accumulator(source(6), weather)?;
        self.row.night = night;
        self.accumulator(source(7), clock)?;
        self.modifier(source(8), self.task + TASK_MODIFIER)?;
        Ok(terrain)
    }

    fn relation(&mut self, province: usize) -> Result<()> {
        let game = self.capture.game;
        let state = self.capture.state;
        let expeditionary = game.field::<i32>(self.task, cunit::EXPEDITIONARY_OWNER)?;
        let index = if expeditionary > 0 {
            expeditionary as u32
        } else {
            self.row.country
        };
        let country = game.naval_country(state, index)?;
        let selector = game.field(province, CONTROLLER)?;
        let slot = if selector == 0 {
            0
        } else {
            game.naval_slot(state, selector)?
        };
        let diplomacy = game.diplomacy(country)?;
        let relations = game.array(diplomacy, diplomacy::RELATIONS, 8)?;
        let cell = relations
            .element(slot, 8)
            .ok_or("native naval relation cell absent")?;
        let relation = game.pointer(cell, 0)?;
        if relation != 0 {
            game.check(
                relation,
                RELATION_STATUS,
                "native naval relation type mismatch",
            )?;
            if game.pointer(relation, STATUS_OWNER)? != diplomacy {
                return Err("native naval relation owner mismatch");
            }
            self.modifier(
                Source {
                    index,
                    selector,
                    ..source(16)
                },
                relation + status::MODIFIER,
            )?;
        }
        Ok(())
    }
}

impl Game {
    pub(in crate::native::game::naval) fn naval_terrain_class(
        &self,
        terrain: usize,
        class: u32,
    ) -> Result<(usize, usize)> {
        let header = Block::<17>::read(self, terrain + CLASS_INDEX)?;
        let data = header.pointer(0)?;
        let size = header.field::<u32>(8)?;
        let mask = header.field::<u32>(12)?;
        if size > mask || (size != 0 && data == 0) {
            return Err("invalid native naval terrain class index");
        }
        let fallback = (terrain + TERRAIN_MODIFIER, terrain + DEFAULT_ADJUSTER);
        if size == 0 {
            return Ok(fallback);
        }
        let mix = |value: u32| (value ^ (value >> 16)).wrapping_mul(0x045d_9f3b);
        let hash = mix(mix(class));
        let first = ((hash ^ (hash >> 16)) & mask) as usize;
        let span = mask as usize + usize::from(header.field::<u8>(16)?) + 1;
        for (distance, index) in (1usize..).zip(first..span) {
            let slot = Block::<12>::read(self, data + index * 12)?;
            let stored = usize::from(slot.field::<u8>(0)?);
            if stored == 255 {
                return Err("native naval terrain index sentinel inside probe");
            }
            if stored < distance {
                break;
            }
            if slot.field::<u32>(4)? == class {
                let list = self.array(terrain, CLASS_ENTRIES, CLASS_STRIDE)?;
                let entry = list
                    .element(slot.field(8)?, CLASS_STRIDE)
                    .ok_or("native naval terrain class outside array")?;
                return Ok((entry + CLASS_MODIFIER, entry + CLASS_ADJUSTER));
            }
        }
        Ok(fallback)
    }
}
