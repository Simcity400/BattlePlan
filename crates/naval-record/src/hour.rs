use crate::{Notes, Source};
use game_base::equipment_names::{NamingCountry, naming_country, variant_suffix, with_suffix};
use recording::{At, Generation, HourRows, Refusal, TableId};
use replay_data::rows::{
    CountryRow, Recorded, RowCodec, ShipModelRow, TableId as Table, TableSchema, VariantDefinitionRow, tables,
};
use replay_frame::frame::Tables;
use std::collections::{BTreeMap, BTreeSet};

const DAY: i32 = 24;

pub const FLEETS: &[Table] = &[
    Table::CountryLinks,
    Table::Countries,
    Table::CountryAppearance,
    Table::Fleets,
    Table::TaskForces,
    Table::TaskForceCounterInputs,
    Table::TaskForceMissions,
    Table::Ships,
    Table::ShipModels,
    Table::VariantDefinitions,
    Table::LexicalTokens,
];

pub const SIDE: &[Table] = &[
    Table::CountryLinks,
    Table::Countries,
    Table::CountryAppearance,
    Table::Fleets,
    Table::TaskForces,
    Table::TaskForceCounterInputs,
    Table::TaskForceMissions,
    Table::NavalMissionTaskForces,
    Table::NavalMissionCommanders,
    Table::NavalRepairTaskForces,
    Table::Ships,
    Table::ShipModels,
    Table::CountryCounterInputs,
    Table::VariantDefinitions,
    Table::VariantModules,
    Table::VariantUpgrades,
    Table::VariantStats,
    Table::VariantBonusSnapshots,
    Table::IndustrialOrganisations,
    Table::IndustrialOrganisationDetails,
    Table::LexicalTokens,
    Table::TechnologyDefinitions,
    Table::ResearchTechnologies,
    Table::DoctrineFolders,
    Table::DoctrineTracks,
    Table::ActiveIdeas,
    Table::TimedIdeas,
    Table::DynamicModifiers,
    Table::HiredAdvisors,
    Table::AdvisorRoles,
    Table::ModifierDefinitions,
    Table::UnitLeaders,
    Table::UnitLeaderTraits,
    Table::Characters,
    Table::CharacterPortraits,
    Table::AirBases,
    Table::AirWings,
    Table::AirAces,
    Table::WingEquipment,
    Table::AirSortieSpecialBases,
];

pub const BATTLE: &[Table] = &[
    Table::NavalBattles,
    Table::NavalCombats,
    Table::NavalCombatDetails,
    Table::NavalCombatParticipants,
    Table::NavalCombatShips,
    Table::NavalRegionControl,
    Table::WeatherRegions,
];

const DESIGNS: &[Table] =
    &[Table::VariantDefinitions, Table::VariantModules, Table::VariantUpgrades, Table::VariantStats, Table::VariantBonusSnapshots, Table::LexicalTokens];

pub(crate) const JOINING: &[Table] = &[
    Table::CountryLinks,
    Table::Countries,
    Table::CountryAppearance,
    Table::CountryCounterInputs,
    Table::Fleets,
    Table::TaskForces,
    Table::TaskForceCounterInputs,
    Table::TaskForceMissions,
    Table::NavalMissionTaskForces,
    Table::NavalMissionCommanders,
    Table::NavalRepairTaskForces,
    Table::Ships,
    Table::ShipModels,
    Table::VariantDefinitions,
    Table::VariantModules,
    Table::VariantUpgrades,
    Table::VariantStats,
    Table::VariantBonusSnapshots,
    Table::IndustrialOrganisations,
    Table::IndustrialOrganisationDetails,
    Table::LexicalTokens,
    Table::UnitLeaders,
    Table::UnitLeaderTraits,
    Table::Characters,
    Table::CharacterPortraits,
    Table::AirBases,
    Table::AirWings,
    Table::AirAces,
    Table::WingEquipment,
    Table::AirSortieSpecialBases,
];

