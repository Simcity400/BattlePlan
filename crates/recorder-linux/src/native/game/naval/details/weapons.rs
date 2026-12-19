pub(in crate::native::game::naval) mod counters;
mod doctrine;
mod location;

use super::super::{
    FLEET, FLEET_LEADER, SHIP_TASK_FORCE, ccountry, cship, cunit, models, movement, task,
};
use super::{
    COMMANDER, COUNTRY_MODIFIERS, FEATURE_FLAGS, Game, MODIFIER, Modifiers, NAVY_LEADER, Result,
    Rva, Trees, definition, trees,
};
use crate::native::game::{
    air,
    equipment::{EQUIPMENT_POOL, entries, visit_entries},
};
use engine_native::{cequipment_variant as variant, creference_registry, equipment_entry};
use engine_native_parts::cair_base_layout as base;
use engine_sites::after_strength;
use replay_data::rows::{
    NavalShipModifierSource as Source, NavalShipModifierTerm as Term,
    NavalShipWeaponContext as Context,
};
use std::collections::HashMap;

const SHIP_CLASS: usize = cship::CLASS_DATABASE_ID;
const WEATHER_FACTOR: usize = 0x268;
const AIR_BASE: usize = 0x720;
const EXPERIENCE: usize = 0x730;
const MEDALS: usize = 0x8d8;
const MEDAL_STORE: Rva = Rva(0x43ec8a8);
const MEDAL_MODIFIER: usize = 0x180;
const CRITICAL_MODIFIERS: usize = 0x98;
const PRIDE_ROOT: Rva = Rva(0x45b76b0);
const PRIDE: usize = 0xb0;
const STATIC_MODIFIER: Rva = Rva(0x4479ff8);
const ATTACK_FUEL_FACTOR: (Rva, Rva) = (Rva(0x45b34e8), Rva(0x4466c18));
const TORPEDO_FUEL_FACTOR: (Rva, Rva) = (Rva(0x45b34f8), Rva(0x4466c50));
const FLAG_MODIFIER: usize = 0x3d8;
const LEADER_TERRAIN: usize = 0x238;
const TERRAIN_INDEX: usize = 0x88;
const ACCUMULATOR: usize = 0x10;

pub(super) struct Weapons<'a> {
    game: &'a Game,
    state: usize,
    definitions: Modifiers,
    terms: HashMap<usize, Vec<Term>>,
    ocean: Option<usize>,
    keys: doctrine::Keys,
    trees: &'a mut Trees,
}

struct Ship<'a, 'b> {
    capture: &'a mut Weapons<'b>,
    id: u64,
    task: usize,
    record_trees: bool,
    row: Context,
}

impl<'a> Weapons<'a> {
    pub(super) fn new(game: &'a Game, state: usize, trees: &'a mut Trees) -> Result<Self> {
        Ok(Self {
            game,
            state,
            definitions: Modifiers::read(game)?,
            terms: HashMap::new(),
            ocean: None,
            keys: doctrine::Keys::default(),
            trees,
        })
    }

    pub(super) fn read(
        &mut self,
        pointer: usize,
        body: &models::Ship,
        side: usize,
        record_trees: bool,
    ) -> Result<Context> {
        let game = self.game;
        let task = body.pointer(SHIP_TASK_FORCE)?;
        let (task_force, kind) = game.unit(task)?;
        if kind != 1 {
            return Err("native naval battle ship belongs to another unit type");
        }
        let country = game.field(task, cunit::ROSTER_OWNER)?;
        let owner = game.naval_country(self.state, country)?;
        let fleet_leader = game.fleet_leader(task)?;
        let current = game.pointer(side, COMMANDER)?;
        let leader = if current != 0 { current } else { fleet_leader };
        let commander = if leader == 0 {
            0
        } else {
            game.check(
                leader,
                NAVY_LEADER,
                "native naval battle leader type mismatch",
            )?;
            game.commander_handle(leader)?
        };
        let mut row = Context {
            task_force,
            country,
            commander,
            ship_class: body.field(SHIP_CLASS)?,
            subunit: body.field(models::SUBUNIT_INDEX)?,
            weather_factor: body.field(WEATHER_FACTOR)?,
            fuel: [game.field(task, 0x4f8)?, game.field(task, 0x500)?],
            formation_flags: body.field(models::FORMATION_FLAGS)?,
            detection_base: body.field(0x1b0)?,
            air_detection_base: body.field(0x1d8)?,
            weapon_bases: [
                body.field(0x1e0)?,
                body.field(0x1f0)?,
                body.field(0x208)?,
                body.field(0x200)?,
                body.field(0x318)?,
            ],
            ..Default::default()
        };
        let air_base = body.pointer(AIR_BASE)?;
        if air_base != 0 {
            row.air_base = game.reference(air_base, air::AIR_BASE, base::TYPE)?;
            row.air_base_maximum = game.field(air_base, base::CAPACITY)?;
        }
        let mut ship = Ship {
            capture: self,
            id: body.field(cship::HANDLE)?,
            task,
            record_trees,
            row,
        };
        ship.equipment(pointer)?;
        ship.accumulator(source(0), owner + COUNTRY_MODIFIERS)?;
        if game.field::<u64>(owner, ccountry::PRIDE_OF_THE_FLEET)? == ship.id {
            ship.accumulator(source(1), game.pride_accumulator()?)?;
        }
        ship.modifier(source(2), pointer + EXPERIENCE)?;
        ship.modifier(source(3), game.medal_modifier(body)?)?;
        ship.doctrine()?;
        let location = game.pointer(task, cunit::LOCATION)?;
        if location != 0 {
            let terrain = ship.location(location)?;
            if leader != 0 {
                ship.terrain_leader(leader, terrain)?;
            }
        }
        ship.leaders(leader, fleet_leader)?;
        ship.criticals(pointer)?;
        ship.headquarters()?;
        ship.globals()?;
        Ok(ship.row)
    }
}

