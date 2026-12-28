//! The windows of the game that stand by themselves (designers of equipment and divisions, organisations, events, the refusal), composed by the Rust app's own `viewer_game_windows::open` and `compose`
//! and written down, each value, place, hover and sprite.
//!
//!     designs-parity explore RECORDING GAME USER CACHE OUT HOURS TAGS LIMIT [KINDS]    chooses designs by rule, clicks through each window and writes OUT.cases and OUT.txt
//!     designs-parity cases   RECORDING GAME USER CACHE OUT CASES [FULL]                 writes OUT.txt for a list of cases
//!     designs-parity edits   IN OUT                                                    (in edits.rs) how serde writes each saved text back
//!
//! A case is a line of words with a blank between them, `%xx` for unusual bytes and `~` for none:
//!     NAME KIND HOUR SUBJECT SCALE SUB_VIEW UNLOCKED DRAFT DESIGN_NAME CARET SAVED_EDIT SCROLL
mod tell;
use replay_data::rows::{TableId, tables};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fmt::Write as _,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};
use tell::word;
use viewer_foundation::tables::whole_rows;
use viewer_game_windows::facts::{Art, Asked, Reading, Recorded, Subject, View};
use viewer_native_gui::sprites::Batch;
use viewer_window_host::{Composition, GameWindowError, GameWindowRegion, GameWindowScrollControl, Service};

type Failure = Box<dyn std::error::Error>;

#[derive(Clone)]
struct Case { name: String, kind: String, hour: i32, subject: String, view: View }

fn opt(text: Option<&str>) -> String { text.map_or("~".into(), |own| word(own.as_bytes())) }
fn unword(text: &str) -> String {
    let (bytes, mut out, mut at) = (text.as_bytes(), Vec::new(), 0);
    if text == "%" { return String::new() }
    while at < bytes.len() {
        if bytes[at] == b'%' { out.push(u8::from_str_radix(&text[at + 1..at + 3], 16).unwrap()); at += 3 } else { out.push(bytes[at]); at += 1 }
    }
    String::from_utf8(out).unwrap()
}
fn unopt(text: &str) -> Option<String> { (text != "~").then(|| unword(text)) }
impl Case {
    fn line(&self) -> String {
        let view = &self.view;
        let scroll = if view.scroll.is_empty() { "~".into() } else { view.scroll.iter().map(|(list, at)| format!("{}={at}", word(list.as_bytes()).replace('=', "%3d"))).collect::<Vec<_>>().join("|") };
        format!("{} {} {} {} {} {} {} {} {} {} {} {scroll}", self.name, self.kind, self.hour, word(self.subject.as_bytes()), view.scale, opt(view.sub_view.as_deref()), u8::from(view.unlocked_only), u8::from(view.draft),
            opt(view.design_name.as_deref()), view.name_caret.map_or("~".into(), |at| at.to_string()), opt(view.saved_edit.as_deref()))
    }
    fn of(line: &str) -> Self {
        let words: Vec<&str> = line.split(' ').collect();
        let scroll = if words[11] == "~" { BTreeMap::new() } else { words[11].split('|').map(|one| { let (list, at) = one.split_once('=').unwrap(); (unword(list), at.parse().unwrap()) }).collect() };
        Self { name: words[0].into(), kind: words[1].into(), hour: words[2].parse().unwrap(), subject: unword(words[3]), view: View { scale: words[4].parse().unwrap(), sub_view: unopt(words[5]), scroll, unlocked_only: words[6] == "1", draft: words[7] == "1", design_name: unopt(words[8]), name_caret: words[9].parse().ok(), saved_edit: unopt(words[10]) } }
    }
}

struct Bench { service: Service, art: Art, frames: Arc<playback_frames::Frames>, definitions: Option<Arc<dataset::definitions::Definitions>>, branch: u64, revision: String, full: bool, tips: HashMap<String, String>, warmed: HashSet<usize> }

fn fnv(text: &str) -> u64 { text.bytes().fold(0xcbf2_9ce4_8422_2325, |held, byte| (held ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)) }

