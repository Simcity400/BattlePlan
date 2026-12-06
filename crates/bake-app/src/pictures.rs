use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dashboard_engine::{BuiltProgram, Clock, Page, Placement, Store};
use dataset::{Instance, Registration, State};
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::Cache;
use views::{OptionValue, Options, Program, Stamped, View};
use widget_bars::Bars;
use widget_core::testing::MonoMeasure;
use widget_core::body::{Choice, Subject};
use widget_core::{Body, Ctx, FrameContent, Panel, TimeChip};

use bake::Opened;
use bake::{fresh, sample_hours};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pictures {
    pub compared: u32,
    pub equal: u32,
    pub first_difference: Option<(i32, String, String)>,
    pub not_covered: Vec<(String, String)>,
    pub stopped: bool,
}

fn leader(state: &State) -> Option<Arc<str>> {
    let column = state.table.column("all.available")?;
    state.table.rows().iter().enumerate().filter_map(|(i, row)| Some((state.table.cell(i, column).value()?.measured()?, row.key.0.clone()))).max_by(|a, b| a.0.cmp(&b.0)).map(|(_, tag)| tag)
}

fn options(view: &'static View, country: Option<Arc<str>>) -> io::Result<Options> {
    let given = view.options.iter().filter(|o| o.name == "country").map(|_| ("country".to_owned(), OptionValue::Country(country.clone())));
    view.options(given).map_err(|e| io::Error::other(e.to_string()))
}

fn expected_frame(view: &View) -> FrameContent {
    FrameContent { title: view.title.to_owned(), icon: None, summary: None, country: None, views: None, time: Some(TimeChip::Live { playing: false }), editing: false, measure: None, busy: false, window: None, back: None }
}

fn expected_subject(view: &View) -> Subject {
    Subject { subject: view.title.to_lowercase(), things: "rows".into(), loading_label: None, pinned: false }
}

pub(crate) fn reference(view: &View, rect: Rect) -> Panel<Bars> {
    Panel::<Bars>::new(expected_frame(view), expected_subject(view), (rect.width(), rect.height()))
}

pub(crate) fn expect(direct: &mut Panel<Bars>, view: &View, options: &Options, state: &State, beside: &views::Beside<'_>, hour: i32) {
    if let Some(choose) = view.unbound(options) {
        direct.set_body(Body::Choose { choice: Choice::Country { prompt: Some(choose.prompt.to_owned()) } });
        return;
    }
    let body = match (&state.missing, dashboard_engine::model(&BuiltProgram::of(view, options), options, state, beside, hour)) {
        (Some(missing), _) => Body::NotRecorded { reason: Some(missing.to_string()), span: None },
        (None, Ok(model)) => {
            direct.set_model(model, None);
            Body::Picture
        }
        (None, Err(reason)) => Body::NotRecorded { reason: Some(reason), span: None },
    };
    direct.set_body(body);
}

pub(crate) fn difference(shown: &Panel<Bars>, direct: &Panel<Bars>) -> Option<String> {
    if shown.frame() != direct.frame() {
        return Some(format!("frame {:?} against {:?}", shown.frame(), direct.frame()));
    }
    if shown.subject() != direct.subject() {
        return Some(format!("subject {:?} against {:?}", shown.subject(), direct.subject()));
    }
    if shown.body() != direct.body() {
        return Some(format!("body {:?} against {:?}", shown.body(), direct.body()));
    }
    let same = shown.model() == direct.model() && shown.scene().semantics() == direct.scene().semantics() && shown.scene().draw_list() == direct.scene().draw_list();
    (!same).then(|| "marks differ".to_owned())
}

pub fn verify_pictures(opened: &Opened, cache: &Cache, samples: u32, seed: u64, stop: &AtomicBool) -> io::Result<Pictures> {
    let views: Vec<&'static View> = catalogue::views().collect();
    pictures_in(opened, cache, &views, samples, seed, stop)
}

