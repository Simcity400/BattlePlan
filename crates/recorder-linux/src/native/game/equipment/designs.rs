mod bonuses;
mod changes;
mod modifiers;
mod owners;
mod speed;

use super::{
    Block, CaptureHour, EQUIPMENT_TYPE, EQUIPMENT_VARIANT, Game, MODULE, Result, Snapshot, TOKEN,
    TableId, TableRows, entries, equipment_variant_identity, organisations, read_blocks, tokens,
    visit_entries,
};
use bonuses::Bonuses;
pub(in crate::native::game) use changes::DesignBaseline;
use engine_native::{cequipment_variant as variant, cname_group_member, creference_registry};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::{equipment_module_entry as module, equipment_upgrade_entry as upgrade};
use engine_sites::{Rva, after_strength};
use owners::Owners;
use replay_data::rows::{
    DesignOrganisationLivenessRow, IndustrialOrganisationBonus, Recorded, VariantDefinitionRow,
    VariantDesignState, VariantMissionStats, VariantModuleMissionExclusion, VariantModuleRow,
    VariantStatEntry, VariantStatsRow, VariantUpgradeRow,
};
use std::collections::{BTreeMap, HashMap};

const NULL_TYPE: Rva = Rva(0x43a20c0);
const UPGRADE: Rva = Rva(0x43a4d08);
const UPGRADE_INSTANCE: Rva = Rva(0x43a3340);
const NAME_GROUP: Rva = Rva(0x446e458);
const EQUIPMENT_VARIANTS: usize = 0x6f8;
const EQUIPMENT_TOKEN: usize = 0x14;
const CREATOR: usize = 0x18;
const ORIGIN: usize = 0x1c;
const APPEND_VARIANT_NAME: usize = 0x20;
const ARCHETYPE: usize = 0x538;
const MODULE_ACTIVE: usize = 0xc;
const MODULE_ENTRIES: usize = variant::MODULES + 8;
const UPGRADE_ENTRIES: usize = variant::UPGRADES + 8;
const COST_CURRENCY: usize = 0xd8;
const MISSION_STRIDE: usize = 40;
const MISSION_STATS: usize = 16;

type Variant = Block<0x4c0>;

#[derive(Default)]
pub(in crate::native::game) struct DesignHistory {
    definitions: Vec<VariantDefinitionRow>,
    modules: Vec<VariantModuleRow>,
    upgrades: Vec<VariantUpgradeRow>,
    stats: Vec<VariantStatsRow>,
    organisations: BTreeMap<u64, bool>,
    bonuses: Bonuses,
    types: HashMap<usize, (u32, u32)>,
    module_types: HashMap<usize, (u32, u8)>,
    upgrade_types: HashMap<usize, (i32, u32)>,
    first_currency: HashMap<u64, u32>,
    team_owners: BTreeMap<u64, u32>,
}

const BASELINE: [TableId; 4] = [
    TableId::VariantDefinitions,
    TableId::VariantModules,
    TableId::VariantUpgrades,
    TableId::VariantStats,
];
const HOURLY: [TableId; 3] = [
    TableId::DesignOrganisationLiveness,
    TableId::VariantBonusSnapshots,
    TableId::VariantChanges,
];

pub(super) fn capture(
    game: &Game,
    state: usize,
    sources: &[(u32, usize)],
    capture: CaptureHour<'_>,
    snapshot: &mut Snapshot,
) {
    let owners = Owners::read(game, state);
    match DesignHistory::read(game, state, &owners) {
        Ok(rows) => {
            let owners = owners.as_ref().map_err(|&reason| reason);
            snapshot.record(
                TableId::DesignCountryModifiers,
                owners.and_then(|owners| rows.modifiers(game, owners, sources)),
            );
            snapshot.record(
                TableId::DesignCountryTemplates,
                owners.map(|owners| owners.table(game, &rows)),
            );
            rows.publish(capture, snapshot);
        }
        Err(reason) => {
            snapshot.group(BASELINE, Err(reason));
            snapshot.group(HOURLY, Err(reason));
            snapshot.record(TableId::DesignCountryModifiers, Err(reason));
            snapshot.record(TableId::DesignCountryTemplates, Err(reason));
        }
    }
}

fn array(body: &Variant, offset: usize, stride: usize) -> Result<Array> {
    Array::from_header(body.field(offset)?, stride).ok_or("invalid native variant array")
}