impl Bench {
    fn compose(&mut self, case: &Case) -> Result<Composition, GameWindowError> {
        let once = |bench: &Self| {
            let asked = Asked { kind: case.kind.clone(), subject: case.subject.clone(), source_id: "designs".into(), revision: bench.revision.clone(), branch: bench.branch, hour: case.hour };
            let subject = match case.kind.as_str() { "designer" => Subject::Equipment, "organisation" => Subject::Organisation, "event" => Subject::Event, "division" => Subject::Division, _ => Subject::Refused { title: "Equipment Designer", why: &case.subject } };
            let (window, facts) = viewer_game_windows::open(subject, &Reading { asked: &asked, frames: Some(&bench.frames), definitions: bench.definitions.as_ref() })?;
            window.compose(&bench.service, &bench.art, &facts, &case.view, &AtomicBool::new(false))
        };
        let made = once(self)?;
        // As the first picture on the screen does: until a shader is there the app draws each letter of a text by itself.
        if self.warm(&made.batch) { once(self) } else { Ok(made) }
    }
    fn warm(&mut self, batch: &Batch) -> bool {
        fn one(own: &viewer_native_gui::native_shader::draw::Quad, warmed: &mut HashSet<usize>) -> bool {
            let is_new = warmed.insert(Arc::as_ptr(&own.effect.asset) as *const () as usize);
            if is_new { own.effect.asset.warm(); }
            own.bake.iter().flat_map(|bake| bake.draws.iter()).fold(is_new, |held, draw| one(draw, warmed) | held)
        }
        batch.quads.iter().filter_map(|quad| quad.exact.as_ref()?.native.as_ref()).fold(false, |held, native| one(native, &mut self.warmed) | held)
    }
    fn quads(&self, batch: &Batch, own: &Composition, out: &mut Vec<String>, is_full: bool) {
        let teller = tell::Teller { images: &own.images, shift: 0 };
        for quad in &batch.quads {
            let line = teller.quad(quad);
            let path = quad.exact.as_ref().and_then(|exact| exact.native.as_ref()).map_or("-".into(), |native| word(native.path.as_bytes()));
            out.push(if is_full { line } else { format!("q {path} {:016x}", fnv(&line)) });
        }
    }
    fn tip(&mut self, own: &Composition, region: &GameWindowRegion) -> Option<String> {
        let tip = region.tooltip.as_ref()?;
        let parts: Vec<&str> = [Some(tip.title.as_str()), tip.body.as_deref(), tip.detail.as_deref()].into_iter().flatten().filter(|part| !part.trim().is_empty()).collect();
        if parts.is_empty() { return None }
        let line = parts.join("\n");
        if let Some(held) = self.tips.get(&line) { return Some(held.clone()) }
        let told = match own.tooltip.as_ref().map_err(Clone::clone).and_then(|art| art.bake(&line)) {
            Ok(tip) => { let mut quads = Vec::new(); self.quads(&tip.batch, own, &mut quads, true); format!("{} {} {} {:016x}", tip.size[0], tip.size[1], quads.len(), fnv(&quads.join("\n"))) }
            Err(why) => format!("refused {}", word(why.as_bytes())),
        };
        // Icons that are still to be read with a later window would change it.
        self.tips.insert(line, told.clone());
        Some(told)
    }
    fn told(&mut self, case: &Case, own: &Composition, out: &mut Vec<String>) {
        out.push(format!("size {} {}", own.logical_size[0], own.logical_size[1]));
        out.push(format!("origin {} {}", own.extent_origin[0], own.extent_origin[1]));
        out.push(format!("head {} {} {} {} {} {}", opt(own.title.as_deref()), own.read_hour.map_or("~".into(), |hour| hour.to_string()), opt(own.back_view.as_deref()), u8::from(own.design_edited), u8::from(own.needs_design_button), opt(own.art_label.as_deref())));
        for region in &own.regions {
            let mut line = tell::Line::new("region");
            line.w(&region.path);
            line.f(&region.rect);
            match region.clip { Some(clip) => line.f(&clip), None => line.raw("~") }
            line.b(region.disabled); line.b(region.close); line.b(region.passthrough);
            line.raw(&opt(region.label.as_deref())); line.raw(&opt(region.view.as_deref())); line.raw(&opt(region.preview.as_deref()));
            line.n(region.modified_views.len());
            for (held, view) in &region.modified_views { line.b(held.shift); line.b(held.ctrl); line.w(view) }
            match &region.scroll {
                Some(scroll) => {
                    line.w(&scroll.list); line.b(scroll.vertical); line.f(&[scroll.position, scroll.range, scroll.step, scroll.page]);
                    line.raw(&match scroll.control { GameWindowScrollControl::List => "List".into(), GameWindowScrollControl::Step { direction } => format!("Step/{direction}"), GameWindowScrollControl::Track => "Track".into(), GameWindowScrollControl::Thumb { travel, thumb } => format!("Thumb/{travel}/{thumb}") });
                }
                None => line.raw("~"),
            }
            match &region.tooltip {
                Some(tip) => { line.w(&tip.title); line.raw(&opt(tip.body.as_deref())); line.raw(&opt(tip.detail.as_deref())); line.n(tip.missing.len()); for why in &tip.missing { line.w(why) } }
                None => line.raw("~"),
            }
            out.push(line.0);
            if let Some(told) = self.tip(own, region) { out.push(format!("tip {} {told}", word(region.path.as_bytes()))) }
        }
        for one in &own.text { out.push(format!("text {} {} {} {}", word(one.path.as_bytes()), word(one.label.as_bytes()), opt(one.value.as_deref()), opt(one.missing.as_deref()))) }
        for one in &own.placeholders { let mut line = tell::Line::new("placeholder"); line.w(&one.path); line.f(&one.rect); line.w(&one.label); out.push(line.0) }
        for one in &own.warnings { out.push(format!("warning {}", word(one.as_bytes()))) }
        for (what, why) in &own.withheld { out.push(format!("withheld {} {}", word(what.as_bytes()), word(why.as_bytes()))) }
        for light in &own.lights { out.push(format!("light {}", word(light.path.as_bytes()))) }
        // Also with a menu, a choice or a scrolled list open, where one part lies over another.
        hits(own, out);
        self.quads(&own.batch, own, out, self.full);
    }
    fn write(&mut self, case: &Case, out: &mut impl std::io::Write) -> Option<Composition> {
        let mut lines = vec![format!("case {}", case.line())];
        let began = Instant::now();
        let made = self.compose(case);
        let took = began.elapsed();
        match &made {
            Ok(own) => self.told(case, own, &mut lines),
            Err(why) => lines.push(format!("failed {}", word(why.to_string().as_bytes()))),
        }
        println!("{} {} {}: {} lines, composed in {:.1} ms", case.name, case.kind, case.subject.replace('\u{1f}', " ").chars().take(40).collect::<String>(), lines.len(), took.as_secs_f64() * 1e3);
        writeln!(out, "{}", lines.join("\n")).unwrap();
        made.ok()
    }
}
/// What the pointer meets, by the app's own search, on a grid of points: for each region how many of them and which.
fn hits(own: &Composition, out: &mut Vec<String>) {
    for wheel in [false, true] {
        let mut met: BTreeMap<usize, (u32, String)> = BTreeMap::new();
        for y in (0..own.logical_size[1]).step_by(13) { for x in (0..own.logical_size[0]).step_by(13) {
            if let Some(at) = app_details::details::game::region_at(&own.regions, [x as f32 + 0.25, y as f32 + 0.25], wheel) { let held = met.entry(at).or_default(); held.0 += 1; write!(held.1, "{x},{y};").unwrap() }
        } }
        for (at, (count, places)) in met { out.push(format!("hit {} {} {count} {:016x}", u8::from(wheel), word(own.regions[at].path.as_bytes()), fnv(&places))) }
    }
}

