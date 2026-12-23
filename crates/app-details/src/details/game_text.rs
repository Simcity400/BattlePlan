use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use content_reader_key_names::characters::ScientistVisibilityTemplate;
use dashboard_base::catalogue::Catalogue;
use dashboard_base::products::game_text::{GameRun, runs};
use dashboard_effects::ScriptedEffects;
use dashboard_effects::effect_description::{Context, Description, IterationScopes, project_iteration_description, project_output_description, technology_description};
use dashboard_text::triggers::{Eval, Evaluator, Scope, Scopes};
use replay_data::rows::TableId;
use replay_frame::frame::DecodedFrame;

use crate::io::Reader;

pub const NO_CONTENT: &str = "the recording holds no content facts to describe effects from";

type Templates = Result<Arc<Vec<ScientistVisibilityTemplate>>, String>;

pub struct Text {
    pub catalogue: Arc<Catalogue>,
    pub projects: Result<Arc<content_reader_military::special_projects::Catalog>, String>,
    tables: Option<engine_executable::executable_tables::Tables>,
    templates: Mutex<BTreeMap<String, Templates>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Iteration {
    pub described: Described,
    pub no_changes: bool,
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

pub struct Kept {
    reader: Weak<Reader>,
    content: u64,
    text: Arc<Mutex<Option<Arc<Text>>>>,
}

impl Kept {
    pub fn text(&self, facts: &dataset::Facts) -> Result<Arc<Text>, String> {
        let mut kept = self.text.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(text) = kept.as_ref().filter(|text| text.is_current()) {
            return Ok(Arc::clone(text));
        }
        let text = of(facts)?;
        *kept = Some(Arc::clone(&text));
        Ok(text)
    }
}

#[derive(Default)]
pub struct Texts(Vec<Arc<Kept>>);

impl Texts {
    pub fn keep<'a>(&mut self, open: impl Iterator<Item = &'a Arc<Reader>> + Clone) {
        self.0.retain(|kept| open.clone().any(|open| Arc::as_ptr(open) == kept.reader.as_ptr() && open.content_generation() == kept.content));
    }

    pub fn rebind(&mut self, old: &Arc<Reader>, new: &Arc<Reader>) {
        let content = old.content_generation();
        for kept in self.0.iter_mut().filter(|kept| kept.reader.as_ptr() == Arc::as_ptr(old) && kept.content == content) {
            *kept = Arc::new(Kept { reader: Arc::downgrade(new), content: new.content_generation(), text: Arc::clone(&kept.text) });
        }
    }

    pub fn of(&mut self, reader: &Arc<Reader>) -> Arc<Kept> {
        let content = reader.content_generation();
        if let Some(kept) = self.0.iter().find(|kept| kept.reader.as_ptr() == Arc::as_ptr(reader) && kept.content == content) {
            return Arc::clone(kept);
        }
        let kept = Arc::new(Kept { reader: Arc::downgrade(reader), content, text: Arc::default() });
        self.0.push(Arc::clone(&kept));
        kept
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
        Ok(Arc::new(Text { catalogue: Arc::new(catalogue), projects, tables: stack.tables, templates: Mutex::default() }))
    })
}

pub(crate) fn technology_tables() -> Vec<TableId> {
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
    pub(crate) fn is_current(&self) -> bool {
        self.catalogue.content.layers.admit_generation().is_ok()
    }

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

    pub fn iteration(&self, frame: &DecodedFrame, slot: u32, owner: u32, local: u32, scopes: IterationScopes, output: &content_reader_military::special_projects::Output) -> Iteration {
        let catalogue = &self.catalogue;
        let made = engine_executable::executable_tables::scope(self.tables, || -> Result<Iteration, String> {
            let scripted = catalogue.scripted_content()?;
            let text = dashboard_text::triggers::inputs::unrecorded(|| dashboard_text::scripted_text::ScriptedText::new(frame, &catalogue.localisation, scripted, slot));
            let cache = scripted.effects()?;
            let context = Context::new(&text, &catalogue.localisation, slot, "special-project iteration", cache.view(None)).with_entity_links();
            let description = project_iteration_description(output, &context, owner, local, scopes);
            let mut withheld = description.refusals;
            let shown = |text: &str, withheld: &mut BTreeMap<String, usize>| runs(text).map_err(|why| *withheld.entry(why).or_default() += 1).ok();
            let mut sections = Vec::new();
            for section in &description.sections {
                let heading = match &section.heading {
                    Some(heading) => match shown(heading, &mut withheld) {
                        Some(heading) => Some(heading),
                        None => continue,
                    },
                    None => None,
                };
                if let Some(body) = shown(&section.text, &mut withheld) {
                    sections.push((heading, body));
                }
            }
            let heading = if sections.is_empty() { None } else { description.heading.as_deref().and_then(|heading| shown(heading, &mut withheld)) };
            let line = |runs: &mut Vec<GameRun>| runs.push(GameRun::Text { text: "\n".to_owned(), tone: None });
            let mut all = Vec::new();
            if let Some(heading) = heading {
                all.extend(heading);
                line(&mut all);
            }
            for (heading, body) in sections {
                if let Some(heading) = heading {
                    all.extend(heading);
                    line(&mut all);
                }
                all.extend(body);
                line(&mut all);
            }
            Ok(Iteration { described: Described { runs: all, withheld }, no_changes: description.no_changes })
        });
        made.unwrap_or_else(|why| Iteration { described: Described { runs: Vec::new(), withheld: BTreeMap::from([(why, 1)]) }, no_changes: false })
    }

    fn templates(&self, path: &str) -> Templates {
        let mut held = self.templates.lock().unwrap_or_else(PoisonError::into_inner);
        held.entry(path.to_owned())
            .or_insert_with(|| {
                self.catalogue
                    .content
                    .layers
                    .read(path)
                    .map_err(|why| format!("Scientist visibility: {path}: {why}"))
                    .and_then(|bytes| content_reader_key_names::characters::parse_scientist_visibility_templates(&bytes).map(Arc::new).map_err(|why| format!("Scientist visibility: {path}: {why}")))
            })
            .clone()
    }

    pub fn visible(&self, world: &DecodedFrame, slot: u32, character: u32, path: &str, line: u32) -> Result<bool, String> {
        let templates = self.templates(path)?;
        let mut found = templates.iter().filter(|template| template.line == line);
        let template = found.next().ok_or(native_research::detail::project::VISIBILITY_ABSENT)?;
        if found.next().is_some() {
            return Err(native_research::detail::project::VISIBILITY_MANY.to_owned());
        }
        let triggers = template.triggers.as_ref().map_err(|why| format!("Scientist visibility: {why}"))?;
        if triggers.is_empty() {
            return Ok(true);
        }
        let catalogue = &self.catalogue;
        engine_executable::executable_tables::scope(self.tables, || {
            let scripted = catalogue.scripted_content()?;
            let text = dashboard_text::triggers::inputs::unrecorded(|| dashboard_text::scripted_text::ScriptedText::new(world, &catalogue.localisation, scripted, slot));
            match Evaluator::new(text.trigger_world()?, None).evaluate(triggers, Scopes::of(Scope::Character(character))) {
                Eval::True => Ok(true),
                Eval::False => Ok(false),
                Eval::Unknown(reasons) => Err(format!("Scientist visibility: {}", reasons.into_iter().collect::<Vec<_>>().join("; "))),
            }
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectAt {
    pub owner: u32,
    pub local: u32,
    pub scientist: Result<Option<u32>, String>,
    pub facility: Result<Option<(u32, u32)>, String>,
}
