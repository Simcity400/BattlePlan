use super::{Dice, Read, VIEW, of_windows, windows};
use crate::tell::{Line, Teller, word};
use content_reader_gui::gui::native::Element;
use std::{collections::BTreeMap, io};
use viewer_foundation::tooltip_text::{TextIcons, Tooltip};
use viewer_gpu::icon_tracks::IconAnchor;
use viewer_native_gui::{
    counter_hovers::{gui_authored::Authored, task_force_port::Metadata},
    gui_resources::{HitMode, HitRectangle, hit_rectangles, observer_hit_rectangle},
    icon_windows::{Drawn, Owner, Painted, Plan, PoolView},
    native_gui::{self, lifecycle::{Instance, MapIconPool, Tick}},
    native_resources::Context,
    native_windows::NativeWindows,
    sprites::{self, Batch, WindowKey, WindowPool},
    tooltip_state::{self, TooltipDefines, TooltipPosition},
};
use viewer_runtime::unit_rules::NavalMember;

fn notes(own: &BTreeMap<String, usize>, out: &mut Vec<String>) { out.extend(own.iter().map(|(line, count)| format!("note {count} {}", word(line.as_bytes())))) }

/// All elements of a window whose path is theirs alone.
fn elements(root: &Element) -> Vec<&Element> {
    let mut all = Vec::new();
    fn walk<'a>(own: &'a Element, all: &mut Vec<&'a Element>) { all.push(own); for child in &own.children { walk(child, all) } }
    walk(root, &mut all);
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for own in &all { *count.entry(own.path.as_str()).or_default() += 1 }
    all.into_iter().filter(|own| count[own.path.as_str()] == 1).collect()
}

pub fn run(read: &Read, out: &mut Vec<String>) -> io::Result<()> {
    let mut dice = Dice(11);
    tips(read, &mut dice, out)?;
    pools(read, &mut dice, out)?;
    hits(read, &mut dice, out)?;
    ports(&mut dice, out);
    Ok(())
}

fn tips(read: &Read, dice: &mut Dice, out: &mut Vec<String>) -> io::Result<()> {
    viewer_tooltip::install();
    let root = read.guis.template(b"ToolTip").unwrap();
    let mut assets = of_windows(read, &[root]);
    let mut texts: Vec<String> = ["Berlin", "A\u{11}RB\u{11}!C", "one\ntwo\n\nthree", "\u{13}GFX_army_experience 5", "", "\u{12}GER and \u{12}SOV", "Paris – Süd—Ost \u{2039}not recorded\u{203a}"].map(str::to_owned).to_vec();
    let mut all = Vec::new();
    read.texts.for_each_uncached(|_, value| if value.len() < 500 { all.push(value.to_owned()) });
    all.sort();
    for _ in 0..260 { texts.push(all[dice.below(all.len() as u64) as usize].clone()) }
    for text in &texts { for icon in text.split('\u{13}').skip(1) { let name: String = icon.chars().take_while(|own| own.is_alphanumeric() || *own == '_').collect(); assets.sprites.insert(name.clone().into_bytes()); assets.sprites.insert(format!("GFX_{name}").into_bytes()); } }
    out.push("group".into());
    for (kind, names) in [("s", &assets.sprites), ("f", &assets.fonts), ("t", &assets.textures)] { out.extend(names.iter().map(|name| format!("want {kind} {}", word(name)))) }
    let (gui, images) = read.load(&assets)?;
    let own = read.assets(&gui);
    let teller = Teller { images: &images, shift: 0 };
    let defines = TooltipDefines::read(&content_reader_defines::defines::for_layers(&read.layers)?)?;
    for text in &texts {
        let point = [dice.between(0.0, 1280.0), dice.between(0.0, 720.0)];
        let time = dice.between(0.0, 4.0);
        out.push(format!("tip {} {:08x} {:08x} {:08x}", word(text.as_bytes()), time.to_bits(), point[0].to_bits(), point[1].to_bits()));
        let mut batch = Batch::default();
        let told = tooltip_state::draw_registered(&own, &mut batch, text, TooltipPosition { point, anchor: None }, [1280.0, 720.0], &defines, time);
        out.extend(batch.quads.iter().map(|quad| teller.quad(quad)));
        notes(&told, out);
    }
    Ok(())
}

