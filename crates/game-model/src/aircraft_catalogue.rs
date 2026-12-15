use std::collections::{BTreeMap, BTreeSet};

pub const EMPTY_PAGE_REFUSAL: &str = "An aircraft catalogue page needs at least one entry";
pub const FALLBACK_LABEL: &str = "Model";
pub const UNKNOWN_ORIGIN_TEXT: &str = "Source unknown";
pub const UNKNOWN_ORIGIN_TOOLTIP: &str = "No game or mod file registers this model";
pub const CATALOGUE_INCOMPLETE_NOTE: &str = "Some game files couldn’t be read, so this list may be incomplete.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtSource {
    CurrentInstallation,
}

impl ArtSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::CurrentInstallation => "Current game installation",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OriginFilter {
    Game,
    Modded,
    Mod(String),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    Game { dlc: Option<String> },
    Mod { id: String, name: String },
}

impl Origin {
    pub fn same_tab(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Game { .. }, Self::Game { .. }) => true,
            (Self::Mod { id, .. }, Self::Mod { id: other, .. }) => id == other,
            _ => false,
        }
    }

    pub fn matches(&self, filter: &OriginFilter) -> bool {
        match (self, filter) {
            (Self::Game { .. }, OriginFilter::Game) => true,
            (Self::Mod { .. }, OriginFilter::Modded) => true,
            (Self::Mod { id, .. }, OriginFilter::Mod(wanted)) => id == wanted,
            _ => false,
        }
    }

    pub fn filter(&self) -> OriginFilter {
        match self {
            Self::Game { .. } => OriginFilter::Game,
            Self::Mod { id, .. } => OriginFilter::Mod(id.clone()),
        }
    }

    pub fn tab_label(&self) -> &str {
        match self {
            Self::Game { .. } => "Vanilla",
            Self::Mod { name, .. } => name.as_str(),
        }
    }

    pub fn dlc(&self) -> Option<&str> {
        match self {
            Self::Game { dlc } => dlc.as_deref(),
            Self::Mod { .. } => None,
        }
    }

    pub fn source_text(&self) -> (&str, Option<String>) {
        match self {
            Self::Game { dlc: Some(dlc) } => ("Vanilla", Some(format!("From the {dlc} DLC"))),
            Self::Game { dlc: None } => ("Vanilla", None),
            Self::Mod { name, .. } => (name.as_str(), None),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OriginCount {
    pub origin: Origin,
    pub count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AircraftKind {
    Entity,
    Mesh,
    Unregistered,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reference {
    Pool {
        bucket: String,
        equipment: String,
        file: String,
    },
    Ladder {
        key: String,
        prefix: Option<String>,
    },
    Design {
        equipment: String,
    },
    CloneOf {
        of: String,
    },
    ClonedBy {
        by: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RefusalKind {
    Unregistered,
    Declaration,
    NoGeometry,
    OutsideReplay,
}

impl RefusalKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unregistered => "not registered by any descriptor",
            Self::Declaration => "a declaration it uses cannot be played",
            Self::NoGeometry => "no geometry to draw",
            Self::OutsideReplay => "installed mod, not in this replay",
        }
    }

    pub fn picker_text(self) -> &'static str {
        match self {
            Self::Declaration => "Can’t be flown: BattlePlan can’t read this model.",
            Self::Unregistered | Self::NoGeometry => "Can’t be flown: its 3D model is missing.",
            Self::OutsideReplay => "Not in this replay’s mod stack",
        }
    }

    pub fn is_unreadable(self) -> bool {
        matches!(self, Self::Declaration)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub kind: RefusalKind,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusalCount {
    pub kind: RefusalKind,
    pub label: &'static str,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusalSummary {
    pub total: u32,
    pub missing_model: u32,
    pub unreadable: u32,
    pub tooltip: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordedDesign {
    pub equipment: String,
    pub model: String,
    pub variants: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VisualModKey {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PresentationVersion {
    pub recording_revision: String,
    pub content_stack_key: [u8; 32],
    pub visual_mods: Vec<VisualModKey>,
    pub visual_revision: String,
    pub language: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AircraftEntry {
    pub name: String,
    pub kind: AircraftKind,
    pub label: String,
    pub titles: Vec<String>,
    pub variants: Vec<String>,
    pub country: Option<String>,
    pub references: Vec<Reference>,
    pub refusal: Option<Refusal>,
    pub origin: Option<Origin>,
}

impl AircraftEntry {
    pub fn is_flyable(&self) -> bool {
        self.refusal.is_none()
    }

    pub fn is_from(&self, origin: &Origin) -> bool {
        self.origin
            .as_ref()
            .is_some_and(|known| known.same_tab(origin))
    }

    pub fn matches_origin(&self, filter: &OriginFilter) -> bool {
        match (&self.origin, filter) {
            (None, OriginFilter::Unknown) => true,
            (Some(known), filter) => known.matches(filter),
            _ => false,
        }
    }

    pub fn also_titles(&self) -> &[String] {
        if self.titles.len() > 1 {
            &self.titles[1..]
        } else {
            &[]
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogueQuery {
    pub query: String,
    pub first: u32,
    pub count: u32,
    pub origin: Option<OriginFilter>,
}

impl CatalogueQuery {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.count == 0 {
            return Err(EMPTY_PAGE_REFUSAL);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CataloguePage {
    pub version: PresentationVersion,
    pub art_source: ArtSource,
    pub matching: u32,
    pub found: u32,
    pub flyable: u32,
    pub first: u32,
    pub entries: Vec<AircraftEntry>,
    pub refusals: Vec<RefusalCount>,
    pub origins: Vec<OriginCount>,
    pub warnings: Vec<String>,
}

impl CataloguePage {
    pub fn refused_count(&self) -> u32 {
        self.matching.saturating_sub(self.flyable)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ListedEntry {
    entry: AircraftEntry,
    search: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogueIndex {
    version: PresentationVersion,
    art_source: ArtSource,
    entries: Vec<ListedEntry>,
    origins: Vec<Origin>,
    warnings: Vec<String>,
}

impl CatalogueIndex {
    pub fn new(
        version: PresentationVersion,
        entries: Vec<AircraftEntry>,
        available_origins: Vec<Origin>,
        warnings: Vec<String>,
    ) -> Self {
        let mut listed: Vec<ListedEntry> = entries
            .into_iter()
            .map(|entry| ListedEntry {
                search: search_text(&entry),
                entry,
            })
            .collect();
        listed.sort_by_cached_key(|item| {
            let entry = &item.entry;
            let shown = entry
                .titles
                .first()
                .cloned()
                .unwrap_or_else(|| readable_name(&entry.name));
            (entry.refusal.is_some(), shown.to_lowercase(), entry.name.clone())
        });
        let origins = listed_origins(&available_origins)
            .into_iter()
            .filter(|origin| listed.iter().any(|item| item.entry.is_from(origin)))
            .collect();
        let mut dedup_warnings = Vec::new();
        let mut seen = BTreeSet::new();
        for warning in warnings {
            if seen.insert(warning.clone()) {
                dedup_warnings.push(warning);
            }
        }
        Self {
            version,
            art_source: ArtSource::CurrentInstallation,
            entries: listed,
            origins,
            warnings: dedup_warnings,
        }
    }

    pub fn version(&self) -> &PresentationVersion {
        &self.version
    }

    pub fn art_source(&self) -> ArtSource {
        self.art_source
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn flyable_count(&self) -> u32 {
        count(self.entries.iter().filter(|item| item.entry.is_flyable()).count())
    }

    pub fn origins(&self) -> &[Origin] {
        &self.origins
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn entry_by_name(&self, name: &str) -> Option<&AircraftEntry> {
        self.entries
            .iter()
            .find(|item| item.entry.name == name)
            .map(|item| &item.entry)
    }

    pub fn entries(&self) -> impl Iterator<Item = &AircraftEntry> {
        self.entries.iter().map(|item| &item.entry)
    }

    pub fn page(&self, query: &CatalogueQuery) -> Result<CataloguePage, &'static str> {
        query.validate()?;
        let needle = query.query.trim().to_lowercase();
        let searched: Vec<&ListedEntry> = self
            .entries
            .iter()
            .filter(|item| needle.is_empty() || item.search.contains(&needle))
            .collect();
        let found = count(searched.len());
        let origins = self
            .origins
            .iter()
            .map(|origin| OriginCount {
                origin: origin.clone(),
                count: count(searched.iter().filter(|item| item.entry.is_from(origin)).count()),
            })
            .collect();
        let filtered: Vec<&ListedEntry> = searched
            .into_iter()
            .filter(|item| {
                query
                    .origin
                    .as_ref()
                    .is_none_or(|filter| item.entry.matches_origin(filter))
            })
            .collect();
        let matching = count(filtered.len());
        let mut refusal_map = BTreeMap::new();
        let mut refused_total: u32 = 0;
        for refusal in filtered
            .iter()
            .filter_map(|item| item.entry.refusal.as_ref())
        {
            *refusal_map.entry(refusal.kind).or_insert(0_u32) += 1;
            refused_total = refused_total.saturating_add(1);
        }
        let refusals = refusal_map
            .into_iter()
            .map(|(kind, count)| RefusalCount {
                kind,
                label: kind.label(),
                count,
            })
            .collect();
        let entries = filtered
            .iter()
            .skip(query.first as usize)
            .take(query.count as usize)
            .map(|item| item.entry.clone())
            .collect();
        Ok(CataloguePage {
            version: self.version.clone(),
            art_source: self.art_source,
            matching,
            found,
            flyable: matching.saturating_sub(refused_total),
            first: query.first,
            entries,
            refusals,
            origins,
            warnings: self.warnings.clone(),
        })
    }
}

pub fn readable_name(name: &str) -> String {
    let mut base = name;
    while let Some(len) = ["_entity", "-entity", "_mesh", "-mesh"]
        .iter()
        .find(|suffix| base.to_ascii_lowercase().ends_with(*suffix))
        .map(|suffix| base.len() - suffix.len())
    {
        base = &base[..len];
    }
    base.split(|ch: char| matches!(ch, '_' | '-' | '.') || ch.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn model_label(name: &str) -> String {
    let words = readable_name(name);
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => {
            let mut out = String::with_capacity(words.len());
            for ch in first.to_uppercase() {
                out.push(ch);
            }
            out.push_str(chars.as_str());
            out
        }
        None => FALLBACK_LABEL.to_owned(),
    }
}

pub fn primary_label(name: &str, titles: &[String]) -> String {
    titles
        .first()
        .cloned()
        .unwrap_or_else(|| model_label(name))
}

fn is_country_tag(value: &str) -> bool {
    value.len() == 3
        && value
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

pub fn country_tag(references: &[Reference]) -> Option<String> {
    for reference in references {
        if let Reference::Ladder {
            prefix: Some(prefix),
            ..
        } = reference
            && is_country_tag(prefix)
        {
            return Some(prefix.clone());
        }
    }
    for reference in references {
        if let Reference::Pool { bucket, .. } = reference
            && is_country_tag(bucket)
        {
            return Some(bucket.clone());
        }
    }
    None
}

pub fn search_text(entry: &AircraftEntry) -> String {
    let mut text = entry.name.clone();
    text.push('\n');
    text.push_str(&readable_name(&entry.name));
    text.push('\n');
    text.push_str(&entry.titles.join(" / "));
    for variant in &entry.variants {
        text.push('\n');
        text.push_str(variant);
    }
    for reference in &entry.references {
        let parts: &[&str] = match reference {
            Reference::Pool {
                bucket, equipment, ..
            } => &[bucket, equipment],
            Reference::Ladder { key, prefix } => &[key, prefix.as_deref().unwrap_or_default()],
            Reference::Design { equipment } => &[equipment],
            Reference::CloneOf { of } => &[of],
            Reference::ClonedBy { by } => &[by],
        };
        for part in parts {
            text.push('\n');
            text.push_str(part);
        }
    }
    text.to_lowercase()
}

pub fn pick_origin<'a>(origins: impl IntoIterator<Item = &'a Origin>) -> Option<Origin> {
    let found: Vec<&Origin> = origins.into_iter().collect();
    let find = |wanted: fn(&Origin) -> bool| found.iter().copied().find(|origin| wanted(origin));
    find(|origin| matches!(origin, Origin::Mod { .. }))
        .or_else(|| find(|origin| matches!(origin, Origin::Game { dlc: Some(_) })))
        .or_else(|| found.first().copied())
        .cloned()
}

pub fn listed_origins(layer_origins: &[Origin]) -> Vec<Origin> {
    let game = layer_origins
        .iter()
        .any(|origin| matches!(origin, Origin::Game { .. }))
        .then_some(Origin::Game { dlc: None });
    let mods = layer_origins.iter().enumerate().filter_map(|(at, origin)| {
        let first = layer_origins[..at]
            .iter()
            .all(|earlier| !earlier.same_tab(origin));
        (matches!(origin, Origin::Mod { .. }) && first).then(|| origin.clone())
    });
    game.into_iter().chain(mods).collect()
}

pub fn refusal_summary(refusals: &[RefusalCount]) -> Option<RefusalSummary> {
    let counted: Vec<&RefusalCount> = refusals.iter().filter(|item| item.count > 0).collect();
    let total: u32 = counted.iter().map(|item| item.count).sum();
    if total == 0 {
        return None;
    }
    let unreadable: u32 = counted
        .iter()
        .filter(|item| item.kind.is_unreadable())
        .map(|item| item.count)
        .sum();
    let missing_model = total.saturating_sub(unreadable);
    let mut tooltip_lines = Vec::new();
    if missing_model > 0 {
        tooltip_lines.push(format!("{missing_model} with a missing 3D model"));
    }
    if unreadable > 0 {
        tooltip_lines.push(format!("{unreadable} that BattlePlan can’t read"));
    }
    let detail = counted
        .iter()
        .map(|item| format!("{}: {}", item.count, item.label))
        .collect::<Vec<_>>()
        .join("\n");
    Some(RefusalSummary {
        total,
        missing_model,
        unreadable,
        tooltip: tooltip_lines.join("\n"),
        detail,
    })
}

pub fn normalize_language(language: &str) -> String {
    let trimmed = language.trim();
    let stripped = trimmed.strip_prefix("l_").unwrap_or(trimmed);
    if stripped.is_empty() {
        "english".to_owned()
    } else {
        stripped.to_owned()
    }
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(language: &str) -> PresentationVersion {
        PresentationVersion {
            recording_revision: "rev-1".to_owned(),
            content_stack_key: [7; 32],
            visual_mods: Vec::new(),
            visual_revision: String::new(),
            language: normalize_language(language),
        }
    }

    fn entry(
        name: &str,
        titles: &[&str],
        references: Vec<Reference>,
        refusal: Option<Refusal>,
        origin: Option<Origin>,
    ) -> AircraftEntry {
        let titles: Vec<String> = titles.iter().map(|t| (*t).to_owned()).collect();
        let label = primary_label(name, &titles);
        let country = country_tag(&references);
        AircraftEntry {
            name: name.to_owned(),
            kind: AircraftKind::Entity,
            label,
            titles,
            variants: Vec::new(),
            country,
            references,
            refusal,
            origin,
        }
    }

    #[test]
    fn names_labels_country_tags_and_language_normalisation_follow_catalogue_rules() {
        assert_eq!(readable_name("ZZA_zz_scout_1_entity"), "ZZA zz scout 1");
        assert_eq!(readable_name("zz_glider-mesh_entity"), "zz glider");
        assert_eq!(model_label("zz_light_scout_entity"), "Zz light scout");
        assert_eq!(model_label("_entity"), FALLBACK_LABEL);
        assert_eq!(primary_label("zz_scout_entity", &["Sky Hawk".into()]), "Sky Hawk");
        assert_eq!(primary_label("zz_scout_entity", &[]), "Zz scout");
        assert_eq!(
            country_tag(&[
                Reference::Pool {
                    bucket: "ZZB".into(),
                    equipment: "zz_scout".into(),
                    file: "00_zz.txt".into(),
                },
                Reference::Ladder {
                    key: "zz_scout".into(),
                    prefix: Some("ZZA".into()),
                },
            ]),
            Some("ZZA".into())
        );
        assert_eq!(
            country_tag(&[Reference::Pool {
                bucket: "ZZB".into(),
                equipment: "zz_scout".into(),
                file: "00_zz.txt".into(),
            }]),
            Some("ZZB".into())
        );
        assert_eq!(
            country_tag(&[Reference::Pool {
                bucket: "default".into(),
                equipment: "zz_scout".into(),
                file: "00_zz.txt".into(),
            }]),
            None
        );
        assert_eq!(normalize_language("l_english"), "english");
        assert_eq!(normalize_language("  french "), "french");
        assert_eq!(normalize_language(""), "english");
    }

    #[test]
    fn origin_precedence_and_tab_order_keep_game_first_and_mods_in_load_order() {
        let game = Origin::Game { dlc: None };
        let dlc = Origin::Game { dlc: Some("Sky Pack".into()) };
        let mod_a = Origin::Mod { id: "mod-a".into(), name: "Aero A".into() };
        let mod_b = Origin::Mod { id: "mod-b".into(), name: "Aero B".into() };
        assert_eq!(pick_origin([&game, &dlc]), Some(dlc.clone()));
        assert_eq!(pick_origin([&dlc, &mod_a, &game]), Some(mod_a.clone()));
        assert_eq!(pick_origin([&game]), Some(game.clone()));
        assert_eq!(pick_origin(std::iter::empty::<&Origin>()), None);
        assert_eq!(
            listed_origins(&[
                dlc,
                mod_b.clone(),
                game.clone(),
                mod_a.clone(),
                Origin::Mod { id: "mod-b".into(), name: "Aero B Dup".into() },
            ]),
            vec![game, mod_b, mod_a]
        );
    }

    #[test]
    fn index_runs_search_then_origin_counts_then_refusal_counts_then_paging() {
        let game = Origin::Game { dlc: None };
        let dlc = Origin::Game { dlc: Some("Pack One".into()) };
        let mod_a = Origin::Mod { id: "mod-a".into(), name: "Cloud Mod".into() };
        let index = CatalogueIndex::new(
            version("l_english"),
            vec![
                entry(
                    "zz_zebra_entity",
                    &["Zebra Jet"],
                    vec![Reference::Ladder { key: "zz_jet".into(), prefix: Some("ZZA".into()) }],
                    None,
                    Some(game.clone()),
                ),
                entry(
                    "zz_alpha_entity",
                    &["Alpha Scout"],
                    vec![Reference::Design { equipment: "zz_scout".into() }],
                    None,
                    Some(dlc),
                ),
                entry(
                    "zz_cloud_entity",
                    &["Cloud Hawk"],
                    vec![Reference::Pool { bucket: "ZZB".into(), equipment: "zz_hawk".into(), file: "00.txt".into() }],
                    None,
                    Some(mod_a.clone()),
                ),
                entry(
                    "zz_ghost_entity",
                    &["Alpha Ghost"],
                    vec![Reference::Design { equipment: "zz_scout".into() }],
                    Some(Refusal { kind: RefusalKind::NoGeometry, reason: "it names no pdxmesh".into() }),
                    Some(mod_a.clone()),
                ),
                entry(
                    "zz_missing_entity",
                    &["Alpha Missing"],
                    vec![Reference::Design { equipment: "zz_scout".into() }],
                    Some(Refusal { kind: RefusalKind::Unregistered, reason: "no descriptor registers it".into() }),
                    None,
                ),
            ],
            vec![game.clone(), mod_a.clone()],
            vec!["warn one".into(), "warn one".into(), "warn two".into()],
        );

        assert_eq!(
            index.page(&CatalogueQuery { query: String::new(), first: 0, count: 0, origin: None }),
            Err(EMPTY_PAGE_REFUSAL)
        );
        assert_eq!(index.warnings(), &["warn one", "warn two"]);

        let all = index
            .page(&CatalogueQuery { query: String::new(), first: 0, count: 10, origin: None })
            .unwrap();
        assert_eq!(
            all.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["zz_alpha_entity", "zz_cloud_entity", "zz_zebra_entity", "zz_ghost_entity", "zz_missing_entity"]
        );
        assert_eq!((all.found, all.matching, all.flyable, all.refused_count()), (5, 5, 3, 2));
        assert_eq!(
            all.origins,
            vec![
                OriginCount { origin: game.clone(), count: 2 },
                OriginCount { origin: mod_a.clone(), count: 2 },
            ]
        );

        let sources = |source| {
            index.page(&CatalogueQuery { query: String::new(), first: 0, count: 10, origin: Some(source) }).unwrap()
                .entries.iter().map(|entry| entry.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(sources(OriginFilter::Game), ["zz_alpha_entity", "zz_zebra_entity"]);
        assert_eq!(sources(OriginFilter::Modded), ["zz_cloud_entity", "zz_ghost_entity"]);
        assert_eq!(sources(OriginFilter::Unknown), ["zz_missing_entity"]);

        let alpha_mod = index
            .page(&CatalogueQuery {
                query: "  ALPHA ".into(),
                first: 0,
                count: 10,
                origin: Some(OriginFilter::Mod("mod-a".into())),
            })
            .unwrap();
        assert_eq!(alpha_mod.found, 3);
        assert_eq!(alpha_mod.matching, 1);
        assert_eq!(alpha_mod.flyable, 0);
        assert_eq!(
            alpha_mod.origins,
            vec![
                OriginCount { origin: game, count: 1 },
                OriginCount { origin: mod_a, count: 1 },
            ]
        );
        assert_eq!(
            alpha_mod.refusals,
            vec![RefusalCount {
                kind: RefusalKind::NoGeometry,
                label: "no geometry to draw",
                count: 1,
            }]
        );
        assert_eq!(alpha_mod.entries.len(), 1);
        assert_eq!(alpha_mod.entries[0].name, "zz_ghost_entity");

        let slice = index
            .page(&CatalogueQuery { query: String::new(), first: 2, count: 2, origin: None })
            .unwrap();
        assert_eq!(slice.first, 2);
        assert_eq!(slice.matching, 5);
        assert_eq!(
            slice.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["zz_zebra_entity", "zz_ghost_entity"]
        );

        let summary = refusal_summary(&all.refusals).unwrap();
        assert_eq!((summary.total, summary.missing_model, summary.unreadable), (2, 2, 0));
        assert_eq!(summary.tooltip, "2 with a missing 3D model");
    }
}
