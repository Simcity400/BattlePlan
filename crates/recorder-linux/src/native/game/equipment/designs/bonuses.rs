use super::{Array, Game, Owners, Result, Rva, TableRows, stat_entries, terrain, variant};
use replay_data::rows::{
    VariantBonusSnapshotRow, VariantBonusSource, VariantNamedBonus, variant_bonus_snapshot_id,
};
use std::collections::{BTreeMap, HashMap};

const IDEA: Rva = Rva(0x43ac768);
const NAMED: Rva = Rva(0x43a3ab0);
const SPECIFIC: Rva = Rva(0x43a3980);
const TRAIT: Rva = Rva(0x43ab808);

#[derive(Default)]
pub(super) struct Bonuses {
    direct: HashMap<usize, u64>,
    rows: BTreeMap<u64, VariantBonusSnapshotRow>,
}

impl Bonuses {
    pub(super) fn factor(&self, ids: &[u64], index: u32) -> Result<i64> {
        ids.iter().try_fold(0i64, |sum, id| {
            let row = self.rows.get(id).ok_or("native variant bonus missing")?;
            let stat = row.source.stats.iter().find(|entry| entry.index == index);
            Ok(sum.wrapping_add(stat.map_or(0, |entry| entry.value)))
        })
    }

    fn insert(&mut self, source: VariantBonusSource) -> Result<u64> {
        let id = variant_bonus_snapshot_id(&source);
        if let Some(previous) = self.rows.get(&id) {
            if !previous.holds(&source) {
                return Err("conflicting native equipment bonus snapshots");
            }
        } else {
            self.rows
                .insert(id, VariantBonusSnapshotRow::new(id, source));
        }
        Ok(id)
    }

    pub(super) fn table(self) -> TableRows {
        TableRows::VariantBonusSnapshots(self.rows.into_values().collect())
    }

    pub(super) fn direct(&mut self, game: &Game, array: Array) -> Result<Vec<u64>> {
        let mut ids = Vec::new();
        for pointer in game.read_slots(array)? {
            if let Some(&id) = self.direct.get(&pointer) {
                ids.push(id);
                continue;
            }
            let id = self.insert(source(game, pointer)?)?;
            self.direct.insert(pointer, id);
            ids.push(id);
        }
        Ok(ids)
    }

    pub(super) fn named(
        &mut self,
        game: &Game,
        owners: &Result<Owners>,
        owner: u32,
        handles: &[u32],
    ) -> Result<Vec<u64>> {
        let mut ids = Vec::new();
        if handles.is_empty() {
            return Ok(ids);
        }
        let owners = owners.as_ref().map_err(|&reason| reason)?;
        let status = owners.production(game, owners.resolve(game, owner)?)?;
        let roster = game.array(
            status,
            variant::COUNTRY_NAMED_BONUSES,
            variant::NAMED_BONUS_STRIDE,
        )?;
        for &handle in handles {
            if handle == u32::MAX {
                continue;
            }
            for index in 0..roster.count {
                let at = roster
                    .element(index, variant::NAMED_BONUS_STRIDE)
                    .ok_or("native equipment bonus index outside roster")?;
                if game.field::<u32>(at, variant::NAMED_BONUS_HANDLE)? != handle {
                    continue;
                }
                game.check(at, NAMED, "native named equipment bonus type mismatch")?;
                let specific = at + variant::NAMED_BONUS_SPECIFIC;
                game.check(
                    specific,
                    SPECIFIC,
                    "native named equipment bonus source mismatch",
                )?;
                let mut bonus = source(game, specific)?;
                bonus.named = Some(VariantNamedBonus {
                    owner,
                    handle,
                    name: game.text(at + variant::NAMED_BONUS_NAME)?,
                    description: game.text(at + variant::NAMED_BONUS_DESCRIPTION)?,
                });
                ids.push(self.insert(bonus)?);
                break;
            }
        }
        Ok(ids)
    }
}

fn source(game: &Game, pointer: usize) -> Result<VariantBonusSource> {
    let class = game.pointer(pointer, 0)?;
    let mut source = VariantBonusSource::default();
    if class == game.site(TRAIT)? {
        let idea = game.pointer(pointer, variant::BONUS_IDEA)?;
        if idea != 0 {
            game.check(idea, IDEA, "native equipment bonus idea type mismatch")?;
            source.idea_token = Some(game.field(idea, 8)?);
            source.idea = Some(game.text(idea + engine_native_parts::cidea::TOKEN)?);
        }
        source.trait_name = Some(game.text(pointer + variant::TRAIT_BONUS_NAME)?);
    } else if class != game.site(SPECIFIC)? {
        return Err("unknown native equipment bonus source type");
    }
    source.stats = stat_entries(game, game.array(pointer, variant::BONUS_STATS, 16)?)?;
    source.terrain_attrition = terrain(game, game.array(pointer, variant::BONUS_TERRAIN, 8)?)?;
    Ok(source)
}
