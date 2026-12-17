use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use content_reader_equipment_graphics::equipment_graphics::{self, aircraft};
use content_reader_key_names::{country_tags, equipment, terrain};
use content_reader_layers::{LayerRole, ResolvedLayers};
use content_reader_localisation::localisation::{self, Localisation};
use content_reader_mesh::mesh::{self, MeshProducts as _};
use content_reader_parser::parser;
pub use game_model::aircraft_catalogue::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedDesigns {
    pub recording_revision: String,
    pub designs: Vec<RecordedDesign>,
    pub mods: BTreeMap<String, String>,
    pub recorded_language: String,
    pub warnings: Vec<String>,
}

impl RecordedDesigns {
    pub fn from_pairs(
        recording_revision: impl Into<String>,
        pairs: impl IntoIterator<Item = (String, String)>,
        mods: BTreeMap<String, String>,
        recorded_language: impl AsRef<str>,
    ) -> Self {
        let mut grouped: BTreeSet<(String, String)> = BTreeSet::new();
        for (equipment, model) in pairs {
            if !model.is_empty() {
                grouped.insert((equipment, model));
            }
        }
        let designs = grouped
            .into_iter()
            .map(|(equipment, model)| RecordedDesign {
                equipment,
                model,
                variants: Vec::new(),
            })
            .collect();
        Self {
            recording_revision: recording_revision.into(),
            designs,
            mods,
            recorded_language: normalize_language(recorded_language.as_ref()),
            warnings: Vec::new(),
        }
    }
}

#[derive(Default)]
pub struct DesignRows {
    found: BTreeMap<(String, String), BTreeSet<String>>,
}

impl DesignRows {
    pub fn note<'a>(&mut self, equipment: &str, entity: &[u8], names: impl IntoIterator<Item = &'a [u8]>) {
        let Ok(model) = parser::text(entity) else { return };
        if model.is_empty() {
            return;
        }
        let labels = self.found.entry((equipment.to_owned(), model.to_owned())).or_default();
        for name in names {
            if let Ok(text) = parser::text(name) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    labels.insert(trimmed.to_owned());
                }
            }
        }
    }

    pub fn designs(
        self,
        recording_revision: String,
        mods: BTreeMap<String, String>,
        language: &str,
        warnings: Vec<String>,
    ) -> RecordedDesigns {
        let designs = self
            .found
            .into_iter()
            .map(|((equipment, model), variants)| RecordedDesign {
                equipment,
                model,
                variants: variants.into_iter().collect(),
            })
            .collect();
        RecordedDesigns {
            recording_revision,
            designs,
            mods,
            recorded_language: normalize_language(language),
            warnings,
        }
    }
}

pub struct RecordingIndex {
    recording_revision: String,
    recorded_stack_key: [u8; 32],
    designs: Vec<RecordedDesign>,
    design_pairs: Vec<(String, String)>,
    variants_by_model: BTreeMap<String, Vec<String>>,
    mods: BTreeMap<String, String>,
    recorded_language: String,
    equipment: Arc<equipment::Database>,
    pools: equipment_graphics::Content,
    recorded_roster: Option<Arc<mesh::Roster>>,
    recorded_catalogue: CatalogueIndex,
    warnings: Vec<String>,
}

impl RecordingIndex {
    pub fn build(
        recorded_designs: RecordedDesigns,
        recorded_layers: &ResolvedLayers,
        recorded_localisation: Option<&Localisation>,
    ) -> Self {
        let base_layers = recorded_layers
            .without_overlays()
            .unwrap_or_else(|| recorded_layers.clone());
        let recorded_stack_key = base_layers.art_stack_key();
        let mut warnings = recorded_designs.warnings;
        let equipment = equipment::Database::shared_complete(&base_layers).unwrap_or_else(|why| {
            warnings.push(format!(
                "Which names are aircraft cannot be told from equipment: the equipment database is refused ({why}), so no aircraft is listed"
            ));
            Arc::new(equipment::Database::default())
        });
        let pools = (|| {
            let default_map = terrain::read_default_map(&base_layers)?;
            let names = equipment_graphics::Names::read(&base_layers, &default_map, &mut warnings)?;
            equipment_graphics::Content::load(&base_layers, &names)
        })()
        .unwrap_or_else(|why| {
            warnings.push(format!(
                "Graphics pools are refused ({why}), so no pool makes a name an aircraft's"
            ));
            equipment_graphics::Content::default()
        });
        let recorded_roster = match base_layers.descriptor_roster() {
            Ok(roster) => Some(roster),
            Err(why) => {
                warnings.push(format!("The descriptor roster is refused: {why}"));
                None
            }
        };

        let design_pairs: Vec<(String, String)> = recorded_designs
            .designs
            .iter()
            .map(|design| (design.equipment.clone(), design.model.clone()))
            .collect();
        let mut variant_sets: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for design in &recorded_designs.designs {
            if !design.variants.is_empty() {
                let entry = variant_sets.entry(design.model.clone()).or_default();
                for variant in &design.variants {
                    entry.insert(variant.clone());
                }
            }
        }
        let variants_by_model: BTreeMap<String, Vec<String>> = variant_sets
            .into_iter()
            .map(|(model, variants)| (model, variants.into_iter().collect()))
            .collect();

        let version = PresentationVersion {
            recording_revision: recorded_designs.recording_revision.clone(),
            content_stack_key: recorded_stack_key,
            visual_mods: Vec::new(),
            visual_revision: String::new(),
            language: recorded_designs.recorded_language.clone(),
        };
        let recorded_catalogue = match &recorded_roster {
            Some(roster) => build_index(
                version,
                roster,
                &base_layers,
                None,
                &equipment,
                &pools,
                &design_pairs,
                &variants_by_model,
                &recorded_designs.mods,
                recorded_localisation,
                &warnings,
            ),
            None => CatalogueIndex::new(version, Vec::new(), Vec::new(), warnings.clone()),
        };

        Self {
            recording_revision: recorded_designs.recording_revision,
            recorded_stack_key,
            designs: recorded_designs.designs,
            design_pairs,
            variants_by_model,
            mods: recorded_designs.mods,
            recorded_language: recorded_designs.recorded_language,
            equipment,
            pools,
            recorded_roster,
            recorded_catalogue,
            warnings,
        }
    }

    pub fn recording_revision(&self) -> &str {
        &self.recording_revision
    }

    pub fn recorded_stack_key(&self) -> [u8; 32] {
        self.recorded_stack_key
    }

    pub fn designs(&self) -> &[RecordedDesign] {
        &self.designs
    }

    pub fn mods(&self) -> &BTreeMap<String, String> {
        &self.mods
    }

