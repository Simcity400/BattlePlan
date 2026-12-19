use super::{
    CaptureHour, DesignHistory, DesignOrganisationLivenessRow, HOURLY, Snapshot, TableRows,
    VariantDefinitionRow, VariantModuleRow, VariantStatsRow, VariantUpgradeRow,
};
use replay_data::rows::{
    VariantChangeRow, VariantOrganisationChange, VariantSnapshot, VariantSnapshotModule,
    VariantSnapshotUpgrade,
};
use std::{collections::BTreeMap, sync::Arc};

pub(in crate::native::game) struct DesignBaseline {
    tables: [Arc<TableRows>; 4],
    organisations: BTreeMap<u64, bool>,
}

#[derive(PartialEq, Eq)]
pub(super) struct Design<'a> {
    pub(super) definition: &'a VariantDefinitionRow,
    pub(super) modules: &'a [VariantModuleRow],
    upgrades: &'a [VariantUpgradeRow],
    stats: &'a VariantStatsRow,
}

impl Design<'_> {
    fn snapshot(&self) -> VariantSnapshot {
        VariantSnapshot {
            definition: self.definition.clone().into(),
            modules: self
                .modules
                .iter()
                .map(|module| VariantSnapshotModule {
                    ordinal: module.source_ordinal,
                    slot: module.slot,
                    definition_token: module.definition_token,
                    active: module.definition_active,
                })
                .collect(),
            upgrades: self
                .upgrades
                .iter()
                .map(|upgrade| VariantSnapshotUpgrade {
                    ordinal: upgrade.source_ordinal,
                    definition_token: upgrade.definition_token,
                    level: upgrade.level,
                })
                .collect(),
            stats: self.stats.values.to_vec(),
        }
    }
}

fn designs<'a>(
    definitions: &'a [VariantDefinitionRow],
    mut modules: &'a [VariantModuleRow],
    mut upgrades: &'a [VariantUpgradeRow],
    stats: &'a [VariantStatsRow],
) -> impl Iterator<Item = Design<'a>> {
    definitions
        .iter()
        .zip(stats)
        .map(move |(definition, stats)| {
            let (installed, rest) =
                modules.split_at(modules.partition_point(|row| row.variant == definition.id));
            modules = rest;
            let (levels, rest) =
                upgrades.split_at(upgrades.partition_point(|row| row.variant == definition.id));
            upgrades = rest;
            Design {
                definition,
                stats,
                modules: installed,
                upgrades: levels,
            }
        })
}

impl DesignHistory {
    pub(super) fn designs(&self) -> impl Iterator<Item = Design<'_>> {
        designs(
            &self.definitions,
            &self.modules,
            &self.upgrades,
            &self.stats,
        )
    }

    fn changes(&self, previous: &DesignBaseline, hour: i32) -> Vec<VariantChangeRow> {
        let [
            TableRows::VariantDefinitions(definitions),
            TableRows::VariantModules(modules),
            TableRows::VariantUpgrades(upgrades),
            TableRows::VariantStats(stats),
        ] = previous.tables.each_ref().map(Arc::as_ref)
        else {
            unreachable!("variant baseline has an unexpected table")
        };
        let mut rows = Vec::new();
        let mut prior = designs(definitions, modules, upgrades, stats).peekable();
        for design in self.designs() {
            let variant = design.definition.id;
            while let Some(removed) = prior.next_if(|old| old.definition.id < variant) {
                rows.push(removal(removed.definition.id));
            }
            if prior.next_if(|old| old.definition.id == variant).as_ref() != Some(&design) {
                rows.push(VariantChangeRow {
                    variant,
                    snapshot: Some(design.snapshot()),
                    ..Default::default()
                });
            }
        }
        rows.extend(prior.map(|old| removal(old.definition.id)));
        for (&organisation, &live) in &self.organisations {
            if previous
                .organisations
                .get(&organisation)
                .is_some_and(|old| *old != live)
            {
                rows.push(VariantChangeRow {
                    organisation: Some(VariantOrganisationChange { organisation, live }),
                    ..Default::default()
                });
            }
        }
        for (index, row) in rows.iter_mut().enumerate() {
            row.sequence = (u64::from(hour as u32) << 32) + index as u64 + 1;
            row.hour = hour;
        }
        rows
    }

    pub(super) fn publish(self, capture: CaptureHour<'_>, snapshot: &mut Snapshot) {
        let hour = capture.hour;
        let previous = capture
            .previous
            .and_then(|history| history.designs.as_ref());
        let changes = previous.map_or_else(Vec::new, |old| self.changes(old, hour));
        let tables = if let Some(old) = previous.filter(|_| changes.is_empty()) {
            old.tables.clone()
        } else {
            [
                TableRows::VariantDefinitions(self.definitions),
                TableRows::VariantModules(self.modules),
                TableRows::VariantUpgrades(self.upgrades),
                TableRows::VariantStats(self.stats),
            ]
            .map(Arc::new)
        };
        snapshot.shared_tables.extend(tables.iter().cloned());
        let liveness = self
            .organisations
            .iter()
            .map(|(&organisation, &live)| DesignOrganisationLivenessRow { organisation, live })
            .collect();
        snapshot.group(
            HOURLY,
            Ok([
                TableRows::DesignOrganisationLiveness(liveness),
                self.bonuses.table(),
                TableRows::VariantChanges(changes),
            ]),
        );
        snapshot.research.designs = Some(DesignBaseline {
            tables,
            organisations: self.organisations,
        });
    }
}

fn removal(variant: u64) -> VariantChangeRow {
    VariantChangeRow {
        variant,
        removed: true,
        ..Default::default()
    }
}
