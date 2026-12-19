use super::game::Game;
use engine_native::cproduction_status::FactoryRow;
use engine_sites::Rva;
use replay_data::rows::{CivilianFactorySinks, CountryFactoriesRow};

pub(super) const PRODUCTION_STATUS: Rva = Rva(0x43b1278);
const CONSUMER_GOODS: Rva = Rva(0x449b6f0);
const SPECIAL_PROJECTS: Rva = Rva(0x449b730);
const LICENSED_PRODUCTION: Rva = Rva(0x449b770);
const TRADE: Rva = Rva(0x449b7b0);
const CONTRACT_PAYMENT: Rva = Rva(0x43b08f0);

pub(super) fn vtables(game: &Game) -> Result<[usize; 6], &'static str> {
    Ok([
        game.site(PRODUCTION_STATUS)?,
        game.site(CONSUMER_GOODS)?,
        game.site(SPECIAL_PROJECTS)?,
        game.site(LICENSED_PRODUCTION)?,
        game.site(TRADE)?,
        game.site(CONTRACT_PAYMENT)?,
    ])
}

pub(super) fn row(row: FactoryRow, sinks: CivilianFactorySinks) -> CountryFactoriesRow {
    CountryFactoriesRow {
        country: row.country,
        military_levels: row.military.levels,
        military_total_raw: row.military.total_raw,
        military_controlled_raw: row.military.controlled_raw,
        military_owned_raw: row.military.owned_raw,
        military_damaged_raw: row.military.damaged_raw,
        military_used: row.military.used,
        military_unavailable: row.military.unavailable,
        military_from_subjects: row.military.from_subjects,
        military_to_overlord: row.military.to_overlord,
        military_from_others: row.military.from_others,
        military_to_others: row.military.to_others,
        naval_levels: row.naval.levels,
        naval_total_raw: row.naval.total_raw,
        naval_controlled_raw: row.naval.controlled_raw,
        naval_owned_raw: row.naval.owned_raw,
        naval_damaged_raw: row.naval.damaged_raw,
        naval_used: row.naval.used,
        naval_unavailable: row.naval.unavailable,
        naval_from_subjects: row.naval.from_subjects,
        naval_to_overlord: row.naval.to_overlord,
        naval_from_others: row.naval.from_others,
        naval_to_others: row.naval.to_others,
        civilian_levels: row.civilian.levels,
        civilian_total_raw: row.civilian.total_raw,
        civilian_controlled_raw: row.civilian.controlled_raw,
        civilian_owned_raw: row.civilian.owned_raw,
        civilian_damaged_raw: row.civilian.damaged_raw,
        civilian_used: row.civilian.used,
        civilian_unavailable: row.civilian.unavailable,
        civilian_from_subjects: row.civilian.from_subjects,
        civilian_to_overlord: row.civilian.to_overlord,
        civilian_from_others: row.civilian.from_others,
        civilian_to_others: row.civilian.to_others,
        civilian_license_exports: row.civilian_license_exports,
        civilian_trade_exports: row.civilian_trade_exports,
        consumer_goods: row.consumer_goods,
        special_projects: row.special_projects,
        license_imports: row.license_imports,
        trade_imports: row.trade_imports,
        contract_payments: row.contract_payments,
        sinks,
    }
}
