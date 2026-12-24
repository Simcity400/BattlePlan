mod more;

use content_reader_image::{bmp, cursor, native, resample, rgba, tga};
use content_reader_layers::{self as layers, content::{ArtFileRead, ArtFileSource, MountLayer}, script_files, textures};
use content_reader_define_values::Defines;
use content_reader_parser::{crt::{self, Scanned}, fields, fixed5, parser::{self, Item, Value, decimal::Decimal}, tokens::Token};
use content_reader_save_core::SavedDate;
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeSet, fmt::Write as _, fs, io::Write as _, path::{Path, PathBuf}};

struct Random(u64);
impl Random {
    fn new(state: u64) -> Self { Self(state) }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
}

fn walk(folder: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() { walk(&path, out) } else { out.push(path) }
    }
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn sha(bytes: &[u8]) -> String { hex(&Sha256::digest(bytes)) }
fn lines(path: &str) -> Vec<String> { fs::read_to_string(path).unwrap().lines().map(str::to_owned).collect() }
fn one_line(text: &str) -> String { text.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r") }

fn blocks(path: &str) -> Vec<Vec<u8>> {
    let bytes = fs::read(path).unwrap();
    let (mut at, mut out) = (0, Vec::new());
    while at < bytes.len() {
        let length = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        out.push(bytes[at + 4..at + 4 + length].to_vec());
        at += 4 + length;
    }
    out
}

fn inputs(folders: &[String], out: &Path) {
    let mut files = Vec::new();
    for folder in folders { walk(Path::new(folder), &mut files); }
    let ending = |path: &PathBuf| path.extension().and_then(|text| text.to_str()).unwrap_or_default().to_ascii_lowercase();
    let list = |name: &str, endings: &[&str]| {
        let text: String = files.iter().filter(|path| endings.contains(&ending(path).as_str())).map(|path| format!("{}\n", path.display())).collect();
        fs::write(out.join(name), text).unwrap();
    };
    list("texts.list", &["txt", "gfx", "gui", "asset", "lua", "mod", "dlc", "settings", "yml"]);
    list("textures.list", &["dds", "tga"]);
    list("pictures.list", &["dds", "tga", "png", "jpg", "jpeg", "bmp", "ico"]);
    list("cursors.list", &["cur", "ani"]);
    let mut words = BTreeSet::new();
    for path in lines(out.join("texts.list").to_str().unwrap()) {
        if path.ends_with(".yml") { continue; }
        words.extend(parser::scalars(&fs::read(path).unwrap()));
    }
    let mut r = Random(0x9e37_79b9_7f4a_7c15);
    let mut kept: Vec<Vec<u8>> = words.into_iter().filter(|word| word.first().is_none_or(|byte| b"0123456789+-. ".contains(byte)) || r.next() % 8 == 0).collect();
    let alphabet: &[u8] = b"0123456789012345678901234567890123456789....--++eExXpP  \t\n\0aAfFinITyNaN()_#\"yesno\xff\x80";
    for _ in 0..120_000 {
        let length = match r.below(8) { 0 => r.below(60), 1 => r.below(30), _ => r.below(12) };
        kept.push((0..length).map(|_| alphabet[r.below(alphabet.len())]).collect());
    }
    for text in ["inf", "-INFINITY", "infin", "nan", "nan(snan)", "NaN(ind)", "nan(abc_1)", "nan(snax", "nan(sind)", "-1.1.1.1", "1936.1.1.1", "1936.2.29.1", "99997.12.31.24", "+1936.+1.1.1", "9223372036854775807", "9223372036854775808", "-9223372036854775808", "-9223372036854775809", "18446744073709551615", "18446744073709551616", "0x7fffffffffffffff", "0xffffffffffffffffff", "1e38", "3.4028235e38", "3.4028236e38", "1e-45", "7e-46", "0x1.fffffep127", "0x1.ffffffp127", "0x1p-149", "0x1p-150", "0x1.8p-150", "92233720368547.75807", "92233720368547.75808"] {
        kept.push(text.as_bytes().to_vec());
    }
    for _ in 0..3_000 {
        let digits = 1 + r.below(900);
        let mut word: Vec<u8> = (0..digits).map(|_| b'0' + r.below(10) as u8).collect();
        word.insert(r.below(digits + 1), b'.');
        if r.below(2) == 0 { write!(word, "e{}", r.below(1200) as i64 - 600).unwrap(); }
        kept.push(word);
    }
    for turn in 0..12_000_u64 {
        let bits = (r.next() as u32) & 0x7fff_ffff;
        let bits = if turn % 3 == 0 { bits % 0x0100_0000 } else { bits };
        let (low, high) = (f32::from_bits(bits), f32::from_bits(bits + 1));
        if !low.is_finite() || !high.is_finite() { continue; }
        let middle = (f64::from(low) + f64::from(high)) / 2.0;
        let exact = format!("{middle:.170}");
        kept.push(exact.trim_end_matches('0').as_bytes().to_vec());
        kept.push(format!("{}1", exact).into_bytes());
        let wide = middle.to_bits();
        let (fraction, exponent) = (wide & 0xf_ffff_ffff_ffff, (wide >> 52) as i64 - 1023);
        let tail = ["", "0000000000001", "00000000000000000", "p"][r.below(3)];
        kept.push(format!("{}0x1.{fraction:013x}{tail}p{exponent}", ["", "-"][r.below(2)]).into_bytes());
        kept.push(format!("0X{:x}P{}", (1_u64 << 52 | fraction) >> r.below(29), exponent - 52).into_bytes());
    }
    let mut file = Vec::new();
    for word in kept {
        file.extend_from_slice(&(word.len() as u32).to_le_bytes());
        file.extend_from_slice(&word);
    }
    fs::write(out.join("words.bin"), file).unwrap();
}

fn scanned<T: std::fmt::Display>(value: Scanned<T>) -> String {
    match value { Scanned::Stored(value) => value.to_string(), Scanned::End => "end".into(), Scanned::NoMatch => "none".into() }
}
fn failed<T>(result: std::io::Result<T>, show: impl FnOnce(T) -> String) -> String {
    match result { Ok(value) => show(value), Err(error) => format!("!{}{}", if fields::is_content_error(&error) { "content " } else { "" }, one_line(&error.to_string())) }
}

fn numbers(words: &str) -> String {
    let mut out = String::new();
    for word in blocks(words) {
        let w = &word[..];
        let float = crt::scan_f32(w);
        let bits = |value: Option<f32>| value.map_or("none".into(), |value| if value.is_nan() { "nan".into() } else { value.to_bits().to_string() });
        let item = |quoted: bool, kind| Item { key: Some(word.clone()), key_quoted: quoted, operator: parser::Operator::Equals, value: Value::Scalar(word.clone()), kind };
        let (bare, quoted) = (item(false, parser::Kind::Bare), item(true, parser::Kind::Quoted));
        writeln!(out, "{} i{} d{} u{} x{} f{} p{} t{} s{:?} a{} D{} I{} F{} o{:?}/{:?} m{} S{} v{} V{} l{}{} n{}{} b{:?} k{:?} K{:?} N{} T{:?} r{} c{} q{:?}",
            hex(w), scanned(crt::scan_i32(w)), scanned(crt::scan_d32(w)), scanned(crt::scan_u32(w)), scanned(crt::scan_x32(w)), bits(float),
            crt::plain_f32(w).map_or("none".into(), |(value, end)| format!("{}@{end}", value.to_bits())), float.map_or(0, crt::truncate_f32),
            fixed5::script_fixed5(w), failed(fixed5::authored_fixed5(w), |raw| raw.to_string()), fixed5::decimal_fixed5(w), fixed5::decimal_i32(w), fixed5::parse_fixed5_string(w),
            fixed5::int_operand(w, false), fixed5::int_operand(w, true),
            failed(Decimal::parse(w), |decimal| format!("{}/{}", decimal.raw, decimal.fractional_digits)),
            failed(SavedDate::parse(w).and_then(SavedDate::engine_hour), |hour| hour.to_string()),
            parser::variable_hash(w), parser::folded_hash(w), u8::from(parser::looked_up(w, false)), u8::from(parser::looked_up(w, true)),
            u8::from(parser::number_token(w, false)), u8::from(parser::number_token(w, true)), parser::read_bool(w),
            bare.value_keyword(), bare.keyword().map(|keyword| keyword.folded().len()), u8::from(quoted.keyword_is("yes")), Token::c_str(w).key().len(),
            sha(parser::read_string(w)).get(..8).unwrap(), parser::c_string(w).len(), String::from_utf8_lossy(w)).unwrap();
    }
    out
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}
fn tree(out: &mut Vec<u8>, items: &[Item]) {
    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for item in items {
        match &item.key { None => out.push(0), Some(key) => { out.push(1); put(out, key) } }
        out.extend_from_slice(&[u8::from(item.key_quoted), item.operator as u8, item.kind as u8]);
        match &item.value {
            Value::Scalar(bytes) => { out.push(0); put(out, bytes) }
            Value::Block(items) => { out.push(1); tree(out, items) }
            Value::Tagged { tag, items } => { out.push(2); put(out, tag); tree(out, items) }
        }
    }
}
fn told(result: std::io::Result<Vec<u8>>) -> String { failed(result, |bytes| format!("{} {}", bytes.len(), &sha(&bytes)[..16])) }
fn document(items: &[Item]) -> Vec<u8> { let mut out = Vec::new(); tree(&mut out, items); out }

fn readings(out: &mut String, name: &str, bytes: &[u8]) {
    let lined = parser::parse_unclosed_lines(bytes).map(|(read, lines, closed)| {
        let mut bytes = document(&read.items);
        for line in lines { for n in [line.open, line.first_token, line.close] { bytes.extend_from_slice(&n.to_le_bytes()); } }
        bytes.push(u8::from(closed));
        bytes
    });
    let unclosed = parser::parse_unclosed(bytes).map(|(read, closed)| { let mut bytes = document(&read.items); bytes.push(u8::from(closed)); bytes });
    let mut words = Vec::new();
    for word in parser::scalars(bytes) { put(&mut words, &word); }
    writeln!(out, "{name} | {} | {} | {} | {} | {} {}", told(parser::parse(bytes).map(|read| document(&read.items))), told(parser::parse_save(bytes).map(|read| document(&read.items))), told(unclosed), told(lined), words.len(), &sha(&words)[..16]).unwrap();
}
fn grammar(list: &str) -> String {
    let mut out = String::new();
    let mut r = Random(77);
    for path in lines(list) {
        let bytes = fs::read(&path).unwrap();
        readings(&mut out, &path, &bytes);
        if bytes.is_empty() { continue; }
        let cut = r.below(bytes.len());
        readings(&mut out, "cut", &bytes[..cut]);
        let (at, byte) = (r.below(bytes.len()), b"{}=<>\"#\\\0 \n"[r.below(11)]);
        let mut changed = bytes.clone();
        changed[at] = byte;
        readings(&mut out, "changed", &changed);
        let (from, length) = (r.below(bytes.len()), r.below(40));
        let mut short = bytes[..from].to_vec();
        short.extend_from_slice(&bytes[(from + length).min(bytes.len())..]);
        readings(&mut out, "short", &short);
    }
    for depth in [126, 127, 128, 129] { readings(&mut out, "deep", format!("{}{}", "a={".repeat(depth), "}".repeat(depth)).as_bytes()); }
    out
}

fn texture(result: Result<content_reader_image::dds::Texture, native::Failure>) -> String {
    match result {
        Err(failure) => one_line(&format!("!{failure:?}")),
        Ok(texture) => {
            let mut hash = Sha256::new();
            for face in &texture.mips { for level in face { hash.update(level.width.to_le_bytes()); hash.update(level.height.to_le_bytes()); hash.update(&*level.data); } }
            let base = match rgba::dds_base(texture.clone()) {
                Ok(image) => {
                    let small = if u64::from(image.width) * u64::from(image.height) <= 1 << 16 { sha(&resample::resample(&image, image.width / 2 + 1, image.height * 2 / 3 + 1).pixels)[..16].to_owned() } else { "-".into() };
                    format!("{} {small}", &sha(&image.pixels)[..16])
                }
                Err(error) => format!("!{}", one_line(&error.to_string())),
            };
            format!("{:?} {}x{} faces {} levels {} {} base {base}", texture.format, texture.width, texture.height, texture.faces, texture.mips.first().map_or(0, Vec::len), &hex(&hash.finalize())[..16])
        }
    }
}
fn views(out: &mut String, name: &str, bytes: &[u8]) {
    let plain = |image: std::io::Result<content_reader_image::Rgba8Image>| failed(image, |image| format!("{}x{} {}", image.width, image.height, &sha(&image.pixels)[..16]));
    let lower = name.to_ascii_lowercase();
    write!(out, "{name} | {}", texture(native::decode_texture_image(name.as_bytes(), bytes, native::Decode::default()))).unwrap();
    write!(out, " | {}", texture(native::decode_texture_image_within(name.as_bytes(), bytes, native::Decode { force_pow2_textures: true }, 1 << 20))).unwrap();
    if lower.ends_with(".tga") { write!(out, " | {}", plain(tga::decode(bytes))).unwrap(); }
    if lower.ends_with(".bmp") {
        write!(out, " | {}", failed(bmp::decode_indexed(bytes), |image| format!("{}x{} {} {}", image.width, image.height, &sha(&image.indices)[..16], &sha(image.palette.as_flattened())[..16]))).unwrap();
        write!(out, " | {}", failed(bmp::rgb_dimensions_prefix(&bytes[..bytes.len().min(200)], bytes.len() as u64), |size| format!("{size:?}"))).unwrap();
    }
    out.push('\n');
}
fn textures(list: &str) -> String {
    let mut out = String::new();
    for path in lines(list) { views(&mut out, &path, &fs::read(&path).unwrap()); }
    out
}
fn pictures(list: &str) -> String {
    let mut out = String::new();
    let mut r = Random(99);
    for path in lines(list) {
        let bytes = fs::read(&path).unwrap();
        if !path.ends_with(".dds") && !path.ends_with(".tga") { views(&mut out, &path, &bytes); }
        if bytes.len() < 8 || bytes.len() > 200_000 { continue; }
        views(&mut out, &path, &bytes[..r.below(bytes.len())]);
        for _ in 0..2 {
            let mut changed = bytes.clone();
            let at = r.below(bytes.len().min(700));
            changed[at] = r.next() as u8;
            views(&mut out, &path, &changed);
        }
    }
    out
}
fn sizes(list: &str) -> String {
    let odd: [u32; 7] = [0, 1, 3, 0xffff, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff];
    let (mut out, mut taken) = (String::new(), [0; 3]);
    for path in lines(list) {
        let Some(kind) = [".dds", ".tga", ".bmp"].iter().position(|ending| path.ends_with(ending)) else { continue };
        if taken[kind] == 30 { continue }
        let bytes = fs::read(&path).unwrap();
        if bytes.len() < 60 || bytes.len() > 200_000 { continue }
        taken[kind] += 1;
        for width in odd { for height in odd {
            let mut changed = bytes.clone();
            let mut put = |at: usize, word: u32, count: usize| changed[at..at + count].copy_from_slice(&word.to_le_bytes()[..count]);
            match kind {
                0 => { put(12, height, 4); put(16, width, 4); if width != height { put(28, width, 4); } }
                1 => { put(12, width, 2); put(14, height, 2); }
                _ => { put(18, width, 4); put(22, height, 4); }
            }
            views(&mut out, &path, &changed);
        } }
    }
    out
}
fn cursors(list: &str) -> String {
    let mut out = String::new();
    let mut r = Random(5);
    let one = |cursor: cursor::Cursor| format!("{}x{} {:?} {}", cursor.image.width, cursor.image.height, cursor.hotspot, &sha(&cursor.image.pixels)[..16]);
    for path in lines(list) {
        let bytes = fs::read(&path).unwrap();
        for turn in 0..20 {
            let mut bytes = bytes.clone();
            if turn > 0 { let at = r.below(bytes.len().min(260)); bytes[at] = r.next() as u8; }
            if turn > 14 { bytes.truncate(r.below(bytes.len())); }
            let still = failed(cursor::decode(&bytes), one);
            let moving = failed(cursor::decode_ani(&bytes), |found| format!("{:?} {}", found.steps, found.frames.into_iter().map(one).collect::<Vec<_>>().join(", ")));
            writeln!(out, "{path} {turn} | {still} | {moving}").unwrap();
        }
    }
    out
}

fn unsystem(text: &str) -> String {
    let mut text = text.replace("\\\\?\\", "");
    while let Some(end) = text.find("(os error ") {
        let from = text[..end].rfind(": ").map_or(0, |at| at + 2);
        let to = end + text[end..].find(')').unwrap() + 1;
        text.replace_range(from..to, "<system>");
    }
    one_line(&text)
}
fn refused<T>(result: std::io::Result<T>, show: impl FnOnce(T) -> String) -> String { match result { Ok(value) => show(value), Err(error) => format!("!{:?} {}", error.kind() == std::io::ErrorKind::NotFound, unsystem(&error.to_string())) } }
fn listed(paths: impl IntoIterator<Item = Vec<u8>>) -> String {
    let all: Vec<Vec<u8>> = paths.into_iter().collect();
    let text: Vec<u8> = all.iter().flat_map(|path| [path.as_slice(), b"\n"].concat()).collect();
    format!("{} {} {}", all.len(), &sha(&text)[..16], all.iter().take(60).map(|path| String::from_utf8_lossy(path).into_owned()).collect::<Vec<_>>().join(" "))
}
fn mounts(list: &str) -> String {
    let work = Path::new(list).parent().unwrap();
    let mut out = String::new();
    for line in lines(list) {
        let parts: Vec<&str> = line.split('\t').collect();
        let step: usize = parts[2].parse().unwrap();
        writeln!(out, "== {} {}", parts[0], parts[1]).unwrap();
        let options = layers::GatherOptions { game_dir: parts[0].into(), user_dir: parts[1].into(), cache_dir: work.join("cache"), dlc_order: None };
        let found = match layers::gather(&options) { Ok(found) => found, Err(error) => { writeln!(out, "refused {}", unsystem(&error.to_string())).unwrap(); continue } };
        writeln!(out, "vanilla {} {}", hex(&found.vanilla_hash), found.language).unwrap();
        for dlc in &found.dlc { writeln!(out, "dlc {} {} {:?}", dlc.id, hex(&dlc.hash), dlc.declared_checksum).unwrap(); }
        for one in &found.mods { writeln!(out, "mod {} {} | {} | {}", one.id, hex(&one.hash), one_line(&one.display_name), one_line(&one.declared_version)).unwrap(); }
        for note in &found.order_notes { writeln!(out, "note {} | {:?}", unsystem(&note.text), note.layers.as_ref().map(|roster| (&roster.dlc, &roster.mods))).unwrap(); }
        for mount in &found.expected_mounts { writeln!(out, "mount {}", unsystem(mount)).unwrap(); }
        for kind in &found.mount_layers { writeln!(out, "kind {}", match kind { None => "-".into(), Some(MountLayer::Dlc(id)) => format!("dlc {id}"), Some(MountLayer::Mod(id)) => format!("mod {id}") }).unwrap(); }
        for name in &found.mod_descriptors { writeln!(out, "descriptor {name}").unwrap(); }
        for (at, why) in &found.withheld { writeln!(out, "withheld {at} {}", unsystem(why)).unwrap(); }
        for (at, why) in &found.withheld_causes { writeln!(out, "cause {at} {}", unsystem(why)).unwrap(); }
        answers(&mut out, &found.layers, work, step);
    }
    out
}
fn answers(out: &mut String, stack: &layers::ResolvedLayers, work: &Path, step: usize) {
        writeln!(out, "effective | {}", refused(stack.effective_paths().map(|paths| paths.map(|(path, layer)| [path, format!(" {layer}").as_bytes()].concat()).collect::<Vec<_>>()), listed)).unwrap();
        let shown: Vec<Vec<u8>> = stack.art_paths().map(<[u8]>::to_vec).collect();
        writeln!(out, "art | {}", listed(shown.clone())).unwrap();
        for path in shown.iter().step_by(step) { writeln!(out, "file {} | {:?} | {}", String::from_utf8_lossy(path), stack.layer_index(path), refused(stack.read_path(path), |bytes| sha(&bytes)[..16].into())).unwrap(); }
        for request in lines(work.join("requests.list").to_str().unwrap()) {
            let path = request.as_bytes();
            let art = refused(stack.art_file_source(path), |source| match source { ArtFileSource::Missing => "missing".into(), ArtFileSource::Unmounted { layer, reason } => format!("unmounted {layer} {}", unsystem(&reason)), ArtFileSource::Mounted { layer, path } => format!("mounted {layer} {}", String::from_utf8_lossy(&path)) });
            let taken = refused(stack.read_art_file(path), |read| match read { ArtFileRead::Mounted { bytes, .. } => sha(&bytes)[..16].into(), _ => "-".into() });
            writeln!(out, "ask {request:?} | {} | {} | {} | {:?} | {} | {art} | {taken}", refused(stack.read_path(path), |bytes| sha(&bytes)[..16].into()), refused(stack.read_uncovered_path(path), |bytes| sha(&bytes)[..16].into()),
                refused(stack.has_file(&request), |has| has.to_string()), stack.layer_index(path), refused(stack.locate_uncovered_path(path), |layer| format!("{layer:?}"))).unwrap();
        }
        let owned = |paths: Vec<layers::content::ScriptPath>| paths.iter().map(|path| path.as_bytes().to_vec()).collect::<Vec<_>>();
        for (folder, endings) in [("gfx", &[".gfx", ".asset"][..]), ("interface", &[".gfx", ".gui"]), ("Interface", &[".GUI"]), ("common", &[".txt"]), ("common/ideas", &[".txt"]), ("events", &[".txt"]), ("history/states", &[".txt"]), ("sound", &[".asset"]), ("music", &[".asset", ".txt"]), ("map", &[".map", ".txt"]), ("none", &[".x"]), ("gfx", &["gfx"]), ("a/../b", &[".x"])] {
            writeln!(out, "descriptors {folder} {endings:?} | {}", refused(stack.descriptor_paths(folder, endings).map(owned), listed)).unwrap();
            writeln!(out, "directory {folder} | {}", refused(stack.directory_files(folder, endings[0]).map(owned), listed)).unwrap();
        }
        for folder in ["common/ideas/", "common/", "events/", "history/states/", "interface/", "gfx/flags/", "Common/Ideas/"] {
            writeln!(out, "listed {folder} | {}", refused(stack.listed_layer_paths(folder.as_bytes()).map(|paths| paths.into_iter().collect::<Vec<_>>()), listed)).unwrap();
            writeln!(out, "suffix {folder} | {}", refused(stack.listed_layer_paths_with_suffix(folder.as_bytes(), b".TXT").map(|paths| paths.into_iter().collect::<Vec<_>>()), listed)).unwrap();
            writeln!(out, "scripts {folder} | {}", refused(script_files::paths(stack, folder, Some(".txt")).map(owned), listed)).unwrap();
            writeln!(out, "database {folder} | {}", refused(script_files::database_paths(stack, folder).map(owned), listed)).unwrap();
            writeln!(out, "order {folder} | {}", listed(script_files::load_order_paths(folder.as_bytes(), b".txt", shown.iter().map(Vec::as_slice)))).unwrap();
        }
        for name in ["gfx/flags/GER.tga", "gfx/flags/GER.dds", "gfx\\flags\\GER.png", "gfx//flags//none.dds", "gfx/flags/GER", "", "map/terrain/colormap.tga", "gfx/interface/three.x"] {
            let located = refused(textures::locate_texture(name.as_bytes(), &|path| stack.locate_uncovered_path(path)), |found| match found { Ok((path, layer)) => format!("{path} {layer}"), Err(why) => one_line(&why.to_string()) });
            writeln!(out, "texture {name:?} | {located}").unwrap();
        }
        let mut lines = Vec::new();
        layers::content::diagnostics::observe(|| stack.read_uncovered("launcher.txt").ok()).1.append_to(&mut lines);
        writeln!(out, "told | {lines:?}").unwrap();
        let some: Vec<Vec<u8>> = shown.iter().step_by(step).cloned().collect();
        let requests: Vec<String> = crate::lines(work.join("requests.list").to_str().unwrap());
        more::also(out, stack, &requests, &some);
}
fn recorded(list: &str) -> String {
    use content_reader_layers::content::facts::Pack;
    use replay_identity::{Dlc, Identity, Loaded, Mod, Roster, Verification};
    let work = Path::new(list).parent().unwrap();
    let mut out = String::new();
    for line in lines(list) {
        let parts: Vec<&str> = line.split('\t').collect();
        writeln!(out, "== {line}").unwrap();
        let bytes = fs::read(parts[0]).unwrap();
        let length = bytes.len() as u64;
        let Ok(pack) = Pack::open(std::sync::Arc::new(bytes), 0, length) else { writeln!(out, "no pack").unwrap(); continue };
        let of = |role| pack.layers.iter().filter(move |layer| layer.role == role);
        let mut identity = Identity {
            game_version: "1".into(), exe_hash: pack.exe_hash, exe_size: 1, vanilla_hash: pack.vanilla_hash,
            dlc: of(layers::LayerRole::Dlc).map(|layer| Dlc { id: layer.id.clone(), hash: layer.hash, declared_checksum: None }).collect(),
            mods: of(layers::LayerRole::Mod).map(|layer| Mod { id: layer.id.clone(), display_name: format!("Mod {}", layer.id), declared_version: String::new(), hash: layer.hash }).collect(),
            coverage_policy: 1, language: pack.language.clone(), recorder_version: "1".into(), collector_hash: [1; 32], verification: Verification::Unchecked,
        };
        let ids = Roster { dlc: identity.dlc.iter().map(|dlc| dlc.id.clone()).collect(), mods: identity.mods.iter().map(|one| one.id.clone()).collect() };
        let nth = |step: usize, from: usize| Roster { dlc: ids.dlc.iter().skip(from).step_by(step).cloned().collect(), mods: ids.mods.iter().skip(from).step_by(step).cloned().collect() };
        let mut facts = Ok(std::sync::Arc::new(pack));
        let mut loaded = Loaded::default();
        match parts[3] {
            "exact" => {}
            "build" => identity.exe_hash = [9; 32],
            "none" => facts = Err("this recording has no game facts".to_owned()),
            "dlc" => identity.dlc.reverse(),
            "mods" => { identity.mods.pop(); }
            "absent" => loaded.absent = nth(2, 0),
            "unproven" => { loaded.unproven = nth(2, 0); loaded.shadowed = nth(4, 0); }
            "order" => { loaded.order = ids.clone(); loaded.order.dlc.reverse(); loaded.order.mods.reverse(); }
            "short" => { loaded.absent = nth(2, 0); loaded.order = nth(2, 1); loaded.order.dlc.reverse(); loaded.order.mods.reverse(); }
            other => panic!("no variant called {other}"),
        }
        if loaded != Loaded::default() { identity.verification = Verification::Partial { reason: "seen".into(), launcher: Roster::default(), memory: Roster::default(), loaded }; }
        let options = layers::ResolveOptions { game_dir: parts[1].into(), user_dir: parts[2].into(), cache_dir: work.join("cache") };
        let found = match layers::playback(&identity, facts, &options) { Ok(found) => found, Err(error) => { writeln!(out, "refused {}", unsystem(&error.to_string())).unwrap(); continue } };
        let without_tables = std::env::var_os("C1_WITHOUT_TABLES").is_some();
        for note in found.notes.iter().filter(|note| !without_tables || !note.contains("tables cannot be read") && !note.contains("another executable's")) { writeln!(out, "line {}", unsystem(note)).unwrap(); }
        for one in &found.changed { writeln!(out, "changed {one} {} {}", hex(&one.recorded), hex(&one.installed)).unwrap(); }
        writeln!(out, "as recorded {}", match found.as_recorded() { Ok(()) => "yes".into(), Err(why) => unsystem(&why) }).unwrap();
        for (at, layer) in found.layers.layers.iter().enumerate() {
            writeln!(out, "layer {at} {:?} {} | {} | {} | {}", layer.role, layer.id, one_line(layer.display_name().unwrap_or("-")), unsystem(layer.art_unmounted().unwrap_or("-")), unsystem(found.layers.unproven_layer(at).unwrap_or("-"))).unwrap();
        }
        writeln!(out, "dlc names {}", refused(found.layers.dlc_names(), |names| format!("{names:?}"))).unwrap();
        writeln!(out, "language {:?} carried {}", found.layers.recorded_language(), found.layers.all_carried()).unwrap();
        writeln!(out, "unproven {}", listed(found.layers.unproven_paths().into_iter().map(|(path, layer)| [path.as_slice(), format!(" {layer}").as_bytes()].concat()))).unwrap();
        let reach = found.layers.unproven_reach();
        for folders in [&["common"][..], &["common/ideas"], &["common/ideas/*"], &["events/", "interface"], &["localisation"], &["common/defines"], &["gfx"], &["history/states"]] {
            let catalogue = reach.catalogue(folders);
            let told = |result: Result<(), String>| result.err().unwrap_or_else(|| "-".into());
            writeln!(out, "reach {folders:?} {} | {} | {} | {} | {}", catalogue.is_clear(), told(catalogue.whole()), told(catalogue.miss()), told(catalogue.key("Ideas")),
                { let keys: Vec<Vec<u8>> = catalogue.keys().map(|(key, why)| format!("{key}={why}").into_bytes()).collect(); listed(keys) }).unwrap();
        }
        writeln!(out, "copies {}", listed(reach.text_copies().iter().map(|(a, b, path)| [format!("{a} {b} ").as_bytes(), path].concat()))).unwrap();
        for miss in reach.text_misses() { match miss { layers::content::reach::TextMiss::File { path, layer, why } => writeln!(out, "miss {layer} {} {why}", String::from_utf8_lossy(path)), layers::content::reach::TextMiss::Folder { why } => writeln!(out, "miss {why}") }.unwrap(); }
        writeln!(out, "answered {}", listed(lines(work.join("requests.list").to_str().unwrap()).iter().filter_map(|request| reach.answer(&layers::content::sanitize(request.as_bytes())?).map(|(layer, why)| format!("{request} {layer} {why}").into_bytes())))).unwrap();
        answers(&mut out, &found.layers, work, parts[4].parse().unwrap());
        let _ = found.layers.report_uncovered_reads();
        for path in ["hoi4.exe", "gfx/units/tank.dds", "music/m.asset"] { writeln!(out, "reported {path} {}", refused(found.layers.read(path), |bytes| sha(&bytes)[..16].into())).unwrap(); }
    }
    out
}

fn cut_packs(recordings: &[String], out: &Path) {
    let mut r = Random(31);
    let mut list = String::new();
    let mut put = |name: String, bytes: &[u8]| { fs::write(out.join(&name), bytes).unwrap(); list.push_str(&format!("{}\n", out.join(&name).display())); };
    for (at, path) in recordings.iter().enumerate() {
        let file = recording_format::file::RecordingFile::open(std::sync::Arc::new(fs::File::open(path).unwrap())).unwrap();
        let Some((_, bytes)) = file.fact("session facts").unwrap() else { println!("{path}: no pack"); continue };
        put(format!("pack-{at}.bin"), &bytes);
        for turn in 0..12 {
            let mut bytes = bytes.clone();
            let place = if turn < 6 { r.below(40) } else { r.below(bytes.len()) };
            bytes[place] ^= 1 << r.below(8);
            if turn == 11 { bytes.truncate(place); }
            put(format!("pack-{at}-{turn}.bin"), &bytes);
        }
    }
    for turn in 0..60 { let bytes = made_pack(&mut r, turn); put(format!("pack-made-{turn}.bin"), &bytes); }
    fs::write(out.join("packs.list"), list).unwrap();
}
const MADE: [&[u8]; 10] = [b"common/defines/x.lua", b"localisation/english/t.yml", b"common/a.txt", b"common/A.txt", b"common/a.txt", b"events/B.txt", b"Events/b.txt", b"common/\xe4.txt", b"interface/c.gui", b"common/a.txt"];
fn made_pack(r: &mut Random, turn: usize) -> Vec<u8> {
    fn framed(out: &mut Vec<u8>, bytes: &[u8]) { put(out, bytes) }
    let files: Vec<Vec<u8>> = (0..9).map(|at| match at % 3 {
        0 => format!("Ideas = {{ country = {{ Idea_{at}_{turn} = {{ name = \"Named_{at}\" ID = {at} token = tok{at} alias = {{ One{at} two x = y }} deep = {{ deeper = {{ deepest = 1 }} }} }} }} }}\nNDefines.X{at} = 5\nif a == b then c{at} = 1").into_bytes(),
        1 => format!("Top{at} = {{ alias = \"line\nbreak\" name = {{ a = b C{at} }} }} # comment = 1\nlocal Word_{at} = {{ Inner = 1 }}").into_bytes(),
        _ => (0..r.below(700)).map(|byte| (byte * (at + 3)) as u8).collect(),
    }).collect();
    let all: Vec<u8> = files.concat();
    let mut manifest = Vec::new();
    manifest.extend_from_slice(&(if turn == 50 { 3_u32 } else { 1 + (turn % 5 == 4) as u32 }).to_le_bytes());
    manifest.extend_from_slice(&[7; 32]);
    manifest.extend_from_slice(&[8; 32]);
    framed(&mut manifest, if turn == 51 { b"\xff" } else { b"l_german" });
    let names = MADE;
    let layers = 1 + r.below(5);
    manifest.extend_from_slice(&(layers as u32).to_le_bytes());
    for at in 0..layers {
        manifest.push(if at == 0 { 0 } else if turn == 52 { 2 } else { [1, 3, 4, 5][r.below(4)] });
        framed(&mut manifest, if at == 0 { "vanilla".into() } else { format!("layer{at}") }.as_bytes());
        manifest.push(r.below(2) as u8);
        manifest.extend_from_slice(&[at as u8; 32]);
        let replaced = if at == 0 { 0 } else { r.below(3) };
        manifest.extend_from_slice(&(replaced as u32).to_le_bytes());
        for _ in 0..replaced { framed(&mut manifest, [b"common".as_slice(), b"events", b"Common"][r.below(3)]); }
        let named = r.below(2);
        manifest.push(named as u8);
        if named == 1 { framed(&mut manifest, "Näme".as_bytes()); }
        if r.below(6) == 0 { manifest.push(1); framed(&mut manifest, b"nobody proved it"); continue }
        manifest.push(0);
        let count = if turn % 5 == 4 { 0 } else { r.below(12) };
        manifest.extend_from_slice(&(count as u32).to_le_bytes());
        for _ in 0..count { framed(&mut manifest, names[r.below(names.len())]); manifest.extend_from_slice(&(r.below(if turn == 53 { 30 } else { 9 }) as u32).to_le_bytes()); }
    }
    manifest.extend_from_slice(&9_u32.to_le_bytes());
    let mut start = 0_u64;
    for file in &files {
        manifest.extend_from_slice(&Sha256::digest(file));
        manifest.extend_from_slice(&start.to_le_bytes());
        manifest.extend_from_slice(&(file.len() as u64 + u64::from(turn == 54) * 9000).to_le_bytes());
        start += file.len() as u64;
    }
    let pack = |bytes: &[u8]| zstd::bulk::compress(bytes, 3).unwrap();
    let chunks: Vec<&[u8]> = all.chunks(1 + r.below(900)).collect();
    let packed: Vec<Vec<u8>> = chunks.iter().map(|chunk| pack(chunk)).collect();
    manifest.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    for (chunk, packed) in chunks.iter().zip(&packed) { manifest.extend_from_slice(&(packed.len() as u32).to_le_bytes()); manifest.extend_from_slice(&(chunk.len() as u32 + u32::from(turn == 55)).to_le_bytes()); }
    if turn % 2 == 0 { manifest.push(0); framed(&mut manifest, b"tables"); } else { manifest.push(1); framed(&mut manifest, b"no tables"); }
    match turn % 3 { 0 => { manifest.push(0); manifest.extend_from_slice(&1_u32.to_le_bytes()); manifest.extend_from_slice(&(r.below(if turn == 57 { 90 } else { 9 }) as u32).to_le_bytes()); } 1 => { manifest.push(0); manifest.extend_from_slice(&2_u32.to_le_bytes()); manifest.extend_from_slice(&1_u32.to_le_bytes()); } _ => { manifest.push(1); framed(&mut manifest, b"no equipment"); } }
    if turn == 56 { manifest.push(0); }
    let list = pack(&manifest);
    let mut out = b"H4FP\x01\0".to_vec();
    out.extend_from_slice(&(list.len() as u32).to_le_bytes());
    out.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
    out.extend_from_slice(&list);
    for chunk in packed { out.extend_from_slice(&chunk); }
    out
}
fn packs(list: &str) -> String {
    use content_reader_layers::content::facts::{LayerFacts, Pack};
    let mut out = String::new();
    for path in lines(list) {
        let bytes = fs::read(&path).unwrap();
        let length = bytes.len() as u64;
        writeln!(out, "== {path}").unwrap();
        let pack = match Pack::open(std::sync::Arc::new(bytes), 0, length) { Ok(pack) => std::sync::Arc::new(pack), Err(error) => { writeln!(out, "refused {}", error).unwrap(); continue } };
        writeln!(out, "pack {} {} {} {} {:?}", pack.language, hex(&pack.exe_hash), hex(&pack.vanilla_hash), pack.is_install_backed(), pack.stats().0).unwrap();
        writeln!(out, "equipment {}", match pack.equipment_section() { Ok(bytes) => sha(&bytes), Err(why) => format!("!{why}") }).unwrap();
        for layer in &pack.layers {
            writeln!(out, "layer {:?} {} {} {} {:?} {:?} {}", layer.role, layer.id, layer.archive, hex(&layer.hash), layer.replace_paths.iter().map(|path| String::from_utf8_lossy(path).into_owned()).collect::<Vec<_>>(), layer.dlc_name,
                match &layer.facts { LayerFacts::Carried(files) => files.len().to_string(), LayerFacts::Withheld(why) => format!("!{why}") }).unwrap();
        }
        let of = |role| pack.layers.iter().filter(move |layer| layer.role == role);
        let identity = replay_identity::Identity {
            game_version: "1".into(), exe_hash: pack.exe_hash, exe_size: 1, vanilla_hash: pack.vanilla_hash,
            dlc: of(layers::LayerRole::Dlc).map(|layer| replay_identity::Dlc { id: layer.id.clone(), hash: layer.hash, declared_checksum: None }).collect(),
            mods: of(layers::LayerRole::Mod).map(|layer| replay_identity::Mod { id: layer.id.clone(), display_name: layer.id.clone(), declared_version: String::new(), hash: layer.hash }).collect(),
            coverage_policy: 1, language: pack.language.clone(), recorder_version: "1".into(), collector_hash: [1; 32], verification: replay_identity::Verification::Unchecked,
        };
        let backed = pack.is_install_backed();
        let options = layers::ResolveOptions { game_dir: PathBuf::new(), user_dir: PathBuf::new(), cache_dir: PathBuf::new() };
        let stack = match layers::playback(&identity, Ok(pack), &options) { Ok(found) => found.layers, Err(_) => continue };
        let mut asked = String::new();
        let mut found: Vec<(Vec<u8>, usize)> = stack.effective_paths().map(|paths| paths.map(|(path, layer)| (path.to_vec(), layer)).collect()).unwrap_or_default();
        if !backed { for layer in 0..stack.layers.len() { for name in MADE { found.push((name.to_vec(), layer)); } } }
        for (at, (path, layer)) in found.iter().enumerate() {
            let mut path = path.clone();
            if at % 3 == 1 { path.make_ascii_uppercase(); }
            if at % 50 == 7 { path.push(b'x'); }
            asked.push_str(&format!("{layer}\t{}\n", hex(&path)));
            writeln!(out, "file {layer} {} | {}", String::from_utf8_lossy(&path), match stack.read_copy(*layer, &path) { Ok(bytes) => sha(&bytes)[..16].to_owned(), Err(error) if error.kind() == std::io::ErrorKind::NotFound => "none".into(), Err(error) => format!("!{error}") }).unwrap();
        }
        fs::write(format!("{path}.asked"), asked).unwrap();
    }
    out
}

fn defines(list: &str) -> String {
    let mut out = String::new();
    let mut held: Vec<Defines> = Vec::new();
    let asked: Vec<(String, String)> = lines(&format!("{list}.names")).iter().map(|line| line.split_once('\t').map(|(a, b)| (a.to_owned(), b.to_owned())).unwrap()).collect();
    let show = |out: &mut String, defines: &Defines| {
        let floats = |values: Vec<f64>| values.iter().map(|value| value.to_bits().to_string()).collect::<Vec<_>>().join(",");
        for (section, name) in &asked {
            writeln!(out, "{section}.{name} | {} | {} | {} | {} | {} | {} | {} | {} | {}", failed(defines.number(section, name), |value| value.to_bits().to_string()), failed(defines.int32(section, name), |value| value.to_string()), failed(defines.boolean(section, name), |value| value.to_string()), failed(defines.text(section, name), |value| format!("{value:?}")),
                failed(defines.numbers(section, name), floats), failed(defines.number_lists(section, name), |lists| lists.into_iter().map(floats).collect::<Vec<_>>().join(";")), failed(defines.strings(section, name), |texts| format!("{texts:?}")), failed(defines.fixed5(section, name), |value| value.to_string()), failed(defines.fixed5_array(section, name), |values| format!("{values:?}"))).unwrap();
        }
    };
    for line in lines(list) {
        writeln!(out, "== {line}").unwrap();
        let defines = Defines::new().unwrap();
        let read = line.split('\t').try_for_each(|path| defines.load(path, &fs::read(path).unwrap()));
        if let Err(error) = read { writeln!(out, "refused {}", one_line(&error.to_string())).unwrap(); continue }
        show(&mut out, &defines);
        held.push(defines);
    }
    for a in 0..held.len() { for b in 0..held.len() {
        writeln!(out, "== {a} with the graphics of {b}").unwrap();
        match held[a].with_graphics_of(&held[b]) { Ok((made, kept)) => { writeln!(out, "kept {kept:?}").unwrap(); show(&mut out, &made); } Err(error) => writeln!(out, "refused {}", one_line(&error.to_string())).unwrap() }
    } }
    let mut r = Random(3);
    for turn in 0..20_000 { let value = if turn % 2 == 0 { f64::from_bits(r.next()) } else { (r.next() as i64 >> r.below(60)) as f64 / 100_000.0 }; writeln!(out, "fixed {} {}", value.to_bits(), content_reader_define_values::fixed5(value).map_or("none".into(), |value| value.to_string())).unwrap(); }
    out
}

fn visual(list: &str) -> String {
    use content_reader_layers::content::visual::{self, Choice, RecordedMod};
    let work = Path::new(list).parent().unwrap();
    let mut out = String::new();
    let go = std::sync::atomic::AtomicBool::new(false);
    for line in lines(list) {
        let parts: Vec<&str> = line.split('\t').collect();
        writeln!(out, "== {line}").unwrap();
        let mut stack = layers::gather(&layers::GatherOptions { game_dir: parts[0].into(), user_dir: parts[1].into(), cache_dir: work.join("cache"), dlc_order: None }).unwrap().layers;
        let options = layers::ResolveOptions { game_dir: parts[0].into(), user_dir: parts[2].into(), cache_dir: work.join("cache") };
        let installed = visual::installed(&options, &go).unwrap();
        for one in &installed { writeln!(out, "installed {} | {} | {} | {} | {}", one.id, one_line(&one.name), one.recorded_id, unsystem(&one.source), unsystem(one.problem.as_deref().unwrap_or("-"))).unwrap(); }
        let recorded: Vec<RecordedMod> = parts[4].split(',').filter(|text| !text.is_empty()).map(|text| { let (id, name) = text.split_once('=').unwrap(); RecordedMod { id: id.into(), name: name.into() } }).collect();
        for pick in parts[3].split(';') {
            let selected: Vec<Choice> = pick.split(',').filter(|id| !id.is_empty()).map(|id| Choice { id: id.into(), name: format!("name of {id}") }).collect();
            writeln!(out, "pick {pick}").unwrap();
            let show = |out: &mut String, plan: &visual::Plan| { writeln!(out, "order {:?}", plan.order.iter().map(|choice| (&choice.id, &choice.name)).collect::<Vec<_>>()).unwrap(); for warning in &plan.warnings { writeln!(out, "warning {} | {}", unsystem(warning), unsystem(visual::not_shown_reason(warning, "mod/nowhere.mod").unwrap_or("-"))).unwrap(); } };
            show(&mut out, &visual::plan(&options, &selected, &recorded, &go).unwrap());
            show(&mut out, &visual::apply(&mut stack, &options, &selected, &recorded, &go).unwrap());
            writeln!(out, "shows {} {} {:?}", stack.shows_visual_mods(), stack.presentation().shows_visual_mods(), stack.presentation().visual_mod_names()).unwrap();
            answers(&mut out, stack.presentation(), work, 1);
            if let Some(defines) = stack.presentation_defines() { answers(&mut out, defines, work, 1); }
            let below = stack.presentation().without_overlays();
            writeln!(out, "below {}", below.is_some()).unwrap();
            for name in ["interface/main.gui", "gfx/flags/GER.tga"] { writeln!(out, "artwork {name} {} {}", refused(stack.artwork(name, |layers| layers.read(name)), |bytes| sha(&bytes)[..16].into()), stack.presentation().supplied_by_visual_mod(name)).unwrap(); }
            let failing = stack.artwork("a picture", |layers| if layers.shows_visual_mods() { Err(std::io::Error::other("broken in the mod")) } else { layers.read("interface/main.gui") });
            writeln!(out, "failing {}", refused(failing, |bytes| sha(&bytes)[..16].into())).unwrap();
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let text = match args[0].as_str() {
        "inputs" => return inputs(&args[2..], Path::new(&args[1])),
        "numbers" => numbers(&args[1]),
        "grammar" => grammar(&args[1]),
        "textures" => textures(&args[1]),
        "pictures" => pictures(&args[1]),
        "sizes" => sizes(&args[1]),
        "cursors" => cursors(&args[1]),
        "cut-packs" => return cut_packs(&args[2..], Path::new(&args[1])),
        "mounts" => mounts(&args[1]),
        "packs" => packs(&args[1]),
        "recorded" => recorded(&args[1]),
        "defines" => defines(&args[1]),
        "visual" => visual(&args[1]),
        "extra" => more::extra(&args[1]),
        "changes" => more::changes(&args[1]),
        "helpers" => more::helpers(&args[1]),
        "carry" => return more::carry(&args[1], &args[2], &args[3], &args[4]),
        other => panic!("no comparison called {other}"),
    };
    fs::write(&args[2], text).unwrap();
}
