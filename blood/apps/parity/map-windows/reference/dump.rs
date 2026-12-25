//! Writes every window of the list in MW_CASES down, one file each below MW_OUT: `NAME KIND WHAT`.
use super::{Options, combat, app, document, extent, tell};
use std::{io, path::Path, sync::Arc};
use viewer_combat::{Selector, values::word};
use viewer_native_gui::sprites::Batch;

fn quads(batch: &Batch, out: &mut Vec<String>) {
    let teller = tell::Teller { images: &[], shift: 0 };
    out.extend(teller.batch(batch));
}
/// Has the shaders of a window compiled, as its first picture on the screen does: until then the app draws each letter of a text by itself.
fn warm(batch: &Batch) {
    fn one(own: &viewer_native_gui::native_shader::draw::Quad) {
        own.effect.asset.warm();
        if let Some(bake) = &own.bake { bake.draws.iter().for_each(one) }
    }
    for quad in &batch.quads { if let Some(native) = quad.exact.as_ref().and_then(|exact| exact.native.as_ref()) { one(native) } }
}
fn whole(drawn: &combat::Drawn, out: &mut Vec<String>) { warm(&drawn.batch); out.extend(drawn.told()); quads(&drawn.batch, out) }
fn control(own: &viewer_combat::picker::Placed) -> String { format!("control {} {:?} {}", word(&format!("{:?}", own.control)), own.rect, u8::from(own.disabled)).replace(", ", "/") }

pub fn run(document: &mut document::Document, options: &Options, ui_scale: f32) -> Result<(), Box<dyn std::error::Error>> {
    let (Some(cases), Some(folder)) = (std::env::var_os("MW_CASES"), std::env::var_os("MW_OUT")) else { return Ok(()) };
    std::fs::create_dir_all(&folder)?;
    for line in std::fs::read_to_string(cases)?.lines().filter(|line| !line.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let mut out = vec![format!("case {line}")];
        let began = std::time::Instant::now();
        let _ = one(document, options, ui_scale, &words[1..], &mut out);
        out.truncate(1);
        if let Err(error) = one(document, options, ui_scale, &words[1..], &mut out) { out.push(format!("failed {}", word(&error.to_string()))) }
        println!("{line}: {} lines in {:.1} ms", out.len(), began.elapsed().as_secs_f64() * 1e3);
        std::fs::write(Path::new(&folder).join(format!("{}.txt", words[0])), out.join("\n") + "\n")?;
    }
    Ok(())
}

fn one(document: &mut document::Document, options: &Options, ui_scale: f32, words: &[&str], out: &mut Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let number = || -> Result<u64, Box<dyn std::error::Error>> { Ok(words.get(1).ok_or("a number is missing")?.parse()?) };
    let selector = match words[0] {
        "battle" => Selector::Id(number()?),
        "at" => Selector::Province(number()? as u32),
        "air" => Selector::AirRegion(number()? as u32),
        "state" => Selector::State(number()? as u32),
        "sea" => Selector::NavalRegion(number()? as u32),
        "picker" => {
            for _ in 0..4 {
                let before = document.icons.lazy.version();
                let drawn = app::picker::dump(document, options)?;
                document.icons.lazy.settle();
                if document.icons.lazy.version() == before {
                    whole(&drawn.drawn, out);
                    out.extend(drawn.controls.iter().map(control));
                    return Ok(());
                }
            }
            return Err("the picker never rested".into());
        }
        "find" => {
            let query = words[1..].join(" ");
            for _ in 0..4 {
                let before = document.icons.lazy.version();
                let (drawn, lines) = app::find_view::dump(document, options, &query)?;
                document.icons.lazy.settle();
                if document.icons.lazy.version() == before {
                    for line in lines { out.push(format!("line {}", word(&line))) }
                    whole(&drawn, out);
                    return Ok(());
                }
            }
            return Err("the search never rested".into());
        }
        "minimap" => {
            for _ in 0..4 {
                let before = document.icons.lazy.version();
                let (drawn, image, controls, refused) = app::minimap::dump(document, options, ui_scale)?;
                document.icons.lazy.settle();
                if document.icons.lazy.version() == before {
                    for (why, count) in refused { out.push(format!("undrawn {count} {}", word(&why))) }
                    out.push(format!("image {image:?}").replace(", ", "/"));
                    out.extend(controls.iter().map(control));
                    whole(&drawn, out);
                    return Ok(());
                }
            }
            return Err("the small map never rested".into());
        }
        other => return Err(format!("no kind of window is called {other}").into()),
    };
    window(document, options, ui_scale, selector, words.contains(&"tactics"), out)
}

fn window(document: &mut document::Document, options: &Options, ui_scale: f32, selector: Selector, tactics: bool, out: &mut Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let mut window = combat::Window::default();
    let selection = selector.resolve(document.frame()?)?;
    window.open(selection);
    window.tactics_open = tactics;
    window.configure_air(options.air_details, options.air_range, options.air_channels);
    window.set_settled(true);
    let raids = Arc::clone(&document.icons.raids);
    window.set_rule_relations(Arc::new(move |frame, rule, country| viewer_unit_reads::movement_reads::rule_relation(frame, raids.movement_reads(), rule, country)));
    let content = Arc::clone(&document.content);
    window.set_navy_sources_of(Arc::new(move |frame, ours, region| content.naval_dominance_sources(frame, ours, region)));
    let rosters = document.playback.roster_sampler();
    // A window slides in: it is written down where it comes to rest, not in its first picture.
    let mut pictures = 0;
    let (mut reads, mut draws) = (Vec::new(), Vec::new());
    let drawn = loop {
        let before = document.icons.lazy.version();
        let frame = match document.playback.current() {
            viewer_playback::map_source::Current::Frame(frame) => Ok(Arc::clone(frame)),
            _ => Err(document.frame().err().map_or_else(String::new, |error| error.to_string())),
        };
        let began = std::time::Instant::now();
        let prepared = window.prepare(&document.combat, &rosters, document.playback.branch(), document.playback.hour(), frame, &options.perspective, None, options.counter_settings(&document.game_options).nato)?;
        reads.push(began.elapsed().as_nanos() as f64 / 1e3);
        let began = std::time::Instant::now();
        // Hovers are asked for, so that their texts are in the picture's list.
        let drawn = window.draw(&document.combat, prepared, extent(options.size, ui_scale), true, options.presentation_time, true, None)?;
        draws.push(began.elapsed().as_nanos() as f64 / 1e3);
        document.icons.lazy.settle();
        if window.loading_title() { std::thread::sleep(std::time::Duration::from_millis(16)) } else if document.icons.lazy.version() == before { pictures += 1; if pictures == 3 { break drawn } }
    };
    println!("  read {:.0} us, a picture with a new hour {:.0} us, one like the last {:.1} us", reads.iter().cloned().fold(0.0, f64::max), draws.iter().cloned().fold(0.0, f64::max), draws.last().unwrap());
    out.push(format!("selection {}", word(&format!("{selection:?}"))));
    if let Some(title) = window.title() { out.push(format!("title {}", word(&title))) }
    out.extend(window.told());
    let Some(drawn) = drawn else {
        out.push(format!("nothing {}", word(&window.not_shown().unwrap_or_default())));
        return Ok(());
    };
    if let Some(why) = drawn.missing() { return Err(Box::new(io::Error::other(why))) }
    whole(&drawn, out);
    Ok(())
}
