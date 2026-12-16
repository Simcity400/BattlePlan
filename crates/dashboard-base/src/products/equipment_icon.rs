use content_reader_key_names::key_name_products::KeyNamesExt as _;

use crate::catalogue::Catalogue;
use content_reader_key_names::equipment::Database;
use dataset::definitions::{Continent, ContinentFact, IconPlace, RecordedIcon, VariantIconQuery};
use dataset::variant_icons::{IconFacts, Original, Variant};
use content_reader_military::technology::Enablers;
use content_reader_equipment_graphics::{
    equipment_graphics, equipment_graphics::Context, equipment_graphics::context::Prepared,
    equipment_graphics::countries::ModelCountry,
};
use replay_data::{
    rows::CountryLinkRow, rows::Recorded, rows::VariantDefinitionRow, rows::tables,
};
use replay_frame::frame::DecodedFrame;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

struct TypeModel<'a> {
    archetype: Option<&'a str>,
    family: Option<&'a str>,
}

fn missing_type(equipment: &Database, key: &str) -> String {
    match &equipment.lost {
        Some(reason) => format!("equipment {key}'s database is refused: {reason}"),
        None => format!("equipment {key} is not in the recorded content"),
    }
}

fn type_model<'a>(equipment: &'a Database, key: &str) -> Result<TypeModel<'a>, String> {
    if equipment.lost.is_some() {
        return Err(missing_type(equipment, key));
    }
    let at = equipment
        .get(key)
        .ok_or_else(|| missing_type(equipment, key))?;
    let kind = &equipment.equipment[at];
    let name = |at: usize| {
        equipment.equipment[at]
            .name_str()
            .map_err(|error| format!("equipment {key}: {error}"))
    };
    Ok(TypeModel {
        archetype: kind.archetype.map(name).transpose()?,
        family: (kind.family != at).then(|| name(kind.family)).transpose()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum Icon {
    Sprite(String),
    Path(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Probe {
    Sprite(String),
    File(String),
    Existing(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
struct ChoiceBranch {
    assignment: Vec<Option<String>>,
    probes: Vec<Probe>,
    otherwise: Result<(), String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct IconChoice {
    branches: Vec<ChoiceBranch>,
    reasons: Vec<String>,
}

impl IconChoice {
    pub fn unknown(reason: String) -> Self {
        Self {
            branches: vec![ChoiceBranch {
                assignment: Vec::new(),
                probes: Vec::new(),
                otherwise: Err(reason),
            }],
            reasons: Vec::new(),
        }
    }

    pub fn walk(
        &self,
        answer: impl Fn(&Probe) -> Result<Option<Icon>, String>,
    ) -> Result<Option<Icon>, String> {
        if self.branches.len() == 1 && self.reasons.is_empty() {
            let branch = &self.branches[0];
            for probe in &branch.probes {
                if let Some(icon) = answer(probe)? {
                    return Ok(Some(icon));
                }
            }
            return branch.otherwise.clone().map(|()| None);
        }
        let mut cache: BTreeMap<&Probe, Result<Option<Icon>, String>> = BTreeMap::new();
        let mut outcomes: Vec<Result<Option<Icon>, String>> =
            Vec::with_capacity(self.branches.len());
        for branch in &self.branches {
            let mut outcome = None;
            for probe in &branch.probes {
                let hit = if let Some(cached) = cache.get(probe) {
                    cached.clone()
                } else {
                    let result = answer(probe);
                    cache.insert(probe, result.clone());
                    result
                };
                match hit {
                    Ok(Some(icon)) => {
                        outcome = Some(Ok(Some(icon)));
                        break;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        outcome = Some(Err(error));
                        break;
                    }
                }
            }
            outcomes.push(outcome.unwrap_or_else(|| branch.otherwise.clone().map(|()| None)));
        }
        let mut first_ok: Option<&Option<Icon>> = None;
        let mut disagrees = false;
        let mut first_err: Option<&String> = None;
        for outcome in &outcomes {
            match outcome {
                Ok(icon) => match first_ok {
                    None => first_ok = Some(icon),
                    Some(seen) if seen != icon => {
                        disagrees = true;
                        break;
                    }
                    Some(_) => {}
                },
                Err(error) => {
                    if first_err.is_none() {
                        first_err = Some(error);
                    }
                }
            }
        }
        if !disagrees {
            if let Some(error) = first_err {
                return Err(error.clone());
            }
            return Ok(first_ok.cloned().flatten());
        }
        if self.reasons.len() == 1 {
            return Err(self.reasons[0].clone());
        }
        for index in 0..self.reasons.len() {
            for a in 0..self.branches.len() {
                let Ok(left_icon) = &outcomes[a] else {
                    continue;
                };
                for b in (a + 1)..self.branches.len() {
                    let Ok(right_icon) = &outcomes[b] else {
                        continue;
                    };
                    if left_icon == right_icon {
                        continue;
                    }
                    let same_other = self.branches[a]
                        .assignment
                        .iter()
                        .zip(&self.branches[b].assignment)
                        .enumerate()
                        .all(|(k, (left, right))| k == index || left == right);
                    if same_other {
                        return Err(self.reasons[index].clone());
                    }
                }
            }
        }
        for a in 0..self.branches.len() {
            let Ok(left_icon) = &outcomes[a] else {
                continue;
            };
            for b in (a + 1)..self.branches.len() {
                let Ok(right_icon) = &outcomes[b] else {
                    continue;
                };
                if left_icon == right_icon {
                    continue;
                }
                if let Some(index) = self.branches[a]
                    .assignment
                    .iter()
                    .zip(&self.branches[b].assignment)
                    .position(|(left, right)| left != right)
                    && let Some(reason) = self.reasons.get(index)
                {
                    return Err(reason.clone());
                }
                return Err(self
                    .reasons
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "continent unknown".to_owned()));
            }
        }
        Err(self
            .reasons
            .first()
            .cloned()
            .unwrap_or_else(|| "continent unknown".to_owned()))
    }

    pub fn shown(&self, catalogue: &Catalogue) -> Result<Option<Icon>, String> {
        let layers = catalogue.content.layers.presentation();
        let sprite = |name: &str| match catalogue.sprites.refusal(name) {
            Some(reason) => Err(reason),
            None => Ok(catalogue
                .sprites
                .contains(name)
                .then(|| Icon::Sprite(name.to_owned()))),
        };
        let file = |path: &str| {
            art_file_present(layers, path).map(|found| found.then(|| Icon::Path(path.to_owned())))
        };
        self.walk(|probe| match probe {
            Probe::Sprite(name) => sprite(name),
            Probe::File(path) => file(path),
            Probe::Existing(name) => match sprite(name)? {
                Some(icon) => Ok(Some(icon)),
                None if reads_as_path(name) => file(name),
                None => Ok(None),
            },
        })
    }
}

fn reads_as_path(name: &str) -> bool {
    name.contains('/') || name.contains('.')
}

pub fn resolve_image(
    catalogue: &Catalogue,
    icon: &Icon,
    max_edge: u32,
) -> super::artwork::ArtResolution {
    super::artwork::resolve_equipment_icon(catalogue, icon, max_edge)
}

pub fn image(catalogue: &Catalogue, icon: &Icon, max_edge: u32) -> io::Result<String> {
    resolve_image(catalogue, icon, max_edge)
        .into_io_result()?
        .ok_or_else(|| crate::invalid("equipment icon unavailable"))
}

pub struct AuthoredIcons {
    pub token: String,
    pub icons: Vec<Icon>,
    pub refusals: Vec<String>,
}

fn icon_suffixes(capital: bool) -> &'static [&'static str] {
    if capital {
        &["_capital_medium", "_medium"]
    } else {
        &["_medium"]
    }
}

fn sprite_names(name: &str, suffix: &str, tag: Option<&str>) -> [Option<String>; 2] {
    [
        tag.map(|tag| format!("GFX_{tag}_{name}{suffix}")),
        Some(format!("GFX_{name}{suffix}")),
    ]
}

type Files = Box<dyn Fn(&str) -> Result<bool, String> + Send + Sync>;

enum LazyGeography {
    Ready(equipment_graphics::context::Content),
    Deferred {
        cell: std::sync::OnceLock<Result<equipment_graphics::context::Content, String>>,
        layers: Arc<content_reader_layers::ResolvedLayers>,
        default_map: Box<content_reader_key_names::terrain::DefaultMap>,
    },
}

impl LazyGeography {
    fn get(&self) -> Result<&equipment_graphics::context::Content, String> {
        match self {
            Self::Ready(content) => Ok(content),
            Self::Deferred { cell, layers, default_map } => cell
                .get_or_init(|| {
                    let t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
                    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
                    hasher.update_str("equipment_graphics_context/v1");
                    hasher.update_fixed(&layers.context_digest());
                    let key = hasher.finish();
                    let res = layers
                        .cached_serde_lazy("equipment-graphics", "context", 1, key, |layers| {
                            equipment_graphics::context::Content::load_fast(layers, default_map)
                        })
                        .map_err(|e| e.to_string());
                    if let Some(t0) = t0 {
                        eprintln!("[PROF equip-geo] {:.1}ms", t0.elapsed().as_secs_f64() * 1000.0);
                    }
                    res
                })
                .as_ref()
                .map_err(Clone::clone),
        }
    }
}

enum LazyEnablers {
    Ready(Enablers),
    Deferred {
        cell: std::sync::OnceLock<Result<Enablers, String>>,
        content: Arc<content_reader_layers::content::ResolvedContent>,
        language: String,
        tables: Option<engine_executable::executable_tables::Tables>,
    },
}

fn eval_static_enabler_item(
    item: &content_reader_parser::parser::Item,
    dlcs: &BTreeSet<String>,
) -> Option<bool> {
    use content_reader_parser::parser::Operator;
    if item.operator != Operator::Equals {
        return None;
    }
    let key = std::str::from_utf8(item.key.as_deref()?).ok()?;
    if key.eq_ignore_ascii_case("has_dlc") {
        let dlc = item.value.scalar_str()?;
        return Some(dlcs.contains(dlc));
    }
    if key.eq_ignore_ascii_case("always") {
        return content_reader_parser::parser::read_bool(item.value.scalar()?);
    }
    if key.eq_ignore_ascii_case("and") || key.eq_ignore_ascii_case("hidden_trigger") {
        return eval_static_enabler_all(item.value.items()?, dlcs);
    }
    if key.eq_ignore_ascii_case("or") {
        return eval_static_enabler_any(item.value.items()?, dlcs);
    }
    if key.eq_ignore_ascii_case("not") {
        return eval_static_enabler_any(item.value.items()?, dlcs).map(|v| !v);
    }
    None
}

fn eval_static_enabler_all(
    items: &[content_reader_parser::parser::Item],
    dlcs: &BTreeSet<String>,
) -> Option<bool> {
    let mut out = true;
    for item in items {
        let v = eval_static_enabler_item(item, dlcs)?;
        out &= v;
    }
    Some(out)
}

fn eval_static_enabler_any(
    items: &[content_reader_parser::parser::Item],
    dlcs: &BTreeSet<String>,
) -> Option<bool> {
    let mut out = false;
    for item in items {
        let v = eval_static_enabler_item(item, dlcs)?;
        out |= v;
    }
    Some(out)
}

fn encode_enablers(enablers: &Enablers) -> Option<Vec<u8>> {
    fn put_str(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }
    let mut out = Vec::with_capacity(16 * 1024);
    out.extend_from_slice(&(enablers.plain.len() as u32).to_le_bytes());
    for (key, list) in &enablers.plain {
        put_str(&mut out, key);
        out.extend_from_slice(&(list.len() as u32).to_le_bytes());
        for entry in list {
            put_str(&mut out, &entry.id);
            match &entry.parent {
                Ok(None) => out.push(0),
                Ok(Some(parent)) => {
                    out.push(1);
                    put_str(&mut out, parent);
                }
                Err(err) => {
                    out.push(2);
                    put_str(&mut out, err);
                }
            }
        }
    }
    out.extend_from_slice(&(enablers.uncertain.len() as u32).to_le_bytes());
    for (key, set) in &enablers.uncertain {
        put_str(&mut out, key);
        out.extend_from_slice(&(set.len() as u32).to_le_bytes());
        for item in set {
            put_str(&mut out, item);
        }
    }
    out.extend_from_slice(&(enablers.any.len() as u32).to_le_bytes());
    for (id, set) in &enablers.any {
        put_str(&mut out, id);
        out.extend_from_slice(&(set.len() as u32).to_le_bytes());
        for item in set {
            put_str(&mut out, item);
        }
    }
    out.extend_from_slice(&(enablers.refused.len() as u32).to_le_bytes());
    for item in &enablers.refused {
        put_str(&mut out, item);
    }
    out.extend_from_slice(&(enablers.unverified.len() as u32).to_le_bytes());
    for item in &enablers.unverified {
        put_str(&mut out, item);
    }
    Some(out)
}

fn decode_enablers(bytes: &[u8]) -> Option<Enablers> {
    let mut pos = 0usize;
    let get_u32 = |pos: &mut usize| -> Option<u32> {
        let slice = bytes.get(*pos..*pos + 4)?;
        *pos += 4;
        Some(u32::from_le_bytes(slice.try_into().ok()?))
    };
    let get_u8 = |pos: &mut usize| -> Option<u8> {
        let b = *bytes.get(*pos)?;
        *pos += 1;
        Some(b)
    };
    let get_str = |pos: &mut usize| -> Option<String> {
        let len = get_u32(pos)? as usize;
        let slice = bytes.get(*pos..*pos + len)?;
        *pos += len;
        std::str::from_utf8(slice).ok().map(str::to_owned)
    };
    let mut enablers = Enablers::default();
    let plain_len = get_u32(&mut pos)? as usize;
    for _ in 0..plain_len {
        let key = get_str(&mut pos)?;
        let list_len = get_u32(&mut pos)? as usize;
        let mut list = Vec::with_capacity(list_len);
        for _ in 0..list_len {
            let id = get_str(&mut pos)?;
            let parent = match get_u8(&mut pos)? {
                0 => Ok(None),
                1 => Ok(Some(get_str(&mut pos)?)),
                2 => Err(get_str(&mut pos)?),
                _ => return None,
            };
            list.push(content_reader_military::technology::Enabler { id, parent });
        }
        enablers.plain.insert(key, list);
    }
    let uncertain_len = get_u32(&mut pos)? as usize;
    for _ in 0..uncertain_len {
        let key = get_str(&mut pos)?;
        let set_len = get_u32(&mut pos)? as usize;
        let mut set = BTreeSet::new();
        for _ in 0..set_len {
            set.insert(get_str(&mut pos)?);
        }
        enablers.uncertain.insert(key, set);
    }
    let any_len = get_u32(&mut pos)? as usize;
    enablers.any.reserve(any_len);
    for _ in 0..any_len {
        let id = get_str(&mut pos)?;
        let set_len = get_u32(&mut pos)? as usize;
        let mut set = BTreeSet::new();
        for _ in 0..set_len {
            set.insert(get_str(&mut pos)?);
        }
        enablers.any.push((id, set));
    }
    let refused_len = get_u32(&mut pos)? as usize;
    enablers.refused.reserve(refused_len);
    for _ in 0..refused_len {
        enablers.refused.push(get_str(&mut pos)?);
    }
    let unverified_len = get_u32(&mut pos)? as usize;
    enablers.unverified.reserve(unverified_len);
    for _ in 0..unverified_len {
        enablers.unverified.push(get_str(&mut pos)?);
    }
    if pos != bytes.len() {
        return None;
    }
    Some(enablers)
}

fn load_enablers(
    content: &Arc<content_reader_layers::content::ResolvedContent>,
    language: &str,
) -> Result<Enablers, String> {
    let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
    let layers = &content.layers;
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("tech_enablers_bin/v1");
    hasher.update_fixed(&layers.recorded_cache_digest());
    hasher.update_str(language);
    let enablers_key = hasher.finish();
    let res = layers
        .cached_bytes_lazy(
            "military",
            "tech_enablers_bin",
            1,
            enablers_key,
            |layers| {
                let dlcs = layers.dlc_names().ok();
                let scripted_cell = std::cell::OnceCell::new();
                content_reader_military::technology::read_enablers(layers, |limit| {
                    if let Some(dlcs) = dlcs.as_ref()
                        && let Some(decided) = eval_static_enabler_all(limit, dlcs)
                    {
                        return Ok(decided);
                    }
                    let scripted = scripted_cell
                        .get_or_init(|| {
                            dashboard_text::scripted_text::ScriptedContent::read_triggers_only(
                                Arc::clone(content),
                                language.to_owned(),
                            )
                        })
                        .as_ref()
                        .map_err(Clone::clone)?;
                    scripted
                        .unrecorded_trigger_world()?
                        .evaluate(limit, crate::triggers::Scopes::empty())
                        .decided()
                })
            },
            |enablers: &Enablers| {
                let cloned = enablers.clone();
                Some(move || encode_enablers(&cloned))
            },
            decode_enablers,
        )
        .map_err(|error| format!("technology equipment enablers are unreadable: {error}"));
    if !layers.is_loading() {
        layers.release_caches();
    }
    if let Some(t0) = prof_t0 {
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        if ms >= 5.0 {
            eprintln!("[PROF equip-enablers] {:.1}ms", ms);
        }
    }
    res
}

impl LazyEnablers {
    fn get(&self) -> Result<&Enablers, String> {
        match self {
            Self::Ready(enablers) => Ok(enablers),
            Self::Deferred { cell, content, language, tables } => cell
                .get_or_init(|| engine_executable::executable_tables::scope(*tables, || load_enablers(content, language)))
                .as_ref()
                .map_err(Clone::clone),
        }
    }
}

pub struct IconContent {
    pub catalogue: Option<Arc<Catalogue>>,
    base_definitions: Option<Arc<dataset::definitions::Definitions>>,
    units: Arc<Database>,
    enablers: LazyEnablers,
    load_warnings: Vec<String>,
    pools: Arc<equipment_graphics::Content>,
    geography: LazyGeography,
    dlc: BTreeSet<String>,
    sprites: BTreeSet<String>,
    refused_sprites: BTreeMap<String, String>,
    files: Files,
    stamped: bool,
}

fn settled<T>(read: std::thread::Result<T>) -> T {
    read.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

pub fn inputs_stamped(layers: &content_reader_layers::ResolvedLayers) -> io::Result<bool> {
    if !layers.stamped("map/default.map")? {
        return Ok(false);
    }
    let default_map = content_reader_key_names::terrain::read_default_map(layers)?;
    for name in ["definitions", "provinces", "continent"] {
        let Ok(path) = default_map.file(name) else {
            return Ok(false);
        };
        if !layers.stamped(&path)? {
            return Ok(false);
        }
    }
    Ok(true)
}

impl IconContent {
    pub fn native(
        layers: Arc<content_reader_layers::ResolvedLayers>,
        units: Arc<Database>,
        scripted: &Result<dashboard_text::scripted_text::ScriptedContent, String>,
        registry: &content_reader_gui::gui::native::resources::Registry,
    ) -> io::Result<Self> {
        let default_map = content_reader_key_names::terrain::read_default_map(&layers)?;
        let provinces = content_reader_map::map::load_definitions(&layers)?;
        let defines = crate::catalogue::defines_for_layers(&layers)?;
        let mut warnings = Vec::new();
        let names = equipment_graphics::Names::read(&layers, &default_map, &mut warnings)?;
        let (enablers, pools, geography) = std::thread::scope(|scope| {
            use content_reader_layers::parallel::{join, spawn};
            let t_pools = spawn(scope, || equipment_graphics::Content::load_shared(&layers, &names));
            let t_geo = spawn(scope, || {
                equipment_graphics::context::Content::load(
                    &layers,
                    &default_map,
                    &provinces,
                    &defines,
                )
            });
            let enablers = content_reader_military::technology::read_enablers(&layers, |limit| {
                scripted
                    .as_ref()
                    .map_err(Clone::clone)?
                    .unrecorded_trigger_world()?
                    .evaluate(limit, crate::triggers::Scopes::empty())
                    .decided()
            });
            (enablers, join(t_pools), join(t_geo))
        });
        let enablers = enablers?;
        let pools = pools?;
        let geography = geography?;
        let dlc = layers.dlc_names()?;
        let sprites = registry
            .visible_sprites()
            .keys()
            .filter_map(|name| std::str::from_utf8(name).ok().map(str::to_owned))
            .collect();
        Ok(Self {
            catalogue: None,
            base_definitions: None,
            units,
            enablers: LazyEnablers::Ready(enablers),
            pools,
            geography: LazyGeography::Ready(geography),
            dlc,
            sprites,
            refused_sprites: BTreeMap::new(),
            files: Box::new(move |path| art_file_present(layers.presentation(), path)),
            stamped: false,
            load_warnings: warnings,
        })
    }

    pub fn native_for_definitions(
        content: Arc<content_reader_layers::content::ResolvedContent>,
        language: String,
        units: Arc<Database>,
        base_definitions: Arc<dataset::definitions::Definitions>,
    ) -> io::Result<Self> {
        let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
        let layers = Arc::new(content.layers.clone());
        let mut warnings = Vec::new();
        let tables = engine_executable::executable_tables::current();
        let (default_map_res, pools_res, enablers_res, dlc_res, (sprites_ms, enablers_ms, pools_ms)) = std::thread::scope(|scope| {
            use content_reader_layers::parallel::{join, spawn};
            let t_sprites = spawn(scope, || {
                let t = prof_t0.map(|_| std::time::Instant::now());
                let _ = base_definitions.sprite_declared("GFX_equipment_unknown");
                let dlc = layers.dlc_names();
                (dlc, t.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0))
            });
            let t_enablers = spawn(scope, || {
                let t = prof_t0.map(|_| std::time::Instant::now());
                let res = engine_executable::executable_tables::scope(tables, || load_enablers(&content, &language));
                (res, t.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0))
            });
            let tp = prof_t0.map(|_| std::time::Instant::now());
            let default_map = content_reader_key_names::terrain::read_default_map(&layers);
            let pools = match &default_map {
                Ok(dm) => equipment_graphics::Names::read(&layers, dm, &mut warnings)
                    .and_then(|names| equipment_graphics::Content::load_shared(&layers, &names)),
                Err(_) => Ok(Arc::new(equipment_graphics::Content::default())),
            };
            let p_ms = tp.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
            let (e_res, e_ms) = join(t_enablers);
            let (dlc_res, s_ms) = join(t_sprites);
            (default_map, pools, e_res, dlc_res, (s_ms, e_ms, p_ms))
        });
        let default_map = default_map_res?;
        let pools = pools_res?;
        if let Some(t0) = prof_t0 {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            if ms >= 4.0 {
                eprintln!("[PROF equip-icon] {:.1}ms (sprites={:.1} enablers={:.1} pools={:.1})", ms, sprites_ms, enablers_ms, pools_ms);
            }
        }
        let dlc = dlc_res?;
        let geography = LazyGeography::Deferred {
            cell: std::sync::OnceLock::new(),
            layers: Arc::clone(&layers),
            default_map: Box::new(default_map),
        };
        let enablers_cell = std::sync::OnceLock::new();
        let _ = enablers_cell.set(enablers_res);
        let enablers = LazyEnablers::Deferred {
            cell: enablers_cell,
            content,
            language,
            tables,
        };
        Ok(Self {
            catalogue: None,
            base_definitions: Some(base_definitions),
            units,
            enablers,
            pools,
            geography,
            dlc,
            sprites: BTreeSet::new(),
            refused_sprites: BTreeMap::new(),
            files: Box::new(move |path| art_file_present(layers.presentation(), path)),
            stamped: false,
            load_warnings: warnings,
        })
    }

    pub fn load(catalogue: Arc<Catalogue>) -> io::Result<Self> {
        Self::with_equipment(catalogue, None)
    }

    pub fn with_equipment(
        catalogue: Arc<Catalogue>,
        units: Option<Arc<Database>>,
    ) -> io::Result<Self> {
        let layers = &catalogue.content.layers;
        let default_map = content_reader_key_names::terrain::read_default_map(layers)?;
        let provinces = content_reader_map::map::load_definitions(layers)?;
        let defines = catalogue.read_defines()?;
        let mut warnings = Vec::new();
        let files = Arc::clone(&catalogue);
        let (names, pools, enablers, units, geography) = std::thread::scope(|threads| {
            use content_reader_layers::parallel::spawn;
            let enablers = spawn(threads, || {
                dashboard_text::catalogue::capture(|| {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let world = std::cell::OnceCell::new();
                        content_reader_military::technology::read_enablers(layers, |limit| {
                            world
                                .get_or_init(|| {
                                    catalogue
                                        .scripted_content()
                                        .and_then(|content| content.unrecorded_trigger_world())
                                })
                                .as_ref()
                                .map_err(Clone::clone)?
                                .evaluate(limit, crate::triggers::Scopes::empty())
                                .decided()
                        })
                    }))
                })
            });
            let units = spawn(threads, || match units {
                Some(units) => Ok(units),
                None => {
                    let names = layers.key_name_products()?;
                    match names.equipment_database() {
                        Some(database) if database.lost.is_none() => {
                            for path in content_reader_key_names::equipment::files(layers)? {
                                path.read(layers)?;
                            }
                            Ok(Arc::clone(database))
                        }
                        _ => Database::shared_complete(layers),
                    }
                }
            });
            let geography = spawn(threads, || {
                equipment_graphics::context::Content::load(
                    layers,
                    &default_map,
                    &provinces,
                    defines,
                )
            });
            let names = equipment_graphics::Names::read(layers, &default_map, &mut warnings);
            let pools = names.as_ref().ok().map(|names| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    equipment_graphics::Content::load(layers, names)
                }))
            });
            let (enablers, units, geography) = (enablers.join(), units.join(), geography.join());
            (names, pools, enablers, units, geography)
        });
        names?;
        let (enablers, noted) = settled(enablers);
        dashboard_text::catalogue::credit(&noted);
        let enablers = settled(enablers)?;
        let units = settled(units)?;
        let pools = settled(pools.expect("the pools are read once the names are"))?;
        let geography = settled(geography)?;
        Ok(Self {
            units,
            enablers: LazyEnablers::Ready(enablers),
            pools: Arc::new(pools),
            geography: LazyGeography::Ready(geography),
            dlc: layers.dlc_names()?,
            sprites: BTreeSet::new(),
            refused_sprites: BTreeMap::new(),
            files: Box::new(move |path| {
                files
                    .content
                    .layers
                    .has_file(path)
                    .map_err(|error| format!("{path}: {error}"))
            }),
            stamped: inputs_stamped(layers).unwrap_or(false),
            catalogue: Some(catalogue),
            base_definitions: None,
            load_warnings: warnings,
        })
    }

    fn file(&self, path: &str) -> Result<bool, String> {
        (self.files)(path)
    }

    pub fn stamped(&self) -> bool {
        self.stamped
    }

    pub fn from_parts(
        units: Database,
        enablers: Enablers,
        pools: equipment_graphics::Content,
        dlc: BTreeSet<String>,
        sprites: BTreeSet<String>,
        files: BTreeSet<String>,
    ) -> Self {
        Self {
            catalogue: None,
            base_definitions: None,
            units: Arc::new(units),
            enablers: LazyEnablers::Ready(enablers),
            load_warnings: Vec::new(),
            pools: Arc::new(pools),
            geography: LazyGeography::Ready(Default::default()),
            dlc,
            sprites,
            refused_sprites: BTreeMap::new(),
            files: Box::new(move |path| Ok(files.contains(path))),
            stamped: false,
        }
    }

    pub fn with_geography(mut self, geography: equipment_graphics::context::Content) -> Self {
        self.geography = LazyGeography::Ready(geography);
        self
    }

    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = self.load_warnings.clone();
        if let Ok(enablers) = self.enablers.get() {
            let refused = &enablers.refused;
            if !refused.is_empty() {
                warnings.push(format!(
                    "{} technologies enable equipment through a script, which is not supported; icons that would use them are unknown: {}",
                    refused.len(),
                    refused.join("; ")
                ));
            }
            if !enablers.unverified.is_empty() {
                warnings.push(format!(
                    "technology equipment enablers are withheld because native technology reading failed: {}",
                    enablers.unverified.join("; ")
                ));
            }
        }
        warnings
    }

    pub fn preparation_warnings(&self) -> Vec<content_reader_parser::Diagnostic> {
        let mut warnings: Vec<_> = self
            .load_warnings
            .iter()
            .cloned()
            .map(|message| (content_reader_parser::DiagnosticKind::Warning, message))
            .collect();
        if let Ok(enablers) = self.enablers.get() {
            warnings.extend(enablers.refused.iter().map(|definition| {
                (content_reader_parser::DiagnosticKind::Unsupported,
                    format!("technology {definition} enables equipment through a script, which is not supported; icons that would use it are unknown"))
            }));
            warnings.extend(enablers.unverified.iter().map(|reason| {
                (
                    content_reader_parser::DiagnosticKind::Unsettled,
                    format!(
                        "technology equipment enablers withheld because native technology reading failed: {reason}"
                    ),
                )
            }));
        }
        warnings.extend(self.pools.refusals().into_iter().map(|(subject, reason)| {
            (
                content_reader_parser::DiagnosticKind::Refused,
                format!("{subject}: {reason}"),
            )
        }));
        warnings
    }

    pub fn authored_icons(&self) -> io::Result<Vec<AuthoredIcons>> {
        self.units
            .equipment
            .iter()
            .map(|equipment| {
                let token = equipment
                    .name_str()
                    .map_err(|why| crate::invalid(why.to_string()))?
                    .to_owned();
                let mut current = Some(token.clone());
                let mut visited = BTreeSet::new();
                let mut icons = BTreeSet::new();
                let mut refusals = BTreeSet::new();
                while let Some(key) = current.take() {
                    if !visited.insert(key.clone()) {
                        break;
                    }
                    let model = match type_model(&self.units, &key) {
                        Ok(model) => model,
                        Err(reason) => {
                            refusals.insert(reason);
                            break;
                        }
                    };
                    let mut bases = vec![key.as_str()];
                    bases.extend(model.archetype);
                    for name in [Some(key.as_str()), model.archetype].into_iter().flatten() {
                        match self.enablers.get().and_then(|e| e.single(name)) {
                            Ok(Some(enabler)) => {
                                bases.push(&enabler.id);
                                match &enabler.parent {
                                    Ok(parent) => bases.extend(parent.as_deref()),
                                    Err(reason) => {
                                        refusals.insert(reason.clone());
                                    }
                                }
                            }
                            Ok(None) => {}
                            Err(reason) => {
                                refusals.insert(reason);
                            }
                        }
                    }
                    for base in bases {
                        for suffix in icon_suffixes(true) {
                            for candidate in sprite_names(base, suffix, None).into_iter().flatten()
                            {
                                match self.sprite(&candidate) {
                                    Ok(Some(icon)) => {
                                        icons.insert(icon);
                                    }
                                    Ok(None) => {}
                                    Err(reason) => {
                                        refusals.insert(reason);
                                    }
                                }
                            }
                        }
                    }
                    current = model.family.map(str::to_owned);
                }
                Ok(AuthoredIcons {
                    token,
                    icons: icons.into_iter().collect(),
                    refusals: refusals.into_iter().collect(),
                })
            })
            .collect()
    }

    fn sprite(&self, name: &str) -> Result<Option<Icon>, String> {
        if let Some(catalogue) = &self.catalogue {
            return catalogue
                .sprites
                .declared(name)
                .map(|found| found.then(|| Icon::Sprite(name.to_owned())));
        }
        if let Some(base) = &self.base_definitions {
            return base
                .sprite_declared(name)
                .map(|found| found.then(|| Icon::Sprite(name.to_owned())));
        }
        if let Some(reason) = self.refused_sprites.get(name) {
            return Err(format!("sprite {name} is refused: {reason}"));
        }
        Ok(self
            .sprites
            .contains(name)
            .then(|| Icon::Sprite(name.to_owned())))
    }

    fn existing(&self, name: &str) -> Result<Option<Icon>, String> {
        if let Some(icon) = self.sprite(name)? {
            return Ok(Some(icon));
        }
        if !reads_as_path(name) {
            return Ok(None);
        }
        Ok(self.file(name)?.then(|| Icon::Path(name.to_owned())))
    }

    pub(crate) fn answer(&self, probe: &Probe) -> Result<Option<Icon>, String> {
        match probe {
            Probe::Sprite(name) => self.sprite(name),
            Probe::File(path) => Ok(self.file(path)?.then(|| Icon::Path(path.clone()))),
            Probe::Existing(name) => self.existing(name),
        }
    }
}

