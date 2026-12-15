use super::{Block, Country, Game, Result, Snapshot};
use engine_executable::modifier_keys as keys;
use engine_native::ccountry;
use engine_native_memory::{cpdx_array::Array, modifier_cache::Value};
use engine_native_parts::{modifier_accumulator, modifier_definition as definition};
use engine_sites::{Rva, linux::MODIFIER_FLAGS_GETTER};
use replay_data::rows::{CountryCommandPowerRow, ModifierDefinitionRow, TableId, TableRows};

const DEFINITIONS: Rva = Rva(0x454ca28);
const ELIGIBILITY_CALLBACK: Rva = Rva(0x45b76a8);
const FEATURE_FLAGS: Rva = Rva(0x45b6978);
pub(super) const COUNTRY_MODIFIERS: usize = 0x5b0;
type Definition = Block<{ definition::STRIDE }>;

#[derive(Clone, Copy)]
pub(super) struct Modifiers {
    definitions: Array,
    eligibility: u8,
    flags: u32,
}

impl Modifiers {
    pub(super) fn read(game: &Game) -> Result<Self> {
        let callback = game.pointer(game.site(ELIGIBILITY_CALLBACK)?, 0)?;
        let flags = if callback == 0 {
            0
        } else if callback == game.site(MODIFIER_FLAGS_GETTER)? {
            game.field(game.site(FEATURE_FLAGS)?, 0)?
        } else {
            return Err("unknown native modifier eligibility getter");
        };
        Ok(Self {
            definitions: game.array(game.site(DEFINITIONS)?, 0, definition::STRIDE)?,
            eligibility: u8::from(callback != 0),
            flags,
        })
    }

    fn row(&self, game: &Game, index: u32) -> Result<(usize, Definition)> {
        let pointer = self
            .definitions
            .element(index, definition::STRIDE)
            .ok_or("native modifier index outside registry")?;
        Ok((pointer, Definition::read(game, pointer)?))
    }

    fn registry(&self, game: &Game) -> Result<TableRows> {
        let mut rows = Vec::new();
        for index in 0..self.definitions.count {
            let (pointer, body) = self.row(game, index)?;
            if !definition::registered(index, &body.0)? {
                continue;
            }
            rows.push(ModifierDefinitionRow {
                index,
                token: body.field(definition::TOKEN)?,
                name_key: body.text(game, pointer, definition::NAME_KEY)?,
                postfix_key: body.text(game, pointer, definition::POSTFIX_KEY)?,
                argument: body.text(game, pointer, definition::ARGUMENT)?,
                flags: body.field(definition::FLAGS)?,
                category_mask: body.field(definition::CATEGORY_MASK)?,
                feature_selector: body.field(definition::FEATURE_SELECTOR)?,
                precision: body.field(definition::PRECISION)?,
                eligibility: self.eligibility,
            });
        }
        if rows.is_empty() || game.array(game.site(DEFINITIONS)?, 0, definition::STRIDE)? != self.definitions {
            return Err("native modifier registry empty or changed during capture");
        }
        Ok(TableRows::ModifierDefinitions(rows))
    }

    pub(super) fn operands(&self, game: &Game, key: u32, name: &[u8]) -> Result<definition::Operands> {
        let (pointer, body) = self.row(game, key)?;
        if !definition::registered(key, &body.0)? || body.text(game, pointer, definition::NAME_KEY)? != name {
            return Err("native country modifier differs from its definition");
        }
        Ok(definition::Operands {
            selector: body.field(definition::FEATURE_SELECTOR)?,
            flags: body.field(definition::FLAGS)?,
            eligibility_flags: self.flags,
        })
    }

    fn command_power(&self, game: &Game, countries: &[Country]) -> Result<TableRows> {
        let keys = [
            keys::AIR_ACE_BONUSES_FACTOR,
            keys::MAX_COMMAND_POWER,
            keys::MAX_COMMAND_POWER_MULT,
            keys::ACE_EFFECTIVENESS_FACTOR,
        ];
        let operands = [
            self.operands(game, keys[0], b"MODIFIER_ACE_BONUSES_FACTOR")?,
            self.operands(game, keys[1], b"MODIFIER_MAX_COMMAND_POWER")?,
            self.operands(game, keys[2], b"MODIFIER_MAX_COMMAND_POWER_MULT")?,
            self.operands(game, keys[3], b"MODIFIER_ACE_EFFECTIVENESS_FACTOR")?,
        ];
        let mut rows = Vec::with_capacity(countries.len());
        for country in countries {
            let [bonuses, maximum, factor, effectiveness] = game.country_modifiers(country.pointer, keys, operands)?;
            rows.push(CountryCommandPowerRow {
                canonical_slot: country.canonical_slot,
                allocated_command_power_raw: game.field(country.pointer, ccountry::ALLOCATED_COMMAND_POWER)?,
                max_command_power: Some(maximum),
                max_command_power_factor: Some(factor),
                ace_effectiveness_factor: Some(effectiveness),
                air_ace_bonuses_factor: Some(bonuses),
            });
        }
        rows.sort_unstable_by_key(|row| row.canonical_slot);
        Ok(TableRows::CountryCommandPower(rows))
    }
}

impl Game {
    pub(super) fn country_modifiers<const N: usize>(
        &self,
        country: usize,
        keys: [u32; N],
        operands: [definition::Operands; N],
    ) -> Result<[i64; N]> {
        let mut values = [Value::default(); N];
        modifier_accumulator::lookup_many_at(self, country + COUNTRY_MODIFIERS, &keys, &mut values)?;
        Ok(std::array::from_fn(|i| operands[i].effective(values[i].raw)))
    }

    pub(super) fn modifiers(&self, countries: &[Country], hour: i32, full: bool, snapshot: &mut Snapshot) {
        let source = Modifiers::read(self);
        snapshot.scheduled(TableId::ModifierDefinitions, hour, full, || source?.registry(self));
        snapshot.record(
            TableId::CountryCommandPower,
            source.and_then(|table| table.command_power(self, countries)),
        );
    }
}
