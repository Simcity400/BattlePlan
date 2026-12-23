//! What the Rust app's own code answers for unit C3. `compare.py` builds it against the libraries of the
//! reference checkout and sets its answers beside those of `main.blood`, line by line.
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
        other => panic!("no comparison called {other}"),
    }
    fs::write(result, out).unwrap();
}
