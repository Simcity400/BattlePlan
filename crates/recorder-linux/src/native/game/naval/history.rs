use super::{Block, Game, Result, Rva, Snapshot, TableId, TableRows};
use crate::native::game::{DATE, PERSISTENT_DATE, PROVINCE, air::SUBUNIT};
use engine_native::{cprovince, csub_unit_definition};
use engine_naval_history::{csunk_convoy_info as convoy, csunk_ship_info as ship};
use replay_data::rows::{SunkConvoyRow, SunkShipEntry, SunkShipsRow};

const SUNK_SHIPS: usize = 0x588;
const SUNK_CONVOYS: usize = 0x5a0;
const SUNK_SHIP: Rva = Rva(0x448ae10);
const SUNK_CONVOY: Rva = Rva(0x448ad98);
const NULL_SUBUNIT: Rva = Rva(0x448ac30);
const SUBUNIT_NAME: usize = 0x10;

impl Game {
    pub(super) fn naval_history(
        &self,
        state: usize,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        snapshot.scheduled(TableId::SunkConvoys, hour, full, || {
            self.sunk_convoys(state)
        });
        snapshot.scheduled(TableId::SunkShips, hour, full, || {
            let mut entries = Vec::new();
            for pointer in self.pointers(state, SUNK_SHIPS)? {
                let entry = self.sunk_ship(pointer)?;
                if entry.sink_hour <= 0 || entry.sink_hour > hour {
                    return Err("native ship loss date outside recorded hour");
                }
                entries.push(entry);
            }
            Ok(TableRows::SunkShips(vec![SunkShipsRow { entries }]))
        });
    }

    fn sunk_convoys(&self, state: usize) -> Result<TableRows> {
        let mut rows = Vec::new();
        for pointer in self.pointers(state, SUNK_CONVOYS)? {
            let body = Block::<{ convoy::READ_EXTENT }>::read(self, pointer)?;
            if body.pointer(0)? != self.site(SUNK_CONVOY)? {
                return Err("native convoy loss type mismatch");
            }
            rows.push(SunkConvoyRow {
                month: body.field(convoy::MONTH)?,
                killer_country: body.field(convoy::KILLER_COUNTRY)?,
                owner_country: body.field(convoy::OWNER_COUNTRY)?,
                convoys: body.field(convoy::CONVOYS)?,
                ordinal: rows.len() as u32,
            });
        }
        rows.sort_unstable_by_key(|row| (row.month as u32, row.killer_country, row.owner_country));
        Ok(TableRows::SunkConvoys(rows))
    }

    pub(in crate::native::game) fn sunk_ship(&self, pointer: usize) -> Result<SunkShipEntry> {
        let body = Block::<{ ship::SIZE }>::read(self, pointer)?;
        if body.pointer(0)? != self.site(SUNK_SHIP)?
            || body.pointer(ship::SINK_DATE)? != self.site(DATE)?
            || body.pointer(ship::SINK_DATE_PERSISTENT)? != self.site(PERSISTENT_DATE)?
        {
            return Err("native ship loss or date type mismatch");
        }
        let cause_record = body.field::<u8>(ship::CAUSE_RECORD)?;
        let assisted_kill = body.field::<u8>(ship::ASSISTED_KILL)?;
        if cause_record > 1 || assisted_kill > 1 {
            return Err("invalid native ship loss flags");
        }
        let class = |source| -> Result<(u32, Vec<u8>)> {
            let vtable = self.pointer(source, 0)?;
            if vtable != self.site(SUBUNIT)? && vtable != self.site(NULL_SUBUNIT)? {
                return Err("native ship loss class mismatch");
            }
            Ok((
                self.field(source, csub_unit_definition::TOKEN)?,
                self.text(source + SUBUNIT_NAME)?,
            ))
        };
        let (class_token, class_name) = class(body.pointer(ship::SHIP_CLASS)?)?;
        let attribution = body.pointer(ship::ATTRIBUTION_CLASS)?;
        let (attribution_class_token, attribution_class_name) = if attribution == 0 {
            (0, Vec::new())
        } else {
            class(attribution)?
        };
        let province_pointer = body.pointer(ship::PROVINCE)?;
        let province = if province_pointer == 0 {
            0
        } else {
            self.check(
                province_pointer,
                PROVINCE,
                "native ship loss province type mismatch",
            )?;
            self.field(province_pointer, cprovince::ID)?
        };
        Ok(SunkShipEntry {
            ship_name: body.text(self, pointer, ship::SHIP_NAME)?,
            attribution_name: body.text(self, pointer, ship::ATTRIBUTION_SOURCE_NAME)?,
            class_name,
            attribution_class_name,
            victim_country: body.field(ship::VICTIM_COUNTRY)?,
            attacker_country: body.field(ship::ATTACKER_COUNTRY)?,
            sink_hour: body.field(ship::SINK_HOUR)?,
            class_token,
            attribution_class_token,
            attribution_class_present: u8::from(attribution != 0),
            model_level: body.field(ship::MODEL_LEVEL)?,
            victim_equipment_variant: body.field(ship::VICTIM_EQUIPMENT_VARIANT)?,
            damage_source_reference: body.field(ship::DAMAGE_SOURCE_REFERENCE)?,
            province,
            province_present: u8::from(province_pointer != 0),
            battle: body.field(ship::BATTLE)?,
            cause_record,
            assisted_kill,
        })
    }
}
