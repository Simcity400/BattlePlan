mod cost;
mod dump;
mod play;
mod tell;

use content_reader_gui::gui::native::{self, resources};
use content_reader_layers as layers;
use content_reader_localisation::localisation;
use dump::Effects;
use engine_executable::executable_tables;
use play::Play;
use std::{collections::{BTreeMap, BTreeSet}, fmt::Write as _, fs, io, path::Path, sync::Arc};
use tell::{Bytes, Told};
use viewer_native_gui::{gui_resources::{self, GuiAssets}, native_gui::{self, Assets, lifecycle::Instance}, native_resources::GuiResources, native_windows as windows};

#[global_allocator]
static COUNTING: cost::Counting = cost::Counting;

const SCREEN: [u32; 2] = [1920, 1080];
const SCALES: [f32; 3] = [0.5, 1.0, 1.5];
const POOLED: [(&str, usize); 8] = [(windows::NAVY_WINDOW, 9), (windows::AIR_MISSION_WINDOW, 1), (windows::NAVAL_COMBAT_WINDOW, 7), (windows::VICTORY_POINT_WINDOW, 10), (windows::OCCUPATION_WINDOW, 19), (windows::RAID_WINDOW, 12), (windows::LAND_COMBAT_WINDOW, 16), (windows::ADJACENCY_RULE_WINDOW, 17)];

fn run(args: &[String]) -> io::Result<()> {
    let [game, user, cache, out, part, steps, show @ ..] = args else { return Err(io::Error::other("GAME USER CACHE OUT AT/OF STEPS [SHOW]")) };
    let (at, of) = part.split_once('/').unwrap();
    let (at, of): (usize, usize) = (at.parse().unwrap(), of.parse().unwrap());
    let options = layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None };
    let mut layers = layers::gather(&options)?.layers;
    if let Ok(chosen) = fs::read_to_string(Path::new(user).join("visual.txt")) {
        use layers::content::visual;
        let choices: Vec<_> = chosen.lines().map(|id| visual::Choice { id: id.into(), name: id.into() }).collect();
        let options = layers::ResolveOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into() };
        let plan = visual::apply(&mut layers, &options, &choices, &[], &false.into())?;
        if plan.order.len() != choices.len() { return Err(io::Error::other(plan.warnings.join(" "))) }
    }
    let decode = content_reader_settings::settings::read_keys(Path::new(user))?.texture_decode();
    let size = shader_pipeline::artwork::map_size(&layers).map_err(io::Error::other)?;
    let (shown, cache_of_windows, _first, declared_for_map) = layers.artwork("map icons and interface", |stack| {
        let windows = windows::WindowCache::new(Arc::new(stack.clone()));
        let first = windows.at(SCREEN)?;
        Ok((stack.clone(), windows, first, resources::Registry::load_object_layers_kept(stack)?))
    })?;
    let fell = layers.read_warnings().overlay_refusals();
    if show.first().is_some_and(|own| own == "open") {
        shown.set_cache_dir(Path::new(cache));
        println!("keeps files: {}", shown.saved().is_some());
        let sizes = SCALES.map(|scale| gui_resources::viewport(SCREEN, scale));
        for round in ["first", "again", "again", "again"] {
            shown.release_caches();
            cost::opened(&format!("{round} windows"), || native::read_layers_kept_at(&shown, sizes[1]).unwrap());
            cost::opened(&format!("{round} other size"), || native::read_layers_kept_at(&shown, sizes[0]).unwrap());
            cost::opened(&format!("{round} sprites"), || resources::Registry::load_object_layers_kept(&shown).unwrap());
            std::thread::sleep(std::time::Duration::from_secs(4));
        }
        return Ok(());
    }
    let registry = Arc::new(resources::Registry::load(&shown)?);
    let texts = localisation::read(&layers, "english")?;
    let viewports = SCALES.map(|scale| gui_resources::viewport(SCREEN, scale));
    let guis = [0, 1, 2].map(|v: usize| Arc::clone(&cache_of_windows.at(viewports[v].map(|side| side as u32)).unwrap().guis));

    let (mut names, mut boxes) = (BTreeSet::new(), BTreeSet::new());
    for path in shown.paths()?.filter(|path| path.starts_with(b"interface/") && path.ends_with(b".gui")) { if let Ok(bytes) = shown.read_path(path) { for own in native::read_at(&bytes, viewports[1]).templates() { names.insert(own.name_bytes().to_ascii_lowercase()); boxes.extend(dump::elements(own).into_iter().filter(|own| own.kind == native::Kind::TextSprite).map(|own| own.name_bytes().to_vec())); } } }
    let all: Vec<Vec<u8>> = names.into_iter().filter(|name| guis[1].template(name).is_some()).collect();
    let costs = show.first().is_some_and(|own| own == "cost");
    let own: Vec<&Vec<u8>> = if costs { all.iter().filter(|name| cost::WINDOWS.iter().any(|own| own.as_bytes().eq_ignore_ascii_case(name))).collect() } else { all.iter().skip(at).step_by(of).collect() };
    let small: Vec<Vec<u8>> = all.iter().filter(|name| guis.iter().all(|guis| guis.template(name).is_some_and(|own| own.container().is_some() && dump::elements(own).len() < 30))).cloned().collect();
    let items: Vec<Vec<u8>> = small.iter().skip(at % 7).step_by((small.len() / 50).max(1)).cloned().collect();

    let declared: Vec<Vec<u8>> = registry.files.iter().flat_map(|file| &file.1.sprites).map(|own| own.name.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    let mut kinds: BTreeMap<String, Vec<&Vec<u8>>> = BTreeMap::new();
    for name in &declared {
        let Some(facts) = registry.sprite(name) else { continue };
        let mut kind = facts.kind.keyword().to_owned();
        if let Some(plain) = facts.kind.plain() { write!(kind, " {} {} {}", !plain.masking_texture.is_empty(), !plain.animations.is_empty(), plain.frame_direction_y()).unwrap() }
        kinds.entry(kind).or_default().push(name);
    }
    let sprites: Vec<Vec<u8>> = kinds.into_values().flat_map(|names| { let step = names.len().div_ceil(12); names.into_iter().skip(at % step).step_by(step).cloned().collect::<Vec<_>>() }).collect();

    let boxes: Vec<Vec<u8>> = boxes.into_iter().filter(|name| !name.is_empty() && registry.sprite(name).is_none()).collect();
    let mut assets = Assets::default();
    for guis in &guis {
        let map = windows::NativeWindows::of(Arc::clone(guis))?;
        if at == 0 { assets.extend(map.assets(&texts)) }
        for name in own.iter().copied().chain(&items) { if let Some(root) = guis.template(name) { assets.extend(native_gui::assets_in(root, &|name| guis.template(name), &texts)) } }
        for name in [native_gui::text_sprites::TOOLTIP, b"defaultTextBox"] { if let Some(root) = guis.template(name) { assets.extend(native_gui::assets_in(root, &|name| guis.template(name), &texts)) } }
    }
    assets.add_text("\u{13}GFX_convoy_texticon \u{13}convoy_texticon \u{13}army_experience \u{13}nothing_like_it \u{13}decision_icon_small|2 ");
    assets.sprites.extend(sprites.iter().cloned());
    assets.sprites.retain(|name| costs || name == native_gui::FALLBACK_SPRITE || dump::hash(&dump::word(name)) % 400 != 7);
    let mut gui = GuiResources::new(Arc::clone(&registry), b"l_english", size, decode);
    gui.load(&shown, &assets, &mut Vec::new())?;
    for effect in gui.effects() { effect.warm() }

    let told = |v: usize| Told { gui: GuiAssets { gui: &gui, guis: &guis[v], localisation: &texts, flags: None, physical_viewport: None, portrait_textures: None }, physical: SCREEN.map(|side| side as i32) };
    let mut file = Bytes::default();
    file.n(SCALES.len());
    for (scale, viewport) in SCALES.iter().zip(&viewports) { file.f(&[*scale]); file.i(viewport) }
    let mut effects = Effects::default();
    file.pictures(&told(1), &assets, &declared, &mut effects);
    if costs {
        fs::write(format!("{out}.told"), &file.0)?;
        fs::write(format!("{out}.rust"), cost::cost(&told(1), &guis[1], viewports[1]))?;
        return Ok(());
    }
    let loaded = if at == 0 { loaded(fell, &declared_for_map) } else { Vec::new() };
    let mut out_text = String::new();
    let show = show.first().map(String::as_str);
    for v in 0..SCALES.len() {
        let told = told(v);
        let items: Vec<Vec<u8>> = items.iter().filter(|name| guis[v].template(name).is_some_and(|root| Instance::construct(root, viewports[v], &told).is_ok())).cloned().collect();
        let mut play = Play::new(&told, &guis[v], &effects, viewports[v], v, &items, &sprites, &boxes, steps.parse().unwrap(), show);
        for name in &own { play.window(name) }
        play.tooltips();
        if at == 0 { play.numbers(&loaded) }
        for (index, (name, kind)) in POOLED.iter().enumerate() { if index % of == at { play.pool(name.as_bytes(), *kind) } }
        file.0.extend(play.script.0);
        out_text += &play.out;
    }
    file.u8(0xff);
    fs::write(format!("{out}.told"), file.0)?;
    fs::write(format!("{out}.rust"), out_text)?;
    println!("{} windows, {} items, {} sprites, {} fonts, {} effects", own.len(), items.len(), assets.sprites.len(), assets.fonts.len(), effects.0.len());
    Ok(())
}

