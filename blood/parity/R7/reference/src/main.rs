mod files;
mod folds;
mod moves;
mod names;
mod pure;
mod rules;
mod tell;
mod world;

use replay::campaign::recorded::{Recorded, Which};
use replay_data::rows::TableId;
use tell::{Tell, word_behind};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = args[1..].to_vec();
    if let Some(path) = word_behind(&options, "--exe") {
        engine_executable::executable_tables::initialize_executable(std::path::Path::new(path)).expect("the game's program is read");
    }
    let out = match args[0].as_str() {
        "rows" => rows(&args[1], &args[2], &options),
        "folds" => folds::folds(&args[1], &args[2], &options),
        "pure" => pure::pure(&options, args[1].parse().expect("a seed"), args[2].parse().expect("a count")),
        "files" => files::files_of(&options, &args[1], &args[2]),
        "words" => engine_executable::modifier_keys::all().expect("the modifiers").map(|key| format!("{} {}\n", key.index, key.name)).collect(),
        other => panic!("no command {other}"),
    };
    match word_behind(&options, "--to") {
        Some(path) => std::fs::write(path, out).expect("the answer is written"),
        None => print!("{out}"),
    }
}

pub struct Asked {
    pub run: u32,
    pub hour: i32,
}

pub fn asked_hours(path: &str, options: &[String]) -> Vec<Asked> {
    let text = std::fs::read_to_string(path).expect("the file of hours");
    let (part, parts) = word_behind(options, "--part").map_or((0, 1), |word| {
        let (part, parts) = word.split_once('/').expect("K/N");
        (part.parse::<usize>().expect("K"), parts.parse::<usize>().expect("N"))
    });
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
        .filter(|(at, _)| at % parts == part)
        .map(|(_, line)| {
            let (run, hour) = line.split_once(' ').expect("RUN HOUR");
            Asked { run: run.parse().expect("run"), hour: hour.trim().parse().expect("hour") }
        })
        .collect()
}

fn rows(path: &str, hours: &str, options: &[String]) -> String {
    let recorded = Recorded::open_as(std::path::Path::new(path), Which::Newest).expect("the recording opens");
    let mut tell = Tell::new(options);
    for asked in asked_hours(hours, options) {
        let span = *recorded.index.iter().find(|span| span.run.0 == asked.run && span.first_hour <= asked.hour && asked.hour <= span.last_hour).expect("the hour is recorded");
        let frame = recorded.frame(&span, asked.hour, TABLES).expect("a frame");
        let at = format!("{} {}", asked.run, asked.hour);
        world::tell(&mut tell, &at, &frame);
        rules::tell(&mut tell, &at, &frame);
        moves::tell(&mut tell, &at, &frame);
        names::tell(&mut tell, &at, &frame);
    }
    tell.out
}

const TABLES: &[TableId] = &[
    TableId::AirBases,
    TableId::AirCountryRelations,
    TableId::AirMissionInputs,
    TableId::AirNavalPatrolHistories,
    TableId::AirReferenceWitnesses,
    TableId::AirRegionCombat,
    TableId::AirRegionalMissions,
    TableId::AirSortieBaseCountries,
    TableId::AirSortieModifierMetadata,
    TableId::AirSortieModifiers,
    TableId::AirSortieSpecialBases,
    TableId::AirWings,
    TableId::Autonomy,
    TableId::CombatEngagementRefreshes,
    TableId::CoreSupplyAccess,
    TableId::Countries,
    TableId::CountryAppearance,
    TableId::CountryCounterInputs,
    TableId::CountryFactories,
    TableId::CountryFuel,
    TableId::CountryIntel,
    TableId::CountryLinks,
    TableId::CountryUnitSpeedEntries,
    TableId::DivisionMovement,
    TableId::DivisionPanelStats,
    TableId::DivisionStatus,
    TableId::DivisionTemplateIcons,
    TableId::DivisionTransportSpeeds,
    TableId::Divisions,
    TableId::FactionMembers,
    TableId::Factions,
    TableId::FuelDemandParts,
    TableId::HumanControllers,
    TableId::LandCombatSides,
    TableId::LandCombats,
    TableId::LexicalTokens,
    TableId::LocalPlayer,
    TableId::ModifierDefinitions,
    TableId::MovementStateTerms,
    TableId::NavalBases,
    TableId::NavalCombatDetails,
    TableId::NavalCombatParticipants,
    TableId::NavalCombatShips,
    TableId::NavalCombats,
    TableId::NavalRegionalMines,
    TableId::NavalRepairBases,
    TableId::NavalRepairQueue,
    TableId::NavalSupremacy,
    TableId::OrdersGroupCounterInputs,
    TableId::Players,
    TableId::PoliticalParties,
    TableId::Politics,
    TableId::ProvinceBuildings,
    TableId::Provinces,
    TableId::RaidAirScores,
    TableId::RailCooldowns,
    TableId::RailEdges,
    TableId::RelationLinks,
    TableId::RelationTuples,
    TableId::ReservedCountryNaming,
    TableId::RiverRelations,
    TableId::ShipModels,
    TableId::Ships,
    TableId::SimulationFeatures,
    TableId::States,
    TableId::Subjects,
    TableId::TaskForces,
    TableId::VolunteerHosts,
    TableId::WarRelations,
    TableId::WeatherProvinces,
    TableId::WeatherRegions,
];