fn art_file_present(layers: &content_reader_layers::ResolvedLayers, path: &str) -> Result<bool, String> {
    match layers.art_file_source(path.as_bytes()) {
        Ok(content_reader_layers::content::ArtFileSource::Mounted { .. }) => Ok(true),
        Ok(content_reader_layers::content::ArtFileSource::Unmounted { layer, reason }) => {
            let owner = &layers.layers[layer];
            let name = owner.display_name().unwrap_or(&owner.id);
            Err(format!(
                "{name} is not mounted ({reason}); {path} cannot be resolved without risking a substitute"
            ))
        }
        Ok(content_reader_layers::content::ArtFileSource::Missing) => Ok(false),
        Err(error) => Err(format!("{path}: {error}")),
    }
}

#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct IconHour {
    links: BTreeMap<u32, u32>,
    countries: BTreeMap<u32, ModelCountry>,
    slot_own_handles: BTreeMap<u32, u32>,
    handle_tags: BTreeMap<u32, String>,
    dynamic_tag_boundary: Result<i32, String>,
    original_refs: Result<BTreeMap<u32, (Recorded<Option<i32>>, Recorded<Option<Vec<u8>>>)>, String>,
    culture_2d: Result<BTreeMap<u32, String>, String>,
    prepared: Result<Prepared, String>,
}

