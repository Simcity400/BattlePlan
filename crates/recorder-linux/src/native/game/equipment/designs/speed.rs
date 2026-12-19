use super::{
    Block, Bonuses, CREATOR, EQUIPMENT_TOKEN, EQUIPMENT_TYPE, Game, MODULE, MODULE_ENTRIES, ORIGIN, Owners, Result,
    UPGRADE, UPGRADE_ENTRIES, UPGRADE_INSTANCE, Variant, after_strength, array, creference_registry, equipment_token,
    module, tokens, upgrade, variant, visit_entries,
};
use crate::native::game::lexical::Dictionary;
use engine_native::cequipment_type as equipment;
use engine_railways::railway_gun_speed::Accumulator;
use engine_sites::{FixedToken, native_stat_index};
use game_base::fixed5::SCALE;

const TYPE_STATS: usize = 0x140;
const UPGRADE_ADD: usize = 0x48;
const MODULE_ADD: usize = 0x130;
const MAXIMUM_SPEED: u32 = 62;
const RELIABILITY: u32 = 65;
const RELIABILITY_TOKEN: u32 = 0x317c;

struct Design<'a> {
    game: &'a Game,
    body: Variant,
    definition: usize,
    bonuses: Bonuses,
    sources: Vec<u64>,
    pointer: usize,
}

impl Game {
    // The railway movement calculation rebuilds the variant stat from the current
    // equipment graph, including bonus sources that can change after construction.
    pub(in crate::native::game) fn railway_maximum_speed(&self, state: usize, handle: u64) -> Result<i64> {
        let Some(pointer) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(0);
        };
        if handle >> 32 == 0 || self.variant(pointer)? != handle {
            return Err("native railway equipment identity mismatch");
        }
        let body = Variant::read(self, pointer)?;
        let definition = body.pointer(after_strength(variant::DEFINITION))?;
        self.check(
            definition,
            EQUIPMENT_TYPE,
            "native railway equipment definition mismatch",
        )?;
        if equipment_token(self, definition)? != body.field::<u32>(EQUIPMENT_TOKEN)? {
            return Err("native railway equipment token mismatch");
        }
        self.check(
            pointer + variant::UPGRADES,
            UPGRADE_INSTANCE,
            "native railway upgrade type mismatch",
        )?;
        let mut bonuses = Bonuses::default();
        let mut sources = bonuses.direct(self, array(&body, variant::BONUS_SOURCES, 8)?)?;
        let named = tokens(self, array(&body, variant::NAMED_BONUSES, 4)?)?;
        if !named.is_empty() {
            let origin = body.field::<i32>(ORIGIN)?;
            let owner = if origin > 0 {
                origin as u32
            } else {
                body.field(CREATOR)?
            };
            sources.extend(bonuses.named(self, &Owners::read(self, state), owner, &named)?);
        }
        let design = Design {
            game: self,
            body,
            definition,
            bonuses,
            sources,
            pointer,
        };
        let mut speed = design.stat(MAXIMUM_SPEED, engine_sites::proven(FixedToken::MaximumSpeed)?)?;
        let reliability = design.entry(
            definition,
            equipment::RELIABILITY_BONUSES,
            native_stat_index(MAXIMUM_SPEED as usize) as u32,
        )?;
        if let Some(weight) = reliability.filter(|&weight| weight != 0) {
            if Dictionary::read(self)?.literal(self, RELIABILITY_TOKEN)? != b"reliability" {
                return Err("native railway reliability token mismatch");
            }
            let value = design.stat(RELIABILITY, RELIABILITY_TOKEN)?.speed()?.clamp(0, SCALE);
            speed.group(value.wrapping_mul(weight) / SCALE, None, 0);
        }
        speed.speed()
    }
}

impl Design<'_> {
    fn entry(&self, object: usize, offset: usize, key: u32) -> Result<Option<i64>> {
        let entries = self.game.array(object, offset, 16)?;
        for index in 0..entries.count {
            let pointer = entries
                .element(index, 16)
                .ok_or("invalid native equipment stat ordinal")?;
            if self.game.field::<u32>(pointer, 0)? == key {
                return self.game.field(pointer, 8).map(Some);
            }
        }
        Ok(None)
    }

    fn stat(&self, selector: u32, token: u32) -> Result<Accumulator> {
        let index = native_stat_index(selector as usize) as u32;
        let base = self.game.field(self.definition, TYPE_STATS + index as usize * 8)?;
        let team = self.entry(self.pointer, after_strength(variant::DESIGN_TEAM_BONUS), token)?;
        let factor = self
            .bonuses
            .factor(&self.sources, selector)?
            .wrapping_add(team.unwrap_or(0));
        let mut result = Accumulator::new(base, factor);
        let mut group = |object, offset, add, factor| {
            let value = |part, scale| {
                self.entry(object, offset + part, index)
                    .map(|value| value.map(|value| value.wrapping_mul(scale) / SCALE))
            };
            result.group(
                value(0, add)?.unwrap_or(0),
                value(0x20, add)?,
                value(0x40, factor)?.unwrap_or(0),
            );
            Ok::<_, &'static str>(())
        };
        let upgrades = array(&self.body, UPGRADE_ENTRIES, upgrade::STRIDE)?;
        visit_entries(self.game, upgrades, |_, entry: Block<{ upgrade::STRIDE }>| {
            let pointer = entry.pointer(upgrade::DEFINITION)?;
            self.game
                .check(pointer, UPGRADE, "native railway upgrade definition mismatch")?;
            let level = i64::from(entry.field::<u8>(upgrade::LEVEL_STORAGE)?) * SCALE;
            group(pointer, UPGRADE_ADD, level, level)
        })?;
        let modules = array(&self.body, MODULE_ENTRIES, module::STRIDE)?;
        if modules.count > 0 {
            let scale = |offset| {
                self.entry(self.definition, offset, index)
                    .map(|value| SCALE.wrapping_add(value.unwrap_or(0)))
            };
            let add = scale(equipment::MODULE_ADD_MULTIPLIERS)?;
            let factor = scale(equipment::MODULE_MULT_MULTIPLIERS)?;
            visit_entries(self.game, modules, |_, entry: Block<{ module::STRIDE }>| {
                let pointer = entry.pointer(module::DEFINITION)?;
                self.game
                    .check(pointer, MODULE, "native railway module definition mismatch")?;
                group(pointer, MODULE_ADD, add, factor)
            })?;
        }
        Ok(result)
    }
}
