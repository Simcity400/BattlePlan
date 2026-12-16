use content_reader_script::unit_stats::{StatKey, stat_key, equipment_pool_shape};
use content_reader_key_names::equipment::equipment_pool_roster;
use std::{collections::BTreeSet, io};

use content_reader_layers::ResolvedLayers;
use content_reader_parser::{fields::invalid, parser::{self, Item}};
use content_reader_script::{modifiers, native::{self, Field, Shape}};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Registry {
    pub units: BTreeSet<Vec<u8>>,
    pub categories: BTreeSet<Vec<u8>>,
    pub terrains: BTreeSet<Vec<u8>>,
    pub equipment: BTreeSet<Vec<u8>>,
}

#[derive(Clone, Copy)]
pub(crate) enum Node {
    File,
    Units,
    Unit,
    Parts,
    Part,
    Stats,
    Adjuster,
    Pool,
    Battalion,
    Modules,
    ModuleAmounts,
    Modifier(modifiers::Node),
}

fn scalar(field: &Field<'_>, refused: &mut Vec<String>) -> Shape<Node> {
    if field.skips_block() {
        refused.push(format!(
            "unit field {}: unsupported block-valued scalar/stat",
            String::from_utf8_lossy(&field.key.text)
        ));
    }
    Shape::One
}

impl Registry {
    pub fn shape(
        &self,
        node: Node,
        field: &Field<'_>,
        undecided: &mut Vec<modifiers::Undecided>,
        refused: &mut Vec<String>,
    ) -> Shape<Node> {
        use Node::*;
        let key = field.keyword();
        match (node, key.as_deref()) {
            (File, Some(b"sub_units")) => Shape::Object(Units),
            (File, Some(b"critical_parts")) => Shape::Object(Parts),
            (File, Some(b"sub_unit_categories")) => Shape::RawList,
            (File, Some(b"sub_unit_modifiers")) => Shape::List,
            (File, _) => Shape::Skip,
            (Units, _) => Shape::Object(Unit),
            (Parts, _) => Shape::Object(Part),
            (Unit, Some(b"type")) if field.opens() => Shape::RawList,
            (Unit, Some(b"type")) => Shape::Current,
            (Unit, Some(b"categories" | b"essential" | b"allowed_battalion_groups")) => {
                Shape::RawList
            }
            (Unit, Some(b"required_dlc" | b"enable_ability" | b"critical_parts")) => Shape::List,
            (Unit, Some(b"need_equipment_modules")) => Shape::Object(Modules),
            (Unit, Some(b"deployed_leader_modifiers")) | (Part, Some(b"modifier")) => {
                Shape::Object(Modifier(modifiers::Node::Modifier))
            }
            (Part, Some(b"stat_penalties")) => {
                Shape::Object(Modifier(modifiers::Node::EquipmentBonus))
            }
            (
                Part,
                Some(
                    b"icon"
                    | b"frame"
                    | b"chance"
                    | b"str_damage"
                    | b"org_damage"
                    | b"str_damage_multiplier"
                    | b"org_damage_multiplier"
                    | b"damage_instance_per_added_module"
                    | b"base_damage_instance"
                    | b"max_damage_instance",
                ),
            ) => Shape::One,
            (Part, _) => Shape::Skip,
            (Modules, Some(b"any")) => Shape::Object(ModuleAmounts),
            (Modules | ModuleAmounts, _) => scalar(field, refused),
            (Unit | Stats, key) => match stat_key(key, &self.terrains) {
                StatKey::Scalar => Shape::One,
                StatKey::Transport => {
                    if field.skips_block() {
                        refused.push(
                            "unit transport: unsupported block-valued equipment lookup".into(),
                        );
                    }
                    Shape::Current
                }
                StatKey::Adjuster => Shape::Object(Adjuster),
                StatKey::Pool => Shape::Object(Pool),
                StatKey::Battalion => Shape::Object(Battalion),
                StatKey::Unknown if matches!(node, Stats) => Shape::Skip,
                StatKey::Unknown => scalar(field, refused),
            },
            (Adjuster, Some(b"attack" | b"defence" | b"movement")) => Shape::One,
            (Adjuster, _) => Shape::Skip,
            (Pool, _) => equipment_pool_shape(field, Some((&self.equipment, None))).map(|()| Pool),
            (Battalion, _) => scalar(field, refused),
            (Modifier(node), _) => {
                modifiers::shape(node, field, modifiers::UNKNOWN, undecided).map(Modifier)
            }
        }
    }

    fn parse_one(&self, bytes: &[u8]) -> io::Result<(Vec<Vec<u8>>, Vec<Vec<u8>>)> {
        let mut undecided = Vec::new();
        let mut refused = Vec::new();
        let read = native::read(
            bytes,
            native::Mode::KeepMark,
            native::Top::File(Node::File),
            None,
            &mut |node, field| self.shape(node, field, &mut undecided, &mut refused),
        );
        if let Some(cause) = read.unsettled {
            return Err(invalid(format!("technology unit registry: {cause}")));
        }
        if let Some(cause) = undecided.first() {
            return Err(invalid(format!("technology unit registry: {cause}")));
        }
        if let Some(cause) = refused.first() {
            return Err(invalid(cause));
        }
        let mut units = Vec::new();
        let mut categories = Vec::new();
        for root in &read.items {
            if root.keyword_is("sub_units") {
                for unit in root.value.items().unwrap_or_default() {
                    if let Some(key) = &unit.key {
                        units.push(parser::c_string(key).to_ascii_lowercase());
                    }
                    for field in unit.value.items().unwrap_or_default() {
                        if field.keyword_is("type")
                            && field.value.items().is_some_and(<[Item]>::is_empty)
                        {
                            return Err(invalid(format!(
                                "subunit {}: unsupported empty type list",
                                String::from_utf8_lossy(unit.key.as_deref().unwrap_or_default())
                            )));
                        }
                    }
                }
            } else if root.keyword_is("sub_unit_categories") {
                for item in root.value.items().unwrap_or_default() {
                    categories.push(
                        item.value
                            .read_string()
                            .ok_or_else(|| invalid("subunit category is not scalar"))?
                            .to_ascii_lowercase(),
                    );
                }
            }
        }
        Ok((units, categories))
    }