fn pools(read: &Read, dice: &mut Dice, out: &mut Vec<String>) -> io::Result<()> {
    let native = NativeWindows::of(read.guis.clone())?;
    for (name, kind, alignment) in [("faction_ping_map_icon", MapIconPool::Ping, 0x12u8), ("resource_mapicon", MapIconPool::Resource, 0x14), ("naval_combat_results_mapicon", MapIconPool::CombatResults, 0), ("victory_point_mapicon", MapIconPool::Label, 0x12), ("land_combat_mapicon", MapIconPool::LandCombat, 0x24), ("naval_combat_mapicon", MapIconPool::Combat, 0x12), ("raid_map_icon", MapIconPool::Raid, 0x12), ("air_base_mapicon", MapIconPool::AirBase, 0x14), ("no_such_window", MapIconPool::Raid, 0)] {
        let empty: Vec<&Element> = read.guis.template(name.as_bytes()).into_iter().collect();
        let assets = of_windows(read, &empty);
        out.push("group".into());
        for (kind, names) in [("s", &assets.sprites), ("f", &assets.fonts), ("t", &assets.textures)] { out.extend(names.iter().map(|name| format!("want {kind} {}", word(name)))) }
        let (gui, images) = read.load(&assets)?;
        let own = read.assets(&gui);
        let teller = Teller { images: &images, shift: 0 };
        let all = empty.first().map(|root| elements(root)).unwrap_or_default();
        let text = all.iter().find(|own| own.text_box().is_some()).map(|own| own.path.clone());
        let icon = all.iter().find(|own| own.icon().is_some()).map(|own| own.path.clone());
        for padded in [true, false] {
            out.push(format!("pool {name} {} {alignment}", i32::from(padded)));
            for path in [&text, &icon] { out.push(format!("at {}", path.as_ref().map_or("-".into(), |own| word(own.as_bytes())))) }
            let mut view: PoolView<u32> = PoolView::default();
            view.set_resources_stamp(Some(1));
            let mut time = 1.0f32;
            let mut places: Vec<(u32, [f32; 2], bool, u32)> = (0..if name == "naval_combat_results_mapicon" { 100 } else { 14 }).map(|id| (id * 3, [dice.between(-150.0, 1400.0), dice.between(-90.0, 800.0)], dice.below(9) == 0, 0)).collect();
            for frame in 0..9 {
                time += [0.016, 0.05, 0.3][dice.below(3) as usize];
                if frame % 3 == 2 { let gone = dice.below(places.len() as u64) as usize; places.swap_remove(gone); places.push((100 + frame, [dice.between(0.0, 1200.0), 300.0], false, 0)) }
                for own in &mut places { if dice.below(3) == 0 { own.1 = [own.1[0] + dice.between(-40.0, 40.0), own.1[1] + dice.between(-40.0, 40.0)] } if dice.below(4) == 0 { own.3 += 1 } }
                out.push(format!("frame {:08x}", time.to_bits()));
                out.extend(places.iter().map(|own| format!("owner {} {:08x} {:08x} {} {}", own.0, own.1[0].to_bits(), own.1[1].to_bits(), i32::from(own.2), own.3)));
                out.push("present".into());
                let owners: Vec<Owner> = places.iter().map(|own| Owner { id: own.0, screen: own.1, dirty: own.2 }).collect();
                let context = Context { resources: &own, windows: &native, viewport: VIEW, time: Some(time) };
                let plan = Plan { name, kind, alignment, owners: &owners };
                let mut told = BTreeMap::new();
                let version = |owner: u32| places.iter().find(|own| own.0 == owner).unwrap().3;
                let write = |owner: u32, _, instance: &mut Instance, root: &Element| -> Result<(), String> {
                    let find = |path: &Option<String>| path.as_ref().and_then(|path| elements(root).into_iter().find(|own| own.path == *path));
                    if let Some(element) = find(&text) { instance.set_text(root, element, &format!("No {} of {}", owner, version(owner)), &own)? }
                    if let Some(element) = find(&icon) { instance.set_frame(root, element, (owner % 3) as i32 + 1)? }
                    if owner % 7 == 3 { return Err(format!("nobody knows {owner}")) }
                    Ok(())
                };
                // As the layers do it: a window that stands is painted once, and moved when it stands elsewhere.
                let mut show = |own_drawn: &Drawn, kept: Option<(u64, &mut Painted<u32, Option<IconAnchor>>)>| {
                    out.push(format!("shown {} {} {}", own_drawn.owner, own_drawn.origin[0], own_drawn.origin[1]));
                    let mut batch = Batch::default();
                    let layer = sprites::layer(2, own_drawn.owner, 3);
                    batch.at_layer(layer);
                    let draw = |batch: &mut Batch| native_gui::draw(&own_drawn.layout, own_drawn.origin, &own, batch);
                    let done = match kept {
                        Some((generation, painted)) => painted.paint(WindowKey::new(WindowPool::LandCombat, 0, u64::from(own_drawn.owner)), own_drawn.owner, generation, own_drawn.origin, layer, None, &mut batch, draw),
                        None => draw(&mut batch),
                    };
                    if let Err(why) = done { out.push(format!("refused {}", word(why.to_string().as_bytes()))) }
                    out.extend(batch.quads.iter().map(|quad| teller.quad(quad)));
                };
                if padded {
                    let _ = view.present_recorded(&context, &plan, Box::new(|_, _| Ok(())), write, |owner| version(*owner), false, &mut told);
                    let (drawn, painted) = view.painted();
                    for (own_drawn, generation) in drawn { show(own_drawn, Some((generation, painted))) }
                    painted.finish();
                } else { for own_drawn in view.present(&context, &plan, Box::new(|_, _| Ok(())), write, &mut told) { show(&own_drawn, None) } }
                notes(&told, out);
                out.push(format!("running {} {}", i32::from(view.take_running()), view.retry().map_or("-".into(), |own| own.requests.to_string())));
            }
        }
    }
    Ok(())
}

