use crate::{answers, failed, hex, lines, listed, one_line, refused, sha, unsystem, Random};
use content_reader_image::{bmp, dds, native, Rgba8Image};
use content_reader_layers::{self as layers, content::{self, diagnostics::{self, Diagnostics}, facts, visual, ContentRead, ReadOutcome}, textures, ResolvedLayers};
use content_reader_parser::{coverage::Coverage, fields, parser::{self, Item, Unheld, Value}, tokens::Token};
use replay_identity::{Dlc, Identity, Loaded, Mod, Roster, Verification};
use sha2::{Digest as _, Sha256};
use std::{fmt::Write as _, fs, io::{self, Seek as _, Write as _}, path::{Path, PathBuf}, sync::{Arc, Mutex}};

#[derive(Default)]
struct Classes(Vec<[u8; 32]>, Vec<[u8; 32]>);
impl Classes {
    fn of(&mut self, digest: [u8; 32]) -> String { Self::among(&mut self.0, digest) }
    fn base(&mut self, digest: [u8; 32]) -> String { Self::among(&mut self.1, digest) }
    fn among(seen: &mut Vec<[u8; 32]>, digest: [u8; 32]) -> String {
        if let Some(at) = seen.iter().position(|held| *held == digest) { return at.to_string(); }
        seen.push(digest);
        format!("new {}", seen.len() - 1)
    }
}
fn short(bytes: &[u8]) -> String { sha(bytes)[..16].to_owned() }
fn told(result: io::Result<impl AsRef<[u8]>>) -> String { refused(result, |bytes| short(bytes.as_ref())) }
fn text_of(text: Option<&str>) -> String { text.map_or_else(|| "-".into(), unsystem) }

fn keys(classes: &mut Classes, stack: &ResolvedLayers, out: &mut String) {
    let shown = stack.presentation();
    let mut line = vec![classes.of(stack.context_digest()), classes.of(stack.art_stack_key()), classes.base(stack.base_only().unwrap().context_digest()), classes.of(shown.context_digest())];
    line.push(classes.of(content::strict(|| shown.art_stack_key())));
    line.push(classes.of(stack.recorded_only().art_stack_key()));
    writeln!(out, "keys {}", line.join(" | ")).unwrap();
}

fn scanned(found: io::Result<Vec<String>>) -> String { refused(found, |found| found.join(",")) }

pub fn also(out: &mut String, stack: &ResolvedLayers, requests: &[String], some: &[Vec<u8>]) {
    let base = stack.base_only().unwrap();
    for request in requests {
        let mut all = Vec::new();
        let pieces = stack.read_pieces(request, &mut |piece| { all.extend_from_slice(piece); Ok(()) }).map(|()| all);
        let one = [request.as_bytes()];
        writeln!(out, "also {request:?} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}",
            refused(stack.stamped(request), |flag| flag.to_string()), refused(stack.uncovered_from_base(request), |flag| flag.to_string()), told(base.read(request)), refused(base.has_file(request), |flag| flag.to_string()),
            refused(stack.read_prefix(request, 7), |(bytes, length)| format!("{} {length}", short(&bytes))), refused(content::open_request(stack, request.as_bytes()), |found| found.map_or_else(|| "None".into(), |bytes| short(&bytes))), told(pieces),
            scanned(stack.scan_paths(&one, |bytes| format!("0 {}", short(bytes)))), scanned(stack.scan_paths_uncovered_indexed(&one, |at, bytes| format!("{at} {}", short(bytes)))),
            content::sanitize(request.as_bytes()).and_then(|path| stack.unproven_answer(&path)).map_or_else(|| "-".into(), |(layer, why)| format!("{layer} {why}"))).unwrap();
    }
    let inside: Vec<&Vec<u8>> = some.iter().filter(|path| stack.covered_path(path)).collect();
    let places = std::sync::atomic::AtomicUsize::new(0);
    let plain = stack.scan_paths(&inside, |bytes| { places.fetch_add(1, std::sync::atomic::Ordering::Relaxed); short(bytes) }).map(|found| found.into_iter().enumerate().map(|(at, text)| format!("{at} {text}")).collect());
    writeln!(out, "scan {} | {}", inside.len(), short(scanned(plain).as_bytes())).unwrap();
    writeln!(out, "scan all {} | {}", some.len(), short(scanned(stack.scan_paths_uncovered_indexed(some, |at, bytes| format!("{at} {}", short(bytes)))).as_bytes())).unwrap();
    writeln!(out, "read all | {}", short(stack.read_paths(&inside).into_iter().map(told).collect::<Vec<_>>().join(",").as_bytes())).unwrap();
    for layer in 0..=stack.layers.len() {
        let copies: Vec<String> = requests.iter().map(|request| told(stack.read_copy(layer, request.as_bytes()))).collect();
        let unproven: Vec<String> = requests.iter().map(|request| told(stack.read_unproven(layer, request.as_bytes()))).collect();
        if stack.layers.len() <= 9 {
            for (at, request) in requests.iter().enumerate() { writeln!(out, "copy {layer} {request:?} | {} | {}", copies[at], unproven[at]).unwrap(); }
        } else {
            writeln!(out, "copies {layer} | {} | {}", short(copies.join(",").as_bytes()), short(unproven.join(",").as_bytes())).unwrap();
        }
    }
    let held = Arc::new(Mutex::new(Vec::<ContentRead>::new()));
    let kept = Arc::clone(&held);
    let logging = stack.with_read_trace(Arc::new(move |read| kept.lock().unwrap().push(read)));
    for request in requests {
        let _ = logging.read(request);
        let _ = logging.read_uncovered(request);
        let _ = logging.has_file(request);
        let _ = logging.locate_uncovered_path(request.as_bytes());
    }
    for read in held.lock().unwrap().iter() {
        let outcome = match &read.outcome { ReadOutcome::Bytes { length, digest } => format!("{length} {}", hex(&digest[..8])), ReadOutcome::Probe(there) => there.to_string(), ReadOutcome::Error { kind, message, .. } => format!("!{} {}", kind == "NotFound", unsystem(message)) };
        writeln!(out, "log {:?} | {:?} | {outcome}", String::from_utf8_lossy(&read.path), read.layer).unwrap();
    }
    let mut names: Vec<Vec<u8>> = [&b"gfx/flags/GER.tga"[..], b"gfx\\flags\\\\GER.dds", b"gfx/interface/three.dds", b"none.dds", b"no ending", b""].iter().map(|name| name.to_vec()).collect();
    for path in some { let lower = path.to_ascii_lowercase(); if names.len() < 14 && path.len() > 4 && (lower.ends_with(b".dds") || lower.ends_with(b".tga")) { names.push(path.clone()); } }
    for name in names {
        let found = textures::texture(&name, &|path| stack.read_uncovered_path(path), native::Decode::default());
        let text = refused(found, |found| match found {
            Ok(own) => format!("{} {}x{} {:?} {}", own.path, own.width, own.height, own.image.format, short(&own.image.mips[0][0].data)),
            Err(why) => format!("!{} {}", why.native_failure(), unsystem(&why.to_string())),
        });
        writeln!(out, "decoded {:?} | {text}", String::from_utf8_lossy(&name)).unwrap();
    }
}