fn plain_path(path: &str) -> String { path.chars().map(|own| if own.is_ascii_digit() { '#' } else { own }).collect() }
fn window_of(own: &Composition) -> String { own.batch.quads.iter().find_map(|quad| Some(quad.exact.as_ref()?.native.as_ref()?.path.split(['/', '.']).next()?.to_owned())).unwrap_or_default() }

struct Walk { cases: Vec<String>, seen: HashMap<String, u32>, limit: usize }
impl Walk {
    fn allows(&mut self, key: String, quota: u32) -> bool { let held = self.seen.entry(key).or_default(); *held += 1; *held <= quota }
    /// The window as it opens and as a draft, and whatever its places lead to, each kind of place a few times over all windows.
    fn go(&mut self, bench: &mut Bench, bases: Vec<Case>, out: &mut impl std::io::Write) {
        self.seen.clear();
        let mut queue: VecDeque<(Case, u32)> = bases.into_iter().map(|base| (base, 0)).collect();
        while let Some((mut case, depth)) = queue.pop_front() {
            if self.cases.len() >= self.limit { return }
            case.name = format!("c{:04}", self.cases.len());
            self.cases.push(case.line());
            let Some(made) = bench.write(&case, out) else { continue };
            let of = window_of(&made);
            if depth == 0 && case.view.sub_view.is_none() {
                if matches!(case.kind.as_str(), "designer" | "division") {
                    queue.push_back((Case { view: View { draft: true, ..case.view.clone() }, ..case.clone() }, 1));
                    if self.allows(format!("{of} unlocked"), 1) { queue.push_back((Case { view: View { unlocked_only: true, ..case.view.clone() }, ..case.clone() }, 1)) }
                    if self.allows(format!("{of} names"), 1) {
                        for (name, caret) in [("", 0), ("Ä long name of a design", 0), ("Ä long name of a design", 5), ("Ä long name of a design", 24)] { queue.push_back((Case { view: View { draft: true, design_name: Some(name.into()), name_caret: Some(caret), ..case.view.clone() }, ..case.clone() }, 9)) }
                    }
                }
                if self.allows(format!("{of} scale"), 1) { queue.push_back((Case { view: View { scale: 1.5, ..case.view.clone() }, ..case.clone() }, 9)) }
            }
            if depth > 3 { continue }
            for region in &made.regions {
                let place = plain_path(&region.path);
                if let Some(scroll) = region.scroll.as_ref().filter(|scroll| scroll.control == GameWindowScrollControl::List && scroll.range > 0.0) {
                    let open = case.view.sub_view.as_deref().map(|view| plain_path(view).chars().take(14).collect::<String>()).unwrap_or_default();
                    for (which, at) in [("one", scroll.step.max(1.0)), ("end", scroll.range)] {
                        if case.view.scroll.is_empty() && self.allows(format!("{of} {place} {open} scroll {which}"), 1) {
                            queue.push_back((Case { view: View { scroll: BTreeMap::from([(scroll.list.clone(), at)]), ..case.view.clone() }, ..case.clone() }, 9));
                        }
                    }
                }
                let views = region.view.iter().map(|view| ("press", view)).chain(region.preview.iter().map(|view| ("preview", view))).chain(region.modified_views.iter().map(|(held, view)| (match (held.shift, held.ctrl) { (true, true) => "both", (true, false) => "shift", _ => "ctrl" }, view)));
                for (how, view) in views {
                    if view.starts_with("designer:") || case.view.sub_view.as_ref() == Some(view) || !self.allows(format!("{of} {} {depth} {how} {place}", case.view.draft), if depth <= 1 { 2 } else { 1 }) { continue }
                    let next = View { sub_view: Some(view.clone()), scroll: BTreeMap::new(), ..case.view.clone() };
                    if case.view.draft && depth == 1 && self.allows(format!("{of} {place} saved"), 1) && self.allows(format!("{of} saved"), 2) { queue.push_back((Case { view: View { saved_edit: Some(view.clone()), ..next.clone() }, ..case.clone() }, 9)) }
                    if self.allows(format!("{of} {place} {how} unlocked"), 1) { queue.push_back((Case { view: View { unlocked_only: true, ..next.clone() }, ..case.clone() }, 9)) }
                    queue.push_back((Case { view: next, ..case.clone() }, depth + 1));
                }
            }
        }
    }
}

