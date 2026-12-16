use skrifa::instance::{Location, Size};
use skrifa::{FontRef, MetadataProvider, Tag};
use scene_style::TypeFamily;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

pub type FontData = Arc<dyn AsRef<[u8]> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontRole {
    Primary,
    Fallback,
}

#[derive(Clone, Copy, Debug)]
pub struct BundledFont {
    pub name: &'static str,
    pub role: FontRole,
    pub bytes: &'static [u8],
}

const fn inter(name: &'static str, role: FontRole, bytes: &'static [u8]) -> BundledFont {
    BundledFont { name, role, bytes }
}

static BUNDLED: [BundledFont; 8] = [
    inter("Inter latin", FontRole::Primary, include_bytes!("../fonts/Inter-latin.ttf")),
    inter("Inter latin-ext", FontRole::Fallback, include_bytes!("../fonts/Inter-latin-ext.ttf")),
    inter("Inter cyrillic", FontRole::Fallback, include_bytes!("../fonts/Inter-cyrillic.ttf")),
    inter("Inter cyrillic-ext", FontRole::Fallback, include_bytes!("../fonts/Inter-cyrillic-ext.ttf")),
    inter("Inter greek", FontRole::Fallback, include_bytes!("../fonts/Inter-greek.ttf")),
    inter("Inter greek-ext", FontRole::Fallback, include_bytes!("../fonts/Inter-greek-ext.ttf")),
    inter("Inter vietnamese", FontRole::Fallback, include_bytes!("../fonts/Inter-vietnamese.ttf")),
    inter("Inter symbols", FontRole::Fallback, include_bytes!("../fonts/Inter-symbols.ttf")),
];

pub fn bundled_fonts() -> &'static [BundledFont] {
    &BUNDLED
}

#[derive(Clone, Copy, Debug)]
pub struct ThemeFace {
    pub family: &'static str,
    pub bytes: &'static [u8],
}

const fn face(family: &'static str, bytes: &'static [u8]) -> ThemeFace {
    ThemeFace { family, bytes }
}

static THEME_FACES: [ThemeFace; 10] = [
    face("Fraunces", include_bytes!("../fonts/theme/Fraunces.ttf")),
    face("Source Serif 4", include_bytes!("../fonts/theme/SourceSerif4.ttf")),
    face("IBM Plex Mono", include_bytes!("../fonts/theme/IBMPlexMono-Regular.ttf")),
    face("IBM Plex Mono", include_bytes!("../fonts/theme/IBMPlexMono-SemiBold.ttf")),
    face("IBM Plex Sans Condensed", include_bytes!("../fonts/theme/IBMPlexSansCondensed-Regular.ttf")),
    face("IBM Plex Sans Condensed", include_bytes!("../fonts/theme/IBMPlexSansCondensed-SemiBold.ttf")),
    face("Space Grotesk", include_bytes!("../fonts/theme/SpaceGrotesk.ttf")),
    face("Space Mono", include_bytes!("../fonts/theme/SpaceMono-Regular.ttf")),
    face("Space Mono", include_bytes!("../fonts/theme/SpaceMono-Bold.ttf")),
    face("Manrope", include_bytes!("../fonts/theme/Manrope.ttf")),
];

pub fn theme_faces() -> &'static [ThemeFace] {
    &THEME_FACES
}

fn with_theme_faces(db: &mut fontdb::Database) {
    for face in &THEME_FACES {
        let data: FontData = Arc::new(face.bytes);
        db.load_font_source(fontdb::Source::Binary(data));
    }
}