pub fn unread(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Gap(_) => "This hour was not recorded.".into(),
        Refusal::Outside { .. } | Refusal::Beyond { .. } => "The recording does not reach this hour.".into(),
        Refusal::Refused { detail, .. } => format!("This hour could not be read: {detail}."),
        Refusal::Cancelled | Refusal::Late | Refusal::Superseded => "The recording changed while this hour was read.".into(),
    }
}

pub fn rows<T: TableSchema>(read: &HourRows) -> &[T::Row] {
    read.frame().rows::<T>(u64::MAX).map(|rows| rows.as_slice()).unwrap_or_default()
}

pub struct Held<'a> {
    pub source: Source<'a>,
    pub hour: i32,
    rows: HourRows,
    later: Vec<HourRows>,
    slots: BTreeMap<u32, u32>,
}

fn read(source: &Source<'_>, hour: i32, tables: &[Table]) -> Result<HourRows, Refusal> {
    let tables: Vec<TableId> = tables.iter().copied().map(TableId::from).collect();
    let generation = Generation::new(0);
    let mut batch = source.reader.batch(&generation);
    let asked = batch.rows(&At { revision: source.reader.revision(), line: source.line.id, hour }, &tables);
    batch.run(None).take(asked)
}

fn next_held(source: &Source<'_>, table: Table, hour: i32) -> Option<i32> {
    let last = source.line.stretches.iter().find(|stretch| (stretch.first..=stretch.last).contains(&hour))?.last;
    let mut reach = DAY;
    loop {
        let until = hour.saturating_add(reach).min(last);
        let generation = Generation::new(0);
        let mut batch = source.reader.batch(&generation);
        let asked = batch.lifetimes(source.line, TableId::from(table), hour..=until);
        let lives = batch.run(None).take(asked).ok()?;
        let held = lives.stretches.iter().filter_map(|lived| {
            let start = lived.unknown.iter().fold(hour, |from, &(first, end)| if first <= from { from.max(end.saturating_add(1)) } else { from });
            (start <= until).then_some(start)
        });
        if let Some(found) = held.min() {
            return Some(found);
        }
        if until == last {
            return None;
        }
        reach = reach.saturating_mul(DAY);
    }
}

impl<'a> Held<'a> {
    pub fn read(source: Source<'a>, hour: i32, wanted: &[&[Table]]) -> Result<Self, Refusal> {
        let tables: BTreeSet<Table> = wanted.iter().copied().flatten().copied().collect();
        let designed = tables.contains(&Table::VariantDefinitions);
        let rows = read(&source, hour, &tables.into_iter().collect::<Vec<_>>())?;
        let mut held = Self { source, hour, rows, later: Vec::new(), slots: BTreeMap::new() };
        if designed
            && !held.whole::<tables::VariantDefinitions>()
            && let Some(later) = next_held(&source, Table::VariantDefinitions, hour)
        {
            held.borrow(later, DESIGNS)?;
        }
        held.slots = held.rows::<tables::CountryLinks>().iter().map(|row| (row.id, row.canonical_slot)).collect();
        Ok(held)
    }

    pub fn borrow(&mut self, hour: i32, tables: &[Table]) -> Result<(), Refusal> {
        self.later.push(read(&self.source, hour, tables)?);
        Ok(())
    }

