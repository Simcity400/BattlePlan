#[path = "drive.rs"]
mod drive;
#[path = "given.rs"]
mod given;
#[path = "look.rs"]
mod look;
#[path = "p.rs"]
mod p;
#[path = "play.rs"]
mod play;
#[path = "tables.rs"]
mod tables;

use app_runtime::data::Reads;
use app_runtime::data::reader::{self, Asked, Opened, Reading};
use dashboard_engine::{Clock, Delivery, Page, Placement, Read, Request};
use dataset::Instance;
use given::RawTable;
use recorder_forms::recorded::{OpenControl, Refreshed, refresh};
use replay::campaign::recorded::Threads;
use scene_marks::{Fades, Rect};
use std::collections::BTreeMap;
use std::path::PathBuf;
use views::{Family, OptionKind, OptionValue, Options, View};
use widget_core::panel::PanelView;
use widget_core::{Ctx, Panel};
use widget_table::TableFamily;

struct Store<'a>(&'a mut Reading);
impl Read for Store<'_> {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery {
        Delivery { request: request.clone(), found: self.0.ask(instance, request) }
    }
}
fn asked(view: &View, country: &str) -> Vec<Options> {
    let given = |name: &str| (name.to_owned(), OptionValue::Country(Some(country.into())));
    let of_a_country = |name: &str| view.options.iter().any(|own| own.name == name && own.kind == OptionKind::Country);
    let needed: Vec<_> = view.choose.iter().filter(|own| of_a_country(own.option)).map(|own| given(own.option)).collect();
    let every: Vec<_> = view.options.iter().filter(|own| of_a_country(own.name)).map(|own| given(own.name)).collect();
    let mut out: Vec<Options> = Vec::new();
    for own in [needed, every] {
        let options = Options::of(view.options, own).unwrap_or_else(|_| Options::defaults(view.options));
        if !out.contains(&options) {
            out.push(options);
        }
    }
    out
}
fn models(opened: &mut Opened, view: &'static View, options: &Options, hour: i32) -> Result<(RawTable, Option<RawTable>), String> {
    let placement = Placement { key: 1, view, options: options.clone(), rect: Rect::new(0.0, 0.0, 900.0, 700.0) };
    let mut page = Page::new(vec![placement], opened.span).map_err(|why| format!("{why:?}"))?;
    let clock = Clock { position: f64::from(hour), speed: 1.0, frame_rate: 60.0, playing: true, generation: 0 };
    let looks = look::looks();
    let (tokens, styles) = &looks[0];
    let cx = Ctx::new(tokens, styles, &look::Ruled, 0).with_art(&look::Pictures);
    for _ in 0..12 {
        page.read(&mut Store(&mut opened.reading), &clock);
        page.update(&cx, &clock, 0.016, Fades::NONE, |_, _| {});
    }
    let panel = page.hosted(0).panel().downcast_ref::<Panel<TableFamily>>().ok_or("no table")?;
    let model = panel.model().ok_or_else(|| format!("{:?}", panel.body()).chars().take(200).collect::<String>())?;
    let raw = RawTable::of(model);
    if raw.build()? != **model {
        return Err("another table came of its parts".to_owned());
    }
    let next = panel.next().map(|own| RawTable::of(own));
    Ok((raw, next))
}

fn main() {
    let done = std::thread::Builder::new().stack_size(1 << 28).spawn(all).unwrap().join();
    std::process::exit(i32::from(done.is_err()));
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
    let views: Vec<&'static View> = catalogue::views().filter(|view| view.family == Family::Table).collect();
    let count = |name: &str, usual: usize| std::env::var(name).ok().and_then(|own| own.parse().ok()).unwrap_or(usual);
    let (hours, share, shares) = (count("HOURS", 6), count("SHARE", 0), count("SHARES", 1));
    if wanted.first().is_some_and(|own| own == "list") {
        views.iter().for_each(|view| println!("{}.{} {:?}", view.kind, view.view, view.choose.map(|own| own.option)));
        return;
    }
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
        let (first, last) = (opened.span.first(), opened.span.last());
        let (mut stage, mut draws) = (drive::Stage::new(), p::Draws::new(&name));
        let (mut made, mut why) = (0, String::new());
        for (way, options) in asked(view, &country).into_iter().enumerate() {
            for number in 1..=hours {
                let hour = first + ((i64::from(last - first) * number as i64) / hours as i64) as i32 - 2;
                match models(opened, view, &options, hour) {
                    Ok((table, next)) => {
                        play::real(&mut draws, &mut stage, &format!("{name}-{way}@{hour}"), view.title, &table, next.as_ref());
                        made += 1;
                    }
                    Err(said) => why = said,
                }
            }
        }
        stage.given.n(0);
        println!("{name}: {made} hours, {} lines {why}", stage.out.lines().count());
        if made > 0 {
            let bytes: Vec<u8> = stage.given.0.iter().flat_map(|value| value.to_le_bytes()).collect();
            std::fs::write(format!("{out}/{name}.draws"), bytes).unwrap();
            std::fs::write(format!("{out}/{name}.rust"), &stage.out).unwrap();
        }
    }
}
