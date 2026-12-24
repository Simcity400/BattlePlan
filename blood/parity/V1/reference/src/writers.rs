use recorder_derive_air::{air_force, air_ledger_totals, air_missions, air_owner_days, air_region_activity, air_region_days, air_region_wings, air_theatre_regions, nuke_totals, raid_ends};
use recorder_derive_economy::{aid, construction_projects, construction_spend, fuel_days, fuel_demand, produced_values, production, supply_health, trade_flows};
use recorder_derive_equipment::{division_equipment, equipment_losses, stock};
use recorder_derive_land::{army, casualties, deployed, division_events, division_kills, experience, garrison_strength, land_battles, leader_battles, leader_commands, leader_traits};
use recorder_derive_naval::{dockyard_repairs, naval_battles, naval_control, naval_losses, navy};
use recorder_derive_politics::{faction_accounts, faction_totals, game_score, peace, power_ledger, research, stability, stability_parts, threat_totals, threats};
use recorder_derive_world::{drops, feed, groups, identity, looks, occupation, temperature_content, territory, territory_regions};
use recorder_derive_framework::framework::{Read, Writer, Writers, definitions::{self, Definition, Definitions, Facts}};
use replay_data::rows::TableId;
use replay_identity::Identity;
use std::collections::BTreeSet;

pub fn every() -> Vec<Box<dyn Writer>> {
    vec![        Box::new(identity::TagHolders::default()),
        Box::new(army::Army::default()),
        Box::new(air_force::AirForce::default()),
        Box::new(air_force::AirForceComposition::default()),
        Box::new(navy::Navy::default()),
        Box::new(deployed::Deployed::default()),
        Box::new(aid::Aid::default()),
        Box::new(supply_health::SupplyHealth::default()),
        Box::new(stability::Stability::default()),
        Box::new(stability_parts::StabilityParts::default()),
        Box::new(territory::Territory::default()),
        Box::new(territory_regions::TerritoryRegions::default()),
        Box::new(temperature_content::TemperatureContent),
        Box::new(groups::Groups::default()),
        Box::new(looks::Looks::default()),
        Box::new(drops::Drops::default()),
        Box::new(equipment_losses::EquipmentLosses::default()),
        Box::new(experience::Experience::default()),
        Box::new(game_score::GameScore::default()),
        Box::new(threats::Threats::default()),
        Box::new(stock::Stockpile::default()),
        Box::new(division_equipment::DivisionEquipment::default()),
        Box::new(trade_flows::TradeFlows::default()),
        Box::new(fuel_days::FuelDays::default()),
        Box::new(fuel_demand::FuelDemand::default()),
        Box::new(construction_spend::ConstructionSpend::default()),
        Box::new(construction_projects::ConstructionProjects::default()),
        Box::new(production::Production::default()),
        Box::new(produced_values::ProducedValues::default()),
        Box::new(dockyard_repairs::DockyardRepairs::default()),
        Box::new(land_battles::LandBattles::default()),
        Box::new(naval_battles::NavalBattles::default()),
        Box::new(naval_losses::NavalLosses::default()),
        Box::new(division_events::DivisionLog::default()),
        Box::new(leader_battles::LeaderBattles::default()),
        Box::new(leader_traits::LeaderTraits),
        Box::new(leader_commands::LeaderCommands::default()),
        Box::new(research::Research::default()),
        Box::new(faction_accounts::FactionAccounts::default()),
        Box::new(peace::Peace::default()),
        Box::new(casualties::Casualties::default()),
        Box::new(occupation::Occupation::default()),
        Box::new(garrison_strength::GarrisonStrength::default()),
        Box::new(division_kills::DivisionKills),
        Box::new(air_missions::AirMissions::default()),
        Box::new(air_region_wings::AirRegionWings::default()),
        Box::new(naval_control::NavalControl::default()),
        Box::new(nuke_totals::NukeTotals::default()),
        Box::new(raid_ends::RaidEnds::default()),
        Box::new(threat_totals::ThreatTotals::default()),
        Box::new(faction_totals::FactionTotals::default()),
        Box::new(air_region_activity::AirRegionActivity::default()),
        Box::new(air_theatre_regions::AirTheatreRegions::default()),
        Box::new(air_region_days::AirRegionDays::default()),
        Box::new(air_owner_days::AirOwnerDays::default()),
        Box::new(air_ledger_totals::AirLossTotals::default()),
        Box::new(air_ledger_totals::BombingTotals::default()),
        Box::new(power_ledger::PowerLedger::default()),
        Box::new(feed::Feed::default()),
    ]
}