    pub fn recorded_language(&self) -> &str {
        &self.recorded_language
    }

    pub fn recorded_catalogue(&self) -> &CatalogueIndex {
        &self.recorded_catalogue
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
}

pub struct PresentationInput<'a> {
    pub layers: &'a ResolvedLayers,
    pub localisation: Option<&'a Localisation>,
    pub language: &'a str,
    pub visual_mods: &'a [VisualModKey],
    pub visual_revision: &'a str,
    pub visual_warnings: &'a [String],
}

impl<'a> PresentationInput<'a> {
    pub fn recorded(
        layers: &'a ResolvedLayers,
        localisation: Option<&'a Localisation>,
        language: &'a str,
    ) -> Self {
        Self {
            layers,
            localisation,
            language,
            visual_mods: &[],
            visual_revision: "",
            visual_warnings: &[],
        }
    }

    pub fn version(&self, recording_revision: &str) -> PresentationVersion {
        PresentationVersion {
            recording_revision: recording_revision.to_owned(),
            content_stack_key: self.layers.presentation().art_stack_key(),
            visual_mods: self.visual_mods.to_vec(),
            visual_revision: self.visual_revision.to_owned(),
            language: normalize_language(self.language),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresentedCatalogue {
    index: CatalogueIndex,
}

pub fn installed_entries(
    recording: &RecordingIndex,
    input: &PresentationInput<'_>,
    installed_origin_id: &str,
    cancel: &AtomicBool,
) -> std::io::Result<Vec<AircraftEntry>> {
    let check_cancelled = || {
        if cancel.load(Ordering::Acquire) {
            Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
        } else {
            Ok(())
        }
    };
    check_cancelled()?;
    let layers = input.layers.presentation();
    if !layers.layers.iter().any(|layer| {
        layer.id == installed_origin_id && layer.visual_mod_name().is_some()
    }) {
        return Ok(Vec::new());
    }

    let equipment = equipment::Database::for_aircraft_catalogue(layers)?;
    let default_map = terrain::read_default_map(layers)?;
    let mut warnings = Vec::new();
    let names = equipment_graphics::Names::read(layers, &default_map, &mut warnings)?;
    let pools = equipment_graphics::Content::load(layers, &names)?;
    check_cancelled()?;
    let roster = layers.descriptor_roster()?;
    let localisation = localisation::read(layers, input.language).ok();
    check_cancelled()?;

    let index = build_index(
        input.version(&recording.recording_revision),
        &roster,
        layers,
        None,
        &equipment,
        &pools,
        &[],
        &BTreeMap::new(),
        &BTreeMap::new(),
        localisation.as_ref(),
        &warnings,
    );
    check_cancelled()?;
    Ok(index
        .entries()
        .filter(|entry| matches!(&entry.origin, Some(Origin::Mod { id, .. }) if id == installed_origin_id))
        .cloned()
        .collect())
}

impl PresentedCatalogue {
    pub fn build(recording: &RecordingIndex, input: &PresentationInput<'_>) -> Self {
        let version = input.version(&recording.recording_revision);
        let shown_layers = input.layers.presentation();
        let mut warnings = recording.warnings.clone();
        warnings.extend(input.visual_warnings.iter().cloned());

        let same_as_recorded = shown_layers.art_stack_key() == recording.recorded_stack_key
            && shown_layers.visual_mod_names().is_empty();
        let shown_roster = if same_as_recorded && let Some(roster) = &recording.recorded_roster {
            Arc::clone(roster)
        } else {
            match shown_layers.descriptor_roster() {
                Ok(roster) => roster,
                Err(why) => {
                    warnings.push(format!("The descriptor roster is refused: {why}"));
                    return Self {
                        index: CatalogueIndex::new(version, Vec::new(), Vec::new(), warnings),
                    };
                }
            }
        };

        let recorded_fallback = match shown_layers.without_overlays() {
            Some(base_layers) => {
                if base_layers.art_stack_key() == recording.recorded_stack_key
                    && let Some(roster) = &recording.recorded_roster
                {
                    Some((base_layers, Arc::clone(roster)))
                } else {
                    match shown_layers.recorded_descriptor_roster() {
                        Ok(Some(roster)) => Some((base_layers, roster)),
                        Ok(None) => None,
                        Err(why) => {
                            warnings.push(format!(
                                "The recorded descriptor roster is refused: {why}"
                            ));
                            None
                        }
                    }
                }
            }
            None => None,
        };

        let fallback_ref = recorded_fallback
            .as_ref()
            .map(|(layers, roster)| (layers, roster.as_ref()));
        let index = build_index(
            version,
            &shown_roster,
            shown_layers,
            fallback_ref,
            &recording.equipment,
            &recording.pools,
            &recording.design_pairs,
            &recording.variants_by_model,
            &recording.mods,
            input.localisation,
            &warnings,
        );
        Self { index }
    }

    pub fn index(&self) -> &CatalogueIndex {
        &self.index
    }

    pub fn version(&self) -> &PresentationVersion {
        self.index.version()
    }

    pub fn art_source(&self) -> ArtSource {
        self.index.art_source()
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn flyable_count(&self) -> u32 {
        self.index.flyable_count()
    }

    pub fn origins(&self) -> &[Origin] {
        self.index.origins()
    }

    pub fn warnings(&self) -> &[String] {
        self.index.warnings()
    }

    pub fn entry_by_name(&self, name: &str) -> Option<&AircraftEntry> {
        self.index.entry_by_name(name)
    }

    pub fn entries(&self) -> impl Iterator<Item = &AircraftEntry> {
        self.index.entries()
    }

    pub fn page(&self, query: &CatalogueQuery) -> Result<CataloguePage, &'static str> {
        self.index.page(query)
    }
}

#[derive(Default)]
pub struct CatalogueCache {
    recording: Option<Arc<RecordingIndex>>,
    presented: Option<Arc<PresentedCatalogue>>,
    presented_builds: u64,
}

impl CatalogueCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn recording(
        &self,
        recording_revision: &str,
        recorded_stack_key: [u8; 32],
    ) -> Option<Arc<RecordingIndex>> {
        self.recording
            .as_ref()
            .filter(|held| {
                held.recording_revision == recording_revision
                    && held.recorded_stack_key == recorded_stack_key
            })
            .map(Arc::clone)
    }

    pub fn install_recording(&mut self, index: Arc<RecordingIndex>) {
        let same = self.presented.as_ref().is_some_and(|held| {
            held.version().recording_revision == index.recording_revision
        });
        if !same {
            self.presented = None;
        }
        self.recording = Some(index);
    }

    pub fn presented(&self, version: &PresentationVersion) -> Option<Arc<PresentedCatalogue>> {
        self.presented
            .as_ref()
            .filter(|held| held.version() == version)
            .map(Arc::clone)
    }

    pub fn is_valid(&self, version: &PresentationVersion) -> bool {
        self.presented
            .as_ref()
            .is_some_and(|held| held.version() == version)
    }

    pub fn presented_version(&self) -> Option<&PresentationVersion> {
        self.presented.as_ref().map(|held| held.version())
    }

    pub fn install_presented(&mut self, presented: Arc<PresentedCatalogue>) {
        self.presented = Some(presented);
    }

    pub fn get_or_build_presented(
        &mut self,
        recording: &RecordingIndex,
        input: &PresentationInput<'_>,
    ) -> Arc<PresentedCatalogue> {
        let version = input.version(&recording.recording_revision);
        if let Some(held) = self.presented(&version) {
            return held;
        }
        let built = Arc::new(PresentedCatalogue::build(recording, input));
        self.presented_builds += 1;
        self.presented = Some(Arc::clone(&built));
        built
    }

    pub fn invalidate_presented(&mut self) {
        self.presented = None;
    }

    pub fn invalidate_all(&mut self) {
        self.recording = None;
        self.presented = None;
    }

    pub fn presented_builds(&self) -> u64 {
        self.presented_builds
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "building one index combines descriptor roster, recorded fallback, equipment, pools, designs, localisation and warnings"
)]
fn build_index(
    version: PresentationVersion,
    shown_roster: &mesh::Roster,
    shown_layers: &ResolvedLayers,
    recorded_fallback: Option<(&ResolvedLayers, &mesh::Roster)>,
    equipment: &equipment::Database,
    pools: &equipment_graphics::Content,
    designs: &[(String, String)],
    variants_by_model: &BTreeMap<String, Vec<String>>,
    mods: &BTreeMap<String, String>,
    localisation: Option<&Localisation>,
    base_warnings: &[String],
) -> CatalogueIndex {
    let inputs = aircraft::Inputs {
        roster: shown_roster,
        equipment,
        pools,
        designs,
    };
    let shown_job = shown_roster.descriptor_job();
    let listing = aircraft::Catalogue::build_for_picker(&inputs, &shown_job);
    let spelled = |folded: &str| {
        equipment
            .named(folded)
            .and_then(|kind| kind.name_str().ok().map(str::to_owned))
            .unwrap_or_else(|| folded.to_owned())
    };
    let title = |key: &str| localise_title(localisation, key);
    let shown_suppliers = Suppliers::new(shown_layers, mods);
    let known_tags = known_country_tags(shown_layers);
    let below = recorded_fallback.map(|(layers, roster)| {
        (roster, roster.descriptor_job(), Suppliers::new(layers, mods))
    });

    let entries: Vec<AircraftEntry> = listing
        .entries
        .into_iter()
        .map(|entry| {
            let mut titles = Vec::new();
            let mut add_title = |text: Option<String>| {
                if let Some(text) = text
                    && !titles.contains(&text)
                {
                    titles.push(text);
                }
            };
            for reference in &entry.references {
                match reference {
                    aircraft::Reference::Pool { equipment, .. } => {
                        add_title(title(&spelled(equipment)));
                    }
                    aircraft::Reference::Ladder { key, prefix } => add_title(
                        prefix
                            .as_ref()
                            .map(|prefix| format!("{prefix}_{key}"))
                            .filter(|prefixed| localisation.is_some_and(|localisation| localisation.defines(prefixed)))
                            .and_then(|prefixed| title(&prefixed))
                            .or_else(|| title(key)),
                    ),
                    aircraft::Reference::Design { equipment } => add_title(title(equipment)),
                    aircraft::Reference::CloneOf { .. } | aircraft::Reference::ClonedBy { .. } => {}
                }
            }

            let recorded = below.as_ref().filter(|(roster, job, _)| {
                let entity = roster.has_entity(&entry.name);
                let registered = match entry.refusal.as_ref().map(|refusal| refusal.kind) {
                    Some(aircraft::RefusalKind::Declaration) => entity,
                    Some(aircraft::RefusalKind::Unregistered) => {
                        entity || roster.mesh_definitions().contains_key(&entry.name)
                    }
                    Some(aircraft::RefusalKind::NoGeometry) | None => false,
                };
                registered && aircraft::refusal_in(job, &entry.name).is_none()
            });
            let (descriptors, suppliers) = match recorded {
                Some((_, job, suppliers)) => (job.view(), suppliers),
                None => (shown_job.view(), &shown_suppliers),
            };
            let origin = match descriptors.inherit(&entry.name) {
                Some(entity) => {
                    let declaration = entity.sources.first().map(|path| path.as_bytes());
                    let mesh = entity
                        .mesh
                        .and_then(|mesh| descriptors.meshes.get(mesh))
                        .map(|mesh| mesh.file.as_bytes());
                    suppliers.origin_with_inheritance(
                        declaration.into_iter().chain(mesh),
                        entity.sources.iter().skip(1).map(|path| path.as_bytes()),
                    )
                }
                None => suppliers.origin(
                    descriptors.meshes.get(&entry.name).map(|mesh| mesh.file.as_bytes()),
                ),
            };

            let references: Vec<Reference> =
                entry.references.into_iter().map(map_reference).collect();
            let label = primary_label(&entry.name, &titles);
            let country = registered_country(&known_tags, &references, &entry.name);
            let variants = variants_by_model
                .get(&entry.name)
                .cloned()
                .unwrap_or_default();
            let kind = match entry.kind {
                _ if recorded.is_some_and(|(roster, _, _)| roster.has_entity(&entry.name)) => {
                    AircraftKind::Entity
                }
                _ if recorded.is_some() => AircraftKind::Mesh,
                aircraft::Kind::Entity => AircraftKind::Entity,
                aircraft::Kind::Mesh => AircraftKind::Mesh,
                aircraft::Kind::Unregistered => AircraftKind::Unregistered,
            };
            let refusal = entry
                .refusal
                .filter(|_| recorded.is_none())
                .map(|refusal| Refusal {
                    kind: map_refusal_kind(refusal.kind),
                    reason: refusal.reason,
                });
            AircraftEntry {
                name: entry.name,
                kind,
                label,
                titles,
                variants,
                country,
                references,
                refusal,
                origin,
            }
        })
        .collect();

    let mut warnings = base_warnings.to_vec();
    warnings.extend(listing.diagnostics);
    CatalogueIndex::new(version, entries, shown_suppliers.origins, warnings)
}

fn normalized_tag(value: &str) -> Option<String> {
    (value.len() == 3 && value.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .then(|| value.to_ascii_uppercase())
}

fn known_country_tags(layers: &ResolvedLayers) -> BTreeSet<String> {
    country_tags::country_tag_index(layers)
        .unwrap_or_default()
        .files
        .keys()
        .filter_map(|tag| normalized_tag(tag))
        .collect()
}

fn registered_country(
    known_tags: &BTreeSet<String>,
    references: &[Reference],
    name: &str,
) -> Option<String> {
    let known = |candidate: &str| normalized_tag(candidate).filter(|tag| known_tags.contains(tag));
    references
        .iter()
        .find_map(|reference| match reference {
            Reference::Ladder {
                prefix: Some(prefix),
                ..
            } => known(prefix),
            _ => None,
        })
        .or_else(|| {
            references.iter().find_map(|reference| match reference {
                Reference::Pool { bucket, .. } => known(bucket),
                _ => None,
            })
        })
        .or_else(|| {
            let (prefix, model) = name.split_once('_')?;
            if model.is_empty() {
                return None;
            }
            known(prefix)
        })
}

fn localise_title(localisation: Option<&Localisation>, key: &str) -> Option<String> {
    let localisation = localisation?;
    localisation.get(key)?;
    let raw = match localisation.localise(key.as_bytes()) {
        Ok(raw) => raw,
        Err(localisation::Unlocalised { cause: localisation::Cause::Withheld(_), .. }) => return Some(localisation::WITHHELD_TEXT.to_owned()),
        Err(_) => return None,
    };
    let plain = localisation::plain_text(&raw).ok()?;
    (!plain.trim().is_empty()).then_some(plain)
}

struct Suppliers<'a> {
    layers: &'a ResolvedLayers,
    origins: Vec<Origin>,
}

impl<'a> Suppliers<'a> {
    fn new(layers: &'a ResolvedLayers, mods: &BTreeMap<String, String>) -> Self {
        let origins = layers
            .layers
            .iter()
            .map(|layer| {
                let named = |name: &str| Origin::Mod {
                    id: layer.id.clone(),
                    name: name.to_owned(),
                };
                if let Some(name) = layer.visual_mod_name() {
                    return named(name);
                }
                match layer.role {
                    LayerRole::Vanilla | LayerRole::Builtin | LayerRole::AboveMods => {
                        Origin::Game { dlc: None }
                    }
                    LayerRole::Dlc => Origin::Game {
                        dlc: Some(
                            layer
                                .dlc_name()
                                .ok()
                                .flatten()
                                .unwrap_or_else(|| layer.id.clone()),
                        ),
                    },
                    LayerRole::Mod | LayerRole::Visual => {
                        named(mods.get(&layer.id).map_or(layer.id.as_str(), String::as_str))
                    }
                    LayerRole::UserDirectory => named("User folder"),
                }
            })
            .collect();
        Self { layers, origins }
    }

    fn origin<'b>(&self, files: impl IntoIterator<Item = &'b [u8]>) -> Option<Origin> {
        let found = files
            .into_iter()
            .filter_map(|file| self.origins.get(self.layers.layer_index(file)?));
        pick_origin(found)
    }

    fn origin_with_inheritance<'b>(
        &self,
        direct: impl IntoIterator<Item = &'b [u8]>,
        inherited: impl IntoIterator<Item = &'b [u8]>,
    ) -> Option<Origin> {
        self.origin(direct).or_else(|| self.origin(inherited))
    }
}