fn loaded(fell: Option<String>, registry: &resources::Registry) -> Vec<(&'static str, String)> {
    let effects = Effects::default();
    let say = |put: &dyn Fn(&mut dump::Dump<'_>)| { let mut own = dump::Dump::new(&effects); put(&mut own); own.end(); own.text };
    let refused = match registry.kept_sprites() { Some(kept) => kept.refused().clone(), None => native::sprites::Refused::of(&registry.files) };
    let refused: Vec<String> = refused.lines.into_iter().chain(registry.fonts.fonts().iter().flat_map(|font| &font.facts.refusals).map(|refusal| format!("font {refusal}"))).collect();
    vec![
        ("notes", say(&|d| d.o(fell.as_ref(), |d, own| d.t(own)))),
        ("refused", say(&|d| if !refused.is_empty() { d.t(format!("Interface files: {} refusals of what the game does not define: {}.", refused.len(), refused.join("; "))) })),
        ("sprites", say(&|d| for (name, facts) in registry.visible_sprites() {
            d.t(name);
            match native::sprites::usable(facts) { Ok((_, texture, frames)) => { d.o(texture, |d, own| d.t(own.as_bytes())); d.n(frames) } Err(why) => d.t(why) }
        })),
    ]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tables = executable_tables::installed(Path::new(&args[0])).unwrap().tables;
    std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(1 << 28).spawn_scoped(scope, || executable_tables::scope(Some(tables), || run(&args).unwrap())).unwrap().join().unwrap();
    });
}