    fn encode_bin(registry: &Self) -> Option<Vec<u8>> {
        fn put_set(out: &mut Vec<u8>, set: &BTreeSet<Vec<u8>>) {
            out.extend_from_slice(&(set.len() as u32).to_le_bytes());
            for item in set {
                out.extend_from_slice(&(item.len() as u32).to_le_bytes());
                out.extend_from_slice(item);
            }
        }
        let mut out = Vec::with_capacity(8192);
        put_set(&mut out, &registry.units);
        put_set(&mut out, &registry.categories);
        put_set(&mut out, &registry.terrains);
        put_set(&mut out, &registry.equipment);
        Some(out)
    }

    fn decode_bin(bytes: &[u8]) -> Option<Self> {
        let mut pos = 0usize;
        let get_u32 = |pos: &mut usize| -> Option<u32> {
            let slice = bytes.get(*pos..*pos + 4)?;
            *pos += 4;
            Some(u32::from_le_bytes(slice.try_into().ok()?))
        };
        let get_set = |pos: &mut usize| -> Option<BTreeSet<Vec<u8>>> {
            let len = get_u32(pos)? as usize;
            let mut set = BTreeSet::new();
            for _ in 0..len {
                let item_len = get_u32(pos)? as usize;
                let slice = bytes.get(*pos..*pos + item_len)?;
                *pos += item_len;
                set.insert(slice.to_vec());
            }
            Some(set)
        };
        let units = get_set(&mut pos)?;
        let categories = get_set(&mut pos)?;
        let terrains = get_set(&mut pos)?;
        let equipment = get_set(&mut pos)?;
        if pos != bytes.len() {
            return None;
        }
        Some(Self { units, categories, terrains, equipment })
    }

    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("unit_registry_bin/v1");
        hasher.update_fixed(&layers.recorded_cache_digest());
        let key = hasher.finish();
        layers.cached_bytes_lazy("military", "unit_registry_bin", 1, key, |layers| {
            let prof = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
            let t0 = prof.then(std::time::Instant::now);
            let (equipment, terrains, listed) = std::thread::scope(|scope| {
                let t_eq = content_reader_layers::parallel::spawn(scope, || {
                    content_reader_key_names::equipment::Database::shared_complete(layers)
                });
                let t_list = content_reader_layers::parallel::spawn(scope, || -> io::Result<Vec<_>> {
                    let mut paths = Vec::new();
                    for folder in [
                        "common/unit_tags",
                        "common/units/critical_parts",
                        "common/units",
                    ] {
                        paths.extend(layers.directory_files(folder, ".txt")?);
                    }
                    Ok(paths)
                });
                let t_tr = content_reader_key_names::terrain::read_definitions(layers);
                (
                    content_reader_layers::parallel::join(t_eq),
                    t_tr,
                    content_reader_layers::parallel::join(t_list),
                )
            });
            let t1 = prof.then(std::time::Instant::now);
            let equipment = equipment?;
            let mut registry = Self {
                equipment: equipment_pool_roster(&equipment),
                terrains: terrains?
                    .categories
                    .into_iter()
                    .map(|entry| entry.name.to_ascii_lowercase())
                    .collect(),
                ..Self::default()
            };
            let all_paths = listed?;
            let t2 = prof.then(std::time::Instant::now);
            let raw_paths: Vec<&[u8]> = all_paths.iter().map(|path| path.as_bytes()).collect();
            let parsed: Vec<io::Result<(Vec<Vec<u8>>, Vec<Vec<u8>>)>> =
                layers.scan_paths(&raw_paths, |bytes| registry.parse_one(bytes))?;
            for (path, item) in all_paths.iter().zip(parsed) {
                let (units, categories) = item.map_err(|e| invalid(format!("{path}: {e}")))?;
                registry.units.extend(units);
                registry.categories.extend(categories);
            }
            if let (Some(t0), Some(t1), Some(t2)) = (t0, t1, t2) {
                eprintln!(
                    "[PROF unit-reg] {:.1}ms (eq+tr={:.1} list={:.1} scan={:.1} n={})",
                    t0.elapsed().as_secs_f64() * 1000.0,
                    t1.duration_since(t0).as_secs_f64() * 1000.0,
                    t2.duration_since(t1).as_secs_f64() * 1000.0,
                    t2.elapsed().as_secs_f64() * 1000.0,
                    all_paths.len(),
                );
            }
            Ok(registry)
        }, |registry: &Self| {
            let cloned = registry.clone();
            Some(move || Self::encode_bin(&cloned))
        }, Self::decode_bin)
    }
}