fn sfnt_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let mut chunks = data.chunks_exact(4);
    for chunk in &mut chunks {
        sum = sum.wrapping_add(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let mut tail = [0u8; 4];
        tail[..rem.len()].copy_from_slice(rem);
        sum = sum.wrapping_add(u32::from_be_bytes(tail));
    }
    sum
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let s = bytes.get(at..at + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let s = bytes.get(at..at + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn tabular_primary_font() -> Option<Vec<u8>> {
    static TABULAR: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    TABULAR.get_or_init(build_tabular_primary_font).clone()
}

fn build_tabular_primary_font() -> Option<Vec<u8>> {
    let bytes = BUNDLED[0].bytes;
    let font = harfrust::FontRef::new(bytes).ok()?;
    let shaper_data = harfrust::ShaperData::new(&font);
    let shaper = shaper_data.shaper(&font).build();
    let mut buffer = harfrust::UnicodeBuffer::new();
    buffer.push_str("0123456789");
    buffer.guess_segment_properties();
    let features = [harfrust::Feature::new(Tag::new(b"tnum"), 1, ..)];
    let shaped = shaper.shape(buffer, harfrust::ShapeOptions::new().features(&features));
    let infos = shaped.glyph_infos();
    if infos.len() != 10 {
        return None;
    }
    let base = infos[0].glyph_id;
    if base + 9 > u32::from(u16::MAX) {
        return None;
    }
    for (i, info) in infos.iter().enumerate() {
        if info.glyph_id != base + i as u32 {
            return None;
        }
    }
    let mut out = bytes.to_vec();
    let num_tables = usize::from(be_u16(&out, 4)?);
    let mut cmap_rec = None;
    let mut head_rec = None;
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        let tag = out.get(rec..rec + 4)?;
        let off = be_u32(&out, rec + 8)? as usize;
        let len = be_u32(&out, rec + 12)? as usize;
        if off.checked_add(len)? > out.len() {
            return None;
        }
        if tag == b"cmap" {
            cmap_rec = Some((rec, off, len));
        } else if tag == b"head" {
            head_rec = Some((rec, off, len));
        }
    }
    let (cmap_rec, cmap_off, cmap_len) = cmap_rec?;
    let (head_rec, head_off, head_len) = head_rec?;
    if head_len < 12 {
        return None;
    }
    let subtables = usize::from(be_u16(&out, cmap_off + 2)?);
    let mut seen = Vec::new();
    let mut patched = false;
    for i in 0..subtables {
        let sub_off = cmap_off.checked_add(be_u32(&out, cmap_off + 4 + i * 8 + 4)? as usize)?;
        if seen.contains(&sub_off) {
            continue;
        }
        seen.push(sub_off);
        if be_u16(&out, sub_off)? != 4 {
            continue;
        }
        let seg_count = usize::from(be_u16(&out, sub_off + 6)?) / 2;
        let ends = sub_off + 14;
        let starts = ends + seg_count * 2 + 2;
        let deltas = starts + seg_count * 2;
        let ranges = deltas + seg_count * 2;
        for s in 0..seg_count {
            let start = be_u16(&out, starts + s * 2)?;
            let end = be_u16(&out, ends + s * 2)?;
            let range = be_u16(&out, ranges + s * 2)?;
            if start == 0x0030 && end == 0x0039 && range == 0 {
                let new_delta = (base as u16).wrapping_sub(0x0030);
                out[deltas + s * 2..deltas + s * 2 + 2].copy_from_slice(&new_delta.to_be_bytes());
                patched = true;
                break;
            }
        }
    }
    if !patched {
        return None;
    }
    let cmap_sum = sfnt_checksum(&out[cmap_off..cmap_off + cmap_len]);
    out[cmap_rec + 4..cmap_rec + 8].copy_from_slice(&cmap_sum.to_be_bytes());
    out[head_off + 8..head_off + 12].copy_from_slice(&0u32.to_be_bytes());
    let head_sum = sfnt_checksum(&out[head_off..head_off + head_len]);
    out[head_rec + 4..head_rec + 8].copy_from_slice(&head_sum.to_be_bytes());
    let total = sfnt_checksum(&out);
    let adjust = 0xB1B0_AFBAu32.wrapping_sub(total);
    out[head_off + 8..head_off + 12].copy_from_slice(&adjust.to_be_bytes());
    let verified = FontRef::new(&out).ok()?;
    let map = verified.charmap();
    for (i, ch) in ('0'..='9').enumerate() {
        if map.map(ch)? != skrifa::GlyphId::new(base + i as u32) {
            return None;
        }
    }
    Some(out)
}

const PREFERRED_FALLBACKS: &[&str] = &[
    "Segoe UI",
    "Noto Sans",
    "Nirmala UI",
    "Microsoft YaHei UI",
    "Microsoft YaHei",
    "Yu Gothic UI",
    "Malgun Gothic",
    "Leelawadee UI",
    "Microsoft JhengHei UI",
    "Ebrima",
    "Gadugi",
    "Segoe UI Historic",
    "Segoe UI Symbol",
    "Noto Sans CJK SC",
    "Noto Sans CJK JP",
    "Noto Sans Arabic",
    "Noto Sans Hebrew",
    "Noto Sans Devanagari",
    "Noto Sans Thai",
    "DejaVu Sans",
    "Arial Unicode MS",
    "Arial",
];

pub(crate) struct Face {
    pub data: FontData,
    pub index: u32,
    pub shaper: harfrust::ShaperData,
    pub upem: f32,
    pub ascent: f32,
    pub descent: f32,
    pub has_weight_axis: bool,
    pub covers_ascii: bool,
    pub covers_ellipsis: bool,
    pub name: String,
}

impl Face {
    fn load(data: FontData, index: u32, name: String) -> Option<Face> {
        let font = FontRef::from_index((*data).as_ref(), index).ok()?;
        let m = font.metrics(Size::unscaled(), &Location::default());
        let shaping_font = harfrust::FontRef::from_index((*data).as_ref(), index).ok()?;
        let shaper = harfrust::ShaperData::new(&shaping_font);
        let has_weight_axis = font.axes().iter().any(|a| a.tag() == Tag::new(b"wght"));
        let charmap = font.charmap();
        let covers_ascii = (0x20u8..0x7fu8).all(|b| charmap.map(b as char).is_some_and(|g| g.to_u32() != 0));
        let covers_ellipsis = charmap.map('\u{2026}').is_some_and(|g| g.to_u32() != 0);
        Some(Face {
            upem: f32::from(m.units_per_em),
            ascent: m.ascent,
            descent: -m.descent,
            shaper,
            has_weight_axis,
            covers_ascii,
            covers_ellipsis,
            name,
            data,
            index,
        })
    }

    pub fn shaping_font(&self) -> harfrust::FontRef<'_> {
        harfrust::FontRef::from_index((*self.data).as_ref(), self.index).expect("shaping face parsed at load")
    }

    pub fn font(&self) -> FontRef<'_> {
        FontRef::from_index((*self.data).as_ref(), self.index).expect("face parsed at load")
    }

    pub fn location(&self, weight: f32) -> Location {
        if self.has_weight_axis { self.font().axes().location([("wght", weight)]) } else { Location::default() }
    }

    pub fn covers(&self, c: char) -> bool {
        self.font().charmap().map(c).is_some_and(|g| g.to_u32() != 0)
    }

    pub fn covers_cluster(&self, cluster: &[char]) -> bool {
        charmap_covers(&self.font().charmap(), cluster)
    }
}

