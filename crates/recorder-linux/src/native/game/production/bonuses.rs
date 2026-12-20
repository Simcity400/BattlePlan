use super::{
    ARCHETYPE, Array, CLASSIFIER_FLAGS, COUNTRY_MODIFIERS, Context, DEFINITION, EQUIPMENT_TYPE,
    Game, Line, ProductionLineModifiersRow, ProductionLineRow, Result, Rva, TableRows, entries,
    line, status,
};
use crate::native::game::modifiers::FEATURE_FLAGS;
use engine_native::cequipment_type::SHIP_MASK;
use engine_production::production_modifiers::{BONUS_COUNT, KEYS, module_mask, normalized};
use rayon::prelude::*;
use replay_data::rows::{CountryProductionModifiersRow, ProductionModifierTree, Recorded};

const BASE_START: Rva = Rva(0x45a84b0);
const BASE_CAP: Rva = Rva(0x45a84c0);
const GAIN: Rva = Rva(0x45a84d0);
const BALANCE: Rva = Rva(0x45a84e0);
const MILITARY_SPEED: Rva = Rva(0x45a8470);
const POWERED_MILITARY_SPEED: Rva = Rva(0x45a84a0);
const NAVAL_SPEED: Rva = Rva(0x45a8460);
const POWERED_NAVAL_SPEED: Rva = Rva(0x45a8490);
const VARIANT_CHANGE: Rva = Rva(0x45a84f0);
const PARENT_CHANGE: Rva = Rva(0x45a8500);
const FAMILY_CHANGE: Rva = Rva(0x45a8510);
const ARCHETYPE_CHANGE: Rva = Rva(0x45a8520);
const CONVERSION_SPEED: Rva = Rva(0x45a8700);
const BONUS_DEFINITIONS: Rva = Rva(0x4551150);
const BONUS_STRIDE: usize = 0x28;
const BONUS_KEY: usize = 0x20;
const INDUSTRIAL_BONUSES: usize = 0xa0;
const BONUS_CACHE_DIRTY: usize = 0xb8;
const RESOURCE_PENALTY: usize = 0xd8;
const FACTORY_POWER: usize = 0x3c0;
const PRIMARY_CATEGORY: usize = 0x598;
const SECONDARY_CATEGORY: usize = 0x5a0;
const CONVERSION_FAMILY: usize = 0x5ae;
const CONVERT_FROM_COUNT: usize = 0x4fc;
const SLOT_COUNT: usize = 0x74;
const ORIGIN_LINK: usize = 0x1c;
const PARENT_VARIANT: usize = 0x400;

impl Game {
    pub(super) fn production_context(&self) -> Result<Context> {
        let mut bonus_keys = [0; BONUS_COUNT];
        let definitions = self.site(BONUS_DEFINITIONS)?;
        for (category, key) in bonus_keys.iter_mut().enumerate() {
            *key = self.field(definitions, category * BONUS_STRIDE + BONUS_KEY)?;
        }
        let speed = |key| self.field::<i64>(self.site(key)?, 0);
        let percentage = |key| self.field::<i32>(self.site(key)?, 0);
        let retention = |key| percentage(key).map(|value| i64::from(value) * 1_000);
        Ok(Context {
            start: percentage(BASE_START)?,
            cap: percentage(BASE_CAP)?,
            gain: speed(GAIN)?,
            balance: speed(BALANCE)?,
            factory_speed: [
                speed(MILITARY_SPEED)?,
                speed(POWERED_MILITARY_SPEED)?,
                speed(NAVAL_SPEED)?,
                speed(POWERED_NAVAL_SPEED)?,
            ],
            retention: [
                retention(VARIANT_CHANGE)?,
                retention(PARENT_CHANGE)?,
                retention(FAMILY_CHANGE)?,
                retention(ARCHETYPE_CHANGE)?,
            ],
            conversion: speed(CONVERSION_SPEED)?,
            module_mask: module_mask(self.field(self.site(FEATURE_FLAGS)?, 0)?),
            bonus_keys,
        })
    }

    pub(super) fn production_countries(
        &self,
        sources: &[(u32, usize)],
        context: &Context,
    ) -> Result<TableRows> {
        let rows: Result<Vec<_>> = sources
            .par_iter()
            .filter_map(
                |&(country, status)| match self.array(status, status::LINES, 8) {
                    Ok(lines) if lines.count == 0 => None,
                    Ok(_) => Some(self.production_country(country, status, context)),
                    Err(reason) => Some(Err(reason)),
                },
            )
            .collect();
        rows.map(TableRows::CountryProductionModifiers)
    }