fn undated(frame: &DecodedFrame, why: impl ToString) -> String {
    why.to_string()
        .replace(&format!("hour {} ", frame.hour), "")
}

impl IconHour {
    pub fn heap(&self) -> usize {
        let text = |text: &String| std::mem::size_of::<String>() + text.len();
        let optional = |text: &Option<String>| text.as_ref().map_or(0, String::len);
        self.links.len() * 2 * std::mem::size_of::<u32>()
            + self
                .countries
                .values()
                .map(|country| {
                    std::mem::size_of::<(u32, ModelCountry)>()
                        + country.tag.len()
                        + country.cosmetic.len()
                        + optional(&country.graphical_culture)
                        + optional(&country.original_tag)
                        + optional(&country.original_graphical_culture)
                        + country
                            .ruling_ideology
                            .as_ref()
                            .and_then(Option::as_ref)
                            .map_or(0, String::len)
                })
                .sum::<usize>()
            + self.slot_own_handles.len() * 2 * std::mem::size_of::<u32>()
            + self.handle_tags.values().map(text).sum::<usize>()
            + match &self.dynamic_tag_boundary {
                Ok(_) => 0,
                Err(why) => why.len(),
            }
            + match &self.original_refs {
                Ok(refs) => refs
                    .values()
                    .map(|(_, bytes)| match bytes {
                        Recorded::Value(Some(bytes)) => bytes.len(),
                        _ => 0,
                    })
                    .sum(),
                Err(why) => why.len(),
            }
            + match &self.culture_2d {
                Ok(cultures) => cultures.values().map(text).sum(),
                Err(why) => why.len(),
            }
            + match &self.prepared {
                Ok(prepared) => prepared.heap(),
                Err(why) => why.len(),
            }
    }

