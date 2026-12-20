use super::{Array, Country, Game, Result, TableRows};
use crate::native::game::{
    cores::words,
    intel,
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
};
use engine_intelligence::{
    cstrategic_operative as strategic, cstrategic_operative_manager as manager,
};
use engine_native::{creference_registry, modifier_accumulator, operative_action as action};
use engine_native_intelligence::{
    ccryptology as crypto, cintelligence_agency as agency, coperative_leader as leader,
    operative_action_implementation as mission,
};
use engine_raid_inputs::raid_intel_inputs::{CRYPTO, DEFENSE, KEYS};
use replay_data::rows::{RaidCounterOperative, RaidIntelInputRow, Recorded, printed_tree};
use std::sync::Arc;

const MISSIONS: usize = 0x28;
const NATIONALITIES: usize = 0xe58;
const OPERATIVE_MODIFIERS: usize = 0x3e8;

impl Game {
    pub(in crate::native::game::air) fn raid_intelligence(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
    ) -> Result<TableRows> {
        let manager = self.pointer(state, intel::STRATEGIC_MANAGER)?;
        let roster = if manager == 0 {
            None
        } else {
            self.check(
                manager,
                intel::MANAGER,
                "invalid native raid operative manager",
            )?;
            Some(self.slots(manager, manager::OPERATIVES_DATA)?)
        };
        let definitions = Modifiers::read(self)?;
        let defense = definitions.registered_operands(self, KEYS[DEFENSE])?;
        let crypto = definitions.registered_operands(self, KEYS[CRYPTO])?;
        let mut rows = Vec::with_capacity(countries.len());
        for &country in countries {
            let strategic = match &roster {
                None => 0,
                Some(objects) => *objects
                    .get(country.canonical_slot as usize)
                    .ok_or("native raid operative slot missing")?,
            };
            let mut row = RaidIntelInputRow {
                country: country.id,
                strategic_present: u8::from(strategic != 0),
                defense_tree: Recorded::Value(None),
                ..Default::default()
            };
            let root = country.pointer + COUNTRY_MODIFIERS;
            if self.raid_cryptology(country)? {
                let raw = modifier_accumulator::lookup_at(self, root, KEYS[CRYPTO])?.raw;
                row.crypto_strength = Some(crypto.effective(raw));
            }
            if strategic != 0 {
                self.check(
                    strategic,
                    intel::STRATEGIC_OPERATIVE,
                    "invalid native raid strategic operative",
                )?;
                if self.air_slot(links, self.field(strategic, strategic::OWNER)?)?
                    != country.canonical_slot
                {
                    return Err("native raid strategic operative owner mismatch");
                }
                let raw = modifier_accumulator::lookup_at(self, root, KEYS[DEFENSE])?.raw;
                row.country_defense = defense.effective(raw);
                row.defense_tree = Recorded::Value(
                    self.modifier_trees(root, [KEYS[DEFENSE]])
                        .ok()
                        .filter(|[tree]| {
                            tree.first()
                                .is_some_and(|node| node.value == row.country_defense)
                        })
                        .and_then(|[tree]| printed_tree(&tree).ok())
                        .map(Arc::new),
                );
                let missions = self.array(strategic, MISSIONS, 8)?;
                for ordinal in 0..missions.count {
                    let entry = missions
                        .element(ordinal, 8)
                        .ok_or("invalid native raid intelligence mission")?;
                    let handle = self.field(entry, 0)?;
                    if let Some(operative) = self.raid_counteroperative(handle, country, links)? {
                        row.operatives.push(operative);
                    }
                }
            }
            rows.push(row);
        }
        rows.sort_unstable_by_key(|row| row.country);
        Ok(TableRows::RaidIntelInputs(rows))
    }

    fn raid_cryptology(&self, country: Country) -> Result<bool> {
        let agency = self.pointer(country.pointer, intel::COUNTRY_AGENCY)?;
        if agency == 0 {
            return Ok(false);
        }
        self.check(
            agency,
            intel::AGENCY,
            "native raid intelligence agency mismatch",
        )?;
        if self.pointer(agency, agency::OWNER_COUNTRY)? != country.pointer {
            return Err("native raid intelligence agency owner mismatch");
        }
        let crypto = self.pointer(agency, agency::CRYPTOLOGY)?;
        if crypto == 0 {
            return Ok(false);
        }
        self.check(
            crypto,
            intel::CRYPTOLOGY,
            "native raid cryptology type mismatch",
        )?;
        if self.pointer(crypto, crypto::OWNER_COUNTRY)? != country.pointer {
            return Err("native raid cryptology owner mismatch");
        }
        Ok(true)
    }

    fn raid_counteroperative(
        &self,
        handle: u64,
        country: Country,
        links: Array,
    ) -> Result<Option<RaidCounterOperative>> {
        let Some(pointer) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(None);
        };
        if self.reference(pointer, intel::OPERATIVE, leader::HANDLE_TYPE)? != handle {
            return Err("native raid counteroperative identity mismatch");
        }
        let Some((action::COUNTER_INTELLIGENCE, mission)) = self.mission_implementation(pointer)?
        else {
            return Ok(None);
        };
        let target = self.field(mission, mission::TARGET_COUNTRY)?;
        if self.air_slot(links, target)? != country.canonical_slot {
            return Ok(None);
        }
        let definition = Modifiers::read(self)?.registered_operands(self, KEYS[DEFENSE])?;
        let value = |address| -> Result<i64> {
            let entry = modifier_accumulator::lookup_at(self, address, KEYS[DEFENSE])?;
            Ok(definition.effective(entry.raw))
        };
        let mut context = 0;
        for nationality in words(self, self.array(pointer, NATIONALITIES, 4)?)? {
            if self.air_slot(links, nationality)? == country.canonical_slot {
                if let Some(root) = self.operative_nationality_modifier()? {
                    context = value(root)?;
                }
                break;
            }
        }
        Ok(Some(RaidCounterOperative {
            handle,
            context,
            defense: value(pointer + OPERATIVE_MODIFIERS)?,
        }))
    }
}
