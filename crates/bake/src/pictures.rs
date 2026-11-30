use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use dashboard_engine::{BuiltProgram, Clock, Page, Placement, Store};
use dataset::{Instance, State};
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::Cache;
use views::{OptionValue, Options, View};
use widget_bars::Bars;
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Panel};

use crate::verify::sample_hours;
use crate::{Opened, evaluator};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pictures {
    pub compared: u32,
    pub equal: u32,
    pub first_difference: Option<(i32, String, String)>,
}

fn leader(state: &State) -> Option<Arc<str>> {
    let column = state.table.column("all.available")?;
    state.table.rows().iter().enumerate().filter_map(|(i, row)| Some((state.table.cell(i, column).value()?.measured()?, row.key.0.clone()))).max_by(|a, b| a.0.cmp(&b.0)).map(|(_, tag)| tag)
}

fn options(view: &'static View, country: Option<Arc<str>>) -> io::Result<Options> {
    let given = view.options.iter().filter(|o| o.name == "country").map(|_| ("country".to_owned(), OptionValue::Country(country.clone())));
    view.options(given).map_err(|e| io::Error::other(e.to_string()))
}

pub fn verify_pictures(opened: &Opened, cache: &Cache, samples: u32, seed: u64) -> io::Result<Pictures> {
    opened.source.in_scope(|| pictures_in(opened, cache, samples, seed))
}

fn pictures_in(opened: &Opened, cache: &Cache, samples: u32, seed: u64) -> io::Result<Pictures> {
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let text = MonoMeasure { em: 0.55 };
    let cx = Ctx::new(&tokens, &styles, &text, 0);
    let all: Vec<&'static View> = views::all().collect();
    let mut instances: Vec<Instance> = Vec::new();
    for view in &all {
        for instance in view.sources(&options(view, None)?).map_err(|e| io::Error::other(e.to_string()))? {
            if !instances.contains(&instance) {
                instances.push(instance);
            }
        }
    }
    let evaluators: Vec<_> = instances.iter().map(|i| evaluator(opened, i).map(|e| (i.clone(), e))).collect::<io::Result<_>>()?;
    let mut store = Store::new(cache.clone(), opened.recording.clone(), opened.span);
    let rect = Rect::new(0.0, 0.0, 520.0, 340.0);
    let mut out = Pictures::default();
    for (i, hour) in sample_hours(opened.span.first(), opened.span.last(), samples, seed).into_iter().enumerate() {
        let fresh: HashMap<Instance, Arc<State>> = evaluators.iter().map(|(instance, e)| (instance.clone(), e.cold(hour))).collect();
        let factories = fresh.iter().find(|(k, _)| k.name() == "world.factories").map(|(_, s)| Arc::clone(s));
        let country = factories.as_deref().and_then(leader);
        let placements = all.iter().map(|view| Ok(Placement { view, options: options(view, country.clone())?, rect })).collect::<io::Result<Vec<_>>>()?;
        let mut page = Page::new(placements, opened.span).map_err(|e| io::Error::other(e.to_string()))?;
        let clock = Clock { position: f64::from(hour) + 0.5, speed: 0.0, frame_rate: 60.0, playing: false, generation: i as u64 };
        page.read(&mut store, &clock);
        page.update(&cx, &clock, 0.0, Fades::NONE, |_, _| {});
        for (w, view) in all.iter().enumerate() {
            let options = options(view, country.clone())?;
            let source = view.sources(&options).map_err(|e| io::Error::other(e.to_string()))?.remove(0);
            let state = &fresh[&source];
            let shown = page.panel(w);
            let mut direct = Panel::<Bars>::new(shown.frame().clone(), shown.subject().clone(), (rect.width(), rect.height()));
            let body = match (&state.missing, dashboard_engine::model(&BuiltProgram::of(view, &options), &options, state, hour)) {
                (Some(missing), _) => Body::NotRecorded { reason: Some(missing.to_string()), span: None },
                (None, Ok(model)) => {
                    direct.set_model(model, None);
                    Body::Picture
                }
                (None, Err(reason)) => Body::NotRecorded { reason: Some(reason), span: None },
            };
            direct.set_body(body);
            direct.rebuild(&cx, Fades::NONE);
            direct.pose(&cx, &widget_core::Clock::still(0.0));
            out.compared += 1;
            let same = shown.body() == direct.body() && shown.model() == direct.model() && shown.scene().semantics() == direct.scene().semantics() && shown.scene().draw_list() == direct.scene().draw_list();
            if same {
                out.equal += 1;
            } else if out.first_difference.is_none() {
                let why = if shown.body() != direct.body() { format!("body {:?} against {:?}", shown.body(), direct.body()) } else { "marks differ".to_owned() };
                out.first_difference = Some((hour, view.id(), why));
            }
        }
    }
    Ok(out)
}
