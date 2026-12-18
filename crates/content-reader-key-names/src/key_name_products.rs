use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    ops::Deref,
    sync::Arc,
};

use crate::{
    buildings,
    equipment::Database,
    ideologies::Ideologies,
    resources::{self, Resources},
};
use content_reader_define_values::Defines;
use content_reader_layers::ResolvedLayers;
use content_reader_script::{
    key_names::{KeyNames, SharedKeyNames, file_tags},
    trigger_keys::CountTriggerNames,
};

mod effect_names;

#[derive(Clone, Debug, Default)]
pub struct KeyNameProducts {
    pub names: KeyNames,
    pub buildings: Option<Arc<buildings::Buildings>>,
    equipment_database: Option<Arc<Database>>,
}

impl Deref for KeyNameProducts {
    type Target = KeyNames;

    fn deref(&self) -> &KeyNames {
        &self.names
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedKeyNameProducts {
    names: KeyNames,
    buildings: Option<buildings::Buildings>,
    equipment_database: Option<Database>,
}

impl KeyNameProducts {
    pub fn equipment_database(&self) -> Option<&Arc<Database>> {
        self.equipment_database.as_ref()
    }

    pub fn read(layers: &ResolvedLayers, defines: DefinesRead) -> io::Result<Self> {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("key_name_products/v1");
        hasher.update_fixed(&layers.recorded_cache_digest());
        hasher.update_bytes(&content_reader_script::availability());
        let key = hasher.finish();
        let wire = layers.cached_serde(
            "key-names",
            "products",
            2,
            key,
            |layers| {
                let built = Self::read_uncached(layers, defines)?;
                Ok(CachedKeyNameProducts {
                    names: built.names,
                    buildings: built.buildings.as_deref().cloned(),
                    equipment_database: built.equipment_database.as_deref().cloned(),
                })
            },
        )?;
        Ok(Self {
            names: wire.names,
            buildings: wire.buildings.map(Arc::new),
            equipment_database: wire.equipment_database.map(Arc::new),
        })
    }

    fn read_uncached(layers: &ResolvedLayers, defines: DefinesRead) -> io::Result<Self> {
        use content_reader_layers::parallel::{join, spawn};
        let (
            ideologies,
            resources,
            scripted,
            scripted_effects,
            countries,
            aliases,
            characters,
            sub_units,
            template_columns,
        ) = std::thread::scope(|scope| {
            let ideologies = spawn(scope, || crate::ideologies::read(layers));
            let resources = spawn(scope, || resources::read(layers));
            let countries = spawn(scope, || country_tags(layers));
            let aliases = spawn(scope, || crate::tag_aliases::names(layers));
            let sub_units = spawn(scope, || crate::unit_leader::sub_units(layers));
            let columns = spawn(scope, || template_columns(layers, defines));
            let scripted = spawn(scope, || crate::scripted_triggers::names(layers));
            let effects = spawn(scope, || crate::scripted_effects::names(layers));
            let characters = crate::characters::tokens(layers);
            (
                join(ideologies),
                join(resources),
                join(scripted),
                join(effects),
                join(countries),
                join(aliases),
                characters,
                join(sub_units),
                join(columns),
            )
        });
        let (ideologies, _) = ideologies?;
        let (resources, _) = resources?;
        let mut names = KeyNames {
            scripted: scripted?,
            scripted_effects: scripted_effects?,
            counts: count_trigger_names(&buildings::Buildings::default(), &ideologies, &resources),
            countries: countries?,
            aliases: aliases?,
            characters: characters?,
            province_buildings: BTreeMap::new(),
            sub_units: Some(sub_units?),
            template_columns: Some(template_columns),
            ..KeyNames::default()
        };
        let has_buildings = layers.paths()?.any(buildings::is_building_file);
        let names_ref = &names;
        let (buildings_res, effect_res) = std::thread::scope(|scope| {
            let buildings_task = has_buildings.then(|| {
                spawn(scope, || {
                    layers.product("building types", 1, &content_reader_script::availability(), |layers| {
                        buildings::read_with(layers, names_ref)
                    })
                })
            });
            let effects = effect_names::read(layers, names_ref);
            let buildings = buildings_task.map(join).transpose();
            (buildings, effects)
        });
        let buildings = if let Some(buildings) = buildings_res? {
            names.counts.buildings =
                count_trigger_names(&buildings, &ideologies, &Default::default()).buildings;
            for (name, building) in &buildings.types {
                let provincial = building.provincial();
                let flag = buildings
                    .repeated_types
                    .get(name)
                    .map_or(Some(provincial), |repeats| {
                        repeats
                            .iter()
                            .all(|other| other.provincial() == provincial)
                            .then_some(provincial)
                    });
                names
                    .province_buildings
                    .insert(name.as_bytes().to_ascii_lowercase(), flag);
            }
            Some(buildings)
        } else {
            None
        };
        let (effects, equipment_database) = effect_res?;
        names.effects = effects;
        Ok(Self {
            names,
            buildings,
            equipment_database: Some(equipment_database),
        })
    }
    pub fn read_trigger_names(layers: &ResolvedLayers, defines: DefinesRead) -> io::Result<KeyNames> {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("trigger_key_names/v2");
        hasher.update_fixed(&layers.recorded_cache_digest());
        hasher.update_bytes(&content_reader_script::availability());
        let key = hasher.finish();
        layers.cached_serde_lazy("key-names", "trigger_names", 2, key, |layers| {
            use content_reader_layers::parallel::{join, spawn};
            let has_buildings = layers.paths()?.any(buildings::is_building_file);
            let (ideologies, resources, scripted, countries, aliases, sub_units, columns, characters, fast_buildings) =
                std::thread::scope(|scope| {
                    let ideologies = spawn(scope, || crate::ideologies::read(layers));
                    let resources = spawn(scope, || resources::read(layers));
                    let countries = spawn(scope, || country_tags(layers));
                    let aliases = spawn(scope, || crate::tag_aliases::names(layers));
                    let sub_units = spawn(scope, || crate::unit_leader::sub_units(layers));
                    let columns = spawn(scope, || template_columns(layers, defines));
                    let scripted = spawn(scope, || crate::scripted_triggers::names(layers));
                    let fast_b = has_buildings.then(|| spawn(scope, || buildings::read_trigger_info(layers)));
                    let characters = crate::characters::tokens(layers);
                    (
                        join(ideologies),
                        join(resources),
                        join(scripted),
                        join(countries),
                        join(aliases),
                        join(sub_units),
                        join(columns),
                        characters,
                        fast_b.map(join).transpose(),
                    )
                });
            let (ideologies, _) = ideologies?;
            let (resources, _) = resources?;
            let mut names = KeyNames {
                scripted: scripted?,
                counts: count_trigger_names(&buildings::Buildings::default(), &ideologies, &resources),
                countries: countries?,
                aliases: aliases?,
                characters: characters?,
                province_buildings: BTreeMap::new(),
                sub_units: Some(sub_units?),
                template_columns: Some(columns),
                ..KeyNames::default()
            };
            if has_buildings {
                if let Some(info) = fast_buildings?.flatten() {
                    names.counts.buildings = info.keys().cloned().collect();
                    names.counts.provincial = info.clone();
                    names.province_buildings = info;
                } else {
                    let b = buildings::read_with(layers, &names)?;
                    names.counts.buildings =
                        count_trigger_names(&b, &ideologies, &Default::default()).buildings;
                    for (name, building) in &b.types {
                        let provincial = building.provincial();
                        let flag = b
                            .repeated_types
                            .get(name)
                            .map_or(Some(provincial), |repeats| {
                                repeats
                                    .iter()
                                    .all(|other| other.provincial() == provincial)
                                    .then_some(provincial)
                            });
                        names
                            .province_buildings
                            .insert(name.as_bytes().to_ascii_lowercase(), flag);
                    }
                }
            }
            Ok(names)
        })
    }
}

pub type DefinesRead = fn(&ResolvedLayers) -> io::Result<Defines>;

pub fn key_names_source(defines: DefinesRead) -> impl Fn(&ResolvedLayers) -> io::Result<SharedKeyNames> + Sync {
    move |layers: &ResolvedLayers| Ok(layers.key_names(defines)? as SharedKeyNames)
}

pub fn shared_key_names(layers: &ResolvedLayers) -> io::Result<SharedKeyNames> {
    Ok(layers.key_names(content_reader_defines::defines::read)? as SharedKeyNames)
}

pub fn trigger_names(layers: &ResolvedLayers) -> io::Result<Arc<KeyNames>> {
    layers.trigger_key_names(content_reader_defines::defines::read)
}

pub trait KeyNamesExt {
    fn key_names(&self, defines: DefinesRead) -> io::Result<Arc<KeyNameProducts>>;
    fn key_name_products(&self, defines: DefinesRead) -> io::Result<Arc<KeyNameProducts>>;
    fn trigger_key_names(&self, defines: DefinesRead) -> io::Result<Arc<KeyNames>>;
}

impl KeyNamesExt for ResolvedLayers {
    fn key_names(&self, defines: DefinesRead) -> io::Result<Arc<KeyNameProducts>> {
        self.key_name_products(defines)
    }

    fn key_name_products(&self, defines: DefinesRead) -> io::Result<Arc<KeyNameProducts>> {
        self.retained_recorded_roster_product("key names", 1, |layers| KeyNameProducts::read(layers, defines), |product| {
            !product
                .names
                .template_columns
                .as_ref()
                .is_some_and(Result::is_err)
        })
    }

    fn trigger_key_names(&self, defines: DefinesRead) -> io::Result<Arc<KeyNames>> {
        self.retained_recorded_product("trigger key names", 1, &[], |layers| KeyNameProducts::read_trigger_names(layers, defines))
    }
}

fn template_columns(layers: &ResolvedLayers, defines: DefinesRead) -> Result<[i32; 3], String> {
    let read = || -> io::Result<[i32; 3]> {
        let defines = defines(layers)?;
        Ok([
            defines.int32("NMilitary", "MAX_DIVISION_BRIGADE_WIDTH")?,
            defines.int32("NMilitary", "MAX_DIVISION_SUPPORT_WIDTH")?,
            defines.int32("NMilitary", "MAX_REGIMENTAL_SUPPORT_WIDTH")?,
        ])
    };
    read().map_err(|why| format!("division-template column defines: {why}"))
}

pub fn country_tags(layers: &ResolvedLayers) -> io::Result<BTreeSet<Vec<u8>>> {
    let paths =
        content_reader_layers::script_files::paths(layers, "common/country_tags/", Some(".txt"))?;
    let raw_paths: Vec<Vec<u8>> = paths.iter().map(|p| p.as_bytes().to_vec()).collect();
    let per_file: Vec<Vec<Vec<u8>>> =
        layers.scan_paths_uncovered_indexed(&raw_paths, |_, bytes| {
            file_tags(bytes).into_iter().collect()
        })?;
    let mut tags = BTreeSet::new();
    for found in per_file {
        tags.extend(found);
    }
    Ok(tags)
}

pub fn count_trigger_names(
    buildings: &buildings::Buildings,
    ideologies: &Ideologies,
    resources: &Resources,
) -> CountTriggerNames {
    let mut provincial = BTreeMap::new();
    for (name, building) in &buildings.types {
        let class = building.provincial();
        let agreed = buildings
            .repeated_types
            .get(name)
            .is_none_or(|repeats| repeats.iter().all(|other| other.provincial() == class));
        let class = agreed.then_some(class);
        provincial
            .entry(name.as_bytes().to_ascii_lowercase())
            .and_modify(|known: &mut Option<bool>| {
                if *known != class {
                    *known = None;
                }
            })
            .or_insert(class);
    }
    CountTriggerNames::new(
        buildings
            .types
            .keys()
            .map(|name| name.as_bytes().to_ascii_lowercase())
            .collect(),
        provincial,
        ideologies
            .groups()
            .0
            .iter()
            .map(|group| group.token.as_bytes().to_ascii_lowercase())
            .collect(),
        ideologies
            .groups()
            .0
            .iter()
            .flat_map(|group| &group.types)
            .map(|token| token.as_bytes().to_ascii_lowercase())
            .collect(),
        ideologies.groups().1.map(ToString::to_string),
        resources
            .declarations
            .iter()
            .map(|resource| resource.token.as_bytes().to_ascii_lowercase())
            .collect(),
        resources.gap().map(ToString::to_string),
    )
}