    fn production_country(
        &self,
        country: u32,
        status: usize,
        context: &Context,
    ) -> Result<CountryProductionModifiersRow> {
        let accumulator = self.pointer(status, status::COUNTRY)? + COUNTRY_MODIFIERS;
        let trees = match self.modifier_trees(accumulator, KEYS) {
            Ok(trees) => KEYS
                .into_iter()
                .zip(trees)
                .map(|(key, nodes)| ProductionModifierTree {
                    key,
                    nodes,
                    failure: Vec::new(),
                })
                .collect(),
            Err(_) => KEYS
                .into_iter()
                .map(|key| match self.modifier_trees(accumulator, [key]) {
                    Ok([nodes]) => ProductionModifierTree {
                        key,
                        nodes,
                        failure: Vec::new(),
                    },
                    Err(reason) => ProductionModifierTree {
                        key,
                        nodes: Vec::new(),
                        failure: reason.as_bytes().to_vec(),
                    },
                })
                .collect(),
        };
        Ok(CountryProductionModifiersRow {
            country,
            power_raw: self.field(status, FACTORY_POWER)?,
            base_start: context.start,
            base_cap: context.cap,
            gain_raw: context.gain,
            balance_raw: context.balance,
            factory_speed: context.factory_speed,
            retention: context.retention,
            conversion_raw: context.conversion,
            trees,
        })
    }

    pub(in crate::native::game) fn production_categories(
        &self,
        definition: usize,
        inherited_mask: u64,
    ) -> Result<(u64, bool)> {
        let mut path = Vec::new();
        let mut current = definition;
        let mut category = 0;
        let mut matches = false;
        loop {
            if path.contains(&current) {
                return Err("cyclic native production archetype");
            }
            path.push(current);
            self.check(
                current,
                EQUIPMENT_TYPE,
                "native production archetype type mismatch",
            )?;
            let parent = self.pointer(current, ARCHETYPE)?;
            let mut primary = self.field::<u64>(current, PRIMARY_CATEGORY)?;
            if primary == 0 {
                primary = self.field(parent, PRIMARY_CATEGORY)?;
            }
            let flags = normalized(primary | self.field::<u64>(current, SECONDARY_CATEGORY)?);
            if current == definition {
                category = flags;
            }
            matches |= flags & inherited_mask != 0;
            if current == parent {
                return Ok((category, matches));
            }
            current = parent;
        }
    }

    fn conversion_target(&self, design: usize, definition: usize, licensed: bool) -> Result<bool> {
        Ok((!licensed
            && (self.pointer(design, PARENT_VARIANT)? != 0
                || self.field::<u8>(definition, CONVERSION_FAMILY)? != 0))
            || self.field::<i32>(definition, CONVERT_FROM_COUNT)? != 0)
    }

    pub(super) fn line_is_converting(&self, body: &Line, design: usize) -> Result<bool> {
        if body.field::<u8>(line::CONVERSION)? == 0 {
            return Ok(false);
        }
        let definition = self.pointer(design, DEFINITION)?;
        self.check(
            definition,
            EQUIPMENT_TYPE,
            "native conversion equipment type mismatch",
        )?;
        self.conversion_target(
            design,
            definition,
            self.field::<i32>(design, ORIGIN_LINK)? > 0,
        )
    }

    pub(super) fn line_modifiers(
        &self,
        context: &Context,
        row: &ProductionLineRow,
        body: &Line,
        design: usize,
        factory_efficiencies: Vec<i64>,
    ) -> Result<ProductionLineModifiersRow> {
        let definition = self.pointer(design, DEFINITION)?;
        let (category, naval_efficiency) = self.production_categories(definition, SHIP_MASK)?;
        let licensed = self.field::<i32>(design, ORIGIN_LINK)? > 0;
        let converting = body.field::<u8>(line::CONVERSION)? != 0;
        let conversion_output = converting
            && self.conversion_target(design, definition, licensed)?
            && (self.field::<i32>(definition, SLOT_COUNT)? == 0
                || category & context.module_mask == 0);
        let cache = Array::from_header(body.field(INDUSTRIAL_BONUSES)?, 16)
            .ok_or("invalid native production bonus cache")?;
        let values = entries::<16, _>(self, cache, |entry| {
            Ok((entry.field::<u32>(0)?, entry.field::<i64>(8)?))
        })?;
        let bonuses = context.bonus_keys.map(|key| {
            values
                .iter()
                .find(|&&(id, _)| key == id)
                .map_or(0, |&(_, value)| value)
        });
        Ok(ProductionLineModifiersRow {
            line: row.handle,
            country: row.country,
            variant: row.variant,
            organisation: row.mio,
            kind: row.kind,
            active_factories: row.active_factories,
            resource_penalty_raw: body.field(RESOURCE_PENALTY)?,
            organisation_dirty: body.field::<u8>(BONUS_CACHE_DIRTY)? != 0,
            conversion: Default::default(),
            licensed,
            bonuses,
            conversion_output,
            refit_output: row.kind == line::KIND_SHIP_REFIT,
            naval_efficiency,
            naval_output: self.field::<u64>(design, CLASSIFIER_FLAGS)? & SHIP_MASK != 0,
            converting: Recorded::Value(converting),
            factory_efficiencies,
        })
    }
}