fn identity_of(found: &layers::GatheredContent, game: &str) -> Identity {
    let exe = fs::read(format!("{game}/hoi4.exe")).unwrap_or_default();
    Identity {
        game_version: "1".into(), exe_hash: Sha256::digest(&exe).into(), exe_size: 1, vanilla_hash: found.vanilla_hash, dlc: found.dlc.clone(), mods: found.mods.clone(),
        coverage_policy: 1, language: found.language.clone(), recorder_version: "1".into(), collector_hash: [1; 32], verification: Verification::Unchecked,
    }
}
fn roster(identity: &Identity) -> Roster { Roster { dlc: identity.dlc.iter().map(|dlc| dlc.id.clone()).collect(), mods: identity.mods.iter().map(|one| one.id.clone()).collect() } }
fn loaded_as(how: &str, ids: &Roster) -> Loaded {
    let nth = |step: usize, from: usize| Roster { dlc: ids.dlc.iter().skip(from).step_by(step).cloned().collect(), mods: ids.mods.iter().skip(from).step_by(step).cloned().collect() };
    let mut loaded = Loaded::default();
    match how {
        "absent" => loaded.absent = nth(2, 0),
        "unproven" => { loaded.unproven = nth(2, 0); loaded.shadowed = nth(4, 0); }
        "order" => { loaded.order = ids.clone(); loaded.order.dlc.reverse(); loaded.order.mods.reverse(); }
        "partly" => loaded.order = nth(2, 1),
        _ => {}
    }
    loaded
}
fn show_layers(out: &mut String, stack: &ResolvedLayers) {
    for (at, layer) in stack.layers.iter().enumerate() {
        writeln!(out, "layer {at} {:?} {} | {} | {} | {}", layer.role, layer.id, unsystem(layer.display_name().unwrap_or(&layer.id)), text_of(layer.art_unmounted()), text_of(stack.unproven_layer(at))).unwrap();
    }
    writeln!(out, "dlc names {}", refused(stack.dlc_names(), |names| format!("{names:?}"))).unwrap();
}
fn gather_options(game: &str, user: &str, cache: PathBuf) -> layers::GatherOptions { layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache, dlc_order: None } }
fn show_plan(out: &mut String, plan: &visual::Plan) {
    writeln!(out, "order {:?}", plan.order.iter().map(|choice| (&choice.id, &choice.name)).collect::<Vec<_>>()).unwrap();
    for warning in &plan.warnings {
        let one_gap = warning.split_whitespace().collect::<Vec<_>>().join(" ");
        let warning = if warning.starts_with("The defines of visual mods") { one_gap } else { warning.clone() };
        writeln!(out, "warning {} | {}", unsystem(&warning), unsystem(visual::not_shown_reason(&warning, "mod/nowhere.mod").unwrap_or("-"))).unwrap();
    }
}

