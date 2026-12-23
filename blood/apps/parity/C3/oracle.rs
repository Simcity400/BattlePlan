//! What the Rust app's own code answers for unit C3. `compare.py` builds it against the libraries of the
//! reference checkout and sets its answers beside those of `main.blood`, line by line.
use content_reader_gui::gui::native as gui;
use content_reader_layers::{self as layers, ResolvedLayers, script_files::ScriptPath};
use content_reader_localisation::localisation::{self as texts, Argument, Cause, Localisation, View};
use content_reader_map::{adjacencies, map, movement, positions, province_geometry::{ProvinceGeometry, land_areas::LandAreas}};
use content_reader_mesh::mesh::{self, Mesh};
use content_reader_sound::{combat_sounds, sound};
use sha2::{Digest as _, Sha256};
use std::{fs, path::{Path, PathBuf}};

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
}

/// Values one after the other, so that a hash of them stands for all.
#[derive(Default)]
struct Dump(Vec<u8>);
impl Dump {
    fn u32(&mut self, x: u32) { self.0.extend(x.to_le_bytes()); }
    fn i32(&mut self, x: i32) { self.u32(x as u32); }
    fn f32(&mut self, x: f32) { self.u32(if x.is_nan() { 0x7fc0_0000 } else { x.to_bits() }); }
    fn floats(&mut self, xs: &[f32]) { for &x in xs { self.f32(x); } }
    fn text(&mut self, x: &str) { self.u32(x.len() as u32); self.0.extend(x.as_bytes()); }
    fn maybe<T>(&mut self, x: Option<T>, put: impl FnOnce(&mut Self, T)) {
        self.0.push(u8::from(x.is_some()));
        if let Some(x) = x { put(self, x); }
    }
    fn transform(&mut self, x: &mesh::Transform) { for axis in &x.basis { self.floats(axis); } self.floats(&x.translation); }
    fn shown(&self) -> String { format!("{} {}", self.0.len(), sha(&self.0)) }
}
fn sha(bytes: &[u8]) -> String { Sha256::digest(bytes)[..8].iter().map(|byte| format!("{byte:02x}")).collect() }
fn one_line(text: &str) -> String { text.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r") }

fn dump_mesh(mesh: &Mesh) -> Dump {
    let mut d = Dump::default();
    d.u32(mesh.lod_distances.len() as u32);
    d.floats(&mesh.lod_distances);
    for shape in &mesh.shapes {
        d.text(&shape.name);
        d.maybe(shape.lod, |d, lod| d.i32(lod));
        for sub in &shape.meshes {
            d.u32(sub.child_index as u32);
            d.u32(sub.vertex_count() as u32);
            for x in &sub.positions { d.floats(x); }
            d.u32(sub.normals.len() as u32);
            for x in &sub.normals { d.floats(x); }
            d.u32(sub.tangents.len() as u32);
            for x in &sub.tangents { d.floats(x); }
            d.u32(sub.uv0.len() as u32);
            for x in &sub.uv0 { d.floats(x); }
            for uv in [&sub.uv1, &sub.uv2, &sub.uv3] { d.maybe(uv.as_ref(), |d, uv| { d.u32(uv.len() as u32); for x in uv { d.floats(x); } }); }
            d.u32(sub.indices.len() as u32);
            for &x in &sub.indices { d.u32(x); }
            d.maybe(sub.bounds, |d, b| { d.floats(&b.min); d.floats(&b.max); });
            d.maybe(sub.material.as_ref(), |d, m| {
                d.maybe(m.shader.as_ref(), |d, x| d.text(x));
                for x in [&m.diffuse, &m.normal, &m.specular] { d.text(x); }
            });
            d.maybe(sub.skin.as_ref(), |d, skin| {
                d.u32(skin.bones);
                for x in &skin.joints { for &j in x { d.i32(j); } }
                for x in &skin.weights { d.floats(x); }
                for vertex in [0, skin.joints.len() / 2, skin.joints.len()] { for (joint, weight) in skin.influences(vertex) { d.u32(joint); d.f32(weight); } }
            });
        }
    }
    for joint in &mesh.skeleton {
        d.text(&joint.name);
        d.u32(joint.index);
        d.maybe(joint.parent, |d, x| d.u32(x));
        d.maybe(joint.inverse_bind.as_ref(), |d, x| { d.transform(x); d.f32(x.determinant()); d.f32(x.uniform_scale()); });
        d.maybe(mesh.bind_pose(&joint.name), |d, x| d.transform(&x));
    }
    for name in &mesh.locators { d.text(name); }
    for level in mesh.lods() { d.u32(level.len() as u32); for shape in level { d.text(&shape.name); } }
    d
}

fn model_line(out: &mut String, name: &str, bytes: &[u8]) {
    let told = match mesh::read(bytes) { Ok(mesh) => dump_mesh(&mesh).shown(), Err(error) => format!("!{}", one_line(&error.to_string())) };
    let tree = match mesh::parse(bytes) {
        Err(error) => format!("!{}", one_line(&error.to_string())),
        Ok(root) => {
            let mut d = Dump::default();
            match mesh::collision(&root) {
                Ok(kept) => d.maybe(kept, |d, c| { for x in &c.positions { d.floats(x); } for &x in &c.indices { d.u32(u32::from(x)); } }),
                Err(error) => d.text(&error.to_string()),
            }
            match mesh::native_skeleton(&root, 1.5) {
                Ok(joints) => for joint in joints { d.text(&joint.name); d.u32(u32::from(joint.parent)); d.floats(&joint.inverse_bind); },
                Err(error) => d.text(&error.to_string()),
            }
            d.shown()
        }
    };
    out.push_str(&format!("{name} | {told} | {tree}\n"));
}

/// Every model, and pieces of some with a byte changed or the end cut off; every movement, and models bent by it.
fn models(stack: &ResolvedLayers, out: &mut String) {
    let mut random = Random(99);
    let meshes = stack.descriptor_paths("gfx", &[".mesh"]).unwrap();
    for (at, path) in meshes.iter().enumerate() {
        let bytes = path.read_uncovered(stack).unwrap();
        model_line(out, &path.text(), &bytes);
        if at % 7 != 0 || bytes.is_empty() { continue; }
        model_line(out, "cut", &bytes[..random.below(bytes.len())]);
        let mut changed = bytes.to_vec();
        let place = random.below(changed.len());
        changed[place] = random.next() as u8;
        model_line(out, "changed", &changed);
        let place = random.below(changed.len().min(400));
        changed[place] = random.next() as u8;
        model_line(out, "changed early", &changed);
    }
    for path in stack.descriptor_paths("gfx", &[".anim"]).unwrap() {
        let text = path.text().into_owned();
        let told = match mesh::read_animation_in(stack, &text) {
            Err(error) => format!("!{}", one_line(&error.to_string())),
            Ok(animation) => {
                let mut d = Dump::default();
                d.f32(animation.fps);
                d.u32(animation.samples);
                d.f32(animation.duration());
                for joint in &animation.joints { d.text(&joint.name); d.text(&joint.channels); d.floats(&joint.translation); d.floats(&joint.rotation); d.f32(joint.scale); }
                let pose = |d: &mut Dump, poses: Vec<mesh::JointPose>| for p in poses { d.floats(&p.translation); d.floats(&p.rotation); d.f32(p.scale); };
                for frame in [0, animation.samples / 2, animation.samples] { pose(&mut d, animation.frame_trs(frame)); }
                for (seconds, looping) in [(0.137, true), (1.71, true), (-0.4, true), (0.93, false), (1e6, false)] { pose(&mut d, animation.sample(seconds, looping)); }
                // The first model beside it, bent by it.
                let folder = path.folder_text().unwrap_or_default().to_owned();
                if let Some(model) = meshes.iter().find(|mesh| mesh.folder_text() == Some(&folder)) && let Ok(model) = mesh::read(&model.read_uncovered(stack).unwrap()) {
                    for x in model.palette(&animation, animation.samples / 3) { d.transform(&x); }
                    for joint in model.skeleton.iter().take(12) { d.maybe(model.pose(&animation, 1, &joint.name), |d, x| d.transform(&x)); }
                }
                d.shown()
            }
        };
        out.push_str(&format!("{text} | {told}\n"));
    }
}

/// A bitmap of a few provinces, some of them wrong in one way or another.
fn bitmap(random: &mut Random, colours: &[[u8; 3]]) -> Vec<u8> {
    let bits = [24, 24, 24, 24, 8, 16, 1, 32][random.below(8)];
    let (width, height) = (1 + random.below(23), 1 + random.below(17));
    let row = match bits { 24 => (width * 3 + 3) & !3, 16 => (width * 2 + 3) & !3, 8 => (width + 3) & !3, _ => (width + 3) >> 3 };
    let mut bytes = vec![0; 54 + row * height];
    bytes[..2].copy_from_slice(b"BM");
    bytes[10] = 54;
    bytes[18..22].copy_from_slice(&(width as u32).to_le_bytes());
    bytes[22..26].copy_from_slice(&(height as u32).to_le_bytes());
    bytes[28] = bits as u8;
    for y in 0..height { for x in 0..width {
        if bits != 24 { continue; }
        let [r, g, b] = colours[random.below(colours.len())];
        let at = 54 + y * row + x * 3;
        bytes[at..at + 3].copy_from_slice(&[b, g, r]);
    } }
    if bits != 24 { for byte in &mut bytes[54..] { *byte = random.below(3) as u8; } }
    match random.below(12) { 0 => bytes.truncate(random.below(80)), 1 => bytes[30] = 1, 2 => bytes[25] = 0xff, _ => {} }
    bytes
}

fn told_land(definitions: &[u8], picture: &[u8], step: usize) -> String {
    let read = || -> std::io::Result<Vec<i64>> {
        let mut areas = LandAreas::new(definitions)?;
        for piece in picture.chunks(step) { areas.piece(piece)?; }
        areas.finish()
    };
    match read() {
        Ok(land) => { let mut d = Dump::default(); for x in &land { d.i32(*x as i32); } format!("{} {}", land.len(), d.shown()) }
        Err(error) => format!("!{}", one_line(&error.to_string())),
    }
}
fn told_rows(input: &[u8]) -> String {
    match map::definition_rows(input) {
        Err(error) => format!("!{}", one_line(&error.to_string())),
        Ok(rows) => {
            let mut d = Dump::default();
            for row in &rows { d.u32(row.line as u32); d.u32(u32::from(row.id)); d.0.extend(row.rgb); d.u32(row.kind.len() as u32); d.0.extend(&row.kind); d.0.push(u8::from(row.coastal)); d.u32(row.terrain.len() as u32); d.0.extend(&row.terrain); d.0.push(row.continent); }
            let kept = match map::read_definitions(input) { Ok(kept) => kept.provinces.len().to_string(), Err(error) => format!("!{}", one_line(&error.to_string())) };
            format!("{} {} {kept}", rows.len(), d.shown())
        }
    }
}
fn told_adjacencies(input: &[u8]) -> String {
    match adjacencies::parse(input) {
        Err(error) => format!("!{}", one_line(&error.to_string())),
        Ok(rows) => {
            let mut d = Dump::default();
            for row in &rows { d.u32(row.from); d.u32(row.to); d.0.push(row.kind); for x in [row.through, row.start.0, row.start.1, row.stop.0, row.stop.1] { d.i32(x); } d.maybe(row.rule.as_ref(), |d, rule| { d.u32(rule.len() as u32); d.0.extend(rule); }); }
            format!("{} {}", rows.len(), d.shown())
        }
    }
}
fn told_stacks(input: &[u8]) -> String {
    match positions::parse_unit_stacks(input) {
        Err(error) => format!("!{}", one_line(&error.to_string())),
        Ok(stacks) => { let mut d = Dump::default(); for s in &stacks { d.u32(s.province); d.u32(s.kind); d.floats(&[s.x, s.y, s.z, s.rotation, s.scale]); } format!("{} {}", stacks.len(), d.shown()) }
    }
}
fn told_weather(input: &[u8]) -> String {
    let (anchors, skipped) = positions::parse_weather_positions(input);
    let mut d = Dump::default();
    for a in &anchors { d.u32(a.line as u32); d.i32(a.region); d.floats(&[a.x, a.y, a.z]); d.0.push(u8::from(a.small)); }
    for (line, fields) in &skipped { d.u32(*line as u32); d.u32(*fields as u32); }
    format!("{} {} {}", anchors.len(), skipped.len(), d.shown())
}
/// The file, and pieces of it with a byte changed: what it is read as each time.
fn damaged(out: &mut String, random: &mut Random, name: &str, bytes: &[u8], told: fn(&[u8]) -> String) {
    out.push_str(&format!("{name} | {}\n", told(bytes)));
    let marks = b";\n\r#-+.0x9 \"\xff\0infnan";
    for _ in 0..400 {
        if bytes.is_empty() { break; }
        let from = random.below(bytes.len());
        let mut piece = bytes[from..(from + 700).min(bytes.len())].to_vec();
        for _ in 0..1 + random.below(3) { let at = random.below(piece.len()); piece[at] = marks[random.below(marks.len())]; }
        out.push_str(&format!("{name} piece | {}\n", told(&piece)));
    }
}

fn provinces(stack: &ResolvedLayers, out: &mut String) {
    let mut random = Random(7);
    let file = |path: &str| stack.read_uncovered(path).map(|bytes| bytes.to_vec()).unwrap_or_default();
    let (definitions, picture) = (file("map/definition.csv"), file("map/provinces.bmp"));
    damaged(out, &mut random, "definition.csv", &definitions, told_rows);
    damaged(out, &mut random, "adjacencies.csv", &file("map/adjacencies.csv"), told_adjacencies);
    damaged(out, &mut random, "unitstacks.txt", &file("map/unitstacks.txt"), told_stacks);
    damaged(out, &mut random, "weatherpositions.txt", &file("map/weatherpositions.txt"), told_weather);
    let mut d = Dump::default();
    let buildings = positions::read_buildings(stack).unwrap();
    for b in &buildings { d.u32(b.state); d.text(&b.kind); d.floats(&[b.x, b.y, b.z, b.rotation]); d.u32(b.adjacent_sea); }
    out.push_str(&format!("buildings.txt | {} {}\n", buildings.len(), d.shown()));
    for step in [1 << 20, 65_537] { out.push_str(&format!("land areas | {}\n", told_land(&definitions, &picture, step))); }

    let geometry = ProvinceGeometry::read(stack).unwrap();
    let mut d = Dump::default();
    d.i32(geometry.width);
    d.i32(geometry.height);
    for (&id, point) in &geometry.centroids { d.u32(id); d.i32(point[0]); d.i32(point[1]); }
    out.push_str(&format!("middles | {} {}\n", geometry.centroids.len(), d.shown()));
    let mut d = Dump::default();
    for (&id, sides) in &geometry.bounds { d.u32(id); for &x in sides { d.i32(x); } }
    out.push_str(&format!("boxes | {} {}\n", geometry.bounds.len(), d.shown()));
    let mut d = Dump::default();
    for &id in geometry.land.iter().chain(&geometry.lake) { d.u32(id); }
    for (&id, &index) in &geometry.nonsea_indices { d.u32(id); d.i32(index); }
    out.push_str(&format!("kinds | {} {} {}\n", geometry.land.len(), geometry.lake.len(), d.shown()));
    let ids: Vec<u32> = geometry.centroids.keys().copied().collect();
    for _ in 0..3_000 {
        let some: Vec<u32> = (0..random.below(6)).map(|_| ids[random.below(ids.len())]).collect();
        let (a, b) = (ids[random.below(ids.len())], ids[random.below(ids.len())]);
        out.push_str(&format!("{some:?} {:?} {:?} {:?} {:?}\n", geometry.state_centre(&some), geometry.nearest_to_centre(&some), geometry.wrapped_distance(a, b), geometry.kind_flags(a)));
    }

    // Small maps, right and wrong ones.
    let colours: Vec<[u8; 3]> = (0..9).map(|at| [at * 20 + 1, 7, at]).collect();
    for turn in 0..6_000 {
        let mut csv = String::new();
        for id in 0..random.below(8) { let [r, g, b] = colours[id]; csv.push_str(&format!("{};{r};{g};{b};{};false;plains;1\n", if random.below(60) == 0 { 9 } else { id }, ["land", "sea", "lake", "moon"][random.below(100).min(3 + random.below(3)) % 4])); }
        let picture = bitmap(&mut random, &colours);
        out.push_str(&format!("small {turn} | {}\n", told_land(csv.as_bytes(), &picture, 1 + random.below(90))));
        let (width, height) = (1 + random.below(12), 1 + random.below(9));
        let ids: Vec<u32> = (0..width * height).map(|_| random.below(7) as u32).collect();
        let lists = movement::raster_neighbours(width, height, &ids).unwrap();
        out.push_str(&format!("touch {turn} | {lists:?}\n"));
    }
}

fn sounds(stack: &ResolvedLayers, out: &mut String) {
    let shown = |x: f32| format!("{:08x}", x.to_bits());
    let range = |x: sound::Range| format!("{}~{}", shown(x.first), shown(x.second));
    let catalog = sound::Catalog::read(stack).unwrap();
    for s in &catalog.sounds { out.push_str(&format!("sound {} {} {} {} {} {:?}\n", s.name, s.path, shown(s.volume), shown(s.priority), s.source, catalog.sound(&s.name))); }
    for e in &catalog.effects {
        let choices: Vec<String> = e.choices.iter().map(|c| format!("{}x{}", c.sound, c.weight)).collect();
        out.push_str(&format!("effect {} [{}] {} {:?} {} {} {} {:?} {} {} {} {} {} {} {} {} {} {} {} {} {:?} {} {:?}\n", e.name, choices.join(" "), shown(e.volume), e.falloff, e.looping, e.positional, e.max_audible, e.overflow, shown(e.fade_in), shown(e.fade_out), range(e.volume_offset), range(e.delay_offset), shown(e.playback_rate), range(e.playback_rate_offset), e.looping_volume_offset, e.looping_delay_offset, e.looping_playback_rate_offset, e.random_sound_when_looping, e.prevent_random_repetition, e.polyphony, e.category, e.source, catalog.effect(&e.name)));
    }
    for f in &catalog.falloffs { out.push_str(&format!("falloff {} {} {} {} {:?} {:?}\n", f.name, shown(f.min_distance), shown(f.max_distance), shown(f.height_scale), f.curve, catalog.falloff(&f.name))); }
    let squeezed = |c: Option<sound::Compressor>| c.map_or("None".to_owned(), |c| format!("{} {} {} {} {} {} {}", c.enabled, shown(c.pregain), shown(c.postgain), shown(c.ratio), shown(c.threshold), shown(c.attack), shown(c.release)));
    for c in &catalog.categories { out.push_str(&format!("category {} {} {:?}\n", c.name, squeezed(c.compressor), catalog.category(&c.name))); }
    out.push_str(&format!("compressors {} | {}\n", squeezed(catalog.master_compressor), squeezed(catalog.music_compressor)));
    for file in &catalog.files { out.push_str(&format!("file {file}\n")); }
    for line in catalog.notes.lines() { out.push_str(&format!("note {}\n", one_line(&line))); }
    let battles = combat_sounds::Layers::read(stack).unwrap();
    for s in &battles.sounds { let plays: String = [0, 1, 2, 3, 5, 9, 20, 400].map(|n| if s.sounds(n) { '1' } else { '0' }).into_iter().collect(); out.push_str(&format!("battle {} {} [{}] {} {:?} {} {plays}\n", s.name, s.effect, s.units.join(" "), s.min, s.max, s.source)); }
    for (unit, at) in &battles.slots { out.push_str(&format!("slot {unit} {at:?}\n")); }
    for line in battles.notes.lines() { out.push_str(&format!("note {}\n", one_line(&line))); }
}

const LANGUAGES: [&str; 10] = ["english", "braz_por", "german", "french", "spanish", "polish", "russian", "japanese", "simp_chinese", "korean"];
fn cause(cause: &Cause) -> String {
    match cause { Cause::CutInsideCharacter => "cut".into(), Cause::NotText => "no text".into(), Cause::Float32Precision { precision } => format!("precision {precision}"), Cause::Withheld(why) => format!("withheld {why}") }
}
fn told(text: Result<String, texts::Unlocalised>) -> String { match text { Ok(text) => format!("+{text}"), Err(error) => format!("!{error} ({})", cause(&error.cause)) } }
/// A value for an argument: 0 text, 1 whole, 2 float, 3 fixed.
struct Value { kind: usize, text: String, number: i64 }
impl Value {
    fn made(random: &mut Random) -> Self {
        let words = ["", "Berlin", "\u{e9}t\u{e9}", "a\0b", "ZZ", "x y z", "\u{4e2d}\u{6587}"];
        let edges = [0, 1, -1, 999, 1000, -1000, 99_999, 100_000, 1_234_567, -7_654_321, 2_147_483_647, -2_147_483_648, 50_000, 149_999, 99_999_999, 123_456_789_012, i64::MIN, i64::MAX];
        let number = if random.below(3) == 0 { edges[random.below(edges.len())] } else { (random.next() as i64) >> random.below(64) };
        Self { kind: random.below(4), text: words[random.below(words.len())].into(), number }
    }
    fn argument(&self) -> Argument<'_> { match self.kind { 0 => Argument::Text(&self.text), 1 => Argument::Int32(self.number as i32), 2 => Argument::Float32(self.number as u32), _ => Argument::Fixed5(self.number) } }
}
fn format(random: &mut Random) -> String { (0..random.below(6)).map(|_| char::from(b"%*+-0123456789=U^_l~RGYbwH"[random.below(26)])).collect() }

fn told_texts(stack: &ResolvedLayers, out: &mut String) {
    let mut random = Random(4242);
    // Every character, by where runs of letters and digits begin and end.
    let mut runs = Vec::new();
    let mut before = false;
    for code in 0..0x11_0000 { let now = char::from_u32(code).is_some_and(char::is_alphanumeric); if now != before { runs.push(code); before = now; } }
    for some in runs.chunks(40) { out.push_str(&format!("letters {some:?}\n")); }

    for wanted in [None, Some("l_german"), Some("l_nope"), Some("german")] { out.push_str(&format!("selected {}\n", one_line(&texts::selected_language(stack, wanted).unwrap_or_else(|error| format!("!{error}"))))); }
    for language in LANGUAGES {
        let all = match texts::read(stack, language) { Ok(all) => all, Err(error) => { out.push_str(&format!("language {language} !{}\n", one_line(&error.to_string()))); continue; } };
        out.push_str(&format!("language {} {} {} {} {}\n", all.language, all.len(), all.logged.len(), all.refused.len(), all.duplicates.len()));
        for (name, lines) in [("logged", &all.logged), ("refused", &all.refused), ("duplicate", &all.duplicates)] { for line in lines { out.push_str(&format!("{name} {}\n", one_line(line))); } }
        let mut d = Dump::default();
        for (at, (key, value)) in all.iter().enumerate() {
            d.text(key);
            d.text(value);
            let (text, notes) = all.localise_with_fallbacks(key.as_bytes(), &[]);
            d.text(&told(text));
            for note in &notes { d.text(note); }
            d.text(&texts::localised(&all, key, View::Plain).unwrap_or_else(|why| format!("!{why}")));
            d.text(&texts::localised(&all, key, View::Scripted).unwrap_or_else(|why| format!("!{why}")));
            d.maybe(texts::elide_scripted(value), |d, x| d.text(&x));
            for piece in texts::pieces(value) { d.text(&piece.describe()); }
            // Its own references, filled in.
            if value.contains('$') && at % 3 == 0 {
                let names: Vec<&str> = value.split('$').skip(1).step_by(2).map(|name| name.split('|').next().unwrap()).collect();
                let values: Vec<Value> = names.iter().map(|_| Value::made(&mut random)).collect();
                let arguments: Vec<(&str, Argument<'_>)> = names.iter().zip(&values).map(|(name, value)| (*name, value.argument())).collect();
                let (text, notes) = all.localise_with_fallbacks(key.as_bytes(), &arguments);
                d.text(&told(text));
                for note in &notes { d.text(note); }
                let bytes = all.localise_bytes(key.as_bytes(), &arguments).unwrap_or_default();
                d.u32(bytes.len() as u32);
                d.0.extend(&bytes);
                for name in &names { d.maybe(texts::argument_format(value, name), |d, x| d.text(x)); }
            }
            if at % 50 == 49 || at + 1 == all.len() { out.push_str(&format!("keys to {key} {}\n", d.shown())); d = Dump::default(); }
        }
        for key in ["", "no_such_key", "NO SUCH $KEY$"] { out.push_str(&format!("{key:?} {:?} {} {}\n", all.get(key), all.defines(key), one_line(&told(all.localise(key.as_bytes()))))); }
    }

    for _ in 0..60_000 {
        let (value, format) = (Value::made(&mut random), format(&mut random));
        let shown = texts::format_argument(value.argument(), format.as_bytes()).unwrap_or_else(|why| format!("!{}", cause(&why)));
        out.push_str(&format!("format {} {:?} {} {format} | {}", value.kind, value.text, value.number, one_line(&shown)));
        out.push_str(&format!(" | {} | {}\n", one_line(&texts::format_scripted_variable(value.number, Some(format.as_bytes()))), texts::format_scripted_variable(value.number, None)));
    }
    // A few texts that refer to each other, also in circles, some of them withheld.
    let bits = ["$A$", "$B$", "$C$", "$D$", "$", "$$", "$A", "text", " ", "\u{a7}R", "\u{a7}!", "@GER", "@@", "\u{a3}icon|3 ", "\u{a4}", "{1}", "[Root.GetName]", "[", "]", "$N|%2$", "$N|+=1$", "\u{e9}", "\u{4e2d}", "\0", "\u{20}\u{a0}"];
    for turn in 0..12_000 {
        let long = turn % 40 == 0;
        let pairs: Vec<(String, String)> = ["A", "B", "C", "D"].iter().map(|key| ((*key).to_owned(), (0..random.below(if long { 900 } else { 7 })).map(|_| bits[random.below(bits.len())]).collect())).collect();
        let shown = if long { String::new() } else { pairs.iter().map(|pair| pair.1.as_str()).collect::<Vec<_>>().join("~") };
        let mut all: Localisation = pairs.into_iter().collect();
        if turn % 5 == 0 { all = all.withholding(["A", "C", ""][random.below(3)], "nobody knows"); }
        let value = Value::made(&mut random);
        let arguments = [("N", value.argument())];
        let mut d = Dump::default();
        for key in ["A", "B", "C", "D", "E"] {
            let (text, notes) = all.localise_with_fallbacks(key.as_bytes(), &arguments);
            d.text(&told(text));
            for note in &notes { d.text(note); }
            d.maybe(all.localise_bytes(key.as_bytes(), &[]).ok(), |d, x| { d.u32(x.len() as u32); d.0.extend(&x); });
            d.text(&match all.localise_with_deferred(key.as_bytes(), &arguments, &["X", "D", "N"]) { Ok(text) => told(text), Err(at) => format!("needs {at}") });
            for view in [View::Plain, View::Scripted] { d.text(&texts::localised(&all, key, view).unwrap_or_else(|why| format!("!{why}"))); }
            let raw = all.get(key).unwrap_or_default().to_owned();
            d.maybe(texts::elide_scripted(&raw), |d, x| d.text(&x));
            d.text(&texts::display_text(raw.as_bytes()).unwrap_or_else(|why| format!("!{why}")));
            for piece in texts::pieces(&raw) { d.text(&piece.describe()); if let texts::Piece::Icon(name) = piece { let (names, frame) = texts::icon_lookup(name); d.u32(names[0].len() as u32); d.0.extend(&names[0]); d.maybe(frame, |d, x| d.i32(x)); } }
            d.text(&texts::crt_case_text(&raw, turn % 2 == 0, turn % 3 == 0));
            for offline in [false, true] { d.text(&match texts::scripted(&raw, View::Scripted, offline) { Ok((text, why)) => format!("{text} {why:?}"), Err(why) => why }); }
            d.0.extend([u8::from(all.defines(key)), u8::from(all.reaches_withheld(key)), u8::from(all.withheld(key).is_some())]);
        }
        out.push_str(&format!("made {turn} {} {}\n", one_line(&shown).replace('\0', "0"), d.shown()));
    }
    // Pieces of the real files with a byte or two changed.
    let files: Vec<ScriptPath> = stack.descriptor_paths("localisation", &[".yml"]).unwrap();
    let marks = b"\"\\\n\r: #0nltT\xff\xc2\0{@$\x14\xa7";
    for turn in 0..9_000 {
        let bytes = files[random.below(files.len())].read_uncovered(stack).unwrap();
        if bytes.is_empty() { continue; }
        let from = random.below(bytes.len());
        let mut piece = Vec::new();
        if random.below(12) != 0 { piece.extend(b"\xef\xbb\xbf"); }
        if random.below(12) != 0 { piece.extend(["l_english:\n", " l_german: \r\n", "l_english:0 \n"][random.below(3)].as_bytes()); }
        piece.extend(&bytes[from..(from + 900).min(bytes.len())]);
        for _ in 0..random.below(4) { let at = random.below(piece.len()); piece[at] = marks[random.below(marks.len())]; }
        let parsed = texts::parse_file(&piece, "english");
        let mut d = Dump::default();
        for (key, value) in &parsed.entries { d.text(key); d.text(value); }
        out.push_str(&format!("file {turn} {} {} | {}\n", parsed.entries.len(), d.shown(), one_line(&[parsed.logged.join(" / "), parsed.refused.join(" / ")].join(" | "))));
    }
}

fn item(d: &mut Dump, items: &[content_reader_parser::parser::Item]) {
    use content_reader_parser::parser::Value;
    d.u32(items.len() as u32);
    for own in items {
        d.maybe(own.key.as_ref(), |d, key| { d.u32(key.len() as u32); d.0.extend(&**key); });
        match &own.value {
            Value::Scalar(text) => { d.0.push(0); d.u32(text.len() as u32); d.0.extend(&**text); }
            Value::Block(inner) => { d.0.push(1); item(d, inner); }
            Value::Tagged { tag, items: inner } => { d.0.push(2); d.u32(tag.len() as u32); d.0.extend(&**tag); item(d, inner); }
        }
    }
}
fn held(d: &mut Dump, bytes: &[u8]) { d.u32(bytes.len() as u32); d.0.extend(bytes); }
fn known<T>(d: &mut Dump, value: &Result<T, String>, put: impl FnOnce(&mut Dump, &T)) { match value { Ok(own) => { d.0.push(1); put(d, own); } Err(why) => { d.0.push(0); d.text(why); } } }
fn failed(out: &mut String, name: &str, error: &std::io::Error) { out.push_str(&format!("{name} !{}\n", one_line(&error.to_string()))); }

fn scripts(stack: &ResolvedLayers, out: &mut String) {
    use content_reader_key_names::key_name_products::{KeyNameProducts, key_names_source};
    use content_reader_map::{adjacency_rules, ambient, cities, continents, movement::{MovementDefines, MovementMap}, province_graph::{self, ProvinceGraph, RaidPath}, railways, scripted_map_modes, strategic_locations, terrain};
    let _ = std::any::type_name::<KeyNameProducts>();
    let source = key_names_source(content_reader_defines::defines::read);
    let defines = content_reader_defines::defines::read(stack).unwrap();

    match terrain::read(stack) {
        Err(error) => failed(out, "terrain", &error),
        Ok((kinds, files)) => {
            out.push_str(&format!("terrain {} {} {:?}\n", kinds.categories.len(), kinds.palette.len(), kinds.skipped));
            for key in ["definitions", "provinces", "terrain", "rivers", "adjacencies", "adjacency_rules", "ambient_object", "continent", "nothing"] { out.push_str(&format!("map file {key} {}\n", files.file(key).unwrap_or_else(|error| format!("!{error}")))); }
            if let Ok(path) = files.file("continent") { match continents::names(&stack.read(&path).unwrap()) { Ok(names) => out.push_str(&format!("continents {names:?}\n")), Err(error) => failed(out, "continents", &error) } }
        }
    }
    match adjacency_rules::read(stack, &source) {
        Err(error) => failed(out, "rules", &error),
        Ok(rules) => for rule in &rules {
            let mut d = Dump::default();
            d.0.extend(rule.permissions);
            for &x in &rule.required_provinces { d.u32(x); }
            for body in [&rule.is_disabled, &rule.is_enemy, &rule.is_friend, &rule.is_neutral] { item(&mut d, body); }
            known(&mut d, &rule.disabled_reason, |d, key| held(d, key));
            known(&mut d, &rule.icon, |d, icon| d.maybe(*icon, |d, x| { d.u32(x.province); d.floats(&x.offset); }));
            let passes: String = [None, Some(adjacency_rules::Verdict::Contested), Some(adjacency_rules::Verdict::Enemy), Some(adjacency_rules::Verdict::Friend), Some(adjacency_rules::Verdict::Neutral)].into_iter().flat_map(|who| [1, 2, 4, 8].map(|bit| if rule.permits(who, bit) { '1' } else { '0' })).collect();
            out.push_str(&format!("rule {} {passes} {:?} {}\n", rule.name, rule.unsupported, d.shown()));
        },
    }
    match ambient::read(stack, &source) {
        Err(error) => failed(out, "ambient", &error),
        Ok((types, refused)) => {
            for own in &types {
                let mut d = Dump::default();
                d.floats(&[own.scale, own.duration]);
                d.0.extend([u8::from(own.use_animation), u8::from(own.always_visible)]);
                d.i32(own.max_visible);
                d.maybe(own.dlc.as_ref(), |d, x| item(d, x));
                for x in &own.objects { d.text(&x.name); d.floats(&x.position); d.floats(&x.rotation); d.0.push(u8::from(x.always_queued)); }
                out.push_str(&format!("ambient {} {} {}\n", own.entity, own.objects.len(), d.shown()));
            }
            for line in &refused { out.push_str(&format!("ambient refused {}\n", one_line(line))); }
        }
    }
    match cities::read(stack) {
        Err(error) => failed(out, "cities", &error),
        Ok((all, picture)) => {
            out.push_str(&format!("cities {} {} {} {}x{} {}\n", all.types_source, all.pixel_step_x, all.pixel_step_y, picture.width, picture.height, sha(&picture.indices)));
            for group in &all.groups { out.push_str(&format!("city {} {:016x} {}\n", group.color_index, group.density.to_bits(), group.buildings.iter().map(|own| format!("{}:{}", own.distance, own.meshes.join("+"))).collect::<Vec<_>>().join(" "))); }
        }
    }
    match railways::read(stack) { Err(error) => failed(out, "railways", &error), Ok(all) => { let mut d = Dump::default(); for own in &all { d.i32(own.level); d.u32(own.provinces.len() as u32); for &x in &own.provinces { d.i32(x); } } out.push_str(&format!("railways {} {}\n", all.len(), d.shown())); } }
    match railways::RailwayAdjacency::read(stack) { Err(error) => failed(out, "railway neighbours", &error), Ok(all) => { let mut d = Dump::default(); for id in 0..20_000 { d.maybe(all.neighbors(id), |d, list| { d.u32(list.len() as u32); for &x in list { d.u32(x); } }); } out.push_str(&format!("railway neighbours {}\n", d.shown())); } }
    match scripted_map_modes::read(stack) {
        Err(error) => failed(out, "map modes", &error),
        Ok(all) => {
            for mode in &all.modes { let mut d = Dump::default(); for layer in [&mode.top, &mode.bottom] { d.text(&format!("{:?} {}", layer.kind, layer.thickness)); item(&mut d, &layer.color); d.maybe(layer.targets.as_ref(), |d, x| item(d, x)); } out.push_str(&format!("map mode {} {} {} {}\n", mode.name, mode.file, mode.update_daily, d.shown())); }
            for (file, why) in &all.refused { out.push_str(&format!("map mode refused {file} {}\n", one_line(why))); }
            out.push_str(&format!("map mode counts {:?}\n", all.refusal_counts()));
        }
    }
    match strategic_locations::read(stack, &source) {
        Err(error) => failed(out, "locations", &error),
        Ok(all) => { for (name, buildings) in &all.locations { out.push_str(&format!("location {} {}\n", String::from_utf8_lossy(name), buildings.iter().map(|own| String::from_utf8_lossy(own).into_owned()).collect::<Vec<_>>().join(" "))); } out.push_str(&format!("locations gap {:?}\n", all.gap)); }
    }
    match MovementDefines::read(&defines).and_then(|own| { out.push_str(&format!("movement {} {} {} {} {} {}\n", own.embark_distance, own.transport_scale, own.invasion_speed, own.outer_scale, own.river_crossing_two, own.river_crossing_three)); MovementMap::read(stack, &defines) }) {
        Err(error) => failed(out, "movement map", &error),
        Ok(map) => for from in (0..map.records() as u32 + 60).step_by(60) {
            let mut d = Dump::default();
            for id in from..from + 60 {
                d.maybe(map.terrain(id), |d, x| { d.0.push(x.flags); d.i32(x.index); });
                d.maybe(map.neighbour_records(id), |d, records| for own in records {
                    d.u32(own.to);
                    d.maybe(own.distance, |d, x| { d.i32(x as i32); d.i32((x >> 32) as i32); });
                    d.maybe(own.kind, |d, x| d.0.push(x));
                    d.0.push(u8::from(own.no_midpoint));
                    d.i32(own.crossing[0]);
                    d.i32(own.crossing[1]);
                    d.maybe(map.front_border_target(id, own.to), |d, x| d.u32(x));
                    d.maybe(map.route_crossing(id, own.to), |d, x| d.maybe(x, |d, x| { d.i32(x[0]); d.i32(x[1]); }));
                });
                for to in [id + 1, 0, 7777] { d.maybe(map.distance(id, to), |d, x| d.i32(x as i32)); d.maybe(map.crossing_kind(id, to), |d, x| d.0.push(x)); match map.neighbour_kind(id, to) { Ok(kind) => d.maybe(kind, |d, x| d.0.push(x)), Err(why) => d.text(&why) } }
            }
            out.push_str(&format!("movement from {from} {}\n", d.shown()));
            if from == 0 { for (pair, why) in map.unavailable_edges() { out.push_str(&format!("unavailable {pair:?} {why}\n")); } }
        },
    }
    match ProvinceGraph::read(stack, &source) {
        Err(error) => failed(out, "graph", &error),
        Ok((graph, geometry)) => {
            let mut d = Dump::default();
            for (at, (&id, edges)) in graph.edges.iter().enumerate() {
                d.u32(id);
                for &(to, distance) in edges { d.u32(to); d.maybe(distance, |d, x| { d.i32(x as i32); d.i32((x >> 32) as i32); }); }
                if at % 200 == 199 { out.push_str(&format!("graph to {id} {}\n", d.shown())); d = Dump::default(); }
            }
            for (pair, own) in &graph.crossings { out.push_str(&format!("crossing {pair:?} {} {} {:?}\n", own.kind, own.through, own.rule)); }
            for (pair, why) in &graph.unavailable { out.push_str(&format!("graph unavailable {pair:?} {why}\n")); }
            let ids: Vec<u32> = graph.edges.keys().copied().collect();
            let mut random = Random(31);
            for _ in 0..150 {
                let (from, to) = (ids[random.below(ids.len())], ids[random.below(ids.len())]);
                for path in [RaidPath::Naval, RaidPath::Land] { out.push_str(&format!("raid {from} {to} {path:?} {:?} {:?}\n", province_graph::raid_distance(&graph, &geometry, from, to, path), province_graph::raid_route(&graph, &geometry, from, to, path).map(|route| route.map(|(_, way)| way)))); }
            }
        }
    }
    let provinces = map::load_definitions(stack).unwrap();
    out.push_str(&format!("definitions {}\n", provinces.len()));
    match map::read_country_colors(stack, &source) { Err(error) => failed(out, "autonomy", &error), Ok(all) => for (name, own) in &all.use_overlord_color { out.push_str(&format!("autonomy {} {own}\n", String::from_utf8_lossy(name))); } }
    match content_reader_states::states::read_with_diagnostics(stack, &defines, &provinces, &source) {
        Err(error) => failed(out, "states", &error),
        Ok((states, notes)) => {
            for (id, own) in states.definitions() {
                let mut d = Dump::default();
                for &x in &own.provinces { d.u32(x); }
                known(&mut d, &own.resources, |d, all| for (name, amount) in all { d.text(name); d.i32(*amount); });
                for &(a, b) in &own.victory_points { d.i32(a); d.i32(b); }
                for (name, level) in &own.buildings { d.text(name); d.i32(level.level); d.0.push(u8::from(level.conditional)); }
                for (province, all) in &own.province_buildings { d.u32(*province); for (name, level) in all { d.text(name); d.i32(level.level); d.0.push(u8::from(level.conditional)); } }
                for x in &own.skipped_history { d.text(x); }
                for x in states.diagnostics(*id) { d.text(x); }
                out.push_str(&format!("state {id} {:?} {:?} {} {:?} {} {}\n", own.name_key, own.category, own.impassable, own.manpower, states.source(*id).unwrap(), d.shown()));
            }
            for note in &notes { out.push_str(&format!("state note {:?} {:?} {}\n", note.kind, note.cause, one_line(&note.message))); }
        }
    }
    match content_reader_regions::regions::read(stack) {
        Err(error) => failed(out, "regions", &error),
        Ok(all) => {
            for (id, own) in &all.regions { let mut d = Dump::default(); for &x in &own.provinces { d.u32(x); } for own in &own.periods { for x in [own.start, own.end, own.minimum as i32, own.maximum as i32] { d.i32(x); } } for x in own.native_provinces(|id| id % 3 != 0) { d.u32(x); } out.push_str(&format!("region {id} {} {:?} {} {:?} {:?} {}\n", own.name_key, own.naval_terrain, own.static_modifiers, own.static_modifier_names, own.periods_refused, d.shown())); }
            for note in &all.notes { out.push_str(&format!("region note {}\n", one_line(note))); }
        }
    }
    match content_reader_wargoals::wargoals::read(stack, &source) {
        Err(error) => failed(out, "war goals", &error),
        Ok(all) => {
            for name in &all.names {
                let shown = String::from_utf8_lossy(name).into_owned();
                let mut d = Dump::default();
                match all.terms(name) { Err(why) => d.text(&why), Ok(own) => { d.0.push(u8::from(own.annex)); item(&mut d, &own.allowed); item(&mut d, &own.available); for x in own.limits { d.i32(x); } for x in own.cost_factors.iter().chain(&own.threat_factors) { d.i32(*x as i32); } for x in &own.conditions { item(&mut d, x); } for x in [own.generate_base_cost, own.generate_per_state_cost, own.expiry_days, own.threat as i32] { d.i32(x); } } }
                out.push_str(&format!("war goal {shown} {}\n", d.shown()));
            }
            for note in &all.notes { out.push_str(&format!("war goal note {}\n", one_line(note))); }
            match content_reader_wargoals::wargoals::read_names(stack, &source) { Err(error) => failed(out, "war names", &error), Ok(names) => for name in all.names.iter().map(|name| String::from_utf8_lossy(name).into_owned()).chain(["nothing".into()]) { out.push_str(&format!("war name {name} {:?}\n", names.prefix(&name))); } }
        }
    }
    match content_reader_division_names::division_names::read::<content_reader_parser::Diagnostic>(stack, &source) {
        Err(error) => failed(out, "division names", &error),
        Ok((all, notes)) => {
            let mut keys = std::collections::BTreeSet::new();
            for folder in content_reader_division_names::division_names::DIRECTORIES { for path in layers::script_files::paths(stack, folder, Some(".txt")).unwrap() { for own in content_reader_parser::parser::parse(&path.read(stack).unwrap()).map(|document| document.items).unwrap_or_default() { keys.extend(own.key.map(|key| key.to_vec())); } } }
            keys.extend([Vec::new(), b"nothing".to_vec()]);
            for key in &keys {
                let mut d = Dump::default();
                for order in [-1, 0, 1, 2, 3, 7, 19, 44, 199, 1994, i32::MAX] { for ordered in [false, true] { for name in [all.resolve(key, order, ordered), all.resolve_any(key, order, ordered)] { d.text(&name.unwrap_or_else(|why| format!("!{why}"))); } } }
                out.push_str(&format!("names {} {} {}\n", key.escape_ascii(), one_line(&all.resolve(key, 1, true).unwrap_or_else(|why| format!("!{why}"))), d.shown()));
            }
            for key in all.refused() { out.push_str(&format!("names refused {}\n", key.escape_ascii())); }
            for (kind, note) in &notes { out.push_str(&format!("names note {kind:?} {}\n", one_line(note))); }
        }
    }
    match content_reader_scripted_localisation::scripted_localisation::names(stack, &source) {
        Err(error) => failed(out, "scripted", &error),
        Ok(all) => {
            use content_reader_scripted_localisation::scripted_localisation::TextValue;
            for (name, entry) in &all.entries {
                let mut d = Dump::default();
                for text in &entry.texts {
                    match &text.value { None => d.0.push(0), Some(TextValue::Key(key)) => { d.0.push(1); held(&mut d, key); } Some(TextValue::RandomList(list)) => { d.0.push(2); item(&mut d, &list.seed); for own in &list.members { d.i32((own.weight / 100_000) as i32); held(&mut d, &own.key); for body in &own.modifiers { item(&mut d, &body.items()); } } } }
                    item(&mut d, &text.trigger.items());
                    d.0.push(u8::from(text.trigger_present));
                }
                out.push_str(&format!("scripted {} {} {:?} {}\n", name.escape_ascii(), entry.texts.len(), all.uncertain(name), d.shown()));
            }
            for (kind, note) in &all.warnings { out.push_str(&format!("scripted note {kind:?} {}\n", one_line(note))); }
        }
    }
    match content_reader_weather::weather::province_modifier_rules(stack) { Err(error) => failed(out, "weather", &error), Ok(own) => { out.push_str(&format!("weather {:?} {:?} {}\nweather reach {:?} {:?}\n", own.temperature, own.ground_snow, own.snow_gain_max, own.reachable_temperature_modifiers(), own.reachable_ground_snow_modifiers())); } }
    let particles = content_reader_mesh::particles::Catalog::read(stack).unwrap();
    for name in particles.objects() { out.push_str(&format!("particle {name} {}\n", particles.resolve(name).map_or_else(|error| format!("!{}", one_line(&error.to_string())), |own| format!("{} {} {:08x} {}", own.path, own.name, own.scale.to_bits(), own.registration)))); }
    for line in particles.refused() { out.push_str(&format!("particle refused {}\n", one_line(line))); }
    out.push_str(&format!("particle files {}\n", particles.assets().len()));
    match content_reader_weather::weather::effects(stack, &particles) {
        Err(error) => failed(out, "weather effects", &error),
        Ok(all) => for ((kind, small), pairs) in &all { for own in pairs {
            let mut d = Dump::default();
            for x in own.entity.iter().chain(&own.fading_entity) { d.text(&x.particle.name); d.f32(x.particle.scale); d.f32(x.delay); }
            for x in &own.parents { d.maybe(x.as_ref(), |d, x| { d.text(&x.name); d.f32(x.radius); for s in &x.sounds { d.text(&s.effect); d.f32(s.time); } }); }
            out.push_str(&format!("effect {kind} {small} {} {:?} {}\n", own.name, own.withheld, d.shown()));
        } },
    }
    let music = content_reader_sound::music::Music::read(stack, &source).unwrap();
    for own in &music.tracks { out.push_str(&format!("track {} {} {:08x} {} {:?}\n", own.name, own.path, own.volume.to_bits(), own.source, music.track(&own.name))); }
    for own in &music.songs { let mut d = Dump::default(); item(&mut d, &own.chance); out.push_str(&format!("song {} {} {} {}\n", own.track, own.station, own.source, d.shown())); }
    for line in music.notes.lines() { out.push_str(&format!("music note {}\n", one_line(&line))); }
    roster(stack, out);
}

// The type of an entity has no public name.
macro_rules! entity { ($d:expr, $own:expr) => {{
    let (d, own): (&mut Dump, _) = ($d, $own);
    for x in [&own.mesh, &own.unbound_mesh, &own.clone, &own.default_state] { d.maybe(x.as_ref(), |d, x| d.text(x)); }
    for x in [own.scale, own.cull_radius] { d.maybe(x, |d, x| d.f32(x)); }
    for x in &own.attachments { d.text(&x.name); d.text(&x.joint); d.text(&x.entity); }
    d.maybe(own.get_state_from_parent, |d, x| d.0.push(u8::from(x)));
    for (name, x) in &own.locators { d.text(name); d.transform(&x.transform); d.maybe(x.parent_joint.as_ref(), |d, x| d.text(x)); d.maybe(x.origin_mesh.as_ref(), |d, x| d.text(x)); }
    d.maybe(own.game_data.as_ref(), |d, x| known(d, x, |d, x| { d.f32(x.texture_anim_speed); d.i32(x.atlas_size[0]); d.i32(x.atlas_size[1]); }));
    for x in &own.sources { d.text(&x.text()); }
    for x in &own.states {
        d.text(&x.name);
        d.text(&x.animation);
        d.0.push(u8::from(x.looping));
        d.maybe(x.next_state.as_ref(), |d, x| d.text(x));
        d.floats(&[x.chance, x.blend, x.speed, x.start, x.random_start]);
        d.maybe(x.chance_weight, |d, x| d.i32(x));
        for (a, b) in &x.propagate { d.text(a); d.text(b); }
        for x in &x.events { d.f32(x.time); d.text(&x.node); for text in [&x.id, &x.light, &x.particle, &x.sound] { d.maybe(text.as_ref(), |d, x| d.text(x)); } d.0.extend([u8::from(x.keep_particle), u8::from(x.trigger_once)]); }
        for x in &x.naval_hitmiss_effects { d.f32(x.time); d.u32(x.kind); }
        d.maybe(x.naval_hitmiss_error.as_ref(), |d, x| d.text(x));
    }
}} }
fn roster(stack: &ResolvedLayers, out: &mut String) {
    let roster = mesh::Roster::read(stack).unwrap();
    for (name, own) in roster.mesh_definitions() {
        let mut d = Dump::default();
        d.floats(&[own.scale, own.cull_distance_squared]);
        for x in &own.settings { d.text(&x.name); d.i32(x.index); for text in [&x.diffuse, &x.normal, &x.specular, &x.shader, &x.shader_file] { d.maybe(text.as_ref(), |d, x| d.text(x)); } }
        for (a, b) in &own.animations { d.text(a); d.text(b); }
        out.push_str(&format!("mesh {name} {} {}\n", own.file, d.shown()));
    }
    for (name, own) in &roster.descriptors.animations { out.push_str(&format!("animation {name} {}\n", own.file)); }
    for (name, items) in &roster.lights { let mut d = Dump::default(); item(&mut d, items); out.push_str(&format!("light {name} {}\n", d.shown())); }
    let job = roster.descriptor_job();
    let view = job.view();
    for own in job.entities() {
        let mut d = Dump::default();
        entity!(&mut d, own);
        let all = view.inherit(&own.name).unwrap();
        d.maybe(all.mesh, |d, x| d.text(x));
        d.maybe(all.default_state, |d, x| d.text(x));
        d.maybe(all.cull_radius, |d, x| d.f32(x));
        for x in &all.attachments { d.text(x.handle()); d.text(&x.entity); }
        for (name, variants) in &all.states { d.text(name); d.u32(variants.len() as u32); }
        let shown = view.resolve_entity(&own.name);
        d.maybe(shown, |d, x| { d.text(&x.definition.name); d.f32(x.scale); d.maybe(x.animation, |d, x| d.text(&x.file)); });
        out.push_str(&format!("entity {} {:?} {:?} {}\n", own.name, roster.refused_declaration(&own.name), roster.unreadable_attachment(&own.name), d.shown()));
    }
    for line in &roster.logged { out.push_str(&format!("model logged {}\n", one_line(line))); }
    for line in &roster.unreadable { out.push_str(&format!("model unreadable {}\n", one_line(line))); }
    for (name, file) in &roster.unreadable_names { out.push_str(&format!("model unknown {} {file}\n", one_line(name))); }
    for (name, parent) in &roster.clones { out.push_str(&format!("clone {name} {parent}\n")); }
}

fn refusals<'a>(d: &mut Dump, all: impl IntoIterator<Item = &'a gui::Refusal>) { for own in all { d.text(&own.to_string()); d.text(&own.path); d.text(&own.key); d.0.push(own.cause as u8); } d.0.push(255); }
fn coordinate(d: &mut Dump, x: &gui::Coordinate) { d.i32(x.value); d.0.extend([u8::from(x.percent), u8::from(x.from_position), u8::from(x.auto)]); }
fn position(d: &mut Dump, x: &gui::Position) { for x in [&x.x, &x.y].into_iter().chain(&x.min).chain(&x.max).chain(&x.step) { coordinate(d, x); } }
fn size(d: &mut Dump, x: &gui::Size) { for x in x.size.iter().chain(&x.min).chain(&x.max).chain(&x.step) { coordinate(d, x); } d.0.push(u8::from(x.preserve_aspect_ratio)); }
fn margin(d: &mut Dump, x: &gui::Margin) { for x in [&x.left, &x.top, &x.right, &x.bottom] { coordinate(d, x); } }
fn formatted(d: &mut Dump, x: &content_reader_script::localization_binding::FormattedLocalization) {
    use content_reader_script::localization_binding::FormattedLocalization as F;
    match x { F::Key(key) => { d.0.push(0); held(d, key); } F::Formatter { formatter, token } => { d.0.push(1); held(d, formatter); held(d, token); } F::Token(token) => { d.0.push(2); held(d, token); } }
}
fn bound(d: &mut Dump, x: &content_reader_script::localization_binding::BoundLocalization) {
    use content_reader_script::localization_binding::BoundValue;
    d.u32(x.nodes.len() as u32);
    for node in &x.nodes { formatted(d, &node.key); d.u32(node.arguments.len() as u32); for own in &node.arguments { held(d, &own.name); match &own.value { BoundValue::Localization(x) => { d.0.push(0); formatted(d, x); } BoundValue::Node(at) => { d.0.push(1); d.u32(*at as u32); } } } }
}
fn ints(d: &mut Dump, xs: &[i32]) { for &x in xs { d.i32(x); } }
fn yes(d: &mut Dump, xs: &[bool]) { for &x in xs { d.0.push(u8::from(x)); } }
fn element(d: &mut Dump, own: &gui::Element) {
    use gui::Fields;
    for x in [own.kind.keyword(), own.kind.lookup(), &own.spelling, &own.path, &own.name()] { d.text(x); }
    held(d, own.name_bytes());
    let c = &own.common;
    for (hash, key) in [(c.tooltip, &c.tooltip_key), (c.delayed_tooltip, &c.delayed_tooltip_key), (c.disabled_tooltip, &c.disabled_tooltip_key), (c.disabled_tooltip_delayed, &c.disabled_tooltip_delayed_key), (0, &c.hint_tag)] { d.u32(hash as u32); d.u32((hash >> 32) as u32); held(d, key); }
    let a = &c.tooltip_anchor;
    yes(d, &[own.hide, a.set, a.relative, a.below, c.context_aware_tooltip]);
    ints(d, &[a.x, a.y]);
    bound(d, &c.bound_tooltip);
    match &own.fields {
        Fields::Container(x) => {
            for x in [&x.position, &x.show_position, &x.hide_position, &x.closed_position, &x.open_position, &x.peek_position, &x.peek_check_top_left] { position(d, x); }
            size(d, &x.size); size(d, &x.peek_check_size);
            for x in [x.orientation, x.origo] { d.text(x.name()); d.i32(x.gui_value()); }
            d.maybe(x.clipping, |d, x| d.0.push(u8::from(x)));
            margin(d, &x.margin); margin(d, &x.background_margin);
            d.floats(&[x.scale, x.scroll_wheel_factor, x.vertical_scroll_step, x.horizontal_scroll_step]);
            d.0.extend([x.show_animation as u8, x.hide_animation as u8, x.fade as u8, x.drag_scroll]);
            ints(d, &[x.fade_time, x.fade_delay, x.show_animation_time, x.hide_animation_time]);
            yes(d, &[x.moveable, x.autohide_scrollbars, x.click_to_front, x.smooth_scrolling, x.peek]);
            for x in [&x.vertical_scrollbar, &x.horizontal_scrollbar, &x.show_sound, &x.hide_sound] { held(d, x); }
        }
        Fields::Icon(x) => { held(d, &x.sprite); d.floats(&x.position); d.floats(&[x.scale, x.rotation]); d.0.push(x.orientation as u8); d.i32(x.frame); yes(d, &[x.always_transparent, x.center_position, x.center_on_anchor]); }
        Fields::Button(x) => {
            ints(d, &x.position); ints(d, &x.size); ints(d, &x.border_size); d.i32(x.frame); d.floats(&[x.scale, x.rotation]);
            d.maybe(x.orientation, |d, x| d.0.push(x as u8));
            d.0.extend([x.format as u8, x.vertical_alignment as u8]);
            yes(d, &[x.center_position, x.always_transparent, x.enabled, x.multiline, x.no_click_sound]);
            for x in [&x.sprite, &x.orientation_text, &x.font, &x.text, &x.parent, &x.up_sprite, &x.down_sprite, &x.over_sprite, &x.dissable_sprite, &x.lua_click, &x.callback_type, &x.callback_argument, &x.up_sound, &x.down_sound, &x.over_sound, &x.click_sound] { held(d, x); }
            for x in &x.shortcuts { held(d, x); }
            for sprite_click in [&b""[..], b"clink"] { for defaults in [gui::DefaultSounds::default(), gui::DefaultSounds { click: Some(b"c".to_vec()), over: Some(b"o".to_vec()), down: Some(Vec::new()), up: Some(b"u".to_vec()) }] { let s = x.sounds(sprite_click, &defaults); for x in [s.over, s.down, s.up, s.click, s.uncheck] { d.maybe(x, |d, x| held(d, &x)); } } }
        }
        Fields::TextBox(x) => {
            for x in [&x.font, &x.text, &x.scrollbar_type] { held(d, x); }
            ints(d, &x.position); ints(d, &x.border_size); d.u32(x.max_width); d.u32(x.max_height);
            d.0.extend([x.format as u8, x.orientation as u8, x.vertical_alignment as u8, x.text_color_code]);
            yes(d, &[x.always_transparent, x.fixed_size, x.truncate, x.multiline, x.ignore_special_chars, x.context_aware]);
            bound(d, &x.bound_text);
        }
        Fields::Grid(x) => { position(d, &x.position); size(d, &x.size); size(d, &x.slot_size); ints(d, &[x.format, x.orientation, x.max_slots[0], x.max_slots[1]]); d.0.push(u8::from(x.add_horizontal)); margin(d, &x.padding); }
        Fields::List(x) => { held(d, &x.parent); ints(d, &x.position); ints(d, &x.size); d.0.extend([x.format as u8, x.orientation as u8, u8::from(x.first_on_top)]); d.i32(x.spacing); }
        Fields::PositionType(x) => { ints(d, &x.position); d.f32(x.scale); }
        Fields::ListBox(x) => {
            for x in [&x.offset, &x.size, &x.position, &x.border_size] { ints(d, x); }
            for x in [&x.parent, &x.scrollbar_type, &x.background, &x.drop_down, &x.heading, &x.orientation, &x.member_name] { held(d, x); }
            d.maybe(x.priority, |d, x| d.f32(x));
            ints(d, &[x.horizontal, x.spacing, x.scrollbar_side]); yes(d, &[x.always_transparent, x.clipping]);
        }
        Fields::EditBox(x) => { for x in [&x.font, &x.texture, &x.text] { held(d, x); } ints(d, &x.slots); for x in [x.position(), x.size(), x.border_size(), x.cursor()] { ints(d, &x); } d.i32(x.orientation()); d.0.extend([x.flags(), u8::from(x.is_multiline())]); }
        Fields::Scrollbar(x) => {
            for x in [&x.position, &x.size, &x.border_size] { ints(d, x); }
            for &x in &x.slots { d.u32(x); }
            yes(d, &[x.min_value_set, x.lockable, x.drag, x.use_range_limit]);
            ints(d, &[x.horizontal, x.scroll_speed, x.listed]);
            for x in [x.range_limit_min, x.range_limit_max] { d.i32(x as i32); d.i32((x >> 32) as i32); }
            for x in [&x.slider, &x.track, &x.right_button, &x.left_button, &x.range_limit_min_icon, &x.range_limit_max_icon, &x.parent] { held(d, x); }
            ints(d, &x.slider_pos_shift()); d.floats(&[x.max_value(), x.step_size(), x.start_value(), x.priority()]); d.maybe(x.min_value(), |d, x| d.f32(x));
        }
        Fields::ExtendedScrollbar(x) => {
            position(d, &x.position); size(d, &x.size); size(d, &x.tile_size); d.0.extend([x.orientation as u8, x.origo as u8]);
            for x in [x.max_value, x.min_value, x.step_size, x.start_value, x.smooth_scrolling] { d.i32(x as i32); d.i32((x >> 32) as i32); }
            yes(d, &[x.horizontal, x.lockable, x.drag, x.click_only, x.set_track_frame_on_change, x.background.is_some(), x.track.is_some(), x.slider.is_some(), x.increase_button.is_some(), x.decrease_button.is_some()]);
        }
        Fields::DropDown(x) => { position(d, &x.position); yes(d, &[x.clipping, x.expanded_on_top, x.hide_header_on_expand, x.contract_on_leave, x.expand_button.is_some(), x.expanded_window.is_some()]); d.maybe(x.switch_frame_on_expand, |d, x| d.0.push(u8::from(x))); }
        Fields::Browser(x) => { ints(d, &x.slots); held(d, &x.sprite); ints(d, &x.position()); ints(d, &x.size()); }
        Fields::Window(x) => {
            for x in [&x.position, &x.show_position, &x.hide_position] { ints(d, x); }
            for x in &x.size { match x { gui::WindowExtent::Pixels(x) => { d.0.push(0); d.i32(*x); } gui::WindowExtent::MaxResolution { less } => { d.0.push(1); d.i32(*less); } } }
            d.0.push(x.orientation as u8); ints(d, &[x.animation_type, x.animation_time, x.moveable]); yes(d, &[x.click_to_front, x.full_screen]); d.maybe(x.priority, |d, x| d.f32(x));
            for x in [&x.parent, &x.background, &x.vertical_scrollbar, &x.horizontal_scrollbar, &x.horizontal_border, &x.vertical_border, &x.up_sound, &x.down_sound] { held(d, x); }
            for &x in &x.unlisted { d.u32(x as u32); }
        }
        Fields::TextSprite(x) => { for x in [&x.font, &x.texture, &x.text] { held(d, x); } ints(d, &x.position); ints(d, &x.border_size); ints(d, &[x.format, x.max_width, x.max_height]); d.0.extend([u8::from(x.fixed_size), x.orientation as u8]); for x in &x.text_blocks { d.floats(&x.color); held(d, &x.font); held(d, &x.text); ints(d, &x.position); ints(d, &x.size); d.i32(x.format); } }
        Fields::Other => d.0.push(77),
    }
    refusals(d, own.refusals());
    let nested = own.nested();
    d.u32(nested.len() as u32);
    for x in nested { element(d, x); }
}
/// Every way to look for something in a window.
fn sought(d: &mut Dump, root: &gui::Element) {
    let mut names = std::collections::BTreeSet::new();
    let mut stack = vec![root];
    while let Some(own) = stack.pop() { names.insert(own.name_bytes().to_vec()); stack.extend(own.nested()); }
    refusals(d, root.subtree_refusals());
    let path = |found: Option<&gui::Element>| found.map(|own| own.path.clone());
    for name in names.iter().take(60) {
        for kind in [gui::Kind::Container, gui::Kind::Icon, gui::Kind::Button, gui::Kind::TextBox, gui::Kind::Grid, gui::Kind::List, gui::Kind::PositionType, gui::Kind::Window] { for found in [root.find(kind, name), root.find_recursive(kind, name)] { d.maybe(path(found), |d, x| d.text(&x)); } }
        for found in [root.find_instance(name), root.find_list_recursive(name), root.child_named(name), root.path_named(&String::from_utf8_lossy(name)), root.path_named(&format!("{}/{}", root.children.first().map_or_else(String::new, |own| own.name().into_owned()), String::from_utf8_lossy(name)))] { d.maybe(path(found), |d, x| d.text(&x)); }
    }
}
fn guis(name: &str, all: &gui::Guis, out: &mut String) {
    let mut d = Dump::default();
    let sounds = all.default_sounds();
    for x in [sounds.click, sounds.over, sounds.down, sounds.up] { d.maybe(x, |d, x| held(d, &x)); }
    for size in [[1920, 1080], [2560, 1440], [0, 0], [1024, 768]] { yes(&mut d, &[all.fits_viewport(size)]); }
    for (file, own) in all.refusals() { d.text(file); d.text(&own.to_string()); }
    out.push_str(&format!("{name} {} {}\n", all.files.len(), d.shown()));
    for (file, own) in &all.files {
        for template in own.templates() {
            let mut d = Dump::default();
            element(&mut d, template);
            sought(&mut d, template);
            let kept = |found: Option<&gui::Element>| found.is_some_and(|found| std::ptr::eq(found, template));
            out.push_str(&format!("{name} {file} {} {} {} {} {}\n", one_line(&template.name()), kept(own.template(template.name_bytes())), kept(all.template(template.name().to_ascii_uppercase())), all.text_box_named(template.name_bytes()), d.shown()));
        }
        for refusal in own.refusals() { out.push_str(&format!("{name} {file} !{}\n", one_line(&refusal.to_string()))); }
    }
}
fn windows(stack: &ResolvedLayers, out: &mut String) {
    let all = gui::read_layers(stack).unwrap();
    guis("windows", &all, out);
    guis("windows wide", &gui::read_shared_layers(stack, Some([1920, 1080])).unwrap(), out);
    for (_, own) in &all.files {
        for template in own.templates() {
            let window = template.name().into_owned();
            let mut warnings = Vec::new();
            for child in template.children.iter().filter(|own| own.kind == gui::Kind::Button).take(4) { let tip = gui::window_button_tooltip(&all, &window, &child.name(), &mut warnings); out.push_str(&format!("tooltip {window} {} {}\n", child.name(), tip.map_or_else(|error| format!("!{}", one_line(&error.to_string())), |tip| one_line(&tip)))); }
            for icon in ["icon", "bg", "nothing"] { let sprite = gui::window_icon_sprite(&all, &window, icon, &mut warnings); out.push_str(&format!("icon {window} {icon} {}\n", sprite.map_or_else(|error| format!("!{}", one_line(&error.to_string())), |x| x))); }
            for inner in template.children.iter().filter(|own| own.kind == gui::Kind::Container).take(2) { let name = inner.name(); let found = gui::window_icon_frame(&all, &window, &[&name], inner.children.iter().find(|own| own.kind == gui::Kind::Icon).map_or("none".into(), |own| own.name()).as_ref(), &mut warnings); out.push_str(&format!("frame {window} {name} {}\n", found.map_or_else(|error| format!("!{}", one_line(&error.to_string())), |(x, at)| format!("{x} {at}")))); }
            for line in &warnings { out.push_str(&format!("warning {}\n", one_line(line))); }
        }
    }
    for window in ["countrypoliticsview", "COUNTRYSTATEVIEW", "topbar", "no_such_window", "main_menu", "tech_infantry"] {
        guis(&format!("only {window}"), &gui::read_window_layers(stack, window).unwrap(), out);
        let mut warnings = Vec::new();
        let sprite = gui::window_button_sprite_in_layers(stack, window, "close_button", &mut warnings);
        out.push_str(&format!("sprite {window} {} {warnings:?}\n", sprite.unwrap_or_else(|error| format!("!{}", one_line(&error.to_string())))));
    }
    // Pieces of the real files with a few words changed.
    let mut random = Random(777);
    let texts: Vec<Vec<u8>> = all.files.iter().map(|(path, _)| stack.read(path).unwrap().to_vec()).collect();
    let words: [&[u8]; 44] = [b"{", b"}", b"=", b"\"", b" ", b"\n", b"#", b"50%", b"100%%", b"%", b"auto", b"-1", b"@x", b"1 2 3 4 5 6 7 8 9 10 11 12 13 14", b"max_resolution", b"parent = \"p\"", b"parent = a", b"name = \"a\"", b"name = \"p\"", b"position = { x = 1 y = 2 }", b"position = { 1 }", b"size = { x = 1 }", b"size = { width = 100% height = 100%% min = { width = 3 } }", b"windowType = {", b"containerWindowType = {", b"scrollbarType = {", b"extendedScrollbarType = {", b"dropDownBoxType = {", b"expandButton = {", b"background = {", b"gridBoxType = {", b"editBoxType = {", b"browserType = {", b"slider_pos_shift = { 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 }", b"slider_pos_shift = { x = 1 y = 2 }", b"max_slots = { 1 2 3 4 5 0 }", b"bound_tooltip = { localization_key = a B = { localization_key = c } }", b"minValue = 0", b"spriteType = \"some_long_sprite_name\"", b"textBlock = { size = { x=1 y=2 } position = { x=5 y=5 } color = { 255 0 1 } }", b"fullScreen = yes", b"buttonType = {", b"iconType = {", b"listBoxType = {"];
    for turn in 0..6_000 {
        let text = &texts[random.below(texts.len())];
        if text.len() < 10 { continue; }
        let from = random.below(text.len());
        let mut piece = b"guiTypes = {\n".to_vec();
        piece.extend(&text[from..(from + 1200).min(text.len())]);
        for _ in 0..random.below(9) { let at = random.below(piece.len()); let end = (at + random.below(6)).min(piece.len()); piece.splice(at..end, words[random.below(words.len())].iter().copied()); }
        let own = if turn % 3 == 0 { gui::read_at(&piece, [800, 600]) } else { gui::read(&piece) };
        let mut d = Dump::default();
        for template in own.templates() { element(&mut d, template); yes(&mut d, &[own.template(template.name_bytes()).is_some_and(|found| std::ptr::eq(found, template)), own.text_box_named(template.name_bytes())]); }
        refusals(&mut d, own.refusals());
        out.push_str(&format!("piece {turn} {} {}\n", own.templates().len(), d.shown()));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, kind, game, user, work, result] = &args[..] else { panic!("usage: oracle KIND GAME USER WORK OUT") };
    let options = layers::GatherOptions { game_dir: PathBuf::from(game), user_dir: PathBuf::from(user), cache_dir: Path::new(work).join("cache"), dlc_order: None };
    let stack = layers::gather(&options).unwrap().layers;
    let mut out = String::new();
    match kind.as_str() {
        "models" => models(&stack, &mut out),
        "provinces" => provinces(&stack, &mut out),
        "sounds" => sounds(&stack, &mut out),
        "texts" => told_texts(&stack, &mut out),
        "windows" => {
            let tables = engine_executable::executable_tables::installed(Path::new(game)).unwrap().tables;
            content_reader_script::scope_tables(Some(tables), || windows(&stack, &mut out));
        }
        "scripts" => {
            let tables = engine_executable::executable_tables::installed(Path::new(game)).unwrap().tables;
            content_reader_script::scope_tables(Some(tables), || scripts(&stack, &mut out));
        }
        other => panic!("no comparison called {other}"),
    }
    fs::write(result, out).unwrap();
}
