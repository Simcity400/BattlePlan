use super::*;
use crate::native::game::{STATE, equipment::EQUIPMENT_POOL, land};
use engine_native::{
    carmy_combat_inputs, cequipment_variant as variant, cname_group_member as member,
    equipment_entry as entry,
};
use engine_native_air::cstrategic_air_manager;

const NAME_GROUP_TYPE: Rva = Rva(0x446e458);
const SHIP_MEMBER: usize = 0x7f8;
const MEMBER_SHIP: usize = 0x40;
const ARMY_RAID_REFERENCE: usize = 0x32c;
const BASE_ACCESS: usize = 0x88;

impl Operands {
    fn string(&mut self, kind: u32, bytes: &[u8]) -> Result<()> {
        self.push(kind, u32::MAX, bytes.len() as i64)?;
        for (index, chunk) in bytes.chunks(8).enumerate() {
            let mut value = [0; 8];
            value[..chunk.len()].copy_from_slice(chunk);
            self.push(kind, index as u32, i64::from_le_bytes(value))?;
        }
        Ok(())
    }

    fn independent_string(&mut self, kind: u32, value: Result<Vec<u8>>) -> Result<()> {
        match value {
            Ok(bytes) => self.string(kind, &bytes),
            Err(_) => self.push(kind, u32::MAX, NameReadError::Unreadable.code()),
        }
    }
}