    pub fn read(frame: &DecodedFrame, content: &IconContent) -> io::Result<Self> {
        let failed = |error: io::Error| io::Error::new(error.kind(), undated(frame, &error));
        let links: BTreeMap<u32, u32> = frame
            .complete::<tables::CountryLinks>()
            .map_err(failed)?
            .iter()
            .map(|row: &CountryLinkRow| (row.id, row.canonical_slot))
            .collect();
        let countries = equipment_graphics::countries::read(frame).map_err(failed)?;
        let country_rows = frame.complete::<tables::Countries>().map_err(failed)?;
        let mut slot_own_handles: BTreeMap<u32, u32> = BTreeMap::new();
        let mut handle_tags: BTreeMap<u32, String> = BTreeMap::new();
        for row in country_rows {
            slot_own_handles.insert(row.canonical_slot, row.id);
            if let Ok(text) = std::str::from_utf8(&row.tag) {
                handle_tags.insert(row.id, text.to_owned());
            }
        }
        let appearance = frame.complete::<tables::CountryAppearance>();
        if let Ok(rows) = &appearance {
            for row in *rows {
                if let (Recorded::Value(Some(orig)), Recorded::Value(Some(bytes))) =
                    (row.original_tag_reference, &row.original_tag)
                    && orig > 0
                    && let Ok(text) = std::str::from_utf8(bytes)
                {
                    handle_tags
                        .entry(orig as u32)
                        .or_insert_with(|| text.to_owned());
                }
            }
        }
        let reserved = frame.complete::<tables::ReservedCountryNaming>();
        let dynamic_tag_boundary = match &reserved {
            Ok(rows) => {
                for row in *rows {
                    if let (Recorded::Value(Some(orig)), Recorded::Value(Some(bytes))) =
                        (row.original_tag_reference, &row.original_tag)
                        && orig > 0
                        && let Ok(text) = std::str::from_utf8(bytes)
                    {
                        handle_tags
                            .entry(orig as u32)
                            .or_insert_with(|| text.to_owned());
                    }
                }
                match rows.first().map(|row| row.dynamic_tag_boundary) {
                    Some(Recorded::Value(Some(boundary))) => Ok(boundary),
                    Some(Recorded::Value(None)) => Err(
                        "the country database's dynamic-tag boundary capture refused".to_owned(),
                    ),
                    Some(Recorded::NotRecorded) => Err(
                        "the country database's dynamic-tag boundary is not recorded".to_owned(),
                    ),
                    None => Err(
                        "reserved country naming has no row, so the dynamic-tag boundary is unknown"
                            .to_owned(),
                    ),
                }
            }
            Err(error) => Err(format!(
                "reserved country naming is unavailable, so the dynamic-tag boundary is unknown: {}",
                undated(frame, error)
            )),
        };
        let original_refs = appearance
            .as_ref()
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| {
                        Some((
                            *links.get(&row.country)?,
                            (row.original_tag_reference, row.original_tag.clone()),
                        ))
                    })
                    .collect()
            })
            .map_err(|error| {
                format!(
                    "the country appearance table is unavailable, so the original tag is unknown: {}",
                    undated(frame, error)
                )
            });
        let culture_2d = appearance
            .as_ref()
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| {
                        Some((
                            *links.get(&row.country)?,
                            String::from_utf8_lossy(&row.graphical_culture_2d).into_owned(),
                        ))
                    })
                    .collect()
            })
            .map_err(|error| {
                format!(
                    "the country appearance table is unavailable: {}",
                    undated(frame, error)
                )
            });
        Ok(Self {
            prepared: content
                .geography
                .get()
                .and_then(|geo| Prepared::read(frame, geo))
                .map_err(|why| undated(frame, why)),
            links,
            countries,
            slot_own_handles,
            handle_tags,
            dynamic_tag_boundary,
            original_refs,
            culture_2d,
        })
    }
}