/// Designs of a country by rule: for each kind the one with the most modules, the one with the fewest and the one in the middle; of the older kinds one for each archetype.
fn chosen(bench: &Bench, hour: i32, tags: &[&str], kinds: &str) -> Result<Vec<Case>, Failure> {
    let read = [TableId::VariantDefinitions, TableId::VariantModules, TableId::LexicalTokens, TableId::Countries, TableId::DivisionTemplates, TableId::IndustrialOrganisations];
    let frame = viewer_window_host::read_through(&bench.frames, bench.branch, hour, &read).map_err(|why| why.to_string())?;
    let words: HashMap<u32, String> = whole_rows::<tables::LexicalTokens>(&*frame)?.iter().map(|row| (row.token, String::from_utf8_lossy(&row.literal).trim_end_matches('\0').to_owned())).collect();
    let mut fitted: HashMap<u64, usize> = HashMap::new();
    for row in whole_rows::<tables::VariantModules>(&*frame)? { if row.definition_token != 0 && words.get(&row.definition_token).is_some_and(|name| name != "empty") { *fitted.entry(row.variant).or_default() += 1 } }
    let mut out = Vec::new();
    let mut add = |kind: &str, subject: String, why: String| { println!("chosen at {hour}: {subject}: {why}"); out.push(Case { name: String::new(), kind: kind.into(), hour, subject, view: View { scale: 1.0, ..View::default() } }) };
    for tag in tags {
        let Some(country) = whole_rows::<tables::Countries>(&*frame)?.iter().find(|row| row.tag == tag.as_bytes()) else { println!("{tag} is not there at {hour}"); continue };
        if kinds.contains('e') {
            let mut own: BTreeMap<String, Vec<(usize, u64, String)>> = BTreeMap::new();
            for row in whole_rows::<tables::VariantDefinitions>(&*frame)?.iter().filter(|row| row.creator_link == country.id) {
                let name = words.get(&row.equipment_token).cloned().unwrap_or_default();
                let archetype = words.get(&row.archetype_token).cloned().unwrap_or_default();
                let group = if name.starts_with("ship_hull") { "1 ship".into() } else if name.contains("tank") && name.contains("chassis") { "0 tank".into() } else if name.contains("airframe") { "2 plane".into() } else { format!("3 {archetype}") };
                own.entry(group).or_default().push((fitted.get(&row.id).copied().unwrap_or(0), row.id, format!("{tag} {name} {}", String::from_utf8_lossy(&row.display_name))));
            }
            let mut older = 0;
            for (group, mut designs) in own {
                designs.sort();
                if group.starts_with('3') { older += 1; if older > 5 { continue } }
                let last = designs.len() - 1;
                for at in if group.starts_with('3') { vec![last] } else { let mut all = vec![last, 0, last / 2]; all.dedup(); all } { let (modules, id, name) = &designs[at]; add("designer", format!("design:{id}"), format!("{group}, {modules} modules, {name}")) }
            }
        }
        if kinds.contains('d') {
            let own: Vec<_> = whole_rows::<tables::DivisionTemplates>(&*frame)?.iter().filter(|row| row.owner == country.id).collect();
            let mut types: Vec<i32> = own.iter().map(|row| row.unit_type).collect(); types.sort(); types.dedup();
            let mut picked: Vec<usize> = types.iter().filter_map(|kind| own.iter().position(|row| row.unit_type == *kind)).collect();
            if !own.is_empty() { picked.extend([0, own.len() / 2, own.len() - 1]) }
            let mut held = HashSet::new();
            for at in picked { if held.insert(at) { let row = own[at]; add("division", native_land::template_view::TemplateShown { template: row.template, hour, stats: Vec::new() }.subject(), format!("{tag} type {} {}", row.unit_type, String::from_utf8_lossy(&row.name))) } }
        }
        if kinds.contains('o') {
            let own: Vec<_> = whole_rows::<tables::IndustrialOrganisations>(&*frame)?.iter().filter(|row| row.country == country.id).collect();
            for at in if own.len() > 2 { vec![0, own.len() / 2, own.len() - 1] } else { (0..own.len()).collect() } { add("organisation", format!("mio:{}", own[at].organisation), format!("{tag} {}", words.get(&own[at].token).cloned().unwrap_or_default())) }
        }
    }
    if kinds.contains('v') {
        let text = |own: &str| Ok(own.to_owned());
        let event = |news, offered, picture: Result<String, String>, options: &[(&str, bool)], note: Option<&str>, seen: &[&str], long: usize| native_politics::feed_view::EventShown {
            news, offered, title: text("The §YTreaty§! of London"), description: Ok(["The delegates met in the great hall, and nobody knew what £pol_power would come of it.\n\n"; 40][..long].concat()), picture,
            options: options.iter().map(|(words, picked)| (text(words), *picked)).collect(), options_note: note.map(str::to_owned), seen: seen.iter().map(|own| (*own).to_owned()).collect(),
        };
        for own in [
            event(false, false, text("GFX_report_event_generic_read_write"), &[("Let us see.", true), ("No.", false)], None, &[], 1),
            event(false, true, text("GFX_report_event_generic_read_write"), &[("Let us see.", false), ("No.", false), ("A §Rthird§! way", false), ("Never", true)], None, &[], 12),
            event(true, false, text("GFX_news_event_generic_read_write"), &[("Interesting.", true)], None, &["Germany", "Italy", "Japan"], 2),
            event(true, true, text("GFX_no_such_picture"), &[], Some("The options were not recorded"), &[], 1),
            event(false, false, Err("The event's picture was not recorded".into()), &[("Yes", true)], None, &["Spain"], 40),
        ] { add("event", own.subject(), "made up".into()) }
        add("event", "event:none".into(), "names none".into());
        add("refused", "That row names no equipment design.".into(), "a refusal".into());
        add("designer", "design:99999999".into(), "no such design".into());
        add("division", "template:99999999".into(), "no such template".into());
        add("organisation", "mio:99999999".into(), "no such organisation".into());
        add("organisation", "mio:x".into(), "no number".into());
    }
    Ok(out)
}

