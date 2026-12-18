use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use content_reader_equipment_graphics::equipment_graphics::{self, aircraft};
use content_reader_key_names::{country_tags, equipment};
use content_reader_map::terrain;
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
        let equipment = equipment::Database::shared_complete(&base_layers, content_reader_defines::defines::read).unwrap_or_else(|why| {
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

    let equipment = equipment::Database::for_aircraft_catalogue(layers, content_reader_defines::defines::read)?;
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


    pub fn install_presented(&mut self, presented: Arc<PresentedCatalogue>) {
        self.presented = Some(presented);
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