impl IconFacts for IconHour {
    fn link(&self, raw: u32) -> Option<u32> {
        self.links.get(&raw).copied()
    }

    fn ruling_and_culture(&self, slot: u32) -> Option<(Option<Option<&str>>, Option<&str>)> {
        self.countries.get(&slot).map(|model| {
            (
                model.ruling_ideology.as_ref().map(Option::as_deref),
                model.graphical_culture.as_deref(),
            )
        })
    }

    fn own_handle(&self, slot: u32) -> Option<u32> {
        self.slot_own_handles.get(&slot).copied()
    }

    fn witnessed(&self, raw: u32) -> Option<&str> {
        self.handle_tags.get(&raw).map(String::as_str)
    }

    fn dynamic_tag_boundary(&self) -> Result<i32, String> {
        self.dynamic_tag_boundary.clone()
    }

    fn original(&self, slot: u32) -> Result<Option<Original<'_>>, String> {
        let refs = self.original_refs.as_ref().map_err(Clone::clone)?;
        Ok(refs.get(&slot).map(|(reference, tag)| Original {
            reference: *reference,
            tag: match tag {
                Recorded::Value(Some(bytes)) => Some(bytes.as_slice()),
                _ => None,
            },
        }))
    }

    fn culture_2d(&self, slot: u32) -> Result<Option<&str>, String> {
        let cultures = self.culture_2d.as_ref().map_err(Clone::clone)?;
        Ok(cultures.get(&slot).map(String::as_str))
    }

    fn place(&self, raw: u32) -> Result<Option<IconPlace>, String> {
        let prepared = self.prepared.as_ref().map_err(Clone::clone)?;
        let Some(place) = prepared.context(raw)? else {
            return Ok(None);
        };
        let continent_fact = prepared
            .capital_continent_token(raw)
            .map(ContinentFact::Token)
            .or_else(|| prepared.capital_state(raw).map(ContinentFact::State))
            .or_else(|| prepared.slot(raw).map(ContinentFact::Slot));
        Ok(Some(IconPlace {
            tag: self
                .witnessed(raw)
                .ok_or_else(|| format!("country reference {raw} has no witnessed tag spelling"))?
                .to_owned(),
            faction_tags: place.faction_tags.clone(),
            capital_continent: match &place.capital_continent {
                Ok(continent) => Continent::Known(continent.clone()),
                Err(why) => Continent::Unknown(why.clone()),
            },
            continent_fact,
        }))
    }
}

impl IconHour {
    pub fn query(&self, variant: &VariantDefinitionRow, spelling: &str) -> VariantIconQuery {
        let facts = Variant {
            id: variant.id,
            creator: variant.creator_link,
            origin: variant.origin_link,
            active: variant.icon_active,
            kind: variant.icon_kind,
            icon: &variant.icon,
            flags: variant.classifier_flags,
        };
        dataset::variant_icons::query(self, &facts, spelling)
    }
}

enum PoolMode<'a> {
    Discover {
        unknowns: &'a mut Vec<(ContinentFact, String, BTreeSet<String>)>,
        probes: &'a mut Vec<Probe>,
    },
    Assume {
        continents: &'a BTreeMap<ContinentFact, Option<String>>,
        probes: &'a mut Vec<Probe>,
    },
}

impl PoolMode<'_> {
    fn push(&mut self, probe: Probe) {
        match self {
            PoolMode::Discover { probes, .. } | PoolMode::Assume { probes, .. } => {
                probes.push(probe);
            }
        }
    }
}

pub fn variant_icon(
    content: &IconContent,
    hour: &IconHour,
    variant: &VariantDefinitionRow,
    spelling: &str,
) -> Result<Option<Icon>, String> {
    query_icon(content, &hour.query(variant, spelling))
}

pub fn query_icon(content: &IconContent, query: &VariantIconQuery) -> Result<Option<Icon>, String> {
    match query_icon_fast(content, query) {
        FastOutcome::Decided(res) => res,
        FastOutcome::Ambiguous => query_choice(content, query).walk(|probe| content.answer(probe)),
    }
}

enum FastOutcome {
    Decided(Result<Option<Icon>, String>),
    Ambiguous,
}