fn stat_entries(game: &Game, array: Array) -> Result<Vec<VariantStatEntry>> {
    entries(game, array, |item: Block<16>| {
        let index = item.field::<u32>(0)? as usize;
        if index >= variant::MAX_STAT_COUNT {
            return Err("native design stat index outside the verified stat block");
        }
        Ok(VariantStatEntry {
            index: engine_sites::stat_index(index) as u32,
            value: item.field(8)?,
        })
    })
}

fn terrain(game: &Game, array: Array) -> Result<Vec<i64>> {
    entries(game, array, |item: Block<8>| Ok(i64::from_le_bytes(item.0)))
}

fn missions(game: &Game, body: &Variant) -> Result<Vec<VariantMissionStats>> {
    let groups = array(
        body,
        after_strength(variant::MISSION_GROUP_DATA),
        MISSION_STRIDE,
    )?;
    entries(game, groups, |entry: Block<MISSION_STRIDE>| {
        let stats = Array::from_header(entry.field(MISSION_STATS)?, 16)
            .ok_or("invalid native variant mission stats")?;
        Ok(VariantMissionStats {
            mask: entry.field(0)?,
            stats: stat_entries(game, stats)?,
        })
    })
}

fn equipment_token(game: &Game, pointer: usize) -> Result<u32> {
    let header = Block::<12>::read(game, pointer)?;
    let class = header.pointer(0)?;
    if class != game.site(EQUIPMENT_TYPE)? && class != game.site(NULL_TYPE)? {
        return Err("native variant equipment type mismatch");
    }
    header.field(TOKEN)
}

fn stat(body: &Variant, index: u32) -> Result<i64> {
    body.field(variant::STATS + engine_sites::native_stat_index(index as usize) * 8)
}

impl DesignHistory {
    fn read(game: &Game, state: usize, owners: &Result<Owners>) -> Result<Self> {
        if engine_sites::stat_count() != variant::MAX_STAT_COUNT {
            return Err("native equipment stat layout unavailable");
        }
        let mut rows = Self::default();
        let expected = game.site(EQUIPMENT_VARIANT)?;
        let registry = game.pointers(state, EQUIPMENT_VARIANTS)?;
        read_blocks(game.pid, &registry, |_, pointer, body: Variant| {
            let id = equipment_variant_identity::identity_header(expected, body.field(0)?)?;
            rows.push(game, owners, pointer, id, &body)
        })?;
        if registry != game.pointers(state, EQUIPMENT_VARIANTS)? {
            return Err("native variant registry changed during capture");
        }
        rows.definitions.sort_unstable_by_key(|row| row.id);
        if rows
            .definitions
            .windows(2)
            .any(|pair| pair[0].id == pair[1].id)
        {
            return Err("duplicate native variant handle");
        }
        rows.modules
            .sort_unstable_by_key(|row| (row.variant, row.source_ordinal));
        rows.upgrades
            .sort_unstable_by_key(|row| (row.variant, row.source_ordinal));
        rows.stats.sort_unstable_by_key(|row| row.variant);
        Ok(rows)
    }

    fn definition(&mut self, game: &Game, body: &Variant) -> Result<(u32, u32)> {
        let pointer = body.pointer(after_strength(variant::DEFINITION))?;
        let (token, archetype) = match self.types.get(&pointer) {
            Some(&tokens) => tokens,
            None => {
                let token = equipment_token(game, pointer)?;
                let archetype = equipment_token(game, game.pointer(pointer, ARCHETYPE)?)?;
                self.types.insert(pointer, (token, archetype));
                (token, archetype)
            }
        };
        if token != body.field::<u32>(EQUIPMENT_TOKEN)? {
            return Err("native variant and equipment definition tokens differ");
        }
        Ok((token, archetype))
    }

    fn module(&mut self, game: &Game, pointer: usize) -> Result<(u32, u8)> {
        if let Some(&held) = self.module_types.get(&pointer) {
            return Ok(held);
        }
        let body = Block::<{ MODULE_ACTIVE + 1 }>::read(game, pointer)?;
        if body.pointer(0)? != game.site(MODULE)? {
            return Err("native variant module class mismatch");
        }
        let definition = (body.field(TOKEN)?, body.field(MODULE_ACTIVE)?);
        self.module_types.insert(pointer, definition);
        Ok(definition)
    }