fn coverage(view: &'static View) -> Result<Vec<Instance>, String> {
    if !matches!(view.program, Program::Bars(_) | Program::BarsAt(_) | Program::Stamped(Stamped::Bars(_))) {
        return Err("its program does not draw bars, and picture verification compares bars only".to_owned());
    }
    let sources = options(view, None).map_err(|e| e.to_string()).and_then(|options| view.sources(&options).map_err(|e| e.to_string()))?;
    for instance in &sources {
        match catalogue::dataset(instance.name()) {
            Some(Registration::Chain(_)) => {}
            Some(Registration::Stream(_)) => return Err(format!("it reads {}, a stream dataset, and picture verification folds table chains only", instance.name())),
            None => return Err(format!("it reads {}, which no batch registers", instance.name())),
        }
    }
    Ok(sources)
}

pub(crate) fn pictures_in(opened: &Opened, cache: &Cache, candidates: &[&'static View], samples: u32, seed: u64, stop: &AtomicBool) -> io::Result<Pictures> {
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let text = MonoMeasure { em: 0.55 };
    let cx = Ctx::new(&tokens, &styles, &text, 0);
    let mut out = Pictures::default();
    let mut all: Vec<&'static View> = Vec::new();
    let mut instances: Vec<Instance> = Vec::new();
    for &view in candidates {
        match coverage(view) {
            Ok(sources) => {
                all.push(view);
                for instance in sources {
                    if !instances.contains(&instance) {
                        instances.push(instance);
                    }
                }
            }
            Err(why) => out.not_covered.push((view.id(), why)),
        }
    }
    let hours = sample_hours(opened.span.first(), opened.span.last(), samples, seed);
    let registered = crate::registered();
    let baked: Vec<(Instance, std::collections::BTreeMap<i32, Arc<State>>)> = instances.iter().map(|i| fresh(opened, &registered, i, &hours).map(|states| (i.clone(), states))).collect::<io::Result<_>>()?;
    let mut store = Store::new(cache.clone(), opened.recording.clone(), opened.span, catalogue::dataset);
    let rect = Rect::new(0.0, 0.0, 520.0, 340.0);
    for (i, hour) in hours.into_iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        let fresh: HashMap<Instance, Arc<State>> = baked.iter().filter_map(|(instance, states)| Some((instance.clone(), Arc::clone(states.get(&hour)?)))).collect();
        let factories = fresh.iter().find(|(k, _)| k.name() == "world.factories").map(|(_, s)| Arc::clone(s));
        let country = factories.as_deref().and_then(leader);
        let placements = all.iter().zip(0..).map(|(view, key)| Ok(Placement { key, view, options: options(view, country.clone())?, rect })).collect::<io::Result<Vec<_>>>()?;
        let mut page = Page::new(placements, opened.span).map_err(|e| io::Error::other(e.to_string()))?;
        let clock = Clock { position: f64::from(hour) + 0.5, speed: 0.0, frame_rate: 60.0, playing: false, generation: i as u64 };
        page.read(&mut store, &clock);
        page.update(&cx, &clock, 0.0, Fades::NONE, |_, _| {});
        for (w, view) in all.iter().enumerate() {
            let options = options(view, country.clone())?;
            let mut sources = view.sources(&options).map_err(|e| io::Error::other(e.to_string()))?;
            let state = &fresh[&sources.remove(0)];
            let sides: Vec<views::Side> = sources
                .iter()
                .map(|instance| {
                    let side = &fresh[instance];
                    side.missing.as_ref().map_or_else(|| views::Side::Read(Arc::clone(side)), |why| views::Side::Without(Arc::clone(why)))
                })
                .collect();
            let reads = view.sides();
            let shown = page.panel(w);
            let mut direct = reference(view, rect);
            expect(&mut direct, view, &options, state, &views::Beside::new(&reads, &sides), hour);
            direct.rebuild(&cx, Fades::NONE);
            direct.pose(&cx, &widget_core::Clock::still(0.0));
            out.compared += 1;
            match difference(shown, &direct) {
                None => out.equal += 1,
                Some(why) => {
                    out.first_difference.get_or_insert((hour, view.id(), why));
                }
            }
        }
    }
    Ok(out)
}