pub fn extra(list: &str) -> String {
    let work = Path::new(list).parent().unwrap();
    let requests = lines(work.join("requests.list").to_str().unwrap());
    let mut classes = Classes::default();
    let mut out = String::new();
    for line in lines(list) {
        writeln!(out, "== {line}").unwrap();
        let parts: Vec<&str> = line.split('\t').collect();
        let told = match parts[0] {
            "gather" => gather(&mut out, &parts, work, &requests, &mut classes),
            "resolve" => resolve(&mut out, &parts, work, &mut classes),
            "over" => over(&mut out, &parts, work, &mut classes),
            other => panic!("no case {other}"),
        };
        if let Err(error) = told { writeln!(out, "refused {}", unsystem(&error.to_string())).unwrap(); }
    }
    out
}

fn gather(out: &mut String, parts: &[&str], work: &Path, requests: &[String], classes: &mut Classes) -> io::Result<()> {
    match content::gather_cancellable(&gather_options(parts[1], parts[2], work.join("cache")), Arc::new(true.into())) {
        Ok(_) => writeln!(out, "not stopped").unwrap(),
        Err(error) => writeln!(out, "stopped {} {}", error.kind() == io::ErrorKind::Interrupted, unsystem(&error.to_string())).unwrap(),
    }
    let found = layers::gather(&gather_options(parts[1], parts[2], work.join("cache")))?;
    writeln!(out, "notes {} | {}", text_of(found.order_note().as_deref()), text_of(found.unproven_note().as_deref())).unwrap();
    show_layers(out, &found.layers);
    keys(classes, &found.layers, out);
    also(out, &found.layers, requests, &[]);
    let identity = identity_of(&found, parts[1]);
    let source = facts::Source { layers: &found.layers, withheld: found.withheld.iter().map(|(at, why)| (*at, unsystem(why))).collect(), loaded: Default::default() };
    for (tables, equipment) in [(Ok(b"the tables".to_vec()), "no equipment"), (Err("the tables are not known".to_owned()), "")] {
        let pack = facts::write_manifest_only(&source, &identity, tables, equipment);
        writeln!(out, "pack {}", refused(pack, |(bytes, _)| format!("{} {}", bytes.len(), short(&bytes)))).unwrap();
    }
    let mut nameless = identity.clone();
    nameless.mods.clear();
    let bare = facts::Source { layers: &found.layers, withheld: Default::default(), loaded: Default::default() };
    writeln!(out, "pack without mods {}", told(facts::write_manifest_only(&bare, &nameless, Err(String::new()), "").map(|(bytes, _)| bytes))).unwrap();
    for how in ["absent", "unproven", "order", "partly"] {
        writeln!(out, "as loaded {how}").unwrap();
        match found.layers.as_loaded(&loaded_as(how, &roster(&identity))) {
            Ok(own) => { show_layers(out, &own); keys(classes, &own, out); answers(out, &own, work, 40); }
            Err(error) => writeln!(out, "refused {}", unsystem(&error.to_string())).unwrap(),
        }
    }
    Ok(())
}

fn resolve(out: &mut String, parts: &[&str], work: &Path, classes: &mut Classes) -> io::Result<()> {
    let found = layers::gather(&gather_options(parts[1], parts[2], work.join("cache")))?;
    let mut identity = identity_of(&found, parts[1]);
    let loaded = loaded_as(parts[5], &roster(&identity));
    if loaded != Loaded::default() { identity.verification = Verification::Partial { reason: "seen".into(), launcher: Roster::default(), memory: Roster::default(), loaded }; }
    match parts[5] {
        "renamed" => for one in &mut identity.mods { one.id = format!("{}x", one.id); },
        "numbered" => for one in &mut identity.mods { one.id = format!("00{}", one.id); },
        "withheld" => for one in &mut identity.mods { one.hash = replay_identity::WITHHELD_LAYER_HASH; },
        "dlc" => identity.dlc.push(Dlc { id: "dlc999_none".into(), hash: [0; 32], declared_checksum: None }),
        _ => {}
    }
    let own = layers::resolve(&identity, &layers::ResolveOptions { game_dir: parts[3].into(), user_dir: parts[4].into(), cache_dir: work.join("cache") })?;
    for note in &own.notes { writeln!(out, "line {}", unsystem(note)).unwrap(); }
    for one in &own.changed { writeln!(out, "changed {one}").unwrap(); }
    writeln!(out, "exact {}", refused(own.clone().exact(), |_| "yes".into())).unwrap();
    let mut warnings = vec!["DLC old changed since the recording (content hash mismatch)".to_owned(), "kept".to_owned()];
    warnings.extend(own.notes.first().cloned());
    own.append_changed_to(&mut warnings);
    writeln!(out, "warnings {:?}", warnings.iter().map(|line| unsystem(line)).collect::<Vec<_>>()).unwrap();
    show_layers(out, &own.layers);
    keys(classes, &own.layers, out);
    answers(out, &own.layers, work, 40);
    Ok(())
}

fn identity_from(pack: &facts::Pack) -> Identity {
    let of = |role| pack.layers.iter().filter(move |layer| layer.role == role);
    Identity {
        game_version: "1".into(), exe_hash: pack.exe_hash, exe_size: 1, vanilla_hash: pack.vanilla_hash,
        dlc: of(layers::LayerRole::Dlc).map(|layer| Dlc { id: layer.id.clone(), hash: layer.hash, declared_checksum: None }).collect(),
        mods: of(layers::LayerRole::Mod).map(|layer| Mod { id: layer.id.clone(), display_name: format!("Mod {}", layer.id), declared_version: String::new(), hash: layer.hash }).collect(),
        coverage_policy: 1, language: pack.language.clone(), recorder_version: "1".into(), collector_hash: [1; 32], verification: Verification::Unchecked,
    }
}
fn chosen(pick: &str) -> Vec<visual::Choice> { pick.split(',').filter(|id| !id.is_empty()).map(|id| visual::Choice { id: id.into(), name: format!("name of {id}") }).collect() }