fn map_reference(reference: aircraft::Reference) -> Reference {
    match reference {
        aircraft::Reference::Pool {
            bucket,
            equipment,
            file,
        } => Reference::Pool {
            bucket,
            equipment,
            file,
        },
        aircraft::Reference::Ladder { key, prefix } => Reference::Ladder { key, prefix },
        aircraft::Reference::Design { equipment } => Reference::Design { equipment },
        aircraft::Reference::CloneOf { of } => Reference::CloneOf { of },
        aircraft::Reference::ClonedBy { by } => Reference::ClonedBy { by },
    }
}

fn map_refusal_kind(kind: aircraft::RefusalKind) -> RefusalKind {
    match kind {
        aircraft::RefusalKind::Unregistered => RefusalKind::Unregistered,
        aircraft::RefusalKind::Declaration => RefusalKind::Declaration,
        aircraft::RefusalKind::NoGeometry => RefusalKind::NoGeometry,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use content_reader_layers::ResolveOptions;
    use content_reader_layers::content::visual::{self, Choice, RecordedMod};
    use std::sync::atomic::AtomicBool;

    use super::*;

    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "bp_native_air_cat_{tag}_{}_{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn write_folder(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
            let folder = self.0.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            for (rel, text) in files {
                let path = folder.join(rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            folder
        }

        fn write_visual_mod(&self, user_dir: &Path, name: &str, files: &[(&str, &str)]) {
            let folder = self.write_folder(&format!("vmod_{name}"), files);
            let descriptor = user_dir.join("mod").join(format!("{name}.mod"));
            std::fs::create_dir_all(descriptor.parent().unwrap()).unwrap();
            let escaped = folder.display().to_string().replace('\\', "/");
            std::fs::write(descriptor, format!("name=\"{name}\"\npath=\"{escaped}\"\n")).unwrap();
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const SYNTHETIC_BASE: &[(&str, &str)] = &[
        ("common/country_tags/zz_countries.txt", "ZZA=countries/zed.txt"),
        (
            "map/default.map",
            "definitions=definition.csv provinces=provinces.bmp terrain=terrain.bmp rivers=rivers.bmp heightmap=heightmap.bmp tree_definition=trees.bmp continent=continent.txt",
        ),
        ("map/continent.txt", "continents={zz_continent}"),
        (
            "common/units/equipment/zz_planes.txt",
            "equipments = {\n\
                zz_scout_frame = { is_archetype = yes type = fighter }\n\
                zz_scout_frame_1 = { archetype = zz_scout_frame }\n\
                zz_rifle_kit = { is_archetype = yes type = infantry }\n\
                zz_rifle_kit_0 = { archetype = zz_rifle_kit }\n\
            }",
        ),
        (
            "gfx/models/zz_planes.gfx",
            r#"objectTypes = {
                pdxmesh = { name = "zz_scout_mesh" file = "gfx/models/zz_scout.mesh" }
                pdxmesh = { name = "zz_bomber_mesh" file = "gfx/models/zz_bomber.mesh" }
                pdxmesh = { name = "zz_bare_mesh" file = "gfx/models/zz_bare.mesh" }
            }"#,
        ),
        ("gfx/models/zz_scout.mesh", "synthetic-mesh"),
        ("gfx/models/zz_bomber.mesh", "synthetic-mesh"),
        (
            "gfx/entities/zz_planes.asset",
            r#"
            entity = { name = "ZZA_zz_scout_frame_1_entity" pdxmesh = "zz_scout_mesh" }
            entity = { name = "zz_light_wing_entity" pdxmesh = "zz_scout_mesh" }
            entity = { name = "zz_reskin_wing_entity" pdxmesh = "zz_bomber_mesh" }
            entity = { name = "zz_ghost_wing_entity" }
            entity = { name = "zz_rifle_entity" pdxmesh = "zz_scout_mesh" }
            "#,
        ),
        (
            "gfx/interface/equipmentdesigner/graphic_db/00_zz_planes.txt",
            "default = { zz_scout_frame = { pool = { models = { zz_light_wing_entity zz_reskin_wing_entity zz_ghost_wing_entity zz_missing_wing_entity } } } }",
        ),
        (
            "localisation/english/zz_planes_l_english.yml",
            "\u{feff}l_english:\n ZZA_zz_scout_frame_1:0 \"Zedland Hawk\"\n zz_scout_frame_1:0 \"Sky Scout Mk I\"\n zz_scout_frame:0 \"Sky Scout\"\n",
        ),
        (
            "localisation/french/zz_planes_l_french.yml",
            "\u{feff}l_french:\n ZZA_zz_scout_frame_1:0 \"Faucon Zed\"\n zz_scout_frame_1:0 \"Eclaireur I\"\n zz_scout_frame:0 \"Eclaireur\"\n",
        ),
    ];

    #[test]
    fn mod_country_uses_registered_metadata_before_a_delimited_model_name() {
        content_reader_script::test_game::enter();
        let root = TempRoot::new("mod_country");
        let game = root.write_folder("game", SYNTHETIC_BASE);
        let addon = root.write_folder(
            "addon",
            &[
                ("common/country_tags/addon.txt", "M9D=countries/addon.txt"),
                ("gfx/flags/M9D.tga", "mod-flag-fixture"),
            ],
        );
        let plain = ResolvedLayers::from_folders(&[(&game, &[][..])]).unwrap();
        let mut modded =
            ResolvedLayers::from_folders(&[(&game, &[][..]), (&addon, &[][..])]).unwrap();
        modded.layers[0].role = LayerRole::Vanilla;
        let tags = known_country_tags(&modded);
        assert!(modded.layer_index(b"gfx/flags/M9D.tga").is_some());
        assert_eq!(registered_country(&known_country_tags(&plain), &[], "m9d_scout"), None);
        assert_eq!(registered_country(&tags, &[], "m9d_scout").as_deref(), Some("M9D"));
        for model in ["UNK_scout", "prefix_M9D_scout", "M9Dscout", "M9D_"] {
            assert_eq!(registered_country(&tags, &[], model), None, "{model}");
        }
        let ladder = |prefix: &str| Reference::Ladder {
            prefix: Some(prefix.into()),
            key: "scout".into(),
        };
        let pool = Reference::Pool {
            bucket: "m9d".into(),
            equipment: "scout".into(),
            file: "pool.txt".into(),
        };
        assert_eq!(
            registered_country(&tags, &[ladder("UNK"), pool.clone()], "ZZA_scout").as_deref(),
            Some("M9D")
        );
        assert_eq!(
            registered_country(&tags, &[pool, ladder("zza")], "M9D_scout").as_deref(),
            Some("ZZA")
        );

        let designs = RecordedDesigns::from_pairs(
            "rev-mod-country",
            [("zz_scout_frame_1".into(), "M9D_unregistered_entity".into())],
            BTreeMap::new(),
            "english",
        );
        let recording = RecordingIndex::build(designs, &modded, None);
        let catalogue = recording.recorded_catalogue();
        let entry = catalogue.entry_by_name("M9D_unregistered_entity").unwrap();
        assert_eq!(entry.country.as_deref(), Some("M9D"));
        assert_eq!(entry.origin, None);
    }

    #[test]
    fn only_unresolved_direct_sources_fall_back_to_an_inherited_supplier() {
        let root = TempRoot::new("inherited_supplier");
        let game = root.write_folder("game", &[("gfx/entities/game.asset", "")]);
        let addon = root.write_folder("addon", &[("gfx/entities/addon.asset", "")]);
        let mut modded =
            ResolvedLayers::from_folders(&[(&game, &[][..]), (&addon, &[][..])]).unwrap();
        modded.layers[0].role = LayerRole::Vanilla;
        let mod_names = BTreeMap::from([("test1".into(), "Addon".into())]);
        let suppliers = Suppliers::new(&modded, &mod_names);
        let game = b"gfx/entities/game.asset".as_slice();
        let addon = b"gfx/entities/addon.asset".as_slice();
        let missing = b"gfx/entities/missing.asset".as_slice();
        assert_eq!(
            suppliers.origin_with_inheritance([game], [addon]),
            Some(Origin::Game { dlc: None })
        );
        assert_eq!(
            suppliers.origin_with_inheritance([missing], [addon]),
            Some(Origin::Mod {
                id: "test1".into(),
                name: "Addon".into(),
            })
        );
        assert_eq!(suppliers.origin_with_inheritance([missing], [missing]), None);
    }

    #[test]
    fn installed_catalogue_reads_scoped_graphics_pools_without_replay_designs() {
        content_reader_script::test_game::enter();
        let root = TempRoot::new("installed_aircraft");
        let game_dir = root.write_folder("game", SYNTHETIC_BASE);
        let user_dir = root.0.join("user");
        let cache_dir = root.0.join("cache");
        std::fs::create_dir_all(&cache_dir).unwrap();
        root.write_visual_mod(
            &user_dir,
            "StandaloneWings",
            &[
                (
                    "gfx/entities/aa_standalone.asset",
                    r#"entity = { name = "standalone_hawk_entity" pdxmesh = "zz_scout_mesh" }"#,
                ),
                (
                    "gfx/interface/equipmentdesigner/graphic_db/00_aa_standalone.txt",
                    "ZZM = { standalone_frame = { pool = { models = { standalone_hawk_entity } } } }",
                ),
                (
                    "common/units/equipment/aa_standalone.txt",
                    "equipments = { standalone_frame = { is_archetype = yes type = fighter } standalone_frame_1 = { archetype = standalone_frame } }",
                ),
                ("common/country_tags/aa_standalone.txt", "ZZM=countries/standalone.txt"),
                ("common/ideas/cannot_read.txt", "ideas = {}"),
                (
                    "localisation/english/aa_standalone_l_english.yml",
                    "\u{feff}l_english:\n standalone_frame:0 \"Standalone Hawk\"\n",
                ),
            ],
        );
        let mut layers = ResolvedLayers::from_folders(&[(&game_dir, &[][..])]).unwrap();
        layers.layers[0].role = LayerRole::Vanilla;
        let recording = RecordingIndex::build(
            RecordedDesigns::from_pairs(
                "rev-standalone",
                [("zz_scout_frame_1".into(), "zz_recorded_only".into())],
                BTreeMap::new(),
                "english",
            ),
            &layers,
            None,
        );
        let cancel = AtomicBool::new(false);
        let choice = Choice {
            id: "mod/StandaloneWings.mod".into(),
            name: "StandaloneWings".into(),
        };
        let (scoped, plan) = visual::mount_aircraft_catalogue(
            &layers,
            &ResolveOptions { game_dir, user_dir, cache_dir },
            &choice,
            &[],
            &cancel,
        )
        .unwrap();
        let shown = scoped.presentation();
        assert!(shown.layer_index(b"common/units/equipment/aa_standalone.txt").is_some(), "equipment file not mounted");
        assert!(known_country_tags(shown).contains("ZZM"), "country tag not registered");
        let db = equipment::Database::for_aircraft_catalogue(shown).unwrap();
        assert!(db.named("standalone_frame_1").is_some(), "equipment not parsed");
        let map = terrain::read_default_map(shown).unwrap();
        let names = equipment_graphics::Names::read(shown, &map, &mut Vec::new()).unwrap();
        let pools = equipment_graphics::Content::load(shown, &names).unwrap();
        assert!(pools.models().any(|model| model.model == "standalone_hawk_entity"), "pool not parsed");
        assert!(shown.descriptor_roster().unwrap().has_entity("standalone_hawk_entity"), "entity not registered");
        let input = PresentationInput::recorded(&scoped, None, "english");
        let entries = installed_entries(
            &recording,
            &input,
            "visual:mod/StandaloneWings.mod",
            &cancel,
        )
        .unwrap();
        assert_eq!(entries.len(), 1, "mount warnings: {:?}; layers: {:?}", plan.warnings, scoped.presentation().layers.iter().map(|layer| &layer.id).collect::<Vec<_>>());
        assert_eq!(entries[0].name, "standalone_hawk_entity");
        assert_eq!(entries[0].country.as_deref(), Some("ZZM"));
        assert_eq!(entries[0].label, "Standalone Hawk");
        assert!(entries[0].is_flyable());
        assert!(!layers.shows_visual_mods());
        assert!(
            scoped
                .presentation()
                .read_path(b"common/ideas/cannot_read.txt")
                .is_err()
        );
        assert!(installed_entries(&recording, &input, "unrelated", &cancel).unwrap().is_empty());
        cancel.store(true, Ordering::Release);
        assert_eq!(
            installed_entries(&recording, &input, "unrelated", &cancel).unwrap_err().kind(),
            std::io::ErrorKind::Interrupted
        );
    }

    fn page(
        catalogue: &PresentedCatalogue,
        query: &str,
        first: u32,
        count: u32,
        origin: Option<OriginFilter>,
    ) -> CataloguePage {
        catalogue
            .page(&CatalogueQuery {
                query: query.to_owned(),
                first,
                count,
                origin,
            })
            .unwrap()
    }

    fn names(reply: &CataloguePage) -> Vec<&str> {
        reply.entries.iter().map(|entry| entry.name.as_str()).collect()
    }

    #[test]
    fn query_origin_refusals_and_paging_follow_picker_order() {
        content_reader_script::test_game::enter();
        let root = TempRoot::new("picker_order");
        let base_dir = root.write_folder("base", SYNTHETIC_BASE);
        let mut layers = ResolvedLayers::from_folders(&[(&base_dir, &[][..])]).unwrap();
        layers.layers[0].role = LayerRole::Vanilla;
        let loc = localisation::read(&layers, "english").unwrap();

        let mut rows = DesignRows::default();
        rows.note("zz_scout_frame_1", b"zz_designer_wing_entity", [b"Night Owl".as_slice()]);
        let index = RecordingIndex::build(rows.designs("rev-1".into(), BTreeMap::new(), "english", Vec::new()), &layers, Some(&loc));
        let input = PresentationInput::recorded(&layers, Some(&loc), "english");
        let presented = PresentedCatalogue::build(&index, &input);

        assert_eq!(presented.art_source(), ArtSource::CurrentInstallation);
        assert_eq!(presented.len(), index.recorded_catalogue().len());

        let all = page(&presented, "", 0, 100, None);
        assert_eq!(
            names(&all),
            [
                "zz_light_wing_entity",
                "zz_reskin_wing_entity",
                "ZZA_zz_scout_frame_1_entity",
                "zz_ghost_wing_entity",
                "zz_missing_wing_entity",
                "zz_designer_wing_entity",
            ]
        );
        assert_eq!((all.found, all.matching, all.flyable), (6, 6, 3));
        assert!(
            !all.entries
                .iter()
                .any(|e| e.name == "zz_rifle_entity" || e.name == "zz_bare_mesh")
        );

        let hawk = presented.entry_by_name("ZZA_zz_scout_frame_1_entity").unwrap();
        assert_eq!(hawk.label, "Zedland Hawk");
        assert_eq!(hawk.country.as_deref(), Some("ZZA"));
        let withheld = loc.clone().withholding("ZZA_zz_scout_frame_1", "the text is not recorded: Utility replaced localisation/english/zz_planes_l_english.yml, and what it dropped is not recorded");
        let designs = RecordedDesigns::from_pairs(
            "rev-withheld",
            [("zz_scout_frame_1".into(), "ZZA_zz_scout_frame_1_entity".into())],
            BTreeMap::new(),
            "english",
        );
        let withheld_index = RecordingIndex::build(designs, &layers, Some(&withheld));
        let withheld_input = PresentationInput::recorded(&layers, Some(&withheld), "english");
        let shown = PresentedCatalogue::build(&withheld_index, &withheld_input);
        assert_eq!(
            shown.entry_by_name("ZZA_zz_scout_frame_1_entity").unwrap().label,
            localisation::WITHHELD_TEXT,
            "a withheld country title is never passed over for the generic one"
        );

        let custom = presented.entry_by_name("zz_designer_wing_entity").unwrap();
        assert_eq!(custom.label, "Sky Scout Mk I");
        assert_eq!(custom.variants, vec!["Night Owl"]);
        assert_eq!(custom.origin, None);

        assert_eq!(
            all.refusals,
            vec![
                RefusalCount {
                    kind: RefusalKind::Unregistered,
                    label: "not registered by any descriptor",
                    count: 2,
                },
                RefusalCount {
                    kind: RefusalKind::NoGeometry,
                    label: "no geometry to draw",
                    count: 1,
                },
            ]
        );

        assert_eq!(names(&page(&presented, "ZEDLAND", 0, 10, None)), ["ZZA_zz_scout_frame_1_entity"]);
        assert_eq!(names(&page(&presented, "night owl", 0, 10, None)), ["zz_designer_wing_entity"]);
        assert_eq!(names(&page(&presented, "Ghost wing", 0, 10, None)), ["zz_ghost_wing_entity"]);
        assert_eq!(
            page(&presented, "designer", 0, 10, None).refusals,
            vec![RefusalCount {
                kind: RefusalKind::Unregistered,
                label: "not registered by any descriptor",
                count: 1,
            }]
        );

        let mut paged = Vec::new();
        for first in (0..all.matching).step_by(2) {
            let slice = page(&presented, "", first, 2, None);
            assert_eq!((slice.first, slice.matching), (first, all.matching));
            paged.extend(slice.entries.into_iter().map(|e| e.name));
        }
        assert_eq!(
            paged,
            all.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>()
        );
        assert_eq!(
            presented.page(&CatalogueQuery {
                query: String::new(),
                first: 0,
                count: 0,
                origin: None,
            }),
            Err(EMPTY_PAGE_REFUSAL)
        );
    }

    #[test]
    fn mod_stack_origins_separate_vanilla_dlc_mods_and_unregistered_designs() {
        content_reader_script::test_game::enter();
        let root = TempRoot::new("mod_stack");
        let vanilla_dir = root.write_folder("vanilla", SYNTHETIC_BASE);
        let dlc_dir = root.write_folder(
            "dlc",
            &[(
                "gfx/entities/zz_dlc_planes.asset",
                r#"entity = { name = "zz_dlc_wing_entity" pdxmesh = "zz_scout_mesh" }"#,
            )],
        );
        let mod_dir = root.write_folder(
            "mod",
            &[
                (
                    "gfx/entities/zz_mod_planes.asset",
                    r#"entity = { name = "zz_mod_wing_entity" pdxmesh = "zz_scout_mesh" }"#,
                ),
                ("gfx/models/zz_bomber.mesh", "mod-reskinned-mesh"),
            ],
        );
        let mut layers = ResolvedLayers::from_folders(&[
            (&vanilla_dir, &[][..]),
            (&dlc_dir, &[][..]),
            (&mod_dir, &[][..]),
        ])
        .unwrap();
        layers.layers[0].role = LayerRole::Vanilla;
        layers.layers[1].role = LayerRole::Dlc;
        let loc = localisation::read(&layers, "english").unwrap();

        let designs = RecordedDesigns::from_pairs(
            "rev-mod-stack",
            [
                "zz_light_wing_entity",
                "zz_reskin_wing_entity",
                "zz_dlc_wing_entity",
                "zz_mod_wing_entity",
                "zz_unregistered_wing_entity",
            ]
            .map(|model| ("zz_scout_frame_1".to_owned(), model.to_owned())),
            BTreeMap::from([("test2".to_owned(), "Skyline Wings".to_owned())]),
            "l_english",
        );

        let index = RecordingIndex::build(designs, &layers, Some(&loc));
        let presented =
            PresentedCatalogue::build(&index, &PresentationInput::recorded(&layers, Some(&loc), "english"));
        let all = page(&presented, "", 0, 100, None);

        let game = Origin::Game { dlc: None };
        let skyline = Origin::Mod {
            id: "test2".into(),
            name: "Skyline Wings".into(),
        };
        let origin_of = |name: &str| {
            all.entries
                .iter()
                .find(|entry| entry.name == name)
                .unwrap()
                .origin
                .clone()
        };
        assert_eq!(origin_of("zz_light_wing_entity"), Some(game.clone()));
        assert_eq!(
            origin_of("zz_dlc_wing_entity"),
            Some(Origin::Game {
                dlc: Some("test1".into()),
            })
        );
        assert_eq!(origin_of("zz_mod_wing_entity"), Some(skyline.clone()));
        assert_eq!(origin_of("zz_reskin_wing_entity"), Some(skyline.clone()));
        assert_eq!(origin_of("zz_unregistered_wing_entity"), None);
        assert_eq!(
            all.origins,
            vec![
                OriginCount { origin: game, count: 4 },
                OriginCount { origin: skyline, count: 2 },
            ]
        );

        let game_only = page(&presented, "", 0, 100, Some(OriginFilter::Game));
        assert_eq!(game_only.found, 8);
        assert_eq!(game_only.matching, 4);
        assert!(game_only.entries.iter().any(|e| e.name == "zz_dlc_wing_entity"));
        assert!(!game_only.entries.iter().any(|e| e.name == "zz_mod_wing_entity"));

        let mod_only = page(
            &presented,
            "",
            0,
            100,
            Some(OriginFilter::Mod("test2".into())),
        );
        assert_eq!(
            names(&mod_only),
            ["zz_reskin_wing_entity", "zz_mod_wing_entity"]
        );

        let dlc_as_mod = page(
            &presented,
            "",
            0,
            100,
            Some(OriginFilter::Mod("test1".into())),
        );
        assert_eq!((dlc_as_mod.matching, dlc_as_mod.origins.len()), (0, 2));

        let searched = page(&presented, "reskin", 0, 100, None);
        assert_eq!(
            searched
                .origins
                .iter()
                .map(|o| o.count)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
    }

    #[test]
    fn visual_mod_and_language_changes_invalidate_presented_index_without_rescanning() {
        content_reader_script::test_game::enter();
        let root = TempRoot::new("visual_invalidation");
        let game_dir = root.write_folder("game", SYNTHETIC_BASE);
        let user_dir = root.0.join("user");
        let cache_dir = root.0.join("cache");
        std::fs::create_dir_all(&user_dir).unwrap();
        std::fs::create_dir_all(&cache_dir).unwrap();
        root.write_visual_mod(
            &user_dir,
            "SkyPaint",
            &[("gfx/models/zz_bomber.mesh", "painted-mesh")],
        );
        root.write_visual_mod(
            &user_dir,
            "BrokenPaint",
            &[(
                "gfx/entities/zz_planes.asset",
                r#"entity = { name = "zz_light_wing_entity" pdxmesh = "zz_scout_mesh" state = { name = idle animation_speed = 0 } }
                   entity = { name = "zz_reskin_wing_entity" }
                   entity = { name = "zz_mod_only_entity" pdxmesh = "zz_scout_mesh" }"#,
            )],
        );

        let mut base_layers = ResolvedLayers::from_folders(&[(&game_dir, &[][..])]).unwrap();
        base_layers.layers[0].role = LayerRole::Vanilla;
        let loc_en = localisation::read(&base_layers, "english").unwrap();
        let loc_fr = localisation::read(&base_layers, "french").unwrap();

        let designs = RecordedDesigns::from_pairs(
            "rev-visual",
            [
                "zz_light_wing_entity",
                "zz_reskin_wing_entity",
                "ZZA_zz_scout_frame_1_entity",
                "zz_mod_only_entity",
            ]
            .map(|model| ("zz_scout_frame_1".to_owned(), model.to_owned())),
            BTreeMap::new(),
            "l_english",
        );
        let recording_index = Arc::new(RecordingIndex::build(designs, &base_layers, Some(&loc_en)));
        let mut cache = CatalogueCache::new();
        cache.install_recording(Arc::clone(&recording_index));

        let plain_input = PresentationInput::recorded(&base_layers, Some(&loc_en), "english");
        let first = cache.get_or_build_presented(&recording_index, &plain_input);
        assert_eq!(cache.presented_builds(), 1);
        assert_eq!(
            first.entry_by_name("zz_reskin_wing_entity").unwrap().origin,
            Some(Origin::Game { dlc: None })
        );
        assert_eq!(
            first.entry_by_name("ZZA_zz_scout_frame_1_entity").unwrap().label,
            "Zedland Hawk"
        );

        let hit = cache.get_or_build_presented(&recording_index, &plain_input);
        assert_eq!(cache.presented_builds(), 1);
        assert!(Arc::ptr_eq(&first, &hit));

        let options = ResolveOptions {
            game_dir,
            user_dir,
            cache_dir,
        };
        let cancel = AtomicBool::new(false);
        let recorded_mods: Vec<RecordedMod> = Vec::new();
        let sky_choice = Choice {
            id: "mod/SkyPaint.mod".into(),
            name: "SkyPaint".into(),
        };
        let mut sky_layers = base_layers.clone();
        let sky_plan = visual::apply(
            &mut sky_layers,
            &options,
            std::slice::from_ref(&sky_choice),
            &recorded_mods,
            &cancel,
        )
        .unwrap();
        let sky_keys = vec![VisualModKey {
            id: sky_choice.id.clone(),
            name: sky_choice.name.clone(),
        }];
        let sky_input = PresentationInput {
            layers: &sky_layers,
            localisation: Some(&loc_en),
            language: "english",
            visual_mods: &sky_keys,
            visual_revision: &sky_plan.revision,
            visual_warnings: &sky_plan.warnings,
        };
        assert!(!cache.is_valid(&sky_input.version("rev-visual")));
        let painted = cache.get_or_build_presented(&recording_index, &sky_input);
        assert_eq!(cache.presented_builds(), 2);
        assert!(matches!(
            painted.entry_by_name("zz_reskin_wing_entity").unwrap().origin,
            Some(Origin::Mod { ref name, .. }) if name == "SkyPaint"
        ));
        assert_eq!(
            painted.entry_by_name("zz_light_wing_entity").unwrap().origin,
            Some(Origin::Game { dlc: None })
        );

        let broken_choice = Choice {
            id: "mod/BrokenPaint.mod".into(),
            name: "BrokenPaint".into(),
        };
        let mut broken_layers = base_layers.clone();
        let broken_plan = visual::apply(
            &mut broken_layers,
            &options,
            std::slice::from_ref(&broken_choice),
            &recorded_mods,
            &cancel,
        )
        .unwrap();
        let broken_keys = vec![VisualModKey {
            id: broken_choice.id.clone(),
            name: broken_choice.name.clone(),
        }];
        let broken_input = PresentationInput {
            layers: &broken_layers,
            localisation: Some(&loc_en),
            language: "english",
            visual_mods: &broken_keys,
            visual_revision: &broken_plan.revision,
            visual_warnings: &broken_plan.warnings,
        };
        let recovered = cache.get_or_build_presented(&recording_index, &broken_input);
        assert_eq!(cache.presented_builds(), 3);
        for name in ["zz_light_wing_entity", "ZZA_zz_scout_frame_1_entity"] {
            let entry = recovered.entry_by_name(name).unwrap();
            assert_eq!(entry.refusal, None, "{name}");
            assert_eq!(entry.origin, Some(Origin::Game { dlc: None }), "{name}");
        }
        assert_eq!(
            recovered
                .entry_by_name("zz_reskin_wing_entity")
                .unwrap()
                .refusal
                .as_ref()
                .map(|r| r.kind),
            Some(RefusalKind::NoGeometry)
        );
        assert_eq!(
            recovered
                .entry_by_name("zz_ghost_wing_entity")
                .unwrap()
                .refusal
                .as_ref()
                .map(|r| r.kind),
            Some(RefusalKind::Unregistered)
        );
        assert!(matches!(
            recovered.entry_by_name("zz_mod_only_entity").unwrap().origin,
            Some(Origin::Mod { ref name, .. }) if name == "BrokenPaint"
        ));
        assert_eq!(
            recovered.entry_by_name("zz_mod_only_entity").unwrap().refusal,
            None
        );

        let french_input = PresentationInput {
            layers: &sky_layers,
            localisation: Some(&loc_fr),
            language: "french",
            visual_mods: &sky_keys,
            visual_revision: &sky_plan.revision,
            visual_warnings: &sky_plan.warnings,
        };
        let french = cache.get_or_build_presented(&recording_index, &french_input);
        assert_eq!(cache.presented_builds(), 4);
        assert_eq!(
            french.entry_by_name("ZZA_zz_scout_frame_1_entity").unwrap().label,
            "Faucon Zed"
        );
        assert_eq!(
            names(&page(&french, "faucon", 0, 10, None)),
            ["ZZA_zz_scout_frame_1_entity"]
        );

        let back_to_plain = cache.get_or_build_presented(&recording_index, &plain_input);
        assert_eq!(cache.presented_builds(), 5);
        assert_eq!(
            back_to_plain
                .entry_by_name("zz_reskin_wing_entity")
                .unwrap()
                .origin,
            Some(Origin::Game { dlc: None })
        );
        assert_eq!(
            back_to_plain
                .entry_by_name("zz_mod_only_entity")
                .unwrap()
                .refusal
                .as_ref()
                .map(|r| r.kind),
            Some(RefusalKind::Unregistered)
        );
        assert_eq!(
            back_to_plain
                .entry_by_name("zz_mod_only_entity")
                .unwrap()
                .origin,
            None
        );
        assert!(cache
            .recording("rev-visual", recording_index.recorded_stack_key())
            .is_some());
    }
}