    fn parts(&mut self, game: &Game, id: u64, body: &Variant) -> Result<()> {
        let modules = array(body, MODULE_ENTRIES, module::STRIDE)?;
        visit_entries(
            game,
            modules,
            |source_ordinal, entry: Block<{ module::STRIDE }>| {
                let (definition_token, definition_active) =
                    self.module(game, entry.pointer(module::DEFINITION)?)?;
                self.modules.push(VariantModuleRow {
                    variant: id,
                    source_ordinal,
                    slot: entry.field(module::SLOT)?,
                    definition_token,
                    definition_active,
                });
                Ok(())
            },
        )?;
        if body.pointer(variant::UPGRADES)? != game.site(UPGRADE_INSTANCE)? {
            return Err("native variant upgrade instance class mismatch");
        }
        let upgrades = array(body, UPGRADE_ENTRIES, upgrade::STRIDE)?;
        visit_entries(
            game,
            upgrades,
            |source_ordinal, entry: Block<{ upgrade::STRIDE }>| {
                let pointer = entry.pointer(upgrade::DEFINITION)?;
                let (definition_token, currency) = match self.upgrade_types.get(&pointer) {
                    Some(&held) => held,
                    None => {
                        let definition = Block::<{ COST_CURRENCY + 4 }>::read(game, pointer)?;
                        if definition.pointer(0)? != game.site(UPGRADE)? {
                            return Err("native variant upgrade class mismatch");
                        }
                        let decoded = (definition.field(TOKEN)?, definition.field(COST_CURRENCY)?);
                        self.upgrade_types.insert(pointer, decoded);
                        decoded
                    }
                };
                if source_ordinal == 0 {
                    self.first_currency.insert(id, currency);
                }
                self.upgrades.push(VariantUpgradeRow {
                    variant: id,
                    source_ordinal,
                    definition_token,
                    level: entry.field(upgrade::LEVEL_STORAGE)?,
                });
                Ok(())
            },
        )
    }

    fn team_is_live(&mut self, game: &Game, team: u64) -> Result<bool> {
        if team == 0 {
            return Ok(false);
        }
        if let Some(&live) = self.organisations.get(&team) {
            return Ok(live);
        }
        let pointer = creference_registry::resolve_linux(game, &game.image, team)?;
        if let Some(pointer) = pointer {
            self.team_owners
                .insert(team, organisations::owner(game, pointer, team)?);
        }
        let live = pointer.is_some();
        self.organisations.insert(team, live);
        Ok(live)
    }