fn over(out: &mut String, parts: &[&str], work: &Path, classes: &mut Classes) -> io::Result<()> {
    let bytes = fs::read(parts[1])?;
    let length = bytes.len() as u64;
    let pack = facts::Pack::open(Arc::new(bytes), 0, length)?;
    let identity = identity_from(&pack);
    let mut stack = layers::playback(&identity, Ok(Arc::new(pack)), &layers::ResolveOptions { game_dir: parts[2].into(), user_dir: parts[3].into(), cache_dir: work.join("cache") })?.layers;
    let options = layers::ResolveOptions { game_dir: parts[2].into(), user_dir: parts[4].into(), cache_dir: work.join("cache") };
    let go = false.into();
    for one in visual::installed(&options, &go)? { writeln!(out, "installed {} | {} | {} | {} | {}", one.id, one_line(&one.name), one.recorded_id, unsystem(&one.source), unsystem(one.problem.as_deref().unwrap_or("-"))).unwrap(); }
    keys(classes, &stack, out);
    for pick in parts[5].split(';') {
        writeln!(out, "pick {pick}").unwrap();
        let plan = visual::apply(&mut stack, &options, &chosen(pick), &[], &go)?;
        show_plan(out, &plan);
        writeln!(out, "shows {} {:?}", stack.presentation().shows_visual_mods(), stack.presentation().visual_mod_names()).unwrap();
        show_layers(out, stack.presentation());
        keys(classes, &stack, out);
        answers(out, stack.presentation(), work, 7);
        if let Some(defines) = stack.presentation_defines() { writeln!(out, "defines {}", defines.reads_visual_defines()).unwrap(); answers(out, defines, work, 7); }
        answers(out, &stack, work, 40);
        pieces(out, &stack.with_own_overlay_diagnostics());
    }
    for pick in parts[5].split(';') {
        for one in chosen(pick) {
            writeln!(out, "pick aircraft {}", one.id).unwrap();
            let (scoped, plan) = visual::mount_aircraft_catalogue(&stack, &options, &one, &[], &go)?;
            show_plan(out, &plan);
            show_layers(out, scoped.presentation());
            keys(classes, &scoped, out);
            answers(out, scoped.presentation(), work, 1);
            writeln!(out, "defines {}", scoped.presentation_defines().is_some()).unwrap();
        }
    }
    Ok(())
}

fn broken(why: &str) -> io::Error { io::Error::other(why.to_owned()) }
fn number(result: io::Result<u64>) -> String { result.map_or_else(|error| format!("!{error}"), |value| value.to_string()) }
fn pieces(out: &mut String, stack: &ResolvedLayers) {
    let mut lines_told = String::new();
    let ((), notes) = diagnostics::observe(|| for (name, strict) in [("usual", false), ("strict", true)] {
        let run = |body: &mut dyn FnMut()| if strict { content::strict(body) } else { body() };
        run(&mut || {
            let art = stack.artwork("a picture", |one| if one.shows_visual_mods() { Err(broken("broken in the mod")) } else { one.read("interface/main.gui") });
            let both = stack.artwork("no picture", |one| one.read("interface/none.gui"));
            writeln!(lines_told, "artwork {name} | {} | {}", told(art), told(both)).unwrap();
            let (graphics, plain) = (7_u64, 3_u64);
            let read = stack.graphics_define("a line", &graphics, &plain, |define| if *define == 7 { Err(broken("no such define")) } else { Ok(define * 2) });
            let good = stack.graphics_define("a line", &graphics, &plain, |define| Ok::<_, io::Error>(define * 2));
            let alone = stack.graphics_define("a line", &plain, &plain, |define| Err::<u64, _>(broken(&format!("not here either {define}"))));
            let neither = stack.graphics_define("two lines", &graphics, &plain, |define| Err::<u64, _>(broken(&format!("not {define}"))));
            writeln!(lines_told, "defines {name} | {} | {} | {} | {}", number(read), number(good), number(alone), number(neither)).unwrap();
            let items: Vec<String> = [("one", true, false, false), ("two", true, true, false), ("three", true, true, true), ("four", false, true, false)].into_iter().map(|(key, below, fails_shown, fails_recorded)| {
                number(stack.artwork_item(&format!("{name} {key}"), below, |from_recording| match (from_recording, fails_shown, fails_recorded) { (true, _, true) => Err(broken("no recorded one")), (true, ..) => Ok(1), (false, true, _) => Err(broken("no shown one")), _ => Ok(2) }))
            }).collect();
            writeln!(lines_told, "items {name} | {}", items.join(" | ")).unwrap();
        });
    });
    out.push_str(&lines_told);
    let ((), more) = diagnostics::observe(|| {
        let _ = stack.read_uncovered("launcher.txt");
        let _ = stack.presentation().read_uncovered("gfx/flags/GER.tga");
        stack.note_shader_warning("a shader".into());
    });
    writeln!(out, "refused {:?}", stack.refused()).unwrap();
    let mut both = notes.clone();
    both.merge(&more);
    for (name, all) in [("one", &notes), ("both", &both)] {
        let mut told: Vec<String> = ["Content: 3 file(s) read outside the recorded content coverage policy 1: old.", "Artwork from visual mods: old.", "kept"].map(str::to_owned).into();
        Diagnostics::append_to(all, &mut told);
        writeln!(out, "told {name} {} | {told:?}", all.is_empty()).unwrap();
    }
}