pub fn read_definitions(facts: &Facts, identity: &Identity, wanted: &[Definition]) -> Definitions {
    definitions::read_with(facts, identity, wanted, |layers| content_reader_weather::weather::temperature::read(layers).map_err(|error| error.to_string()), |layers| content_reader_province_area::province_area::ProvinceAreas::read(layers).map(|areas| areas.land))
}

fn makes(writer: &dyn Writer) -> Vec<TableId> {
    writer.tables().iter().map(|output| output.table()).collect()
}

pub struct Chosen {
    pub names: Vec<String>,
    pub inputs: BTreeSet<TableId>,
    pub outputs: BTreeSet<TableId>,
    before: BTreeSet<&'static str>,
    pub recorded: BTreeSet<TableId>,
}

fn is_in(names: &[String], name: &str) -> bool {
    names.iter().any(|one| one == name)
}

pub fn choose(asked: Option<&str>) -> Chosen {
    let all = every();
    let names: Vec<String> = match asked {
        None | Some("V1") => V1.iter().map(|&name| name.to_owned()).collect(),
        Some("V2") => V2.iter().map(|&name| name.to_owned()).collect(),
        Some("all") => all.iter().map(|writer| writer.name().to_owned()).collect(),
        Some(asked) => asked.split(',').map(str::to_owned).collect(),
    };
    for name in &names {
        assert!(all.iter().any(|writer| writer.name() == name), "no writer {name}");
    }
    let ours = |writer: &dyn Writer| is_in(&names, writer.name());
    let outputs: BTreeSet<TableId> = all.iter().filter(|writer| ours(&***writer)).flat_map(|writer| makes(&**writer)).collect();
    let reads = |reads: &[Read]| reads.iter().map(|read| read.table).collect::<Vec<_>>();
    let mut inputs: BTreeSet<TableId> = all.iter().filter(|writer| ours(&***writer)).flat_map(|writer| reads(writer.reads())).collect();
    inputs.retain(|table| !outputs.contains(table));
    let mut wanted = inputs.clone();
    let mut before: BTreeSet<&'static str> = BTreeSet::new();
    loop {
        let more: Vec<_> = all.iter().filter(|writer| !before.contains(writer.name()) && makes(&***writer).iter().any(|table| wanted.contains(table))).collect();
        if more.is_empty() {
            break;
        }
        for writer in more {
            assert!(!ours(&**writer), "{} is asked for and needed before", writer.name());
            before.insert(writer.name());
            for table in reads(writer.reads()) {
                assert!(!outputs.contains(&table), "{} stands before a writer that is asked for and reads its {table:?}", writer.name());
                wanted.insert(table);
            }
        }
    }
    let derived: BTreeSet<TableId> = all.iter().flat_map(|writer| makes(&**writer)).collect();
    let recorded = wanted.iter().copied().filter(|table| !derived.contains(table)).collect();
    Chosen { names, inputs, outputs, before, recorded }
}

pub const V1: [&str; 19] = [
    "Stability",
    "StabilityParts",
    "GameScore",
    "Threats",
    "Research",
    "FactionAccounts",
    "Peace",
    "ThreatTotals",
    "FactionTotals",
    "PowerLedger",
    "Aid",
    "SupplyHealth",
    "TradeFlows",
    "FuelDays",
    "FuelDemand",
    "ConstructionSpend",
    "ConstructionProjects",
    "Production",
    "ProducedValues",
];

pub const V2: [&str; 40] = [
    "TagHolders",
    "Army",
    "AirForce",
    "AirForceComposition",
    "Navy",
    "Deployed",
    "Territory",
    "TerritoryRegions",
    "TemperatureContent",
    "Groups",
    "Looks",
    "Drops",
    "EquipmentLosses",
    "Experience",
    "Stockpile",
    "DivisionEquipment",
    "DockyardRepairs",
    "LandBattles",
    "NavalBattles",
    "NavalLosses",
    "DivisionLog",
    "LeaderBattles",
    "LeaderTraits",
    "LeaderCommands",
    "Casualties",
    "Occupation",
    "GarrisonStrength",
    "DivisionKills",
    "AirMissions",
    "AirRegionWings",
    "NavalControl",
    "NukeTotals",
    "RaidEnds",
    "AirRegionActivity",
    "AirTheatreRegions",
    "AirRegionDays",
    "AirOwnerDays",
    "AirLossTotals",
    "BombingTotals",
    "Feed",
];

impl Chosen {
    pub fn before(&self) -> Writers {
        Writers::new(every().into_iter().filter(|writer| self.before.contains(writer.name())).collect())
    }
}

pub fn named(names: &[String]) -> Writers {
    Writers::new(every().into_iter().filter(|writer| is_in(names, writer.name())).collect())
}

pub fn uses(names: &[String]) -> Vec<Definition> {
    named(names).wanted()
}