    fn push(
        &mut self,
        game: &Game,
        owners: &Result<Owners>,
        pointer: usize,
        id: u64,
        body: &Variant,
    ) -> Result<()> {
        let (equipment_token, archetype_token) = self.definition(game, body)?;
        self.parts(game, id, body)?;
        let creator_link = body.field(CREATOR)?;
        let origin_link = body.field(ORIGIN)?;
        let parent = body.pointer(after_strength(variant::PARENT))?;
        let group = body.pointer(after_strength(variant::DIVISION_NAMES_GROUP))?;
        let division_names_group = if group == 0 {
            None
        } else {
            game.check(group, NAME_GROUP, "native variant name group type mismatch")?;
            Some(game.text(group + cname_group_member::GROUP_KEY)?)
        };
        let exclusions = array(body, after_strength(variant::MODULE_MISSION_EXCLUSIONS), 16)?;
        let module_mission_exclusions = entries(game, exclusions, |item: Block<16>| {
            Ok(VariantModuleMissionExclusion {
                module_token: self.module(game, item.pointer(0)?)?.0,
                mask: item.field(8)?,
            })
        })?;
        let resources = array(body, after_strength(variant::BUILD_RESOURCES), 16)?;
        let build_resources = entries(game, resources, |entry: Block<16>| {
            Ok(VariantStatEntry {
                index: entry.field(8)?,
                value: entry.field(0)?,
            })
        })?;
        let design_team = body.field(after_strength(variant::DESIGN_TEAM))?;
        let design_team_traits = body.field(after_strength(variant::DESIGN_TEAM_TRAITS))?;
        let bonuses = array(body, after_strength(variant::DESIGN_TEAM_BONUS), 16)?;
        let design_team_bonus = entries(game, bonuses, |item: Block<16>| {
            Ok(VariantStatEntry {
                index: item.field(0)?,
                value: item.field(8)?,
            })
        })?;
        let mut values = [None; variant::STAT_LANE_COUNT];
        for (lane, index) in values.iter_mut().zip(VariantStatsRow::LANE_STATS) {
            *lane = Some(stat(body, index)?);
        }
        self.stats.push(VariantStatsRow {
            variant: id,
            values,
            organisation: design_team,
            organisation_trait_count: design_team_traits,
            organisation_bonuses: design_team_bonus
                .iter()
                .map(|entry| IndustrialOrganisationBonus {
                    key: entry.index,
                    value_raw: entry.value,
                })
                .collect(),
        });
        let stat_cache = VariantStatsRow::cache_stats_for(variant::MAX_STAT_COUNT)
            .map(|index| {
                Ok(VariantStatEntry {
                    index,
                    value: stat(body, index)?,
                })
            })
            .collect::<Result<_>>()?;
        let named_bonuses = tokens(game, array(body, variant::NAMED_BONUSES, 4)?)?;
        let owner = if (origin_link as i32) > 0 {
            origin_link
        } else {
            creator_link
        };
        let design = VariantDesignState {
            parent: (parent != 0).then(|| game.variant(parent)).transpose()?,
            max_version: body.field(after_strength(variant::MAX_VERSION))?,
            is_frame: body.field(after_strength(variant::IS_FRAME))?,
            manpower: body.field(after_strength(variant::MANPOWER))?,
            auto_upgraded: body.field(after_strength(variant::AUTO_UPGRADED))?,
            highlight: body.field(after_strength(variant::HIGHLIGHT))?,
            can_upgrade_type: body.field(after_strength(variant::CAN_UPGRADE_TYPE))?,
            can_upgrade_variant: body.field(after_strength(variant::CAN_UPGRADE_VARIANT))?,
            can_upgrade_modules: body.field(after_strength(variant::CAN_UPGRADE_MODULES))?,
            role_icon_index: body.field(after_strength(variant::ROLE_ICON_INDEX))?,
            division_names_group,
            pending_parent_version: body.field(after_strength(variant::PENDING_PARENT_VERSION))?,
            module_priority_sum: body.field(after_strength(variant::MODULE_PRIORITY_SUM))?,
            module_mission_exclusions,
            terrain_attrition: terrain(
                game,
                array(body, after_strength(variant::TERRAIN_ATTRITION), 8)?,
            )?,
            niches: tokens(game, array(body, after_strength(variant::NICHES), 4)?)?,
            build_cost: body.field(after_strength(variant::BUILD_COST))?,
            build_resources,
            design_team,
            design_team_serialized: self.team_is_live(game, design_team)?,
            design_team_traits,
            design_team_bonus,
            bonus_sources: self
                .bonuses
                .direct(game, array(body, variant::BONUS_SOURCES, 8)?)?,
            named_sources: self.bonuses.named(game, owners, owner, &named_bonuses)?,
            named_bonuses,
            mission_stats: missions(game, body)?,
            stat_cache,
        };
        self.definitions.push(VariantDefinitionRow {
            id,
            equipment_token,
            archetype_token,
            creator_link,
            origin_link,
            append_variant_name: body.field(APPEND_VARIANT_NAME)?,
            obsolete: body.field(after_strength(variant::OBSOLETE))?,
            classifier_flags: body.field(after_strength(variant::CLASSIFIER_FLAGS))?,
            mission_mask: body.field(after_strength(variant::MISSION_MASK))?,
            display_name: body.text(game, pointer, variant::DISPLAY_NAME)?,
            variant_name: body.text(game, pointer, variant::VARIANT_NAME)?,
            explicit_entity: body.text(game, pointer, after_strength(variant::EXPLICIT_ENTITY))?,
            icon_active: body.field(after_strength(variant::ICON_OVERRIDE_ACTIVE))?,
            icon_kind: body.field(after_strength(variant::ICON_OVERRIDE_KIND))?,
            icon: body.text(game, pointer, after_strength(variant::ICON_OVERRIDE_TOKEN))?,
            version: Recorded::Value(body.field(after_strength(variant::VERSION))?),
            design: Recorded::Value(design.into()),
        });
        Ok(())
    }
}