struct Session { stack: Option<ResolvedLayers>, seen: Option<content::FoldersSeen>, failed: u64, identity: Option<Identity>, pack: Vec<u8>, classes: Classes, writers: Vec<fs::File> }

pub fn changes(list: &str) -> String {
    let steps = lines(list);
    let root = steps[0].clone();
    let mut session = Session { stack: None, seen: None, failed: 0, identity: None, pack: Vec::new(), classes: Classes::default(), writers: Vec::new() };
    let mut out = String::new();
    for line in &steps[1..] {
        writeln!(out, "> {}", line.replace('\t', " ")).unwrap();
        let parts: Vec<String> = line.split('\t').map(|part| part.replace('~', &root)).collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        if let Err(error) = step(&mut session, &parts, &root, &mut out) { writeln!(out, "  !{} {}", error.kind() == io::ErrorKind::NotFound, brief(&error.to_string(), &root)).unwrap(); }
    }
    out
}
fn brief(why: &str, root: &str) -> String { unsystem(&why.replace(r"\\?\", "").replace(&root.replace('/', "\\"), "~").replace(root, "~")) }
fn dated(file: &str, date: std::time::SystemTime) -> io::Result<()> { fs::File::options().write(true).open(file)?.set_modified(date) }

fn step(session: &mut Session, parts: &[&str], root: &str, out: &mut String) -> io::Result<()> {
    let cache = || PathBuf::from(format!("{root}/cache"));
    fn tell<T>(result: io::Result<T>, root: &str, show: impl FnOnce(T) -> String) -> String {
        match result {
            Ok(value) => show(value),
            Err(error) => { let why = error.to_string(); let why = if why.starts_with("content product changed within its generation") { "content file changed since it was read" } else { &why }; format!("!{} {}", error.kind() == io::ErrorKind::NotFound, brief(why, root)) }
        }
    }
    let shown = |result: io::Result<content::Bytes>| tell(result, root, |bytes| format!("{:?}", String::from_utf8_lossy(&bytes)));
    match parts[0] {
        "case" => { session.stack = None; session.classes = Classes::default(); }
        "record" => {
            let found = layers::gather(&gather_options(parts[1], parts[2], cache()))?;
            let identity = identity_of(&found, parts[1]);
            let source = facts::Source { layers: &found.layers, withheld: found.withheld.iter().map(|(at, why)| (*at, unsystem(why))).collect(), loaded: Default::default() };
            session.pack = facts::write_manifest_only(&source, &identity, Err("no tables".into()), "no equipment")?.0;
            session.identity = Some(identity);
            writeln!(out, "  recorded {}", session.pack.len()).unwrap();
        }
        "pack" => {
            session.pack = fs::read(parts[1])?;
            session.identity = Some(identity_from(&facts::Pack::open(Arc::new(session.pack.clone()), 0, session.pack.len() as u64)?));
        }
        "mount" => {
            session.stack = None;
            let pack = facts::Pack::open(Arc::new(session.pack.clone()), 0, session.pack.len() as u64)?;
            let found = layers::playback(session.identity.as_ref().unwrap(), Ok(Arc::new(pack)), &layers::ResolveOptions { game_dir: parts[1].into(), user_dir: parts[2].into(), cache_dir: cache() })?;
            for one in &found.changed { writeln!(out, "  changed {one}").unwrap(); }
            writeln!(out, "  unproven {}", found.layers.unproven_paths().len()).unwrap();
            session.failed = layers::failed_reads();
            session.stack = Some(found.layers);
        }
        "bare" => {
            session.stack = None;
            session.stack = Some(layers::playback(session.identity.as_ref().unwrap(), Err("no pack".into()), &layers::ResolveOptions { game_dir: parts[1].into(), user_dir: parts[2].into(), cache_dir: cache() })?.layers);
            session.failed = layers::failed_reads();
        }
        "settle" => {
            let mut found;
            let mut turns = 0;
            loop {
                session.stack = None;
                let pack = facts::Pack::open(Arc::new(session.pack.clone()), 0, session.pack.len() as u64)?;
                found = layers::playback(session.identity.as_ref().unwrap(), Ok(Arc::new(pack)), &layers::ResolveOptions { game_dir: parts[1].into(), user_dir: parts[2].into(), cache_dir: cache() })?;
                let held = shown(found.layers.read(parts[3]));
                turns += 1;
                if found.layers.admit_generation().is_ok() || turns == 3 { writeln!(out, "  settled {} {held}", turns < 3).unwrap(); break }
            }
            for one in &found.changed { writeln!(out, "  changed {one}").unwrap(); }
            session.stack = Some(found.layers);
        }
        "installed" => { session.stack = None; session.stack = Some(layers::gather(&gather_options(parts[1], parts[2], cache()))?.layers); session.failed = layers::failed_reads(); }
        "looks" => {
            let options = layers::ResolveOptions { game_dir: parts[1].into(), user_dir: parts[2].into(), cache_dir: cache() };
            let plan = visual::apply(session.stack.as_mut().unwrap(), &options, &chosen(parts[3]), &[], &false.into())?;
            writeln!(out, "  order {}", plan.order.len()).unwrap();
            for warning in &plan.warnings { writeln!(out, "  warning {}", brief(warning, root)).unwrap(); }
        }
        "listen" => session.seen = Some(session.stack.as_ref().unwrap().watch_folders()),
        "stir" => {
            let (stack, seen) = (session.stack.as_ref().unwrap(), session.seen.as_ref().unwrap());
            for _ in 0..500 { if stack.folders_may_have_changed_since(seen) { break } std::thread::sleep(std::time::Duration::from_millis(10)); }
        }
        "validate" => writeln!(out, "  {}", if session.stack.as_ref().unwrap().validate_generation().is_ok() { "stands" } else { "over" }).unwrap(),
        "admit" => writeln!(out, "  {}", if session.stack.as_ref().unwrap().admit_generation().is_ok() { "stands" } else { "over" }).unwrap(),
        "unsound" => writeln!(out, "  {} {}", session.stack.as_ref().unwrap().is_unsound(), layers::failed_reads() > session.failed).unwrap(),
        "keys" => keys(&mut session.classes, session.stack.as_ref().unwrap(), out),
        "read" => writeln!(out, "  {}", shown(session.stack.as_ref().unwrap().read(parts[1]))).unwrap(),
        "uncovered" => writeln!(out, "  {}", shown(session.stack.as_ref().unwrap().read_uncovered(parts[1]))).unwrap(),
        "shown" => writeln!(out, "  {}", shown(session.stack.as_ref().unwrap().presentation().read_uncovered(parts[1]))).unwrap(),
        "has" => writeln!(out, "  {}", tell(session.stack.as_ref().unwrap().has_file(parts[1]), root, |flag| flag.to_string())).unwrap(),
        "layer" => writeln!(out, "  {:?}", session.stack.as_ref().unwrap().layer_index(parts[1])).unwrap(),
        "list" => writeln!(out, "  {}", refused(session.stack.as_ref().unwrap().descriptor_paths(parts[1], &[parts[2]]).map(|paths| paths.iter().map(|path| path.as_bytes().to_vec()).collect::<Vec<_>>()), listed)).unwrap(),
        "names" => writeln!(out, "  {}", tell(session.stack.as_ref().unwrap().dlc_names(), root, |names| format!("{names:?}"))).unwrap(),
        "write" => fs::write(parts[1], parts[2])?,
        "again" => {
            let date = fs::metadata(parts[1])?.modified()?;
            if parts.len() > 3 { let other = format!("{}.other", parts[1]); fs::write(&other, parts[2])?; fs::rename(other, parts[1])?; } else { fs::write(parts[1], parts[2])?; }
            dated(parts[1], date)?;
        }
        "remove" => if Path::new(parts[1]).is_dir() { fs::remove_dir_all(parts[1])? } else { fs::remove_file(parts[1])? },
        "move" => fs::rename(parts[1], parts[2])?,
        "copy" => { fs::write(parts[2], fs::read(parts[1])?)?; }
        "folder" => fs::create_dir_all(parts[1])?,
        "link" => fs::hard_link(parts[1], parts[2])?,
        "clock" => {
            let probe = format!("{root}/clock");
            let now = || { fs::write(&probe, "tick").unwrap(); fs::metadata(&probe).unwrap().modified().unwrap() };
            let before = now();
            while now() <= before {}
        }
        "open" => {
            let file = fs::File::options().read(true).write(true).open(parts[1])?;
            if parts.len() > 2 && file.try_lock().is_err() { writeln!(out, "  no lock").unwrap(); }
            session.writers.push(file);
        }
        "put" => { session.writers[0].rewind()?; session.writers[0].write_all(parts[1].as_bytes())?; }
        "shut" => session.writers.clear(),
        other => panic!("no step {other}"),
    }
    Ok(())
}

const ART: [&str; 24] = [".dds", ".tga", ".png", ".jpg", ".jpeg", ".mesh", ".anim", ".fnt", ".ttf", ".otf", ".fx", ".fxh", ".shader", ".wav", ".ogg", ".mp3", ".cur", ".ani", ".ico", ".psd", ".pdn", ".bik", ".webm", ".mp4"];
fn is_art(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if lower.starts_with("gfx/") { return ![".gfx", ".asset", ".txt"].iter().any(|ending| lower.ends_with(ending)); }
    lower.starts_with("map/terrain/") || lower.starts_with("map/world_normal.") || ART.iter().any(|ending| lower.ends_with(ending))
}
pub fn carry(game: &str, user: &str, cache: &str, out: &str) {
    let found = layers::gather(&gather_options(game, user, cache.into())).unwrap();
    let identity = identity_of(&found, game);
    let framed = |out: &mut Vec<u8>, bytes: &[u8]| { out.extend_from_slice(&(bytes.len() as u32).to_le_bytes()); out.extend_from_slice(bytes); };
    let (mut list, mut files, mut all) = (Vec::new(), Vec::new(), Vec::new());
    list.extend_from_slice(&1_u32.to_le_bytes());
    list.extend_from_slice(&identity.exe_hash);
    list.extend_from_slice(&identity.vanilla_hash);
    framed(&mut list, identity.language.as_bytes());
    let own: Vec<_> = found.layers.layers.iter().filter(|layer| layer.role != layers::LayerRole::UserDirectory).collect();
    list.extend_from_slice(&(own.len() as u32).to_le_bytes());
    for layer in own {
        let (byte, hash) = match layer.role {
            layers::LayerRole::Vanilla => (0, identity.vanilla_hash), layers::LayerRole::Builtin => (1, [0; 32]),
            layers::LayerRole::Dlc => (3, identity.dlc.iter().find(|dlc| dlc.id == layer.id).unwrap().hash), layers::LayerRole::Mod => (4, identity.mods.iter().find(|one| one.id == layer.id).unwrap().hash), _ => (5, [0; 32]),
        };
        let layers::content::LayerSource::Folder(root) = &layer.source else { panic!("{} is an archive", layer.id) };
        list.push(byte);
        framed(&mut list, layer.id.as_bytes());
        list.push(0);
        list.extend_from_slice(&hash);
        list.extend_from_slice(&(layer.replace_paths.len() as u32).to_le_bytes());
        for path in &layer.replace_paths { framed(&mut list, path); }
        match layer.dlc_name().unwrap() { Some(name) => { list.push(1); framed(&mut list, name.as_bytes()); } None => list.push(0) }
        list.push(0);
        let mut paths = Vec::new();
        crate::walk(root, &mut paths);
        let carried: Vec<(String, &PathBuf)> = paths.iter().map(|path| (path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/"), path)).filter(|(path, _)| content::covered(path) && !is_art(path)).collect();
        list.extend_from_slice(&(carried.len() as u32).to_le_bytes());
        for (path, place) in carried {
            framed(&mut list, path.as_bytes());
            list.extend_from_slice(&(files.len() as u32).to_le_bytes());
            let bytes = fs::read(place).unwrap();
            files.push((Sha256::digest(&bytes), all.len() as u64, bytes.len() as u64));
            all.extend(bytes);
        }
    }
    list.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (digest, offset, length) in files { list.extend_from_slice(&digest); list.extend_from_slice(&offset.to_le_bytes()); list.extend_from_slice(&length.to_le_bytes()); }
    let chunk = zstd::bulk::compress(&all, 3).unwrap();
    list.extend_from_slice(&1_u32.to_le_bytes());
    list.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
    list.extend_from_slice(&(all.len() as u32).to_le_bytes());
    for why in ["no tables", "no equipment"] { list.push(1); framed(&mut list, why.as_bytes()); }
    let packed = zstd::bulk::compress(&list, 3).unwrap();
    let mut pack = b"H4FP\x01\0".to_vec();
    pack.extend_from_slice(&(packed.len() as u32).to_le_bytes());
    pack.extend_from_slice(&(list.len() as u32).to_le_bytes());
    pack.extend_from_slice(&packed);
    pack.extend_from_slice(&chunk);
    fs::write(out, pack).unwrap();
}

pub fn helpers(list: &str) -> String {
    let mut out = String::new();
    let mut r = Random::new(41);
    let pieces: Vec<&[u8]> = vec![b"common", b"Common", b"gfx", b"flags", b"interface", b"a.txt", b"x.gfx", b"music", b"Sound", b"map", b"terrain", b".", b"..", b"", b"C:", b"b\\c", b"\x01", b"\x7f", b"\xc2\x85", b"\xff", b"\xc3\xa4", b"a\0b", b" ", b"posteffect_volumes.txt", b"0394360", b"394360", b"000", b"0", b"-1", b"1936", b"name"];
    for line in ["Artwork from visual mods not shown: 1 file(s)", "Artwork from visual mods: 3", "Artwork from visual mods not shown:", ""] { writeln!(out, "told {}", content::is_overlay_refusal_line(line)).unwrap(); }
    for turn in 0..60_000 {
        let mut path = Vec::new();
        for at in 0..1 + r.below(5) { if at > 0 { path.extend_from_slice(if r.below(9) == 0 { b"//" } else { b"/" }); } path.extend_from_slice(pieces[r.below(pieces.len())]); }
        let text = String::from_utf8_lossy(&path).into_owned();
        let other = String::from_utf8_lossy(pieces[r.below(pieces.len())]).into_owned();
        let token = Token::c_str(&path);
        let known = [Token::register(b"COMMON"), Token::register(b"map/terrain")];
        writeln!(out, "path {turn} {} | {} | {} | {} | {} | {} | {} | {} | {} | {:?} | {} | {:?}", hex(&path), failed(content::normalize_path(&path), |path| hex(&path)), content::sanitize(&path).map_or_else(|| "none".into(), |path| hex(&path)), content::covered_path(&path),
            replay_identity::mod_id_key(&other), replay_identity::same_mod_id(&other, "394360"), replay_identity::layer_id_is_valid(&text), path.escape_ascii(), parser::fold_token(&text), textures::texture_candidates(&path), token.is_rejected(), Token::existing(&path, &known).map(|token| token.key())).unwrap();
    }
    for turn in 0..4_000 {
        let mut coverage = Coverage::default();
        let names = ["a", "b", "c", "d"];
        for at in 0..r.below(14) { match r.below(5) { 0 | 1 => coverage.next_file(), 2 => coverage.add(names[r.below(4)]), 3 => coverage.replace(names[r.below(4)]), _ => coverage.gap(names[r.below(4)], format!("cause {at}")) } }
        write!(out, "coverage {turn} {}", coverage.file()).unwrap();
        for name in names { for gap in [coverage.unknown(name), coverage.before_first(name), coverage.through_first(name)] { write!(out, " | {}", gap.map_or_else(|| "-".into(), ToString::to_string)).unwrap(); } }
        for at in 0..4 { write!(out, " | {}", coverage.gap_before(at).map_or("-", |gap| gap.cause.as_str())).unwrap(); }
        writeln!(out, " | {} | {}", coverage.any_gap().map_or("-", |gap| gap.path.as_str()), coverage.gaps().count()).unwrap();
    }
    for line in lines(list) {
        let bytes = parser_text(&line);
        let Ok(document) = parser::parse(&bytes) else { writeln!(out, "text {line} refused").unwrap(); continue };
        writeln!(out, "text {line} {}", document.items.len()).unwrap();
        for key in ["a", "b", "yes", "list"] {
            let flag = [parser::read_bool_field(&document.items, key, true), parser::read_bool_field(&document.items, key, false)];
            let value = |value: Option<&Value>| value.map_or_else(|| "-".into(), |value| value.scalar().map_or_else(|| "block".into(), |bytes| hex(bytes)));
            writeln!(out, "field {key} | {flag:?} | {} | {} | {} | {}", value(fields::last(&document.items, key.as_bytes())), fields::all(&document.items, key.as_bytes()).map(|own| value(Some(own))).collect::<Vec<_>>().join(","), failed(fields::require(&document.items, key, "a thing"), |own| value(Some(own))),
                document.get(key.as_bytes()).map_or_else(|| "-".into(), |own| value(Some(own))) + &format!(" {}", document.get_all(key.as_bytes()).count())).unwrap();
        }
        let mut unheld = Unheld::default();
        for item in &document.items { show_item(&mut out, item, &mut unheld); }
        let mut whole = Unheld::default();
        whole.absorb(&unheld);
        writeln!(out, "unheld {:?}", whole.cause()).unwrap();
    }
    let formats = [dds::TextureFormat::Bc1, dds::TextureFormat::Bc2, dds::TextureFormat::Bc3, dds::TextureFormat::Bc7 { srgb: true }, dds::TextureFormat::Rgba8, dds::TextureFormat::B5G6R5, dds::TextureFormat::B5G5R5A1];
    for format in formats {
        writeln!(out, "format {format:?} {:?} {:?}", format.block_bytes(), format.unit()).unwrap();
        for (width, height) in [(0, 0), (1, 1), (4, 4), (5, 9), (16384, 16384), (u32::MAX, u32::MAX), (u32::MAX, 1)] { writeln!(out, "level {width} {height} {}", failed(format.level_bytes(width, height), |bytes| bytes.to_string())).unwrap(); }
        for word in (0..=65535_u16).step_by(37) { writeln!(out, "sample {word} {}", format.sample_16(word).map_or_else(|| "none".into(), |colour| colour.map(|part| part.to_bits().to_string()).join(" "))).unwrap(); }
    }
    let image = dds::Texture::from_rgba8(Rgba8Image { width: 3, height: 2, pixels: (0..24).collect::<Vec<u8>>() });
    writeln!(out, "image {:?} {} {} {} {} {}", image.format, image.width, image.height, image.faces, image.mips[0].len(), hex(&image.mips[0][0].data)).unwrap();
    let _ = bmp::decode_indexed(&[]);
    out
}
fn parser_text(line: &str) -> Vec<u8> { (0..line.len() / 2).map(|at| u8::from_str_radix(&line[at * 2..at * 2 + 2], 16).unwrap()).collect() }
fn show_item(out: &mut String, item: &Item, unheld: &mut Unheld) {
    let kept = |text: Result<&str, parser::NotText>| text.map_or_else(|why| format!("!{why}"), |text| format!("{text:?}"));
    writeln!(out, "item {} | {} | {} | {} | {} | {} | {} | {} | {:?} | {:?} | {} | {}", kept(item.key_str()), kept(item.value.read_str()), kept(item.value.c_str()), failed(fields::text(&item.value, "it"), |text| format!("{text:?}")), failed(fields::number(&item.value, "it"), |value| value.to_bits().to_string()), failed(fields::boolean(&item.value, "it"), |value| value.to_string()),
        failed(fields::block(&item.value, "it"), |items| items.len().to_string()), failed(fields::scalar_list(&item.value, "it"), |list| format!("{list:?}")), unheld.keep("a field", item.value.read_str()), unheld.cause(), failed(fields::key_str(item, "it"), |text| format!("{text:?}")), item.value.scalar_str().unwrap_or("-")).unwrap();
}
