use super::{Array, Block, Game, Result, Rva, Snapshot, TableId, TableRows, cadence};
use engine_deployment::{
    army_upgrade_request_row as request, carmy_upgrades_requests as group,
    cupgrade_delivery as delivery,
};
use engine_native::{
    carmy,
    cequipment_variant::pool::{self, DivisionSource},
};
use replay_data::rows::{
    ArmyUpgradeDeliveryRow, ArmyUpgradeGroupRow, ArmyUpgradeProducedRow, ArmyUpgradeRequestRow,
};

const ARMY_REQUESTS: Rva = Rva(0x4485778);
const UPGRADE_GROUP: Rva = Rva(0x4485600);
const PERSISTENT_GROUP: Rva = Rva(0x4485660);
const UPGRADE_DELIVERY: Rva = Rva(0x44855a0);

impl Game {
    pub(in crate::native::game) fn army_upgrades(
        &self,
        divisions: &[DivisionSource],
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let rows = if cadence::should_walk(TableId::ArmyUpgradeGroups, hour, full) {
            self.upgrade_rows(divisions)
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        snapshot.group(
            [
                TableId::ArmyUpgradeGroups,
                TableId::ArmyUpgradeRequests,
                TableId::ArmyUpgradeDeliveries,
                TableId::ArmyUpgradeProduced,
            ],
            rows,
        );
    }

    fn upgrade_rows(&self, divisions: &[DivisionSource]) -> Result<[TableRows; 4]> {
        let mut groups = Vec::with_capacity(divisions.len());
        let mut requests = Vec::new();
        let mut deliveries = Vec::new();
        let mut produced = Vec::new();
        for &DivisionSource {
            country,
            division: army,
            pointer,
            ..
        } in divisions
        {
            let outer = self.pointer(pointer, carmy::REQUESTS)?;
            self.check(outer, ARMY_REQUESTS, "native army requests type mismatch")?;
            let group = Block::<{ group::DELIVERIES_DATA + 16 }>::read(
                self,
                outer + group::IN_ARMY_REQUESTS,
            )?;
            if group.pointer(0)? != self.site(UPGRADE_GROUP)?
                || group.pointer(group::PERSISTENT_SUBOBJECT)? != self.site(PERSISTENT_GROUP)?
                || group.pointer(group::ARMY)? != pointer
            {
                return Err("native upgrade group type or army mismatch");
            }
            groups.push(ArmyUpgradeGroupRow {
                country,
                army,
                priority: group.field(group::PRIORITY)?,
            });
            let items = Array::from_header(group.field(group::REQUESTS_DATA)?, request::STRIDE)
                .ok_or("invalid native army upgrade requests")?;
            for ordinal in 0..items.count {
                let address = items
                    .element(ordinal, request::STRIDE)
                    .ok_or("invalid native upgrade request")?;
                let item = Block::<{ request::STRIDE }>::read(self, address)?;
                requests.push(ArmyUpgradeRequestRow {
                    country,
                    army,
                    ordinal,
                    equipment: self.variant(item.pointer(request::EQUIPMENT_VARIANT)?)?,
                    request_raw: item.field(request::REQUEST)?,
                    total_raw: item.field(request::TOTAL)?,
                });
            }
            let children = Array::from_header(
                group.field(group::DELIVERIES_DATA)?,
                group::DELIVERY_ENTRY_STRIDE,
            )
            .ok_or("invalid native army upgrade deliveries")?;
            for (index, child) in self.read_slots(children)?.into_iter().enumerate() {
                let ordinal = index as u32;
                self.check(
                    child,
                    UPGRADE_DELIVERY,
                    "native upgrade delivery type mismatch",
                )?;
                let status = self.field(child, delivery::STATUS)?;
                let pool = child + delivery::PRODUCED_EQUIPMENT_POOL;
                self.inventory(pool, |item, equipment, amount_raw| {
                    produced.push(ArmyUpgradeProducedRow {
                        country,
                        army,
                        delivery_ordinal: ordinal,
                        ordinal: item,
                        equipment,
                        amount_raw,
                    });
                })?;
                deliveries.push(ArmyUpgradeDeliveryRow {
                    country,
                    army,
                    ordinal,
                    status,
                    progress_raw: (status == delivery::PROGRESS_AVAILABLE_STATUS)
                        .then(|| self.field(child, delivery::PROGRESS))
                        .transpose()?,
                    total_progress_raw: self.field(child, delivery::TOTAL_PROGRESS)?,
                    allow_zero_entries: self.field(pool, pool::ALLOW_ZERO)?,
                });
            }
        }
        groups.sort_unstable_by_key(|row| row.army);
        requests.sort_unstable_by_key(|row| (row.army, row.ordinal));
        deliveries.sort_unstable_by_key(|row| (row.army, row.ordinal));
        produced.sort_unstable_by_key(|row| (row.army, row.delivery_ordinal, row.ordinal));
        Ok([
            TableRows::ArmyUpgradeGroups(groups),
            TableRows::ArmyUpgradeRequests(requests),
            TableRows::ArmyUpgradeDeliveries(deliveries),
            TableRows::ArmyUpgradeProduced(produced),
        ])
    }
}
