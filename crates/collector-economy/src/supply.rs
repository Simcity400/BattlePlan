use engine_native::ccountry_supply_system;
use engine_railways::{disrupted_supply_bucket, sprovince_supply_data};
use replay_data::rows::{DisruptedSupplyRow, HubMotorizationRow, ProvinceSupplyRow};

pub fn province(row: &sprovince_supply_data::Row) -> ProvinceSupplyRow {
    ProvinceSupplyRow {
        province: row.province,
        controller_index: row.controller_index,
        capital_country_index: row.capital_country_index,
        supply_node_level: row.supply_node_level,
        naval_base_level: row.naval_base_level,
        flags: row.flags,
    }
}

pub fn hub_motorization(row: &ccountry_supply_system::Row) -> HubMotorizationRow {
    HubMotorizationRow {
        owner: row.owner,
        actor: row.actor,
        node_index: row.node_index,
        map_entry_index: row.map_entry_index,
        province: row.province,
        node_type: row.node_type,
        level: row.level,
    }
}

pub fn disrupted(row: &disrupted_supply_bucket::Row) -> DisruptedSupplyRow {
    DisruptedSupplyRow {
        country: row.country,
        province: row.province,
        node_type: row.node_type,
        value: row.value,
    }
}