fn source(scope: u8) -> Source {
    Source {
        scope,
        ..Default::default()
    }
}

fn weights(game: &Game, pointer: usize) -> Result<[i64; 2]> {
    Ok([game.field(pointer, 0x10)?, game.field(pointer, 0x18)?])
}

impl Ship<'_, '_> {
    fn modifier(&mut self, source: Source, modifier: usize) -> Result<()> {
        self.capture.game.check(
            modifier,
            MODIFIER,
            "native naval weapon modifier type mismatch",
        )?;
        self.accumulator(source, modifier + ACCUMULATOR)
    }

    fn accumulator(&mut self, mut source: Source, address: usize) -> Result<()> {
        let capture = &mut *self.capture;
        let game = capture.game;
        if self.record_trees
            && let Some(owner) = trees::ship_owner(
                source.scope,
                source.index,
                source.selector,
                source.reference,
                self.id,
                self.row.task_force,
                self.row.country,
                self.row.commander,
                self.row.ship_class,
                self.row.subunit,
            )
        {
            capture.trees.demand(owner, address)?;
        }
        let terms = match capture.terms.entry(address) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let values = game.array(address, 0, 16)?;
                let mut previous = 0;
                entry.insert(entries::<16, _>(game, values, |item| {
                    let key = item.field(0)?;
                    if key <= previous {
                        return Err("native naval modifier keys out of order");
                    }
                    previous = key;
                    let (_, metadata) = capture.definitions.row(game, key)?;
                    Ok(Term {
                        key,
                        raw: item.field(8)?,
                        metadata_flags: metadata.field(definition::FLAGS)?,
                        feature_selector: metadata.field(definition::FEATURE_SELECTOR)?,
                    })
                })?)
            }
        };
        source.terms = terms.clone();
        self.row.sources.push(source);
        Ok(())
    }

    fn equipment(&mut self, pointer: usize) -> Result<()> {
        let game = self.capture.game;
        let pool = pointer + cship::EQUIPMENT_POOL;
        game.check(
            pool,
            EQUIPMENT_POOL,
            "native naval battle ship pool type mismatch",
        )?;
        let list = game.array(pool, variant::pool::ITEMS, equipment_entry::STRIDE)?;
        visit_entries::<{ equipment_entry::STRIDE }>(game, list, |index, entry| {
            let variant = entry.pointer(equipment_entry::VARIANT)?;
            self.row.sources.push(Source {
                index,
                reference: game.variant(variant)?,
                weights: [
                    entry.field(equipment_entry::AMOUNT)?,
                    game.field(variant, after_strength(variant::CLASSIFIER_FLAGS))?,
                ],
                ..source(27)
            });
            Ok(())
        })
    }

    fn terrain_leader(&mut self, leader: usize, terrain: usize) -> Result<()> {
        let game = self.capture.game;
        let selector = game.field::<u32>(terrain, TERRAIN_INDEX)?;
        let list = game.array(leader, LEADER_TERRAIN, 0x28)?;
        let adjuster = list
            .element(selector, 0x28)
            .or_else(|| list.element(0, 0x28))
            .ok_or("native naval terrain adjustment missing")?;
        self.row.sources.push(Source {
            selector,
            weights: weights(game, adjuster)?,
            ..source(21)
        });
        Ok(())
    }

    fn leaders(&mut self, leader: usize, fleet_leader: usize) -> Result<()> {
        let game = self.capture.game;
        let selector = self.row.subunit;
        if leader != 0 {
            self.modifier(source(9), leader + FLAG_MODIFIER)?;
            self.modifier(source(10), game.naval_leader_class(leader, selector, true)?)?;
            let adjuster = game.naval_leader_class(leader, selector, false)?;
            self.row.sources.push(Source {
                selector,
                weights: weights(game, adjuster)?,
                ..source(22)
            });
            self.row.sources.push(Source {
                weights: [game.field(leader, 0x260)?, game.field(leader, 0x268)?],
                ..source(23)
            });
        }
        if fleet_leader != 0 {
            let reference = game.commander_handle(fleet_leader)?;
            self.modifier(
                Source {
                    reference,
                    ..source(31)
                },
                fleet_leader + FLAG_MODIFIER,
            )?;
            let class = game.naval_leader_class(fleet_leader, selector, true)?;
            self.modifier(
                Source {
                    reference,
                    selector,
                    ..source(32)
                },
                class,
            )?;
        }
        Ok(())
    }

    fn criticals(&mut self, pointer: usize) -> Result<()> {
        let game = self.capture.game;
        let list = game.array(pointer, models::CRITICALS, 16)?;
        visit_entries::<16>(game, list, |index, item| {
            let definition = item.pointer(0)?;
            let count = i64::from(item.field::<i32>(8)?);
            self.accumulator(
                Source {
                    index,
                    weights: [count, 0],
                    ..source(11)
                },
                definition + CRITICAL_MODIFIERS,
            )
        })
    }

    fn headquarters(&mut self) -> Result<()> {
        let game = self.capture.game;
        let list = game.array(self.task, movement::HEADQUARTERS, 8)?;
        for (index, reference) in game.naval_headquarters(list)?.into_iter().enumerate() {
            let Some(sources) = game.naval_influence(reference)? else {
                continue;
            };
            for (scope, modifier) in (12..).zip(sources) {
                self.modifier(
                    Source {
                        index: index as u32,
                        reference,
                        ..source(scope)
                    },
                    modifier,
                )?;
            }
        }
        Ok(())
    }

    fn globals(&mut self) -> Result<()> {
        let game = self.capture.game;
        let fuel = |(value, registry)| {
            game.scalar_define(value, registry)
                .ok_or("native naval weapon fuel factor unavailable")
        };
        self.row.sources.push(Source {
            weights: [fuel(ATTACK_FUEL_FACTOR)?, fuel(TORPEDO_FUEL_FACTOR)?],
            ..source(24)
        });
        self.row.sources.push(Source {
            weights: [
                i64::from(game.field::<u32>(game.site(FEATURE_FLAGS)?, 0)?),
                i64::from(self.capture.definitions.eligibility),
            ],
            ..source(26)
        });
        Ok(())
    }
}