fn check_pool_fast(
    content: &IconContent,
    key: &str,
    place: Option<&Place>,
    ideology: Option<&str>,
    culture: Option<&str>,
) -> FastOutcome {
    let model = match type_model(&content.units, key) {
        Ok(m) => m,
        Err(err) => return FastOutcome::Decided(Err(err)),
    };
    let family = match model
        .family
        .map(|name| type_model(&content.units, name).map(|family| (name, family.archetype)))
        .transpose()
    {
        Ok(f) => f,
        Err(err) => return FastOutcome::Decided(Err(err)),
    };
    let place = match place {
        Some(Ok(place)) => place.as_ref(),
        Some(Err(err)) => return FastOutcome::Decided(Err(err.clone())),
        None => None,
    };
    let continent = match place.map(|place| &place.capital_continent) {
        None => Ok(None),
        Some(Continent::Known(continent)) => Ok(continent.clone()),
        Some(Continent::OfState(state)) => content.geography.get().and_then(|geo| geo.state_continent(*state)),
        Some(Continent::Unknown(why)) => Err(why.clone()),
    };
    if continent.is_ok() {
        let capital_continent = continent.as_ref().map(Option::as_deref).map_err(String::as_str);
        let context = Context {
            equipment: key,
            archetype: model.archetype,
            family,
            subunit: None,
            ideology,
            culture,
            country: place.map(|place| place.tag.as_str()),
            faction_tags: place.map_or(&[], |place| place.faction_tags.as_slice()),
            capital_continent,
        };
        let has_dlc = |name: &str| Some(content.dlc.contains(name));
        return FastOutcome::Decided(
            content
                .pools
                .find_icon_known_continent(&context, has_dlc, |candidate| content.existing(candidate)),
        );
    }
    let mut unknowns = Vec::new();
    let mut probes = Vec::new();
    let mut mode = PoolMode::Discover {
        unknowns: &mut unknowns,
        probes: &mut probes,
    };
    if let Err(err) = pool(content, key, place.map(|p| Ok(Some(p.clone()))).as_ref(), ideology, culture, &mut mode) {
        return FastOutcome::Decided(Err(err));
    }
    if !unknowns.is_empty() {
        return FastOutcome::Ambiguous;
    }
    for probe in &probes {
        match content.answer(probe) {
            Ok(Some(icon)) => return FastOutcome::Decided(Ok(Some(icon))),
            Ok(None) => {}
            Err(err) => return FastOutcome::Decided(Err(err)),
        }
    }
    FastOutcome::Decided(Ok(None))
}

fn format_gfx_2(buf: &mut String, a: &str, suffix: &str) {
    buf.clear();
    buf.push_str("GFX_");
    buf.push_str(a);
    buf.push_str(suffix);
}

fn format_gfx_3(buf: &mut String, a: &str, b: &str, suffix: &str) {
    buf.clear();
    buf.push_str("GFX_");
    buf.push_str(a);
    buf.push('_');
    buf.push_str(b);
    buf.push_str(suffix);
}

fn fallback_fast(
    content: &IconContent,
    key: &str,
    names: &Names<'_>,
    capital: bool,
    place: Option<&Place>,
    visited: &mut Vec<String>,
    buf: &mut String,
) -> FastOutcome {
    let model = match type_model(&content.units, key) {
        Ok(m) => m,
        Err(err) => return FastOutcome::Decided(Err(err)),
    };
    if visited.iter().any(|v| v == key) {
        return FastOutcome::Decided(Ok(None));
    }
    visited.push(key.to_owned());
    let suffixes = icon_suffixes(capital);
    for suffix in suffixes {
        for name in [Some(key), model.archetype].into_iter().flatten() {
            match &names.tag {
                Ok(Some(tag)) => {
                    format_gfx_3(buf, tag, name, suffix);
                    match content.sprite(buf) {
                        Ok(Some(icon)) => return FastOutcome::Decided(Ok(Some(icon))),
                        Ok(None) => {}
                        Err(err) => return FastOutcome::Decided(Err(err)),
                    }
                }
                Ok(None) => {}
                Err(err) => return FastOutcome::Decided(Err(err.clone())),
            }
            format_gfx_2(buf, name, suffix);
            match content.sprite(buf) {
                Ok(Some(icon)) => return FastOutcome::Decided(Ok(Some(icon))),
                Ok(None) => {}
                Err(err) => return FastOutcome::Decided(Err(err)),
            }
        }
    }
    for name in [Some(key), model.archetype].into_iter().flatten() {
        let enabler = match content.enablers.get().and_then(|e| e.single(name)) {
            Ok(Some(e)) => e,
            Ok(None) => continue,
            Err(err) => return FastOutcome::Decided(Err(err)),
        };
        for suffix in suffixes {
            for technology in [
                Ok(Some(enabler.id.as_str())),
                enabler.parent.as_ref().map(Option::as_deref),
            ] {
                let technology = match technology {
                    Ok(Some(t)) => t,
                    Ok(None) => continue,
                    Err(err) => return FastOutcome::Decided(Err(err.clone())),
                };
                match &names.technology_tag {
                    Ok(Some(tag)) => {
                        format_gfx_3(buf, tag, technology, suffix);
                        match content.sprite(buf) {
                            Ok(Some(icon)) => return FastOutcome::Decided(Ok(Some(icon))),
                            Ok(None) => {}
                            Err(err) => return FastOutcome::Decided(Err(err)),
                        }
                    }
                    Ok(None) => {}
                    Err(err) => return FastOutcome::Decided(Err(err.clone())),
                }
                match &names.culture_2d {
                    Ok(Some(culture)) => {
                        format_gfx_3(buf, culture, technology, suffix);
                        match content.sprite(buf) {
                            Ok(Some(icon)) => return FastOutcome::Decided(Ok(Some(icon))),
                            Ok(None) => {}
                            Err(err) => return FastOutcome::Decided(Err(err)),
                        }
                    }
                    Ok(None) => {}
                    Err(err) => return FastOutcome::Decided(Err(err.clone())),
                }
                format_gfx_2(buf, technology, suffix);
                match content.sprite(buf) {
                    Ok(Some(icon)) => return FastOutcome::Decided(Ok(Some(icon))),
                    Ok(None) => {}
                    Err(err) => return FastOutcome::Decided(Err(err)),
                }
            }
        }
    }
    if let Some(family) = model.family {
        match fallback_fast(content, family, names, capital, place, visited, buf) {
            FastOutcome::Decided(Ok(None)) => {}
            other => return other,
        }
    }
    check_pool_fast(content, key, place, None, None)
}

fn query_icon_fast(content: &IconContent, query: &VariantIconQuery) -> FastOutcome {
    let unit = match content.units.named(&query.equipment) {
        Some(u) => u,
        None => return FastOutcome::Decided(Err(missing_type(&content.units, &query.equipment))),
    };
    let key = match unit.name_str() {
        Ok(k) => k,
        Err(err) => return FastOutcome::Decided(Err(err.to_string())),
    };
    match &query.entry {
        RecordedIcon::Pool => {
            let designer = match query.designer.as_ref() {
                Ok(d) => d,
                Err(err) => return FastOutcome::Decided(Err(err.clone())),
            };
            let res = match designer {
                None => check_pool_fast(content, key, None, None, None),
                Some(designer) => check_pool_fast(
                    content,
                    key,
                    Some(&designer.place),
                    designer.ideology.as_deref(),
                    Some(&designer.culture),
                ),
            };
            match res {
                FastOutcome::Decided(Ok(None)) => {}
                other => return other,
            }
        }
        RecordedIcon::Sprite(name) => match content.sprite(name) {
            Ok(Some(icon)) => return FastOutcome::Decided(Ok(Some(icon))),
            Ok(None) => {}
            Err(err) => return FastOutcome::Decided(Err(err)),
        },
        RecordedIcon::Path(path) => match content.file(path) {
            Ok(true) => return FastOutcome::Decided(Ok(Some(Icon::Path(path.clone())))),
            Ok(false) => {}
            Err(err) => return FastOutcome::Decided(Err(err)),
        },
        RecordedIcon::Inactive => {}
        RecordedIcon::Refused(why) => return FastOutcome::Decided(Err(why.clone())),
    }
    let owner = match query.owner.as_ref() {
        Ok(o) => o.as_ref(),
        Err(err) => return FastOutcome::Decided(Err(err.clone())),
    };
    let names = match owner {
        Some(owner) => Names {
            tag: owner.tag.as_deref().map(Some).map_err(Clone::clone),
            technology_tag: owner.technology_tag.as_deref().map(Some).map_err(Clone::clone),
            culture_2d: owner.culture_2d.as_ref().map(Option::as_deref).map_err(Clone::clone),
        },
        None => Names { tag: Ok(None), technology_tag: Ok(None), culture_2d: Ok(None) },
    };
    let mut visited = Vec::with_capacity(4);
    let mut buf = String::with_capacity(96);
    fallback_fast(
        content,
        key,
        &names,
        query.capital,
        owner.map(|owner| &owner.place),
        &mut visited,
        &mut buf,
    )
}

