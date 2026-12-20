use super::{
    Array, Block, Country, GIVER_RESOURCES, Game, LEND_LEASE, RECEIVER, Result, Snapshot, TableId,
    TableRows,
};
use crate::native::game::resources::{COUNTRY_RESOURCES, RESOURCES};
use engine_resources::{ccountry_resources, clend_lease_exchange as lease};
use replay_data::rows::{LendLeaseAgreementRow, LendLeaseEquipmentRow};

const MONTHLY: usize = 0xd0;
const PERCENTAGE: usize = 0x110;
const ONCE: usize = 0x150;
const SUNK: usize = 0x290;
const DELIVERED: usize = 0x2d0;
const LAST_DELIVERY: usize = 0x318;
const ACTIVE_SINCE: usize = 0x330;
const FUEL_DAILY: usize = 0x348;
const FUEL_PERCENTAGE: usize = 0x350;
const FUEL_SENT: usize = 0x358;
const FUEL_SUNK: usize = 0x360;
pub(super) const LAST_FUEL_DELIVERED: usize = 0x368;

impl Game {
    pub(super) fn lend_lease(
        &self,
        countries: &[Country],
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let agreements = self.lease_agreements(countries, links);
        snapshot.scheduled(TableId::LendLeaseEquipment, hour, full, || {
            let mut equipment = Vec::new();
            for (giver, row) in agreements.as_ref().map_err(|&reason| reason)? {
                for (kind, pool) in [
                    (lease::DELIVERED_KIND, &row.delivered),
                    (lease::SUNK_KIND, &row.sunk),
                ] {
                    for item in &pool.items {
                        equipment.push(LendLeaseEquipmentRow {
                            giver: *giver,
                            exchange: (row.id >> 32) as u32,
                            kind,
                            variant: (item.variant >> 32) as u32,
                            receiver: row.receiver,
                            amount_raw: item.amount_raw,
                        });
                    }
                }
            }
            let key =
                |row: &LendLeaseEquipmentRow| (row.giver, row.exchange, row.kind, row.variant);
            equipment.sort_unstable_by_key(key);
            if equipment
                .windows(2)
                .any(|pair| key(&pair[0]) == key(&pair[1]))
            {
                return Err("duplicate native lend-lease equipment");
            }
            Ok(TableRows::LendLeaseEquipment(equipment))
        });
        snapshot.record(
            TableId::LendLeaseAgreements,
            agreements.map(|rows| {
                TableRows::LendLeaseAgreements(rows.into_iter().map(|(_, row)| row).collect())
            }),
        );
    }

    pub(super) fn lease_agreements(
        &self,
        countries: &[Country],
        links: Array,
    ) -> Result<Vec<(u32, LendLeaseAgreementRow)>> {
        let mut rows = Vec::new();
        for country in countries {
            let resources = self.pointer(country.pointer, RESOURCES)?;
            self.check(
                resources,
                COUNTRY_RESOURCES,
                "native lease resources type mismatch",
            )?;
            let owner = self.field(resources, ccountry_resources::OWNER)?;
            if self.market_slot(links, owner)? != country.canonical_slot {
                return Err("native lend-lease resources country mismatch");
            }
            for pointer in self.pointers(resources, lease::OUTGOING)? {
                let body = Block::<{ LAST_FUEL_DELIVERED + 8 }>::read(self, pointer)?;
                if body.pointer(0)? != self.site(LEND_LEASE)? {
                    return Err("native lend-lease exchange type mismatch");
                }
                let giver = body.pointer(GIVER_RESOURCES)?;
                if giver != resources {
                    return Err("native outgoing lend-lease giver mismatch");
                }
                let row = LendLeaseAgreementRow {
                    country: owner,
                    id: body.field(lease::HANDLE)?,
                    receiver: body.field(RECEIVER)?,
                    active_since: body.field(ACTIVE_SINCE)?,
                    last_delivery: body.field(LAST_DELIVERY)?,
                    monthly: self.market_pool(pointer + MONTHLY)?,
                    percentage: self.market_pool(pointer + PERCENTAGE)?,
                    once: self.market_pool(pointer + ONCE)?,
                    delivered: self.market_pool(pointer + DELIVERED)?,
                    sunk: self.market_pool(pointer + SUNK)?,
                    fuel_daily_raw: body.field(FUEL_DAILY)?,
                    fuel_percentage_raw: body.field(FUEL_PERCENTAGE)?,
                    fuel_sent_raw: body.field(FUEL_SENT)?,
                    fuel_sunk_raw: body.field(FUEL_SUNK)?,
                    last_fuel_delivered_raw: body.field(LAST_FUEL_DELIVERED)?,
                    ..Default::default()
                };
                rows.push((country.id, row));
            }
        }
        rows.sort_unstable_by_key(|(_, row)| (row.country, row.id));
        Ok(rows)
    }
}