impl Tooltip<'_> {
    pub(super) fn unit_names(
        &self,
        army: Option<usize>,
        wing: Option<usize>,
        out: &mut Operands,
    ) -> Result<()> {
        let game = self.game;
        out.push(NAME, ARMY_RESOLVED, i64::from(army.is_some()))?;
        out.push(NAME, WING_RESOLVED, i64::from(wing.is_some()))?;
        let reference: u64 = match (army, wing) {
            (Some(pointer), _) => game.field(pointer, ARMY_RAID_REFERENCE)?,
            (_, Some(pointer)) => game.field(pointer, air::RAID_REFERENCE)?,
            _ => return Ok(()),
        };
        out.push(NAME, UNIT_RAID_REFERENCE, reference as i64)?;
        let resolved = creference_registry::resolve_linux(game, &game.image, reference)?;
        out.push(NAME, UNIT_RAID_RESOLVED, i64::from(resolved.is_some()))?;
        if let Some(army) = army {
            self.member(
                game.pointer(army, carmy_combat_inputs::NAME_GROUP_MEMBER)?,
                false,
                out,
            )?;
        } else if let Some(wing) = wing {
            out.independent_string(WING_NAME, game.text(wing + air::NAME))?;
        }
        Ok(())
    }

    pub(super) fn source(&self, instance: &Instance, out: &mut Operands) -> Result<()> {
        let game = self.game;
        let body = &instance.body;
        let airbase = match game.raid_source(body, self.links)?.kind {
            Some(0) => {
                let country = body.field(SOURCE + source::COUNTRY)?;
                let owner = self
                    .owner(country)?
                    .ok_or("native raid source air owner missing")?;
                let province = body.pointer(SOURCE + source::PROVINCE)?;
                let state = game.pointer(province, target::PROVINCE_STATE)?;
                game.check(state, STATE, "native raid source state mismatch")?;
                let access = game.pointer(owner, BASE_ACCESS)?;
                game.check(access, air::MANAGER, "native raid source manager mismatch")?;
                let bases = game.array(access, cstrategic_air_manager::STATE_AIR_BASES, 8)?;
                let at = bases
                    .element(game.field(state, air::STATE_ID)?, 8)
                    .ok_or("native raid source base outside roster")?;
                game.pointer(at, 0)?
            }
            Some(3 | 4) => {
                let reference: u64 = body.field(SOURCE + SHIP)?;
                out.push(REFERENCES, 2, reference as i64)?;
                let ship = self.ship(reference)?;
                out.push(NAME, SOURCE_SHIP_RESOLVED, i64::from(ship.is_some()))?;
                if let Some(ship) = ship {
                    self.member(game.pointer(ship, SHIP_MEMBER)?, true, out)?;
                    game.pointer(ship, air::CARRIER_AIR_BASE)?
                } else {
                    0
                }
            }
            _ => return Ok(()),
        };
        let kind = if airbase == 0 {
            -1
        } else {
            game.check(
                airbase,
                air::AIR_BASE,
                "native raid source airbase mismatch",
            )?;
            game.field::<i32>(airbase, air::KIND)?
        };
        out.push(NAME, SOURCE_AIR_BASE_KIND, i64::from(kind))
    }

    fn member(&self, pointer: usize, source: bool, out: &mut Operands) -> Result<()> {
        let game = self.game;
        let body = Block::<{ member::INPUT_SPAN }>::read(game, pointer)?;
        if body.pointer(0)? != game.site(land::NAME_MEMBER)? {
            return Err("native raid name member mismatch");
        }
        let (scalar, group_kind, custom_kind) = if source {
            out.independent_string(
                SOURCE_CACHED_NAME,
                body.text(game, pointer, member::CACHED_NAME),
            )?;
            (SOURCE_NAME, SOURCE_NAME_GROUP, SOURCE_CUSTOM_NAME)
        } else {
            (NAME, NAME_GROUP, CUSTOM_NAME)
        };
        let kind = body.field::<i32>(member::TYPE)?;
        let programmatic = body.field::<u8>(member::FLAG_B)?;
        let custom = body.text(game, pointer, member::OVERRIDE_NAME)?;
        out.push(scalar, NAME_MEMBER_TYPE, i64::from(kind))?;
        out.push(
            scalar,
            NAME_MEMBER_ORDER,
            i64::from(body.field::<i32>(member::ORDER)?),
        )?;
        out.push(
            scalar,
            NAME_MEMBER_ORDERED,
            i64::from(body.field::<u8>(member::FLAG_A)?),
        )?;
        out.push(scalar, NAME_MEMBER_PROGRAMMATIC, i64::from(programmatic))?;
        out.push(
            scalar,
            NAME_MEMBER_OVERRIDE_NAME_LENGTH,
            custom.len() as i64,
        )?;
        if !custom.is_empty() {
            if programmatic == 0 {
                out.string(custom_kind, &custom)?;
            }
            return Ok(());
        }
        let group = match kind {
            0 => {
                let handle: u64 = body.field(member::TEMPLATE_REFERENCE)?;
                out.push(scalar, NAME_MEMBER_TEMPLATE_REFERENCE, handle as i64)?;
                let Some(template) = creference_registry::resolve_linux(game, &game.image, handle)?
                else {
                    return Ok(());
                };
                game.check(
                    template,
                    land::DIVISION_TEMPLATE,
                    "native raid name template mismatch",
                )?;
                game.pointer(template, member::TEMPLATE_NAME_GROUP)?
            }
            1 => {
                let variant = match body.pointer(member::NAMING_EQUIPMENT)? {
                    0 => self.ship_equipment(body.pointer(MEMBER_SHIP)?)?,
                    pointer => pointer,
                };
                if variant == 0 {
                    return Ok(());
                }
                game.variant(variant)?;
                game.pointer(
                    variant,
                    engine_sites::after_strength(variant::DIVISION_NAMES_GROUP),
                )?
            }
            _ => return Ok(()),
        };
        if group != 0 {
            game.check(group, NAME_GROUP_TYPE, "native raid name group mismatch")?;
            out.string(group_kind, &game.text(group + member::GROUP_KEY)?)?;
        }
        Ok(())
    }

    fn ship_equipment(&self, ship: usize) -> Result<usize> {
        if ship == 0 {
            return Ok(0);
        }
        let game = self.game;
        game.check(ship, naval::SHIP, "native raid naming ship mismatch")?;
        let pool = ship + cship::EQUIPMENT_POOL;
        game.check(pool, EQUIPMENT_POOL, "native raid equipment pool mismatch")?;
        let entries = game.array(pool, variant::pool::ITEMS, entry::STRIDE)?;
        let mut best = None;
        for index in 0..entries.count {
            let at = entries
                .element(index, entry::STRIDE)
                .ok_or("native raid ship equipment outside roster")?;
            let item = Block::<{ entry::STRIDE }>::read(game, at)?;
            let amount = item.field::<i64>(entry::AMOUNT)?;
            if best.is_none_or(|(_, old)| amount > old) {
                best = Some((item.pointer(entry::VARIANT)?, amount));
            }
        }
        Ok(best.map_or(0, |(pointer, _)| pointer))
    }
}
