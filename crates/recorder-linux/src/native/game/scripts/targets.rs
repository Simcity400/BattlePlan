use super::{CHARACTER, Game, Result, TableRows};
use crate::native::game::Block;
use engine_native::creference_registry::resolve_linux;
use engine_native_memory::cpdx_array::Array;
use engine_scripts::saved_event_targets::{REFERENCES, STRIDE};
use engine_sites::Rva;
use replay_data::rows::GlobalSavedEventTargetRow as Target;

const REGISTRY: usize = 0x6b0;
const IN_GAME: usize = 0xa59;
const TARGET: Rva = Rva(0x446f140);
const NAMES: Rva = Rva(0x45b5b28);
const NAME_ID: usize = 0x68;
const STATE_ID: usize = 8;
const COUNTRY_ID: usize = 0xc;
const REGION: usize = 0x20;
const COMBATANT: usize = 0x28;
const UNIT_LEADER: usize = 0xc0;
const OPERATIVE: usize = 0x100;
const REFERENCE: usize = 8;

impl Game {
    pub(super) fn saved_event_targets(&self, state: usize) -> Result<TableRows> {
        if self.field::<u8>(state, IN_GAME)? != 1 {
            return Err("native saved event targets outside initialized game");
        }
        let registry_at = state + REGISTRY;
        let names_at = self.site(NAMES)?;
        let registry_header = self.field::<[u8; 16]>(registry_at, 0)?;
        let names_header = self.field::<[u8; 16]>(names_at, 0)?;
        let registry = Array::from_header(registry_header, STRIDE)
            .ok_or("invalid native saved event target array")?;
        let names = Array::from_header(names_header, 32)
            .ok_or("invalid native saved event target names")?;
        if registry.count != 0 && names.count > u32::from(u16::MAX) + 1 {
            return Err("native saved event target name IDs have wrapped");
        }
        let mut rows = Vec::new();
        for ordinal in 0..registry.count {
            let pointer = registry
                .element(ordinal, STRIDE)
                .ok_or("invalid native saved event target slot")?;
            let body = Block::<STRIDE>::read(self, pointer)?;
            if body.pointer(0)? != self.site(TARGET)? {
                return Err("native saved event target type mismatch");
            }
            let id = body.field::<u16>(NAME_ID)?;
            let name = names
                .element(u32::from(id), 32)
                .ok_or("native event target name index outside registry")?;
            let mut row = Target {
                ordinal,
                name: self.text(name)?,
                state: body.field(STATE_ID)?,
                country: body.field(COUNTRY_ID)?,
                character: (body.field::<u64>(REFERENCES[0])? >> 32) as u32,
                live: 0,
                character_leader: None,
            };
            if id == 0 {
                row.live |= Target::UNSAVED_NAME;
            }
            if body.field::<u64>(REGION)? != 0 {
                row.live |= Target::REGION;
            }
            if body.field::<u64>(COMBATANT)? != 0 {
                row.live |= Target::COMBATANT;
            }
            if row.state == 0 && row.country <= 0 {
                self.saved_references(&body, &mut row)?;
            }
            rows.push(row);
        }
        if self.field::<[u8; 16]>(registry_at, 0)? != registry_header
            || self.field::<[u8; 16]>(names_at, 0)? != names_header
        {
            return Err("native saved event targets changed during capture");
        }
        Ok(TableRows::GlobalSavedEventTargets(rows))
    }

    fn saved_references(&self, body: &Block<STRIDE>, row: &mut Target) -> Result<()> {
        for (index, offset) in REFERENCES.into_iter().enumerate() {
            let handle = body.field::<u64>(offset)?;
            let Some(object) = resolve_linux(self, &self.image, handle)? else {
                continue;
            };
            let kind = 1_u16 << index;
            if kind == Target::UNIT && object == 0x10 {
                continue;
            }
            row.live |= kind;
            if kind == Target::CHARACTER {
                self.check(object, CHARACTER, "native saved character type mismatch")?;
                if self.field::<u64>(object, REFERENCE)? != handle {
                    return Err("native saved character identity mismatch");
                }
                let leader = match self.pointer(object, UNIT_LEADER)? {
                    0 => resolve_linux(self, &self.image, self.field(object, OPERATIVE)?)?,
                    pointer => Some(pointer),
                };
                row.character_leader = leader
                    .map(|pointer| self.field(pointer, REFERENCE))
                    .transpose()?;
            }
        }
        Ok(())
    }
}