pub fn icon_choice(
    content: &IconContent,
    hour: &IconHour,
    variant: &VariantDefinitionRow,
    spelling: &str,
) -> IconChoice {
    query_choice(content, &hour.query(variant, spelling))
}

pub fn query_choice(content: &IconContent, query: &VariantIconQuery) -> IconChoice {
    let mut unknowns = Vec::new();
    let mut probes = Vec::new();
    let otherwise = rule(
        content,
        query,
        &mut PoolMode::Discover {
            unknowns: &mut unknowns,
            probes: &mut probes,
        },
    );
    if unknowns.is_empty() {
        return IconChoice {
            branches: vec![ChoiceBranch {
                assignment: Vec::new(),
                probes,
                otherwise,
            }],
            reasons: Vec::new(),
        };
    }
    let mut assignments: Vec<Vec<Option<String>>> = vec![Vec::new()];
    for (_, _, relevant) in &unknowns {
        let mut next = Vec::with_capacity(assignments.len() * (1 + relevant.len()));
        for base in &assignments {
            let mut none_vec = base.clone();
            none_vec.push(None);
            next.push(none_vec);
            for continent in relevant {
                let mut some_vec = base.clone();
                some_vec.push(Some(continent.clone()));
                next.push(some_vec);
            }
        }
        assignments = next;
    }
    let reasons: Vec<String> = unknowns.iter().map(|(_, why, _)| why.clone()).collect();
    let mut branches = Vec::with_capacity(assignments.len());
    for assignment in assignments {
        let continents: BTreeMap<ContinentFact, Option<String>> = unknowns
            .iter()
            .zip(&assignment)
            .map(|((fact, _, _), continent)| (*fact, continent.clone()))
            .collect();
        let mut branch_probes = Vec::new();
        let branch_otherwise = rule(
            content,
            query,
            &mut PoolMode::Assume {
                continents: &continents,
                probes: &mut branch_probes,
            },
        );
        branches.push(ChoiceBranch {
            assignment,
            probes: branch_probes,
            otherwise: branch_otherwise,
        });
    }
    if let Some(first) = branches.first()
        && branches
            .iter()
            .all(|branch| branch.probes == first.probes && branch.otherwise == first.otherwise)
    {
        return IconChoice {
            branches: vec![ChoiceBranch {
                assignment: Vec::new(),
                probes: first.probes.clone(),
                otherwise: first.otherwise.clone(),
            }],
            reasons: Vec::new(),
        };
    }
    IconChoice { branches, reasons }
}

type Place = Result<Option<IconPlace>, String>;

fn rule(content: &IconContent, query: &VariantIconQuery, mode: &mut PoolMode<'_>) -> Result<(), String> {
    let key = content
        .units
        .named(&query.equipment)
        .ok_or_else(|| missing_type(&content.units, &query.equipment))?
        .name_str()
        .map_err(|error| error.to_string())?;
    match &query.entry {
        RecordedIcon::Pool => match query.designer.as_ref().map_err(Clone::clone)? {
            None => pool(content, key, None, None, None, mode)?,
            Some(designer) => pool(
                content,
                key,
                Some(&designer.place),
                designer.ideology.as_deref(),
                Some(&designer.culture),
                mode,
            )?,
        },
        RecordedIcon::Sprite(name) => mode.push(Probe::Sprite(name.clone())),
        RecordedIcon::Path(path) => mode.push(Probe::File(path.clone())),
        RecordedIcon::Inactive => {}
        RecordedIcon::Refused(why) => return Err(why.clone()),
    }
    let owner = query.owner.as_ref().map_err(Clone::clone)?.as_ref();
    let names = match owner {
        Some(owner) => Names {
            tag: owner.tag.as_deref().map(Some).map_err(Clone::clone),
            technology_tag: owner.technology_tag.as_deref().map(Some).map_err(Clone::clone),
            culture_2d: owner.culture_2d.as_ref().map(Option::as_deref).map_err(Clone::clone),
        },
        None => Names { tag: Ok(None), technology_tag: Ok(None), culture_2d: Ok(None) },
    };
    fallback(
        content,
        key,
        names,
        query.capital,
        owner.map(|owner| &owner.place),
        &mut BTreeSet::new(),
        mode,
    )
}

#[derive(Clone)]
struct Names<'a> {
    tag: Result<Option<&'a str>, String>,
    technology_tag: Result<Option<&'a str>, String>,
    culture_2d: Result<Option<&'a str>, String>,
}

fn fallback(
    content: &IconContent,
    key: &str,
    names: Names,
    capital: bool,
    place: Option<&Place>,
    visited: &mut BTreeSet<String>,
    mode: &mut PoolMode<'_>,
) -> Result<(), String> {
    let model = type_model(&content.units, key)?;
    if !visited.insert(key.to_owned()) {
        return Ok(());
    }
    let suffixes = icon_suffixes(capital);
    for suffix in suffixes {
        for name in [Some(key), model.archetype].into_iter().flatten() {
            if let Some(tag) = names.tag.clone()? {
                mode.push(Probe::Sprite(format!("GFX_{tag}_{name}{suffix}")));
            }
            mode.push(Probe::Sprite(format!("GFX_{name}{suffix}")));
        }
    }
    for name in [Some(key), model.archetype].into_iter().flatten() {
        let Some(enabler) = content.enablers.get().and_then(|e| e.single(name))? else {
            continue;
        };
        for suffix in suffixes {
            for technology in [
                Ok(Some(enabler.id.as_str())),
                enabler.parent.as_ref().map(Option::as_deref),
            ] {
                let Some(technology) = technology.map_err(Clone::clone)? else {
                    continue;
                };
                if let Some(tag) = names.technology_tag.clone()? {
                    mode.push(Probe::Sprite(format!("GFX_{tag}_{technology}{suffix}")));
                }
                if let Some(culture) = names.culture_2d.clone()? {
                    mode.push(Probe::Sprite(format!("GFX_{culture}_{technology}{suffix}")));
                }
                mode.push(Probe::Sprite(format!("GFX_{technology}{suffix}")));
            }
        }
    }
    if let Some(family) = model.family {
        fallback(content, family, names.clone(), capital, place, visited, mode)?;
    }
    pool(content, key, place, None, None, mode)
}

fn pool(
    content: &IconContent,
    key: &str,
    place: Option<&Place>,
    ideology: Option<&str>,
    culture: Option<&str>,
    mode: &mut PoolMode<'_>,
) -> Result<(), String> {
    let model = type_model(&content.units, key)?;
    let family = model
        .family
        .map(|name| type_model(&content.units, name).map(|family| (name, family.archetype)))
        .transpose()?;
    let place = match place {
        Some(place) => place.as_ref().map_err(Clone::clone)?.as_ref(),
        None => None,
    };
    let continent = match place.map(|place| &place.capital_continent) {
        None => Ok(None),
        Some(Continent::Known(continent)) => Ok(continent.clone()),
        Some(Continent::OfState(state)) => content.geography.get().and_then(|geo| geo.state_continent(*state)),
        Some(Continent::Unknown(why)) => Err(why.clone()),
    };
    let continent_fact = place.and_then(|place| place.continent_fact);
    let capital_continent = continent.as_ref().map(Option::as_deref).map_err(String::as_str);
    let context = Context {
        equipment: key,
        archetype: model.archetype,
        family,
        subunit: None,
        ideology,
        culture,
        country: place.map(|place| place.tag.as_str()),
        faction_tags: place.map_or(&[], |place| place.faction_tags.as_slice()),
        capital_continent,
    };
    let has_dlc = |name: &str| Some(content.dlc.contains(name));
    match (continent_fact, capital_continent, mode) {
        (Some(fact), Err(why), PoolMode::Discover { unknowns, probes }) => {
            let relevant = content.pools.relevant_icon_continents(&context, has_dlc);
            if relevant.is_empty() {
                let branch = content
                    .pools
                    .lookup_icon_branch(&context, None, has_dlc)?;
                for candidate in branch.items {
                    probes.push(Probe::Existing(candidate));
                }
            } else if let Some((_, _, set)) = unknowns.iter_mut().find(|(id, _, _)| *id == fact) {
                set.extend(relevant);
            } else {
                unknowns.push((fact, why.to_owned(), relevant.into_iter().collect()));
            }
        }
        (Some(fact), Err(why), PoolMode::Assume { continents, probes }) => {
            let assumed = continents.get(&fact).and_then(|c| c.as_deref());
            let branch = content
                .pools
                .lookup_icon_branch(&context, assumed, has_dlc)?;
            for candidate in branch.items {
                probes.push(Probe::Existing(candidate));
            }
            if branch.truncated {
                return Err(why.to_owned());
            }
        }
        (_, _, mode) => {
            let plan = content.pools.lookup_icon_plan(&context, has_dlc)?;
            if let Some(branch) = plan.branches.into_iter().next() {
                for candidate in branch.items {
                    mode.push(Probe::Existing(candidate));
                }
            }
        }
    }
    Ok(())
}