fn main() -> Result<(), Failure> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [recording, game, user, cache, out] = [1, 2, 3, 4, 5].map(|at| PathBuf::from(&args[at]));
    replay_combat::install();
    catalogue::install(&catalogue_native::REGISTRY);
    content_reader_layers::set_hash_cache_dir(cache.clone());
    content_reader_layers::set_install_dirs(game.clone(), user.clone());
    let (_, reader) = app_details::io::open(&recording, &Default::default())?;
    let native = reader.native();
    let on = native.on_reader()?;
    let resolve = content_reader_layers::ResolveOptions { game_dir: game, user_dir: user, cache_dir: cache };
    let content = on.content_shared(&resolve)?;
    let identity = on.recorded().identity();
    let language = identity.language.strip_prefix("l_").unwrap_or(&identity.language).to_owned();
    let mods: Vec<_> = identity.mods.iter().map(|entry| content_reader_layers::content::visual::RecordedMod { id: entry.id.clone(), name: entry.display_name.clone() }).collect();
    let art = native.scoped(|| Art::resolve(Recorded { source_id: "designs", revision: "1", content, resolve, mods: &mods, language }, &[], &AtomicBool::new(false))).map_err(|why| why.to_string())?;
    let branch = on.main();
    let mut bench = Bench { service: Service::default(), art, frames: Arc::new(playback_frames::Frames::new(on.reader(), on.choices().clone())), definitions: native.facts(branch).ok().map(|facts| Arc::clone(&facts.definitions)), branch, revision: "1".into(), full: args.iter().any(|own| own == "FULL"), tips: HashMap::new(), warmed: HashSet::new() };
    println!("the history has the hours {:?}", on.range(branch));
    let mut file = std::io::BufWriter::new(std::fs::File::create(with(&out, "txt"))?);
    native.scoped(|| -> Result<(), Failure> {
        if args[0] == "cases" {
            for line in std::fs::read_to_string(&args[6])?.lines().filter(|line| !line.is_empty()) { bench.write(&Case::of(line), &mut file); }
            return Ok(());
        }
        let hours: Vec<i32> = args[6].split(',').map(|own| own.parse().unwrap()).collect();
        let tags: Vec<&str> = args[7].split(',').collect();
        let kinds = args.get(9).map_or("edov", String::as_str);
        let mut walk = Walk { cases: Vec::new(), seen: HashMap::new(), limit: 0 };
        let limit: usize = args[8].parse()?;
        for (at, hour) in hours.iter().enumerate() {
            walk.limit = limit * (at + 1) / hours.len();
            let bases = chosen(&bench, *hour, &tags, if at == 0 { kinds } else { &kinds[..kinds.find('v').unwrap_or(kinds.len())] })?;
            walk.go(&mut bench, bases, &mut file);
        }
        std::fs::write(with(&out, "cases"), walk.cases.join("\n") + "\n")?;
        Ok(())
    })?;
    file.flush()?;
    Ok(())
}
fn with(out: &Path, end: &str) -> PathBuf { PathBuf::from(format!("{}.{end}", out.display())) }
