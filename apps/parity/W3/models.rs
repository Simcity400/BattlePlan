#![allow(dead_code)]
mod p;
mod axis;
mod body;
mod fit;
mod lists;
mod marks;
mod moves;
mod series;
mod value;
mod widgets;
mod words;
mod bars;
mod cards;
mod drive;
mod flows;
mod given;
mod meters;
mod upgrades;

use app_runtime::data::Reads;
use app_runtime::data::reader::{self, Asked, Opened, Reading};
use dashboard_engine::{Clock, Delivery, Page, Placement, Read, Request};
use dataset::Instance;
use drive::{Around, Made};
use recorder_forms::recorded::{OpenControl, Refreshed, refresh};
use replay::campaign::recorded::Threads;
use scene_marks::{Fades, Rect};
use std::collections::BTreeMap;
use std::path::PathBuf;
use views::{Family, OptionValue, Options, View};
use widget_core::panel::PanelView;
use widget_core::{Ctx, Panel};

struct Store<'a>(&'a mut Reading);
impl Read for Store<'_> {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery {
        Delivery { request: request.clone(), found: self.0.ask(instance, request) }
    }
}
fn models<F: Made + 'static>(opened: &mut Opened, view: &'static View, country: &str, hour: i32) -> Result<(F::Model, Option<F::Model>), String>
where
    F::Model: Clone,
{
    let given = view.choose.iter().map(|own| (own.option.to_owned(), OptionValue::Country(Some(country.into()))));
    let options = Options::of(view.options, given).unwrap_or_else(|_| Options::defaults(view.options));
    let placement = Placement { key: 1, view, options, rect: Rect::new(0.0, 0.0, 900.0, 700.0) };
    let mut page = Page::new(vec![placement], opened.span).map_err(|why| format!("{why:?}"))?;
    let clock = Clock { position: f64::from(hour), speed: 1.0, frame_rate: 60.0, playing: true, generation: 0 };
    let looks = fit::looks();
    let (tokens, styles) = &looks[0];
    let cx = Ctx::new(tokens, styles, &fit::Ruled, 0).with_art(&marks::Pictures);
    for _ in 0..12 {
        page.read(&mut Store(&mut opened.reading), &clock);
        page.update(&cx, &clock, 0.016, Fades::NONE, |_, _| {});
    }
    let panel = page.hosted(0).panel().downcast_ref::<Panel<F>>().ok_or("another family")?;
    let model = panel.model().ok_or_else(|| format!("{:?}", panel.body()).chars().take(200).collect::<String>())?;
    Ok((F::Model::clone(model), panel.next().map(|own| F::Model::clone(own))))
}
fn go<F: Made + 'static>(opened: &mut Opened, view: &'static View, country: &str, hours: usize) -> (String, String, String)
where
    F::Model: Clone,
{
    let (first, last) = (opened.span.first(), opened.span.last());
    let (mut all, mut why, mut script, mut out) = (Vec::new(), String::new(), given::Given::default(), String::new());
    for number in 1..=hours {
        match models::<F>(opened, view, country, first + ((i64::from(last - first) * number as i64) / hours as i64) as i32 - 2) {
            Ok(own) => all.push(own),
            Err(said) => why = said,
        }
    }
    if all.is_empty() {
        return (script.text, out, format!("0 hours {why}"));
    }
    let mut draws = p::Draws::new(&format!("{}.{}", view.kind, view.view));
    script.word(&format!("{:?}", view.family));
    let sizes = [(260.0, 140.0), (560.0, 320.0), (900.0, 620.0)];
    let count = sizes.len() * 2;
    script.len(count);
    let mut number = 0;
    drive::survivors(count, &mut draws, &mut script, &mut out, |d, given, out| {
        let around = Around { withheld: vec![], history: number % 4 == 1, start: Some((number % 2, sizes[number / 2 % sizes.len()], all.len())) };
        number += 1;
        let mut at = 0;
        drive::drive::<F>(d, given, out, &around, |_, _, _| {
            at += 1;
            all[(at - 1) % all.len()].clone()
        });
    });
    (script.text, out, format!("{} hours {why}", all.len()))
}

fn main() {
    std::thread::Builder::new().stack_size(1 << 29).spawn(all).unwrap().join().unwrap();
}
fn all() {
    widget_frame::install();
    dashboard_widgets::install();
    replay_combat::install();
    ::catalogue::install(&catalogue_native::REGISTRY);
    app_runtime::entry::read_weather();
    let given: Vec<String> = std::env::args().skip(1).collect();
    let [out, recording, game, user, cache, wanted @ ..] = given.as_slice() else { panic!("OUT RECORDING GAME USER CACHE [VIEW ..]") };
    let cache = PathBuf::from(cache);
    content_reader_layers::set_install_dirs(game.into(), user.into());
    content_reader_layers::content::set_hash_cache_dir(cache.join("hashes"));
    let control = OpenControl { cache_root: Some(cache.join("form-cache")), ..Default::default() };
    let recording = PathBuf::from(recording);
    if let Refreshed::Kept(why) = refresh(&recording, Threads::Global, &control, || {}, None).unwrap() {
        println!("the recording's analytics were not updated: {why:?}");
        std::process::exit(1);
    }
    let views: Vec<&'static View> = catalogue::views().filter(|view| matches!(view.family, Family::Bars | Family::Flow | Family::Card | Family::Meter | Family::Upgrades)).collect();
    if wanted.first().is_some_and(|own| own == "list") {
        views.iter().for_each(|view| println!("{}.{} {:?} {:?}", view.kind, view.view, view.family, view.choose.map(|own| own.option)));
        return;
    }
    let count = |name: &str, usual: usize| std::env::var(name).ok().and_then(|own| own.parse().ok()).unwrap_or(usual);
    let (hours, share, shares) = (count("HOURS", 6), count("SHARE", 0), count("SHARES", 1));
    let country = std::env::var("COUNTRY").unwrap_or_else(|_| "GER".to_owned());
    let mut opened: Option<Opened> = None;
    for (at, view) in views.iter().enumerate() {
        let name = format!("{}.{}", view.kind, view.view);
        if !wanted.is_empty() && !wanted.contains(&name) || at % shares != share {
            continue;
        }
        let instance = match app_runtime::data::instance(view.reads[0].dataset.name, &[]) {
            Ok(own) => own,
            Err(why) => {
                println!("{name}: {}", why.message);
                continue;
            }
        };
        let opened = opened.get_or_insert_with(|| reader::open(&recording, None, &BTreeMap::new(), &Asked { instance: &instance, hours: [i32::MIN, i32::MIN], show_hidden: false }, &control, &|| {}).unwrap_or_else(|why| panic!("{}", why.why)));
        let (text, said, note) = match view.family {
            Family::Bars => go::<widget_bars::Bars>(opened, view, &country, hours),
            Family::Flow => go::<widget_flow::Flow>(opened, view, &country, hours),
            Family::Card => go::<widget_card::Card>(opened, view, &country, hours),
            Family::Meter => go::<widget_card::meter::Meters>(opened, view, &country, hours),
            _ => go::<widget_card::upgrades::Upgrades>(opened, view, &country, hours),
        };
        println!("{name} {:?}: {} lines, {note}", view.family, said.lines().count());
        if !said.is_empty() {
            std::fs::write(format!("{out}/{name}.given"), text).unwrap();
            std::fs::write(format!("{out}/{name}.rust"), said).unwrap();
        }
    }
}