struct Icons;
impl TextIcons for Icons { fn icon(&self, name: &str) -> Option<(u32, i64)> { (name.len() % 5 != 0).then_some((3, (name.len() % 4) as i64)) } }

fn place(own: Option<&HitRectangle>, assets: &dyn native_gui::Resources, out: &mut Vec<String>, what: &str) {
    let mut line = Line::new(what);
    match own {
        None => line.raw("-"),
        Some(own) => {
            line.f(&own.rect); line.n(own.order); line.b(own.supported); line.b(own.disabled);
            match &own.geometry {
                None => line.raw("-"),
                Some(area) => {
                    match area.bounds() { Some(rect) => line.f(&rect), None => line.raw("none") }
                    let [x, y, w, h] = own.rect;
                    let _ = assets;
                    for point in [[x + 1.0, y + 1.0], [x + w * 0.5, y + h * 0.5], [x - 3.0, y], [x + w + 2.0, y + h * 0.5]] { line.b(area.contains(point)) }
                }
            }
        }
    }
    out.push(line.0);
}

fn hits(read: &Read, dice: &mut Dice, out: &mut Vec<String>) -> io::Result<()> {
    let texts = &read.texts;
    let roots: Vec<_> = windows(read, 9);
    for roots in roots.chunks(40) {
        let assets = of_windows(read, roots);
        out.push("group".into());
        for (kind, names) in [("s", &assets.sprites), ("f", &assets.fonts), ("t", &assets.textures)] { out.extend(names.iter().map(|name| format!("want {kind} {}", word(name)))) }
        let (gui, _) = read.load(&assets)?;
        let own = read.assets(&gui);
        for root in roots {
            let origin = [dice.below(90) as i32 - 30, dice.below(40) as i32];
            out.push(format!("hits {} {} {}", word(root.name_bytes()), origin[0], origin[1]));
            let laid = (|| {
                let mut instance = Instance::construct(root, VIEW, &own)?;
                let _ = instance.gui_show(root, root);
                instance.settle_transitions();
                for step in [0.0, 0.5] { instance.tick(root, &own, Tick { time: 3.0 + step, dt: f32::min(step, 0.1) })? }
                instance.layout_with_regions(root, &own, None, true).map_err(|_| "refused".to_owned())
            })();
            let layout = match laid { Ok(Some(layout)) => layout, _ => { out.push("laid 0".into()); continue } };
            out.push("laid 1".into());
            let mut told = BTreeMap::new();
            for element in elements(root) {
                out.push(format!("element {}", word(element.path.as_bytes())));
                for one in hit_rectangles(element, &layout, origin, &own, &mut told) { place(Some(&one), &own, out, "drawn") }
                place(observer_hit_rectangle(element, &layout, origin, &own, &mut told, HitMode::NativeGeometry).as_ref(), &own, out, "native");
                for disabled in [false, true] {
                    let Some(tip) = Authored::read(element, disabled) else { continue };
                    let mut card = Tooltip::default();
                    tip.fallback(texts, &Icons, &mut card);
                    out.push(format!("words {} {} {}", i32::from(disabled), word(card.title.as_bytes()), word(card.body.as_bytes())));
                    out.extend(card.refused.iter().map(|(line, count)| format!("note {count} {}", word(line.as_bytes()))));
                }
            }
            notes(&told, out);
        }
    }
    Ok(())
}

