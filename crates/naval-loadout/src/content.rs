use crate::spirits::{self, Officials};
use crate::units::{self, Flyer, Units};
use content_reader_defines::defines::{self, Defines};
use content_reader_key_names::equipment::{Database as Equipment, Groups};
use content_reader_key_names::unit_leader::Leaders;
use content_reader_layers::ResolvedLayers;
use content_reader_military::doctrines::{self, Database as Doctrines};
use content_reader_military::unit_medals::{Medal, Medals};
use content_reader_military::mio_traits::{self, Catalog as Organisations};
use content_reader_parser::fixed5::parse_fixed5_string;
use content_reader_parser::parser::Item;
use content_reader_politics::dynamic_modifiers::Database as Dynamics;
use content_reader_politics::ideas::{self, IdeaContent};
use content_reader_politics::static_modifiers;
use content_reader_script::equipment_stats::category_mask;
use content_reader_script::modifiers::Modifiers;
use content_reader_script::terrain::TerrainDefinitions;
use game_naval::factors::Factors;
use game_naval::rivalry::Against;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;

pub const STATICS: [&str; 15] = [
    "night",
    "screening_bonus",
    "capital_screening_bonus",
    "pride_of_the_fleet",
    "ship_experience_bonus_max",
    "ship_experience_malus_min",
    "carrier_experience_bonus_max",
    "carrier_experience_malus_min",
    "weather_rain_light",
    "weather_rain_heavy",
    "weather_snow",
    "weather_blizzard",
    "weather_sandstorm",
    "weather_arctic_water",
    "naval_mines_effect",
];

#[derive(Clone, Debug, Default)]
pub struct Ace {
    pub planes: u64,
    pub weight: i64,
    pub effect: Modifiers,
}

pub struct Content {
    pub defines: Defines,
    pub equipment: Arc<Equipment>,
    pub years: BTreeMap<String, i32>,
    pub doctrines: Doctrines,
    pub leaders: Leaders,
    pub ideas: IdeaContent,
    pub officials: Officials,
    pub dynamics: Arc<Dynamics>,
    pub terrain: TerrainDefinitions,
    pub organisations: Organisations,
    pub units: Units,
    pub statics: BTreeMap<String, Factors>,
    pub medals: BTreeMap<String, Medal>,
    pub aces: BTreeMap<String, Ace>,
    pub projects: BTreeSet<String>,
    pub groups: Groups,
}

pub fn gathered(modifiers: &Modifiers) -> Factors {
    let mut sum = Factors::default();
    for value in &modifiers.values {
        if let Some(factor) = Factors::named(&value.name) {
            sum[factor] = sum[factor].wrapping_add(value.value);
        }
    }
    for child in &modifiers.children {
        sum.add(&gathered(child));
    }
    sum
}

pub fn aimed(modifiers: &Modifiers) -> Against {
    let mut sum = Against::default();
    for value in &modifiers.values {
        if let Some(held) = sum.named(&value.name) {
            *held = held.wrapping_add(value.value);
        }
    }
    for child in &modifiers.children {
        sum.add(&aimed(child));
    }
    sum
}

fn research_years(layers: &ResolvedLayers) -> io::Result<BTreeMap<String, i32>> {
    let mut years = BTreeMap::new();
    for path in layers.directory_files("common/technologies", ".txt")? {
        let document = content_reader_parser::parser::parse(&path.read(layers)?)
            .map_err(|error| io::Error::other(format!("{path}: {error}")))?;
        let mut constants = BTreeMap::new();
        for item in &document.items {
            if let (Some(key), Some(value)) = (item.key.as_deref(), item.value.scalar_str())
                && key.starts_with(b"@")
            {
                constants.insert(String::from_utf8_lossy(key).into_owned(), value.to_owned());
            }
        }
        for root in document.items.iter().filter(|root| root.keyword_is("technologies")) {
            for technology in root.value.items().unwrap_or_default() {
                let Some(key) = technology.keyword() else { continue };
                for field in technology.value.items().unwrap_or_default().iter().filter(|field| field.keyword_is("start_year")) {
                    let text = field.value.scalar_str().unwrap_or_default();
                    let text = constants.get(text).map_or(text, String::as_str);
                    if let Ok(year) = text.parse() {
                        years.insert(String::from_utf8_lossy(&key.folded()).into_owned(), year);
                    }
                }
            }
        }
    }
    Ok(years)
}

fn medals(layers: &ResolvedLayers) -> io::Result<BTreeMap<String, Medal>> {
    let held = Medals::load(layers, &|_| Some(true))?.definitions.into_iter();
    Ok(held.map(|medal| (String::from_utf8_lossy(&medal.name).into_owned(), medal)).collect())
}