pub(crate) fn variation_selector(c: char) -> bool {
    matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

fn charmap_covers(map: &skrifa::charmap::Charmap<'_>, cluster: &[char]) -> bool {
    cluster.iter().enumerate().all(|(i, &c)| match i.checked_sub(1).map(|p| cluster[p]) {
        Some(base) if variation_selector(c) => map.map_variant(base, c).is_some(),
        _ => map.map(c).is_some_and(|g| g.to_u32() != 0),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledFamily {
    pub name: String,
    pub monospace: bool,
}

pub struct SystemFace {
    pub name: String,
    pub data: FontData,
    pub index: u32,
}

const CJK_SAMPLES: [char; 8] = ['\u{4e2d}', '\u{3042}', '\u{30a2}', '\u{d55c}', '\u{7ebf}', '\u{555f}', '\u{20bb7}', '\u{282e2}'];

static CJK_FACES: OnceLock<Vec<SystemFace>> = OnceLock::new();

pub fn cjk_faces() -> &'static [SystemFace] {
    CJK_FACES.get_or_init(|| Catalogue::system().covering(&CJK_SAMPLES))
}

pub fn cjk_faces_ready() -> Option<&'static [SystemFace]> {
    CJK_FACES.get().map(Vec::as_slice)
}

pub struct Catalogue {
    db: Mutex<fontdb::Database>,
    families: Vec<InstalledFamily>,
    fallbacks: Vec<fontdb::ID>,
}

#[cfg(windows)]
const WINDOWS_FALLBACK_FILES: &[&str] = &[
    "segoeui.ttf",
    "Nirmala.ttc",
    "msyh.ttc",
    "YuGothM.ttc",
    "malgun.ttf",
    "leelawui.ttf",
    "msjh.ttc",
    "ebrima.ttf",
    "gadugi.ttf",
    "seguihis.ttf",
    "seguisym.ttf",
    "arial.ttf",
];

static SYSTEM: OnceLock<Arc<Catalogue>> = OnceLock::new();

#[cfg(windows)]
struct LazyWindowsFallback {
    next: usize,
    db: fontdb::Database,
    ids: Vec<fontdb::ID>,
}

#[cfg(windows)]
static WINDOWS_FALLBACK: OnceLock<Mutex<LazyWindowsFallback>> = OnceLock::new();

impl Catalogue {
    pub fn system() -> Arc<Catalogue> {
        Arc::clone(SYSTEM.get_or_init(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            with_theme_faces(&mut db);
            Arc::new(Catalogue::over(db))
        }))
    }

    pub fn system_ready() -> Option<Arc<Catalogue>> {
        SYSTEM.get().cloned()
    }

    #[cfg(windows)]
    fn windows_fallback() -> &'static Mutex<LazyWindowsFallback> {
        WINDOWS_FALLBACK.get_or_init(|| {
            Mutex::new(LazyWindowsFallback { next: 0, db: fontdb::Database::new(), ids: Vec::new() })
        })
    }

    pub fn bundled_shared() -> Arc<Catalogue> {
        static BUNDLED: OnceLock<Arc<Catalogue>> = OnceLock::new();
        Arc::clone(BUNDLED.get_or_init(|| Arc::new(Catalogue::bundled())))
    }

    pub fn bundled() -> Catalogue {
        let mut db = fontdb::Database::new();
        with_theme_faces(&mut db);
        Catalogue::over(db)
    }

    pub fn named<'a>(fonts: impl IntoIterator<Item = (&'a str, FontData)>) -> Catalogue {
        let mut db = fontdb::Database::new();
        for (name, data) in fonts {
            for id in db.load_font_source(fontdb::Source::Binary(data)) {
                let Some(mut info) = db.face(id).cloned() else { continue };
                db.remove_face(id);
                info.families = vec![(name.to_owned(), fontdb::Language::English_UnitedStates)];
                info.id = fontdb::ID::dummy();
                db.push_face_info(info);
            }
        }
        Catalogue::over(db)
    }

    fn over(db: fontdb::Database) -> Catalogue {
        let mut families: Vec<InstalledFamily> = Vec::new();
        let mut seen: HashMap<String, usize> = HashMap::new();
        for face in db.faces() {
            let Some((name, _)) = face.families.first() else { continue };
            if name.is_empty() || name.starts_with('@') {
                continue;
            }
            match seen.get(name) {
                Some(&at) => families[at].monospace |= face.monospaced,
                None => {
                    seen.insert(name.clone(), families.len());
                    families.push(InstalledFamily { name: name.clone(), monospace: face.monospaced });
                }
            }
        }
        families.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
        let mut order: Vec<(usize, u16, fontdb::ID)> = db
            .faces()
            .filter(|f| f.style == fontdb::Style::Normal)
            .map(|f| {
                let rank = f
                    .families
                    .iter()
                    .filter_map(|(name, _)| PREFERRED_FALLBACKS.iter().position(|p| p.eq_ignore_ascii_case(name)))
                    .min()
                    .unwrap_or(PREFERRED_FALLBACKS.len());
                (rank, f.weight.0.abs_diff(400), f.id)
            })
            .collect();
        order.sort_by_key(|&(rank, weight, _)| (rank, weight));
        Catalogue { db: Mutex::new(db), families, fallbacks: order.into_iter().map(|(_, _, id)| id).collect() }
    }

    pub fn families(&self) -> &[InstalledFamily] {
        &self.families
    }

    pub fn family(&self, name: &str) -> Option<&InstalledFamily> {
        self.families.iter().find(|family| family.name == name)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, fontdb::Database> {
        self.db.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn best(db: &fontdb::Database, name: &str, weight: u16) -> Option<fontdb::ID> {
        let families = [fontdb::Family::Name(name)];
        db.query(&fontdb::Query { families: &families, weight: fontdb::Weight(weight), ..fontdb::Query::default() })
    }

    pub fn regular(&self, name: &str) -> Option<(Vec<u8>, u32)> {
        let db = self.lock();
        let id = Self::best(&db, name, 400)?;
        db.with_face_data(id, |data, index| (data.to_vec(), index))
    }

    pub fn covering(&self, samples: &[char]) -> Vec<SystemFace> {
        let mut db = self.lock();
        let mut left = samples.to_vec();
        let mut found: Vec<SystemFace> = Vec::new();
        for &id in &self.fallbacks {
            if left.is_empty() {
                break;
            }
            let takes = db
                .with_face_data(id, |data, index| {
                    let Ok(font) = FontRef::from_index(data, index) else { return false };
                    let charmap = font.charmap();
                    let before = left.len();
                    left.retain(|&sample| !charmap_covers(&charmap, &[sample]));
                    left.len() < before
                })
                .unwrap_or(false);
            if takes && let Some((data, index, name)) = Self::shared(&mut db, id) {
                found.push(SystemFace { name, data, index });
            }
        }
        found
    }

    fn shared(db: &mut fontdb::Database, id: fontdb::ID) -> Option<(FontData, u32, String)> {
        let name = db.face(id).and_then(|f| f.families.first()).map_or_else(String::new, |(n, _)| n.clone());
        // SAFETY: the face data maps an installed font file, and the mapping is sound only while no
        // other process rewrites that file. We accept that, as every font stack that maps system
        // fonts does. fontdb keeps the mapping alive for as long as the returned Arc lives.
        let (data, index) = unsafe { db.make_shared_face_data(id) }?;
        Some((data, index, name))
    }
}

pub(crate) enum Source {
    Bundled,
    System,
    Given(Arc<Catalogue>),
}

pub(crate) struct Fonts {
    pub faces: Vec<Face>,
    bundled: usize,
    source: Source,
    catalogue: Option<Arc<Catalogue>>,
    loaded: HashMap<(u8, fontdb::ID), u16>,
    coverage: HashMap<char, Option<u16>>,
    chosen: crate::Families,
    picked: HashMap<(usize, u16), Option<u16>>,
}

impl Fonts {
    pub fn new(allow_system: bool) -> Self {
        Self::from(if allow_system { Source::System } else { Source::Bundled })
    }

    pub fn from(source: Source) -> Self {
        let faces: Vec<Face> = bundled_fonts()
            .iter()
            .map(|font| {
                let data: FontData = Arc::new(font.bytes);
                Face::load(data, 0, font.name.to_owned()).expect("bundled Inter parses")
            })
            .collect();
        Fonts {
            bundled: faces.len(),
            faces,
            source,
            catalogue: None,
            loaded: HashMap::new(),
            coverage: HashMap::new(),
            chosen: Default::default(),
            picked: HashMap::new(),
        }
    }

    fn catalogue(&mut self) -> Option<Arc<Catalogue>> {
        if self.catalogue.is_none() {
            self.catalogue = match &self.source {
                Source::Bundled => Some(Catalogue::bundled_shared()),
                Source::System => Some(Catalogue::system()),
                Source::Given(given) => Some(Arc::clone(given)),
            };
        }
        self.catalogue.clone()
    }

    pub fn choose(&mut self, chosen: crate::Families) -> bool {
        if self.chosen == chosen {
            return false;
        }
        self.chosen = chosen;
        self.picked.clear();
        true
    }

    pub fn first_cached(&self, family: TypeFamily, weight: f32) -> Option<Option<u16>> {
        let at = family.index();
        if self.chosen[at].is_none() {
            return Some(None);
        }
        let key = (at, weight.round() as u16);
        self.picked.get(&key).copied()
    }

    pub fn first(&mut self, family: TypeFamily, weight: f32) -> Option<u16> {
        let at = family.index();
        self.chosen[at].as_ref()?;
        let key = (at, weight.round() as u16);
        if let Some(&hit) = self.picked.get(&key) {
            return hit;
        }
        let found = self.pick(at, key.1);
        self.picked.insert(key, found);
        found
    }

    fn pick(&mut self, at: usize, weight: u16) -> Option<u16> {
        let name = self.chosen[at].clone()?;
        if matches!(self.source, Source::System) {
            let bundled = Catalogue::bundled_shared();
            let mut db = bundled.lock();
            if let Some(id) = Catalogue::best(&db, &name, weight) {
                return self.load(1, &mut db, id);
            }
        }
        let catalogue = self.catalogue()?;
        let mut db = catalogue.lock();
        let id = Catalogue::best(&db, &name, weight)?;
        self.load(0, &mut db, id)
    }

    fn load(&mut self, space: u8, db: &mut fontdb::Database, id: fontdb::ID) -> Option<u16> {
        if let Some(&i) = self.loaded.get(&(space, id)) {
            return Some(i);
        }
        let (data, index, name) = Catalogue::shared(db, id)?;
        if let Some(existing) = self
            .faces
            .iter()
            .position(|f| f.name == name && f.index == index && (Arc::ptr_eq(&f.data, &data) || (*f.data).as_ref() == (*data).as_ref()))
        {
            let idx = u16::try_from(existing).ok()?;
            self.loaded.insert((space, id), idx);
            return Some(idx);
        }
        let face = Face::load(data, index, name)?;
        self.faces.push(face);
        let idx = u16::try_from(self.faces.len() - 1).ok()?;
        self.loaded.insert((space, id), idx);
        Some(idx)
    }

    pub fn face_for_cached(&self, c: char, current: Option<u16>, first: Option<u16>) -> Option<Option<u16>> {
        if let Some(first) = first
            && self.faces[usize::from(first)].covers(c)
        {
            return Some(Some(first));
        }
        if let Some(cur) = current
            && self.faces[usize::from(cur)].covers(c)
        {
            return Some(Some(cur));
        }
        if let Some(&hit) = self.coverage.get(&c) {
            return Some(hit);
        }
        (0..self.bundled).find(|&i| self.faces[i].covers(c)).map(|i| Some(i as u16))
    }

    pub fn face_for_cluster_cached(&self, cluster: &[char], current: Option<u16>, first: Option<u16>) -> Option<Option<u16>> {
        let all = |f: &Face| f.covers_cluster(cluster);
        if let Some(first) = first
            && all(&self.faces[usize::from(first)])
        {
            return Some(Some(first));
        }
        if let Some(cur) = current
            && all(&self.faces[usize::from(cur)])
        {
            return Some(Some(cur));
        }
        (0..self.bundled).find(|&i| all(&self.faces[i])).map(|i| Some(i as u16))
    }

    pub fn face_for(&mut self, c: char, current: Option<u16>, first: Option<u16>) -> Option<u16> {
        if let Some(first) = first
            && self.faces[usize::from(first)].covers(c)
        {
            return Some(first);
        }
        if let Some(cur) = current
            && self.faces[usize::from(cur)].covers(c)
        {
            return Some(cur);
        }
        if let Some(&hit) = self.coverage.get(&c) {
            return hit;
        }
        let found = (0..self.bundled).find(|&i| self.faces[i].covers(c)).map(|i| i as u16).or_else(|| self.system_face_for(&[c]));
        self.coverage.insert(c, found);
        found
    }

    pub fn face_for_cluster(&mut self, cluster: &[char], current: Option<u16>, first: Option<u16>) -> Option<u16> {
        let all = |f: &Face| f.covers_cluster(cluster);
        if let Some(first) = first
            && all(&self.faces[usize::from(first)])
        {
            return Some(first);
        }
        if let Some(cur) = current
            && all(&self.faces[usize::from(cur)])
        {
            return Some(cur);
        }
        (0..self.bundled).find(|&i| all(&self.faces[i])).map(|i| i as u16).or_else(|| self.system_face_for(cluster))
    }

    fn system_face_for(&mut self, cluster: &[char]) -> Option<u16> {
        #[cfg(windows)]
        if matches!(self.source, Source::System) && self.catalogue.is_none() && Catalogue::system_ready().is_none() {
            let mut fast = Catalogue::windows_fallback().lock().unwrap_or_else(|e| e.into_inner());
            let mut checked = 0usize;
            loop {
                while checked < fast.ids.len() {
                    let id = fast.ids[checked];
                    checked += 1;
                    let covers = match self.loaded.get(&(2, id)) {
                        Some(&i) => self.faces[usize::from(i)].covers_cluster(cluster),
                        None => fast
                            .db
                            .with_face_data(id, |data, index| FontRef::from_index(data, index).is_ok_and(|f| charmap_covers(&f.charmap(), cluster)))
                            .unwrap_or(false),
                    };
                    if covers {
                        return self.load(2, &mut fast.db, id);
                    }
                }
                if fast.next >= WINDOWS_FALLBACK_FILES.len() {
                    break;
                }
                let file = WINDOWS_FALLBACK_FILES[fast.next];
                fast.next += 1;
                if let Some(windir) = std::env::var_os("WINDIR") {
                    let path = std::path::PathBuf::from(windir).join("Fonts").join(file);
                    if path.is_file() {
                        let before = fast.db.len();
                        if fast.db.load_font_file(&path).is_ok() && fast.db.len() > before {
                            let mut new_ids: Vec<(usize, u16, fontdb::ID)> = fast
                                .db
                                .faces()
                                .filter(|f| f.style == fontdb::Style::Normal && !fast.ids.contains(&f.id))
                                .map(|f| {
                                    let rank = f
                                        .families
                                        .iter()
                                        .filter_map(|(name, _)| PREFERRED_FALLBACKS.iter().position(|p| p.eq_ignore_ascii_case(name)))
                                        .min()
                                        .unwrap_or(PREFERRED_FALLBACKS.len());
                                    (rank, f.weight.0.abs_diff(400), f.id)
                                })
                                .collect();
                            new_ids.sort_by_key(|&(rank, diff, _)| (rank, diff));
                            fast.ids.extend(new_ids.into_iter().map(|(_, _, id)| id));
                        }
                    }
                }
            }
        }
        let catalogue = self.catalogue()?;
        let mut db = catalogue.lock();
        let id = catalogue.fallbacks.iter().copied().find(|id| match self.loaded.get(&(0, *id)) {
            Some(&i) => self.faces[usize::from(i)].covers_cluster(cluster),
            None => db.with_face_data(*id, |data, index| FontRef::from_index(data, index).is_ok_and(|f| charmap_covers(&f.charmap(), cluster))).unwrap_or(false),
        })?;
        self.load(0, &mut db, id)
    }

    pub fn primary(&self) -> &Face {
        &self.faces[0]
    }

    pub fn face(&self, first: Option<u16>) -> &Face {
        first.map_or_else(|| self.primary(), |at| &self.faces[usize::from(at)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_theme_face_resolves_without_scanning_system_fonts() {
        let mut fonts = Fonts::new(true);
        let mut chosen: crate::Families = Default::default();
        chosen[TypeFamily::Display.index()] = Some(theme_faces()[0].family.to_owned());
        assert!(fonts.choose(chosen));
        let face = fonts.first(TypeFamily::Display, 400.0);
        assert!(face.is_some());
        assert!(fonts.catalogue.is_none(), "bundled theme faces must not trigger system font discovery");
    }

    #[test]
    fn covering_finds_one_face_per_script_and_leaves_out_what_no_face_covers() {
        let face = |name: &str| bundled_fonts().iter().find(|font| font.name == name).map(|font| Arc::new(font.bytes) as FontData).unwrap();
        let catalogue = Catalogue::named([("Latin", face("Inter latin")), ("Cyrillic", face("Inter cyrillic"))]);
        let found = catalogue.covering(&['A', 'B', '\u{416}', '\u{4e2d}']);
        let mut names: Vec<&str> = found.iter().map(|face| face.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Cyrillic", "Latin"], "a sample a found face already covers takes no other face, and one nothing covers is skipped");
        assert!(found.iter().all(|face| FontRef::from_index((*face.data).as_ref(), face.index).is_ok()), "each face parses, so egui can load it");
        assert!(Catalogue::named(std::iter::empty::<(&str, FontData)>()).covering(&['\u{4e2d}']).is_empty(), "no installed CJK font leaves the bundled fonts alone");

        let holding = |chars: &[char]| with_charmap(bundled_fonts()[0].bytes, chars);
        let catalogue = Catalogue::named([
            ("Chinese", holding(&['\u{4e2d}', '\u{3042}', '\u{30a2}', '\u{7ebf}', '\u{555f}', '\u{570b}'])),
            ("Korean", holding(&['\u{4e2d}', '\u{3042}', '\u{d55c}'])),
            ("Japanese", holding(&['\u{4e2d}', '\u{3042}', '\u{30a2}', '\u{7530}', '\u{20bb7}'])),
            ("Han", holding(&['\u{4e2d}', '\u{7530}'])),
        ]);
        let found = catalogue.covering(&CJK_SAMPLES);
        let names: Vec<&str> = found.iter().map(|face| face.name.as_str()).collect();
        assert_eq!(names, ["Chinese", "Korean", "Japanese"], "each face that first holds a script's sample is taken, in fallback order");
        for c in "\u{20bb7}\u{7530}\u{4e2d}\u{570b}\u{d55c}\u{30a2}\u{7ebf}\u{555f}".chars() {
            assert!(
                found.iter().any(|face| FontRef::from_index((*face.data).as_ref(), face.index).is_ok_and(|font| charmap_covers(&font.charmap(), &[c]))),
                "U+{:X}, which an installed face holds, reaches egui",
                u32::from(c)
            );
        }
    }

    fn with_charmap(font: &[u8], chars: &[char]) -> FontData {
        let be16 = |at: usize| usize::from(u16::from_be_bytes([font[at], font[at + 1]]));
        let be32 = |at: usize| u32::from_be_bytes([font[at], font[at + 1], font[at + 2], font[at + 3]]) as usize;
        let mut codes: Vec<u32> = chars.iter().map(|&c| u32::from(c)).collect();
        codes.sort_unstable();
        let groups = u32::try_from(codes.len()).unwrap();
        let mut cmap = [0u16, 1, 3, 10].iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
        cmap.extend(12u32.to_be_bytes());
        cmap.extend([12u16, 0].iter().flat_map(|v| v.to_be_bytes()));
        for word in [16 + 12 * groups, 0, groups].into_iter().chain(codes.iter().flat_map(|&code| [code, code, 1])) {
            cmap.extend(word.to_be_bytes());
        }
        let count = be16(4);
        let tables: Vec<(&[u8], &[u8])> = (0..count)
            .map(|i| {
                let record = 12 + 16 * i;
                let tag = &font[record..record + 4];
                (tag, if tag == b"cmap" { &cmap[..] } else { &font[be32(record + 8)..be32(record + 8) + be32(record + 12)] })
            })
            .collect();
        let mut out = font[..12].to_vec();
        let mut body = Vec::new();
        let start = 12 + 16 * count;
        for (tag, table) in &tables {
            out.extend(*tag);
            out.extend([0; 4]);
            out.extend(u32::try_from(start + body.len()).unwrap().to_be_bytes());
            out.extend(u32::try_from(table.len()).unwrap().to_be_bytes());
            body.extend(*table);
            body.resize(body.len().next_multiple_of(4), 0);
        }
        out.extend(body);
        Arc::new(out)
    }
}
