use super::{
    BASELINE, CaptureHour, DesignHistory, DesignOrganisationLivenessRow, HOURLY, Snapshot, TableId,
    TableRows, VariantDefinitionRow, VariantModuleRow, VariantStatsRow, VariantUpgradeRow,
};
use replay_data::{
    cadence,
    rows::{
        VariantChangeRow, VariantOrganisationChange, VariantSnapshot, VariantSnapshotModule,
        VariantSnapshotUpgrade,
    },
};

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

impl DesignHistory {
    pub(super) fn designs(&self) -> impl Iterator<Item = Design<'_>> {
        let mut modules = self.modules.as_slice();
        let mut upgrades = self.upgrades.as_slice();
        self.definitions
            .iter()
            .zip(&self.stats)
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

    fn changes(&self, previous: &Self, hour: i32) -> Vec<VariantChangeRow> {
        let mut rows = Vec::new();
        let mut prior = previous.designs().peekable();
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

    pub(super) fn publish(mut self, capture: CaptureHour<'_>, snapshot: &mut Snapshot) {
        let hour = capture.hour;
        let previous = capture
            .previous
            .and_then(|history| history.designs.as_ref());
        let changes = previous.map_or_else(Vec::new, |old| self.changes(old, hour));
        let baseline = capture.full || previous.is_none() || !changes.is_empty();
        if cadence::should_walk(TableId::VariantDefinitions, hour, baseline) {
            snapshot.group(
                BASELINE,
                Ok([
                    TableRows::VariantDefinitions(self.definitions.clone()),
                    TableRows::VariantModules(self.modules.clone()),
                    TableRows::VariantUpgrades(self.upgrades.clone()),
                    TableRows::VariantStats(self.stats.clone()),
                ]),
            );
        } else {
            snapshot.group(BASELINE, Err(cadence::SKIPPED_REASON));
        }
        let liveness = self
            .organisations
            .iter()
            .map(|(&organisation, &live)| DesignOrganisationLivenessRow { organisation, live })
            .collect();
        snapshot.group(
            HOURLY,
            Ok([
                TableRows::DesignOrganisationLiveness(liveness),
                std::mem::take(&mut self.bonuses).table(),
                TableRows::VariantChanges(changes),
            ]),
        );
        snapshot.research.designs = Some(self);
    }
}

fn removal(variant: u64) -> VariantChangeRow {
    VariantChangeRow {
        variant,
        removed: true,
        ..Default::default()
    }
}