fn aces(layers: &ResolvedLayers) -> io::Result<BTreeMap<String, Ace>> {
    let mut aces = BTreeMap::new();
    for path in layers.directory_files("common/aces", ".txt")? {
        let document = content_reader_parser::parser::parse(&path.read(layers)?).map_err(|error| io::Error::other(format!("{path}: {error}")))?;
        for ace in named(&document.items, b"modifiers").flat_map(|held| held.value.items().unwrap_or_default()) {
            let Some(name) = ace.keyword() else { continue };
            let fields = ace.value.items().unwrap_or_default();
            let mut held = Ace::default();
            for kinds in named(fields, b"type") {
                let listed = kinds.value.items().unwrap_or_default().iter().filter_map(|item| item.value.scalar());
                for kind in kinds.value.scalar().into_iter().chain(listed) {
                    held.planes |= category_mask(kind).map_err(io::Error::other)?.unwrap_or_default();
                }
            }
            for chance in named(fields, b"chance") {
                held.weight = parse_fixed5_string(chance.value.scalar().unwrap_or_default());
            }
            for effect in named(fields, b"effect") {
                held.effect.read_all(effect.value.items().unwrap_or_default());
            }
            aces.insert(String::from_utf8_lossy(&name.folded()).into_owned(), held);
        }
    }
    Ok(aces)
}

fn named<'a>(items: &'a [Item], key: &'static [u8]) -> impl Iterator<Item = &'a Item> {
    items.iter().filter(move |item| item.keyword().is_some_and(|held| *held.folded() == *key))
}

fn projects(layers: &ResolvedLayers) -> io::Result<BTreeSet<String>> {
    let mut projects = BTreeSet::new();
    for path in layers.directory_files("common/special_projects/projects", ".txt")? {
        let document = content_reader_parser::parser::parse(&path.read(layers)?).map_err(|error| io::Error::other(format!("{path}: {error}")))?;
        projects.extend(document.items.iter().filter_map(|item| Some(String::from_utf8_lossy(&item.keyword()?.folded()).into_owned())));
    }
    Ok(projects)
}

impl Content {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let terrain = content_reader_map::terrain::read_definitions(layers)?;
        let known: BTreeSet<String> =
            terrain.categories.iter().map(|category| String::from_utf8_lossy(&category.name).to_ascii_lowercase()).collect();
        let units = units::read(layers)?;
        let supports: BTreeSet<&str> = units.supports.values().flatten().map(|(name, _)| name.as_str()).collect();
        let named: Vec<&str> = STATICS.into_iter().chain(supports).collect();
        let blocks = static_modifiers::read_blocks(layers, &named)?;
        let statics = named
            .iter()
            .zip(blocks.blocks)
            .map(|(name, block)| {
                let block = block.map_err(|refusal| io::Error::other(format!("static modifier {name}: {}", refusal.reason)))?;
                Ok(((*name).to_owned(), gathered(&block)))
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            defines: defines::read(layers)?,
            equipment: Equipment::shared_complete(layers, defines::read)?,
            years: research_years(layers)?,
            doctrines: doctrines::read(layers)?,
            leaders: Leaders::load(layers, defines::read, &|name| known.contains(&name.to_ascii_lowercase()).then(|| name.to_owned()))?,
            ideas: ideas::read(layers, &[])?.0,
            officials: Officials::read(layers)?,
            dynamics: spirits::dynamics(layers)?,
            terrain,
            organisations: mio_traits::read(layers)?,
            units,
            statics,
            medals: medals(layers)?,
            aces: aces(layers)?,
            projects: projects(layers)?,
            groups: Groups::load(layers)?,
        })
    }

    pub fn flyer(&self, plane: &str) -> Option<&Flyer> {
        let frame = |name: &[u8]| {
            let held = self.equipment.named(name)?;
            Some((&held.archetype.and_then(|at| self.equipment.equipment.get(at)).unwrap_or(held).name, held.carrier_capable))
        };
        let (wanted, _) = frame(plane.as_bytes())?;
        let flies = |flyer: &&Flyer, carried: bool| frame(&flyer.needs).is_some_and(|(name, capable)| capable == carried && name.eq_ignore_ascii_case(wanted));
        [true, false].into_iter().find_map(|carried| self.units.flyers.iter().find(|flyer| flies(flyer, carried)))
    }

    pub fn fixed(&self, name: &str) -> Factors {
        self.statics.get(name).copied().unwrap_or_default()
    }
}