fn ports(dice: &mut Dice, out: &mut Vec<String>) {
    let maybe = |dice: &mut Dice| [None, Some(false), Some(true)][dice.below(3) as usize];
    let told = |own: Option<bool>| match own { None => "-", Some(true) => "1", Some(false) => "0" };
    let aggression = [1i64, 2, 3, 4, 5];
    for _ in 0..3000 {
        let count = dice.below(4);
        let mut line = Line::new("port");
        line.n(count as usize);
        let inputs: Vec<_> = (0..count).map(|_| replay_data::rows::TaskForceCounterInputRow { running_away: dice.below(2) as u8, engagement_rule: dice.below(6) as i32, mission_region_count: dice.below(2) as i32, repair_parent: u64::from(dice.below(5) == 0), detached_activity: dice.below(2) as i32, repair_last_mission: dice.below(4) as i32, ..Default::default() }).collect();
        let members: Vec<NavalMember<'_>> = inputs.iter().map(|inputs| NavalMember { visible: true, own: dice.below(4) != 0, mission: dice.below(11) as u32, has_fleet: dice.below(3) != 0, inputs: (dice.below(6) != 0).then_some(inputs), fleet_regions: [None, Some(0), Some(2)][dice.below(3) as usize], pride: maybe(dice) }).collect();
        for own in &members {
            line.b(own.own); line.n(own.mission as usize); line.b(own.has_fleet);
            match own.fleet_regions { Some(count) => line.n(count as usize), None => line.raw("-") }
            line.raw(told(own.pride));
            match own.inputs { None => line.raw("-"), Some(own) => { line.raw("i"); line.n(own.running_away as usize); line.n(own.engagement_rule as usize); line.n(own.mission_region_count as usize); line.n(own.repair_parent as usize); line.n(own.detached_activity as usize); line.n(own.repair_last_mission as usize) } }
        }
        let own = Metadata::from_members(&members, &aggression, 1, 0, Ok(false));
        line.raw("="); for value in [own.hold_fire, own.idle, own.no_regions, own.pride] { line.raw(told(value)) }
        out.push(line.0);
    }
}
