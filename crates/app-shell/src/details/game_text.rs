use std::collections::BTreeMap;
use std::sync::Arc;

use dashboard_base::catalogue::Catalogue;
use dashboard_base::products::game_text::{GameRun, runs};
use dashboard_effects::ScriptedEffects;
use dashboard_effects::effect_description::{Context, Description, project_output_description, technology_description};
use replay_data::rows::TableId;
use replay_frame::frame::DecodedFrame;

pub const NO_CONTENT: &str = "the recording holds no content facts to describe effects from";

pub struct Text {
    pub catalogue: Arc<Catalogue>,
    pub projects: Result<Arc<content_reader_military::special_projects::Catalog>, String>,
    tables: Option<engine_executable::executable_tables::Tables>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Described {
    pub runs: Vec<GameRun>,
    pub withheld: BTreeMap<String, usize>,
}

impl From<Description> for Described {
    fn from(mut description: Description) -> Self {
        let runs = runs(&description.text).unwrap_or_else(|why| {
            *description.refusals.entry(why).or_default() += 1;
            Vec::new()
        });
        Self { runs, withheld: description.refusals }
    }
}

pub fn of(facts: &dataset::Facts) -> Result<Arc<Text>, String> {
    let stack = recording_facts::RecordedStack::of(&facts.definitions).ok_or(NO_CONTENT)?;
    let built = stack.kept(|| build(&stack)).ok_or(NO_CONTENT)?;
    match &*built {
        Ok(text) => Ok(Arc::clone(text)),
        Err(why) => Err(why.clone()),
    }
}

fn build(stack: &recording_facts::RecordedStack) -> Result<Arc<Text>, String> {
    engine_executable::executable_tables::scope(stack.tables, || {
        let sprites = stack.content.layers.artwork("interface sprites", content_reader_gfx::gfx::read).unwrap_or_default();
        let catalogue = Catalogue::from_parts(
            Arc::clone(&stack.content),
            dashboard_core::presentation::Presentation::default(),
            Arc::clone(&stack.localisation),
            sprites,
            Vec::new(),
            Vec::new(),
            stack.language.clone(),
            Err(NO_CONTENT.to_owned()),
            Some(dashboard_effects::effect_describer),
        );
        let projects = content_reader_military::special_projects::Catalog::cached(&stack.content.layers);
        Ok(Arc::new(Text { catalogue: Arc::new(catalogue), projects, tables: stack.tables }))
    })
}

pub fn technology_tables() -> Vec<TableId> {
    let mut tables: Vec<TableId> = dashboard_effects::effect_description::recorded_tables()
        .chain([
            TableId::TechnologyDefinitions,
            TableId::ResearchTechnologies,
            TableId::SimulationFeatures,
            TableId::CountryAppearance,
            TableId::LexicalTokens,
            TableId::CountryLinks,
            TableId::RaidFacilities,
            TableId::Provinces,
        ])
        .collect();
    tables.sort_unstable();
    tables.dedup();
    tables
}

pub fn scoped<T>(text: &Text, run: impl FnOnce() -> T) -> T {
    engine_executable::executable_tables::scope(text.tables, run)
}

impl Text {
    fn described(&self, frame: &DecodedFrame, slot: u32, source: &str, describe: impl FnOnce(&Context<'_, '_>) -> Description) -> Described {
        let catalogue = &self.catalogue;
        let made = engine_executable::executable_tables::scope(self.tables, || -> Result<Description, String> {
            let scripted = catalogue.scripted_content()?;
            let text = dashboard_text::triggers::inputs::unrecorded(|| dashboard_text::scripted_text::ScriptedText::new(frame, &catalogue.localisation, scripted, slot));
            let cache = scripted.effects()?;
            let context = Context::new(&text, &catalogue.localisation, slot, source, cache.view(None)).with_entity_links();
            Ok(describe(&context))
        });
        match made {
            Ok(description) => description.into(),
            Err(why) => Described { runs: Vec::new(), withheld: BTreeMap::from([(why, 1)]) },
        }
    }

    pub fn technology(&self, frame: &DecodedFrame, slot: u32, token: &str, database_index: Option<i32>) -> Described {
        self.described(frame, slot, "technology effects", |context| technology_description(token, database_index, context, slot))
    }

    pub fn project_output(&self, frame: &DecodedFrame, slot: u32, at: ProjectAt, output: &content_reader_military::special_projects::Output) -> Described {
        self.described(frame, slot, "special-project output", |context| project_output_description(output, context, at.owner, at.local, at.scientist, at.facility))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectAt {
    pub owner: u32,
    pub local: u32,
    pub scientist: Result<Option<u32>, String>,
    pub facility: Result<Option<(u32, u32)>, String>,
}