impl Game {
    fn pride_accumulator(&self) -> Result<usize> {
        let root = self.pointer(self.site(PRIDE_ROOT)?, 0)?;
        let pride = self.pointer(root, PRIDE)?;
        self.check(
            pride,
            STATIC_MODIFIER,
            "native pride of fleet modifier type mismatch",
        )?;
        Ok(pride + ACCUMULATOR)
    }

    fn medal_modifier(&self, body: &models::Ship) -> Result<usize> {
        let medals = body.pointer(MEDALS)?;
        self.check(
            medals,
            MEDAL_STORE,
            "native naval medal store type mismatch",
        )?;
        Ok(medals + MEDAL_MODIFIER)
    }

    pub(in crate::native::game::naval) fn fleet_leader(&self, task: usize) -> Result<usize> {
        let fleet = self.pointer(task, task::FLEET)?;
        if fleet == 0 {
            return Ok(0);
        }
        self.check(fleet, FLEET, "native naval task force fleet type mismatch")?;
        let reference = self.field(fleet, FLEET_LEADER)?;
        let Some(leader) = creference_registry::resolve_linux(self, &self.image, reference)? else {
            return Ok(0);
        };
        self.check(leader, NAVY_LEADER, "native fleet leader type mismatch")?;
        if self.commander_handle(leader)? != reference {
            return Err("native fleet leader identity mismatch");
        }
        Ok(leader)
    }

    pub(in crate::native::game::naval) fn naval_leader_class(
        &self,
        leader: usize,
        subunit: u32,
        modifier: bool,
    ) -> Result<usize> {
        let (offset, stride, fallback) = if modifier {
            (0x148, 0xc0, 0x188)
        } else {
            (0x130, 0x38, 0x160)
        };
        let list = self.array(leader, offset, stride)?;
        let mut previous = None;
        let mut selected = leader + fallback;
        for index in 0..list.count {
            let entry = list
                .element(index, stride)
                .ok_or("native naval leader class entry absent")?;
            let key = self.field::<i32>(entry, 8)?;
            if previous.is_some_and(|last| last >= key) {
                return Err("native naval leader class order invalid");
            }
            previous = Some(key);
            if key == subunit as i32 {
                selected = entry + 0x10;
            }
        }
        Ok(selected)
    }
}
