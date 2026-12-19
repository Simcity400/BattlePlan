use super::{Game, PROVINCE, Result, complete};
use engine_native_land::battle_sounds;
use engine_native_memory::walk::Buffer;
use engine_sites::Rva;
use replay_data::rows::{BattleSoundRow, TableRows};

const BATTLE_SOUND_MANAGER: Rva = Rva(0x45a0f60);

impl Game {
    pub(super) fn battle_sounds(&self) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut provinces = Vec::new();
        let walk = battle_sounds::walk_with_sites(
            self,
            self.image.at(BATTLE_SOUND_MANAGER),
            || self.image.at(PROVINCE),
            Buffer::Growing(&mut rows),
            Buffer::Growing(&mut provinces),
        );
        let rows = complete(walk.outcome, rows)?;
        let provinces = provinces
            .get(..walk.provinces)
            .ok_or("invalid native battle sound arena")?;
        let mut sounds = Vec::with_capacity(rows.len());
        for row in rows {
            let members = provinces
                .get(row.provinces_start..row.provinces_start + row.provinces_len)
                .ok_or("invalid native battle sound members")?;
            sounds.push(BattleSoundRow {
                ordinal: row.ordinal,
                center_x: row.center_x,
                center_z: row.center_z,
                radius: row.radius,
                provinces: members.to_vec(),
                sounding: row.sounding,
                object: row.object,
            });
        }
        Ok(TableRows::BattleSounds(sounds))
    }
}
