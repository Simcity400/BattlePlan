use skrifa::instance::{Location, Size};
use skrifa::{FontRef, MetadataProvider, Tag};
use std::collections::HashMap;
use std::sync::Arc;

pub(crate) type FontData = Arc<dyn AsRef<[u8]> + Send + Sync>;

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
    pub name: String,
}

impl Face {
    fn load(data: FontData, index: u32, name: String) -> Option<Face> {
        let font = FontRef::from_index((*data).as_ref(), index).ok()?;
        let m = font.metrics(Size::unscaled(), &Location::default());
        let shaper = harfrust::ShaperData::new(&font);
        let has_weight_axis = font.axes().iter().any(|a| a.tag() == Tag::new(b"wght"));
        Some(Face {
            upem: f32::from(m.units_per_em),
            ascent: m.ascent,
            descent: -m.descent,
            shaper,
            has_weight_axis,
            name,
            data,
            index,
        })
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

pub(crate) struct Fonts {
    pub faces: Vec<Face>,
    bundled: usize,
    system: Option<fontdb::Database>,
    system_order: Vec<fontdb::ID>,
    loaded: HashMap<fontdb::ID, u16>,
    coverage: HashMap<char, Option<u16>>,
    pub allow_system: bool,
}

impl Fonts {
    pub fn new(allow_system: bool) -> Self {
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
            system: None,
            system_order: Vec::new(),
            loaded: HashMap::new(),
            coverage: HashMap::new(),
            allow_system,
        }
    }

    pub fn face_for(&mut self, c: char, current: Option<u16>) -> Option<u16> {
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

    pub fn face_for_cluster(&mut self, cluster: &[char], current: Option<u16>) -> Option<u16> {
        let all = |f: &Face| f.covers_cluster(cluster);
        if let Some(cur) = current
            && all(&self.faces[usize::from(cur)])
        {
            return Some(cur);
        }
        (0..self.bundled).find(|&i| all(&self.faces[i])).map(|i| i as u16).or_else(|| self.system_face_for(cluster))
    }

    fn system_face_for(&mut self, cluster: &[char]) -> Option<u16> {
        if !self.allow_system {
            return None;
        }
        if self.system.is_none() {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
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
            self.system_order = order.into_iter().map(|(_, _, id)| id).collect();
            self.system = Some(db);
        }
        let db = self.system.as_ref()?;
        let id = self.system_order.iter().copied().find(|id| match self.loaded.get(id) {
            Some(&i) => self.faces[usize::from(i)].covers_cluster(cluster),
            None => db.with_face_data(*id, |data, index| FontRef::from_index(data, index).is_ok_and(|f| charmap_covers(&f.charmap(), cluster))).unwrap_or(false),
        })?;
        if let Some(&i) = self.loaded.get(&id) {
            return Some(i);
        }
        let db = self.system.as_mut()?;
        let name = db.face(id).and_then(|f| f.families.first()).map_or_else(String::new, |(n, _)| n.clone());
        // SAFETY: the face data maps an installed system font file, and the mapping is sound only
        // while no other process rewrites that file. We accept that, as every font stack that maps
        // system fonts does. fontdb keeps the mapping alive for as long as the returned Arc lives.
        let (data, index) = unsafe { db.make_shared_face_data(id) }?;
        let face = Face::load(data, index, name)?;
        self.faces.push(face);
        let idx = u16::try_from(self.faces.len() - 1).ok()?;
        self.loaded.insert(id, idx);
        Some(idx)
    }

    pub fn primary(&self) -> &Face {
        &self.faces[0]
    }
}