impl From<Icon> for dataset::definitions::Picture {
    fn from(icon: Icon) -> Self {
        match icon {
            Icon::Sprite(name) => Self::Sprite(name),
            Icon::Path(path) => Self::Path(path),
        }
    }
}

const MAX_CHOSEN_PICTURES: usize = 16_384;

struct RecordedIcons {
    stack: Arc<recording_facts::RecordedStack>,
    base: Arc<dataset::definitions::Definitions>,
    warm_started: std::sync::atomic::AtomicBool,
    units: std::sync::OnceLock<Result<Arc<Database>, String>>,
    full: std::sync::OnceLock<Result<IconContent, String>>,
}

impl RecordedIcons {
    fn units(&self) -> Result<&Arc<Database>, String> {
        self.units
            .get_or_init(|| {
                engine_executable::executable_tables::scope(self.stack.tables, || {
                    recording_facts::definitions::registries()?;
                    let layers = &self.stack.content.layers;
                    let _loading = layers.loading();
                    let units = Database::shared_complete(layers)
                        .map_err(|error| format!("The recording's equipment definitions are unreadable: {error}"));
                    drop(_loading);
                    if !layers.is_loading() {
                        layers.release_caches();
                    }
                    units
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn sprite(&self, name: &str) -> Result<Option<Icon>, String> {
        self.base
            .sprite_declared(name)
            .map(|found| found.then(|| Icon::Sprite(name.to_owned())))
    }

    fn full(&self) -> Result<&IconContent, String> {
        let mut loading_guard = None;
        let res = self.full
            .get_or_init(|| {
                engine_executable::executable_tables::scope(self.stack.tables, || {
                    let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
                    recording_facts::definitions::registries()?;
                    let layers = &self.stack.content.layers;
                    loading_guard = Some(layers.loading());
                    let (units_res, built_res) = std::thread::scope(|scope| {
                        use content_reader_layers::parallel::{join, spawn};
                        let t_units = spawn(scope, || self.units().map(Arc::clone));
                        let built = IconContent::native_for_definitions(
                            Arc::clone(&self.stack.content),
                            self.stack.language.clone(),
                            Arc::new(Database::default()),
                            Arc::clone(&self.base),
                        )
                        .map_err(|error| format!("The recording's equipment graphics are unreadable: {error}"));
                        (join(t_units), built)
                    });
                    let built = match (units_res, built_res) {
                        (Ok(units), Ok(mut icon_content)) => {
                            icon_content.units = units;
                            Ok(icon_content)
                        }
                        (Err(e), _) | (_, Err(e)) => Err(e),
                    };
                    if let Some(t0) = prof_t0 {
                        let ms = t0.elapsed().as_secs_f64() * 1000.0;
                        if ms >= 5.0 {
                            eprintln!("[PROF def] {:.1}ms type=equipment_icon::recorded_content", ms);
                        }
                    }
                    built
                })
            })
            .as_ref()
            .map_err(Clone::clone);
        if let Some(guard) = loading_guard {
            drop(guard);
            if !self.stack.content.layers.is_loading() {
                self.stack.content.layers.release_caches();
            }
        }
        res
    }

    fn choose(&self, query: &VariantIconQuery) -> Result<Option<dataset::definitions::Picture>, String> {
        use dataset::definitions::Picture;
        if matches!(query.entry, RecordedIcon::Pool | RecordedIcon::Refused(_)) {
            let content = self.full()?;
            return engine_executable::executable_tables::scope(self.stack.tables, || {
                query_icon(content, query).map(|icon| icon.map(Picture::from))
            });
        }
        if !self.warm_started.load(std::sync::atomic::Ordering::Acquire)
            && self.warm_started.compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            ).is_ok()
        {
            let _ = self.full();
        }
        let units = self.units()?;
        let key = units
            .named(&query.equipment)
            .ok_or_else(|| missing_type(units, &query.equipment))?
            .name_str()
            .map_err(|error| error.to_string())?;
        let layers = &self.stack.content.layers;
        match &query.entry {
            RecordedIcon::Sprite(name) => {
                if let Some(icon) = self.sprite(name)? {
                    return Ok(Some(Picture::from(icon)));
                }
            }
            RecordedIcon::Path(path) => {
                if art_file_present(layers.presentation(), path)? {
                    return Ok(Some(Picture::Path(path.clone())));
                }
            }
            RecordedIcon::Inactive => {}
            RecordedIcon::Pool | RecordedIcon::Refused(_) => unreachable!(),
        }
        if let Ok(owner) = &query.owner {
            let tag = match owner {
                Some(owner) => owner.tag.as_deref().map(Some),
                None => Ok(None),
            };
            if let Ok(tag) = tag {
                let model = type_model(units, key)?;
                let mut buf = String::with_capacity(96);
                for suffix in icon_suffixes(query.capital) {
                    for name in [Some(key), model.archetype].into_iter().flatten() {
                        if let Some(tag) = tag {
                            format_gfx_3(&mut buf, tag, name, suffix);
                            if let Some(icon) = self.sprite(&buf)? {
                                return Ok(Some(Picture::from(icon)));
                            }
                        }
                        format_gfx_2(&mut buf, name, suffix);
                        if let Some(icon) = self.sprite(&buf)? {
                            return Ok(Some(Picture::from(icon)));
                        }
                    }
                }
            }
        }
        let content = self.full()?;
        engine_executable::executable_tables::scope(self.stack.tables, || {
            query_icon(content, query).map(|icon| icon.map(Picture::from))
        })
    }
}

pub fn recorded_pictures(facts: dataset::Facts) -> dataset::Facts {
    use dataset::definitions::{Picture, VariantIconQuery};
    if !facts.definitions.has_source() {
        return facts;
    }
    type HeldIcons = Option<Arc<RecordedIcons>>;
    const CHOSEN_SHARDS: usize = 64;
    const SHARD_LIMIT: usize = MAX_CHOSEN_PICTURES / CHOSEN_SHARDS;
    let base = Arc::clone(&facts.definitions);
    let icons = Arc::new(std::sync::RwLock::new(Arc::new(std::sync::OnceLock::<HeldIcons>::new())));
    let chosen: Arc<Vec<std::sync::RwLock<std::collections::HashMap<VariantIconQuery, Result<Option<Picture>, String>>>>> =
        Arc::new((0..CHOSEN_SHARDS).map(|_| std::sync::RwLock::new(std::collections::HashMap::new())).collect());
    let icons_for_choose = Arc::clone(&icons);
    let chosen_for_choose = Arc::clone(&chosen);
    let choose = move |query: &VariantIconQuery| {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        query.hash(&mut h);
        let shard = &chosen_for_choose[(h.finish() as usize) & (CHOSEN_SHARDS - 1)];
        if let Some(known) = shard.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(query) {
            return known.clone();
        }
        let slot = Arc::clone(&icons_for_choose.read().unwrap_or_else(std::sync::PoisonError::into_inner));
        let resolved = slot.get_or_init(|| {
            let stack = recording_facts::RecordedStack::of(&base)?;
            Some(Arc::new(RecordedIcons {
                stack,
                base: Arc::clone(&base),
                warm_started: std::sync::atomic::AtomicBool::new(false),
                units: std::sync::OnceLock::new(),
                full: std::sync::OnceLock::new(),
            }))
        });
        let shown = match resolved {
            None => base.variant_icon(query),
            Some(recorded) => recorded.choose(query),
        };
        let mut cache = shard.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if cache.len() >= SHARD_LIMIT {
            cache.clear();
        }
        cache.insert(query.clone(), shown.clone());
        shown
    };
    let icons_for_warm = Arc::clone(&icons);
    let base_for_warm = Arc::clone(&facts.definitions);
    let warm = move || {
        let slot = Arc::clone(&icons_for_warm.read().unwrap_or_else(std::sync::PoisonError::into_inner));
        let resolved = slot.get_or_init(|| {
            let stack = recording_facts::RecordedStack::of(&base_for_warm)?;
            Some(Arc::new(RecordedIcons {
                stack,
                base: Arc::clone(&base_for_warm),
                warm_started: std::sync::atomic::AtomicBool::new(false),
                units: std::sync::OnceLock::new(),
                full: std::sync::OnceLock::new(),
            }))
        });
        if let Some(recorded) = resolved
            && !recorded.warm_started.swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            let _ = recorded.full();
        }
    };
    let icons_for_has = Arc::clone(&icons);
    let has_caches = move || icons_for_has.read().unwrap_or_else(std::sync::PoisonError::into_inner).get().is_some();
    let release = move || {
        *icons.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(std::sync::OnceLock::new());
    };
    dataset::Facts { definitions: Arc::new(facts.definitions.choosing_pictures_with_release_and_warm(Arc::new(choose), Arc::new(has_caches), Arc::new(release), Arc::new(warm))), ..facts }
}

#[cfg(test)]
mod tests;
