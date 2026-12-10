use super::TableId;

pub const STORED_ONCE_TABLES: [TableId; 5] = [
    TableId::DivisionStatus,
    TableId::DivisionPanelStats,
    TableId::DivisionMovement,
    TableId::LandCombatDivisions,
    TableId::LandCombatDivisionModifiers,
];

#[derive(Clone, Copy, Debug)]
pub struct RetiredField {
    pub table: TableId,
    pub index: usize,
    pub name: &'static str,
}

const fn retired(table: TableId, index: usize, name: &'static str) -> RetiredField {
    RetiredField { table, index, name }
}

pub static RETIRED_TABLES: [TableId; 19] = [
    TableId::NavalMineLevels,
    TableId::DivisionEtaInputs,
    TableId::AttritionModifierBreakdowns,
    TableId::ReservedNearestNavies,
    TableId::ReservedNearestBases,
    TableId::ReserveModifierBreakdowns,
    TableId::NavalModifierBreakdowns,
    TableId::OwnedWargoals,
    TableId::AirRegionHistory,
    TableId::AirRegionDamage,
    TableId::TransportNavies,
    TableId::TransportLedgers,
    TableId::TransportReceivers,
    TableId::TransportSearchRegions,
    TableId::TransportSpottingOwners,
    TableId::TransportSpottingRegions,
    TableId::TransportAirRoots,
    TableId::TransportAirRegions,
    TableId::TransportRiskShips,
];

pub static RETIRED_FIELDS: [RetiredField; 52] = [
    retired(TableId::Provinces, 8, "selected_areas"),
    retired(TableId::Players, 2, "user"),
    retired(TableId::DivisionLandInputs, 1, "received_supply"),
    retired(TableId::DivisionLandInputs, 2, "maximum_grace"),
    retired(TableId::DivisionLandInputs, 3, "remaining_grace"),
    retired(TableId::CountryAppearance, 21, "transport_convoys"),
    retired(TableId::CountryCounterInputs, 13, "movement"),
    retired(TableId::RailwayGunCounterInputs, 29, "transport"),
    retired(TableId::AirBaseRegistrations, 3, "transport_planes"),
    retired(TableId::ReservedCountryNaming, 15, "movement"),
    retired(
        TableId::ReservedCountryNaming,
        21,
        "raw_country_observations",
    ),
    retired(
        TableId::ReservedCountryNaming,
        22,
        "transport_mission_inputs",
    ),
    retired(TableId::LandCombatModifiers, 1, "divisions"),
    retired(TableId::LandCombatDetails, 7, "sides.anti_air_attack"),
    retired(TableId::LandCombatDetails, 7, "sides.damage[2..6]"),
    retired(TableId::LandCombatDetails, 7, "sides.commander_experience"),
    retired(
        TableId::LandCombatDetails,
        7,
        "sides.commander_description_token",
    ),
    retired(TableId::LandCombatDetails, 7, "sides.timed_traits"),
    retired(TableId::LandCombatDetails, 7, "sides.learning_traits"),
    retired(TableId::LandCombatProgress, 0, "attacker_progress"),
    retired(TableId::LandCombatProgress, 1, "defender_progress"),
    retired(TableId::LandCombatProgress, 2, "direction_attacker"),
    retired(TableId::LandCombatProgress, 3, "direction_province"),
    retired(TableId::ShipModels, 7, "strike"),
    retired(TableId::CountryFuel, 2, "gain_raw"),
    retired(TableId::CountryFuel, 3, "cost_raw"),
    retired(TableId::CountryFuel, 4, "gain_from_states_raw"),
    retired(TableId::CountryFuel, 6, "lend_lease_consumption_raw"),
    retired(TableId::CountryFuel, 7, "gain_per_oil_raw"),
    retired(TableId::CountryFuel, 8, "history_index"),
    retired(TableId::CountryFuel, 9, "remaining_hours"),
    retired(TableId::CountryFuel, 13, "ring_requested_0_raw"),
    retired(TableId::CountryFuel, 14, "ring_requested_1_raw"),
    retired(TableId::CountryFuel, 15, "ring_requested_2_raw"),
    retired(TableId::CountryFuel, 20, "awards"),
    retired(TableId::Politics, 1, "election_frequency"),
    retired(TableId::Politics, 2, "elections_allowed"),
    retired(TableId::Capitulation, 2, "last_surrender_hour"),
    retired(TableId::Capitulation, 3, "faction_join_hour"),
    retired(TableId::Capitulation, 4, "legitimacy_raw"),
    retired(TableId::Capitulation, 5, "exile_army_leaders"),
    retired(TableId::ProductionLines, 8, "produced_raw"),
    retired(TableId::ProductionLineOutput, 4, "mio_credit"),
    retired(TableId::ProductionLineOutput, 10, "instant_raw"),
    retired(TableId::ProductionLineModifiers, 7, "conversion"),
    retired(TableId::InvasionPreparations, 9, "zero_war_present"),
    retired(TableId::InvasionPreparations, 10, "zero_war_retired"),
    retired(TableId::InvasionPreparations, 11, "zero_co_belligerent"),
    retired(TableId::InvasionPreparations, 12, "co_belligerents"),
    retired(TableId::CountryMarket, 4, "auto_accept_market_access"),
    retired(TableId::CountryMarket, 6, "auto_accept_purchase"),
    retired(TableId::CountryPowerChanges, 5, "balance_after_raw"),
];

impl TableId {
    pub fn retired(self) -> bool {
        RETIRED_TABLES.contains(&self) || self == TableId::PowerSpendTotals
    }

    pub fn retired_refusal(self) -> Option<String> {
        self.retired().then(|| format!("{self:?} is retired and no longer recorded"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_tables_are_refused_by_name_and_retired_fields_name_real_columns() {
        assert!(TableId::NavalMineLevels.retired_refusal().is_some_and(|why| why.contains("NavalMineLevels")));
        assert!(TableId::PowerSpendTotals.retired());
        assert!(TableId::Clock.retired_refusal().is_none());
        for field in RETIRED_FIELDS {
            assert!(field.index < field.table.field_count(), "{:?}.{}", field.table, field.name);
        }
    }
}