    pub fn every<T: TableSchema<Row: 'static>>(&self) -> impl Iterator<Item = &T::Row> {
        self.later.iter().rev().chain([&self.rows]).flat_map(rows::<T>)
    }

    pub fn rows<T: TableSchema>(&self) -> &[T::Row] {
        rows::<T>(&self.rows)
    }

    pub fn whole<T: TableSchema>(&self) -> bool {
        self.rows.frame().complete_rows::<T>(u64::MAX).is_ok()
    }

    pub fn first<T: TableSchema<Row: 'static>>(&self, meant: impl Fn(&T::Row) -> bool) -> Vec<&T::Row> {
        let held = self.later.iter().rev().chain([&self.rows]).map(|held| rows::<T>(held).iter().filter(|row| meant(row)).collect::<Vec<_>>());
        held.into_iter().find(|found| !found.is_empty()).unwrap_or_default()
    }

    pub fn noted<T: TableSchema>(&self, what: &str, notes: &mut Notes) -> &[T::Row] {
        if !self.whole::<T>() {
            notes.add(format!("The recording does not hold {what} at this hour."));
        }
        self.rows::<T>()
    }

    pub fn row<T: TableSchema>(&self, key: u128) -> Option<&T::Row> {
        [&self.rows].into_iter().chain(&self.later).find_map(|held| {
            let rows = rows::<T>(held);
            rows.binary_search_by_key(&key, RowCodec::key).ok().map(|at| &rows[at])
        })
    }

    pub fn slot(&self, country: u32) -> Option<u32> {
        self.slots.get(&country).copied()
    }

    pub fn country(&self, slot: u32) -> Option<&CountryRow> {
        self.rows::<tables::Countries>().iter().find(|row| row.canonical_slot == slot)
    }

    pub fn tag(&self, slot: u32) -> Option<String> {
        self.country(slot).and_then(|row| text(&row.tag))
    }

    pub fn country_name(&self, slot: u32, tag: &str) -> String {
        let name = self.source.facts.identities.at_slot(tag, slot, self.hour).name;
        name.text().map_or_else(|| tag.to_owned(), |name| name.as_str().to_owned())
    }

    pub fn token(&self, token: u32) -> Option<String> {
        self.row::<tables::LexicalTokens>(u128::from(token)).and_then(|row| text(&row.literal))
    }

    pub fn model(&self, ship: u64) -> Option<&ShipModelRow> {
        self.row::<tables::ShipModels>(u128::from(ship))
    }

    pub fn spelled(&self, key: &str) -> String {
        self.named(key).unwrap_or_else(|| key.to_owned())
    }

    fn named(&self, key: &str) -> Option<String> {
        self.source.facts.names.get(key).ok().flatten().filter(|name| !name.trim().is_empty())
    }

    fn naming_tag(&self, variant: &VariantDefinitionRow) -> Option<String> {
        match naming_country(variant.creator_link, variant.origin_link) {
            NamingCountry::Origin(country) => self.tag(self.slot(country)?),
            NamingCountry::Creator(country) => {
                let slot = self.slot(country)?;
                let looks = self.rows::<tables::CountryAppearance>();
                let original = looks.iter().find(|row| self.slot(row.country) == Some(slot)).and_then(|row| text(&row.name_tag));
                original.or_else(|| self.tag(slot))
            }
        }
    }

    pub fn design_name(&self, variant: &VariantDefinitionRow) -> Option<String> {
        let base = match text(&variant.display_name) {
            Some(own) => own,
            None => {
                let token = self.token(variant.equipment_token)?;
                self.naming_tag(variant).and_then(|tag| self.named(&format!("{tag}_{token}"))).unwrap_or_else(|| self.spelled(&token))
            }
        };
        let own = text(&variant.variant_name).unwrap_or_default();
        Some(variant_suffix(variant.append_variant_name != 0, &own).map_or_else(|| base.clone(), |suffix| with_suffix(&base, suffix)))
    }

    pub fn region_name(&self, region: u32) -> String {
        let key = self.source.facts.definitions.strategic_region(region).ok().flatten().map(|held| held.name_key);
        key.filter(|key| !key.is_empty()).and_then(|key| self.named(&key)).unwrap_or_else(|| format!("Region {region}"))
    }
}

pub fn text(bytes: &[u8]) -> Option<String> {
    std::str::from_utf8(bytes).ok().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

pub fn recorded<T: Clone>(value: &Recorded<Option<T>>) -> Option<T> {
    match value {
        Recorded::Value(value) => value.clone(),
        Recorded::NotRecorded => None,
    }
}
