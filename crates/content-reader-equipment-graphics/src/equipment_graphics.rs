use content_reader_script::native::{self, Shape};
use content_reader_key_names::key_name_products::KeyNamesExt as _;

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

use crate::{
    ResolvedLayers,
    fixed5::script_fixed5,
    key_names::KeyNames,
    parser::{
        self, Item, Operator, Value,

    },
};

pub mod aircraft;
pub mod context;
pub mod countries;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub entity: String,
    pub weight: i64,
}

pub fn insert_legacy(candidates: &mut Vec<Candidate>, candidate: Candidate) -> bool {
    insert(candidates, candidate, false)
}

fn insert(candidates: &mut Vec<Candidate>, candidate: Candidate, after_equal: bool) -> bool {
    if candidates
        .iter()
        .any(|entry| entry.entity == candidate.entity)
    {
        return false;
    }
    let at = candidates.partition_point(|entry| {
        entry.weight > candidate.weight || (after_equal && entry.weight == candidate.weight)
    });
    candidates.insert(at, candidate);
    true
}

#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    pub equipment: &'a str,
    pub archetype: Option<&'a str>,
    pub family: Option<(&'a str, Option<&'a str>)>,
    pub subunit: Option<&'a str>,
    pub ideology: Option<&'a str>,
    pub culture: Option<&'a str>,
    pub country: Option<&'a str>,
    pub faction_tags: &'a [String],
    pub capital_continent: Result<Option<&'a str>, &'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Bucket {
    Default,
    Country(String),
    Faction(String),
    Continent(String),
}

impl std::fmt::Display for Bucket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::Country(tag) => f.write_str(tag),
            Self::Faction(tag) => write!(f, "FACTION_{tag}"),
            Self::Continent(continent) => f.write_str(continent),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolModel<'a> {
    pub bucket: &'a Bucket,
    pub equipment: &'a str,
    pub file: &'a str,
    pub model: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Limit {
    Dlc(String),
    All(Vec<Limit>),
    Any(Vec<Limit>),
    Not(Vec<Limit>),
    Unsupported(String),
}

impl Limit {
    fn parse(items: &[Item]) -> io::Result<Vec<Self>> {
        items
            .iter()
            .map(|item| {
                let name = key(item)?;
                if item.operator != Operator::Equals {
                    return Ok(Self::Unsupported(format!(
                        "{name} {}",
                        String::from_utf8_lossy(item.operator.text())
                    )));
                }
                let keyword = item.keyword().map(parser::Keyword::folded);
                Ok(match (keyword.as_deref(), &item.value) {
                    (Some(b"has_dlc"), value) => match value.scalar_str() {
                        Some(dlc) if !dlc.starts_with('@') => Self::Dlc(dlc.to_owned()),
                        _ => Self::Unsupported(format!("has_dlc {value:?}")),
                    },
                    (Some(b"and"), Value::Block(inner)) => Self::All(Self::parse(inner)?),
                    (Some(b"or"), Value::Block(inner)) => Self::Any(Self::parse(inner)?),
                    (Some(b"not"), Value::Block(inner)) => Self::Not(Self::parse(inner)?),
                    (None, _) if item.key_quoted => {
                        Self::Unsupported(format!("quoted {name:?} (no built-in token)"))
                    }
                    _ => Self::Unsupported(name.to_owned()),
                })
            })
            .collect()
    }
}

fn eval_limit_item(
    item: &Item,
    has_dlc: &impl Fn(&str) -> Option<bool>,
) -> io::Result<bool> {
    let name = key(item)?;
    if item.operator != Operator::Equals {
        return Err(io::Error::other(format!(
            "unsupported empty-scope predicate {name} {}",
            String::from_utf8_lossy(item.operator.text())
        )));
    }
    let kw = item.keyword();
    if let Some(kw) = kw {
        if kw.is("has_dlc") {
            let Some(dlc) = item.value.scalar_str().filter(|d| !d.starts_with('@')) else {
                return Err(io::Error::other(format!(
                    "unsupported empty-scope predicate has_dlc {:?}",
                    item.value
                )));
            };
            return has_dlc(dlc).ok_or_else(|| {
                io::Error::other(format!("DLC availability is unknown for {dlc}"))
            });
        }
        if kw.is("and")
            && let Value::Block(inner) = &item.value
        {
            return eval_limit_items(inner, has_dlc);
        }
        if kw.is("or")
            && let Value::Block(inner) = &item.value
        {
            for sub in inner {
                if eval_limit_item(sub, has_dlc)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        if kw.is("not")
            && let Value::Block(inner) = &item.value
        {
            for sub in inner {
                if eval_limit_item(sub, has_dlc)? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
    } else if item.key_quoted {
        return Err(io::Error::other(format!(
            "unsupported empty-scope predicate quoted {name:?} (no built-in token)"
        )));
    }
    Err(io::Error::other(format!(
        "unsupported empty-scope predicate {name}"
    )))
}

fn eval_limit_items(
    items: &[Item],
    has_dlc: &impl Fn(&str) -> Option<bool>,
) -> io::Result<bool> {
    for item in items {
        if !eval_limit_item(item, has_dlc)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn empty_scope_condition(
    items: &[Item],
    has_dlc: impl Fn(&str) -> Option<bool>,
) -> io::Result<bool> {
    if items.is_empty() {
        return Ok(true);
    }
    eval_limit_items(items, &has_dlc)
}

pub trait PoolLimits {
    fn holds(&self, pool: usize, items: &[Item]) -> Result<bool, String>;
}

impl<F: Fn(&str) -> Option<bool>> PoolLimits for F {
    fn holds(&self, _pool: usize, items: &[Item]) -> Result<bool, String> {
        empty_scope_condition(items, self).map_err(|error| error.to_string())
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Pool {
    id: usize,
    weight: i64,
    models_weight: i64,
    icons_weight: i64,
    icons: Vec<String>,
    models: Vec<String>,
    subunits: BTreeSet<String>,
    ideologies: BTreeSet<String>,
    cultures: BTreeSet<String>,
    limit: Vec<Item>,
    file: String,
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            id: 0,
            weight: 100_000,
            models_weight: 0,
            icons_weight: 0,
            icons: Vec::new(),
            models: Vec::new(),
            subunits: BTreeSet::new(),
            ideologies: BTreeSet::new(),
            cultures: BTreeSet::new(),
            limit: Vec::new(),
            file: String::new(),
        }
    }
}

impl Pool {
    fn weight(&self) -> i64 {
        if self.models_weight == 0 {
            self.weight
        } else {
            self.models_weight
        }
    }

    fn icons_weight(&self) -> i64 {
        if self.icons_weight == 0 {
            self.weight
        } else {
            self.icons_weight
        }
    }

    fn matches(&self, context: &Context<'_>) -> bool {
        let accepts = |allowed: &BTreeSet<String>, value: Option<&str>| {
            if allowed.is_empty() {
                return true;
            }
            let val = value.unwrap_or_default();
            allowed.iter().any(|s| s.eq_ignore_ascii_case(val))
        };
        accepts(&self.subunits, context.subunit)
            && accepts(&self.ideologies, context.ideology)
            && accepts(&self.cultures, context.culture)
    }
}

type PoolRank = (std::cmp::Reverse<i64>, usize, u8);
type RankedPools<'p, 'a> = (Vec<(&'p Pool, usize, u8)>, Option<(PoolRank, &'a str)>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateBranch {
    pub items: Vec<String>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SinglePlan {
    pub branches: Vec<CandidateBranch>,
    pub ambiguity: Option<String>,
}

impl SinglePlan {
    pub fn resolve(&self, accept: impl Fn(&str) -> bool) -> Result<Option<String>, String> {
        if self.branches.len() == 1 && self.ambiguity.is_none() {
            return Ok(self.branches[0]
                .items
                .iter()
                .find(|item| accept(item))
                .cloned());
        }
        let mut cache: BTreeMap<&str, bool> = BTreeMap::new();
        let mut agreed: Option<Option<&str>> = None;
        for branch in &self.branches {
            let mut found = None;
            for item in &branch.items {
                let hit = *cache.entry(item.as_str()).or_insert_with(|| accept(item));
                if hit {
                    found = Some(item.as_str());
                    break;
                }
            }
            if found.is_none() && branch.truncated {
                return Err(self
                    .ambiguity
                    .clone()
                    .unwrap_or_else(|| "continent unknown".to_owned()));
            }
            match agreed {
                None => agreed = Some(found),
                Some(prev) if prev == found => {}
                Some(_) => {
                    return Err(self
                        .ambiguity
                        .clone()
                        .unwrap_or_else(|| "continent unknown".to_owned()));
                }
            }
        }
        Ok(agreed.flatten().map(str::to_owned))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Content {
    buckets: Arc<BTreeMap<Bucket, BTreeMap<String, Vec<Pool>>>>,
    pool_count: usize,
}

pub struct Names {
    pub countries: BTreeSet<String>,
    pub continents: BTreeSet<String>,
}

impl Names {
    pub fn read(
        layers: &ResolvedLayers,
        default_map: &crate::terrain::DefaultMap,
        warnings: &mut Vec<String>,
    ) -> io::Result<Self> {
        let continent_file = default_map.file("continent")?;
        if !layers.shows_visual_mods() {
            let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
            hasher.update_str("equipment_graphics/names_bin/v1");
            hasher.update_fixed(&layers.recorded_cache_digest());
            hasher.update_str(&continent_file);
            let (countries, continents, warning): (BTreeSet<String>, BTreeSet<String>, Option<String>) =
                layers.cached_bytes_lazy(
                    "equipment_graphics",
                    "names_bin",
                    1,
                    hasher.finish(),
                    |layers| {
                        let (index_res, continent_res) = std::thread::scope(|scope| {
                            use content_reader_layers::parallel::{join, spawn};
                            let t_cont = spawn(scope, || {
                                layers
                                    .read(&continent_file)
                                    .and_then(|bytes| context::continent_names(&bytes))
                            });
                            let idx = crate::country_tags::country_tag_index(layers);
                            (idx, join(t_cont))
                        });
                        let index = index_res?;
                        let warning = index.warning();
                        let countries: BTreeSet<String> = index.files.into_keys().collect();
                        let continents: BTreeSet<String> = continent_res?.into_iter().collect();
                        Ok((countries, continents, warning))
                    },
                    |(countries, continents, warning): &(BTreeSet<String>, BTreeSet<String>, Option<String>)| {
                        let countries = countries.clone();
                        let continents = continents.clone();
                        let warning = warning.clone();
                        Some(move || {
                            let mut out = Vec::with_capacity(countries.len() * 8 + continents.len() * 12 + 32);
                            put_u32(&mut out, countries.len() as u32);
                            for c in &countries {
                                put_str(&mut out, c);
                            }
                            put_u32(&mut out, continents.len() as u32);
                            for c in &continents {
                                put_str(&mut out, c);
                            }
                            match &warning {
                                Some(w) => {
                                    out.push(1);
                                    put_str(&mut out, w);
                                }
                                None => out.push(0),
                            }
                            Some(out)
                        })
                    },
                    |bytes| {
                        let mut pos = 0;
                        let n_countries = get_u32(bytes, &mut pos)? as usize;
                        let mut countries = BTreeSet::new();
                        for _ in 0..n_countries {
                            countries.insert(get_str(bytes, &mut pos)?);
                        }
                        let n_continents = get_u32(bytes, &mut pos)? as usize;
                        let mut continents = BTreeSet::new();
                        for _ in 0..n_continents {
                            continents.insert(get_str(bytes, &mut pos)?);
                        }
                        let warning = match get_u8(bytes, &mut pos)? {
                            0 => None,
                            1 => Some(get_str(bytes, &mut pos)?),
                            _ => return None,
                        };
                        (pos == bytes.len()).then_some((countries, continents, warning))
                    },
                )?;
            if let Some(w) = warning {
                warnings.push(w);
            }
            return Ok(Self { countries, continents });
        }
        let index = crate::country_tags::country_tag_index(layers)?;
        warnings.extend(index.warning());
        Ok(Self {
            countries: index.files.into_keys().collect(),
            continents: context::continent_names(&layers.read(&continent_file)?)?
                .into_iter()
                .collect(),
        })
    }

    fn bucket(&self, key: &[u8], default: bool) -> Option<Bucket> {
        if default {
            return Some(Bucket::Default);
        }
        let key = std::str::from_utf8(parser::c_string(key)).ok()?;
        if key.len() == 3 {
            let b = key.as_bytes();
            let lower_buf = [
                b[0].to_ascii_lowercase(),
                b[1].to_ascii_lowercase(),
                b[2].to_ascii_lowercase(),
            ];
            if let Ok(folded) = std::str::from_utf8(&lower_buf)
                && self.continents.contains(folded)
            {
                return Some(Bucket::Continent(folded.to_owned()));
            }
            let upper_buf = [
                b[0].to_ascii_uppercase(),
                b[1].to_ascii_uppercase(),
                b[2].to_ascii_uppercase(),
            ];
            let tag = std::str::from_utf8(&upper_buf).ok()?;
            return self
                .countries
                .contains(tag)
                .then(|| Bucket::Country(tag.to_owned()));
        }
        if let Some(tag) = key.strip_prefix("FACTION_")
            && tag.len() == 3
            && !tag.contains('_')
        {
            return Some(Bucket::Faction(tag.to_owned()));
        }
        let folded = key.to_ascii_lowercase();
        self.continents
            .contains(&folded)
            .then_some(Bucket::Continent(folded))
    }
}

#[derive(Clone, Copy)]
enum Node {
    File,
    Bucket,
    Equipment,
    Pool,
}

fn document(bytes: &[u8], names: &Names, key_names: Option<&KeyNames>) -> io::Result<Vec<Item>> {
    let read = native::read(
        bytes,
        native::Mode::SkipMark,
        native::Top::File(Node::File),
        key_names,
        &mut |node, field| match node {
            Node::File => match names.bucket(&field.key.text, field.keyword_is("default")) {
                Some(_) => Shape::Object(Node::Bucket),
                None => Shape::Skip,
            },
            Node::Bucket => Shape::ObjectOrSkip(Node::Equipment),
            Node::Equipment if field.keyword_is("pool") => Shape::ObjectOrSkip(Node::Pool),
            Node::Equipment => Shape::Skip,
            Node::Pool => match field.keyword().as_deref() {
                Some(b"weight" | b"models_weight" | b"icons_weight") => Shape::One,
                Some(b"models" | b"icons") if field.opens() => Shape::RawList,
                Some(b"ideologies" | b"cultures" | b"sub_units") => Shape::List,
                Some(b"limit") => Shape::Trigger,
                _ => Shape::Skip,
            },
        },
    );
    if let Some(cause) = read.unsettled {
        return Err(invalid(cause.to_string()));
    }
    Ok(read.items)
}

impl Content {
    pub fn load_shared(layers: &ResolvedLayers, names: &Names) -> io::Result<Arc<Self>> {
        if layers.shows_visual_mods() {
            return Self::read(layers, names).map(Arc::new);
        }
        let mut key = Vec::new();
        for roster in [&names.countries, &names.continents] {
            key.extend((roster.len() as u64).to_le_bytes());
            for name in roster {
                content_reader_layers::kept::put_bytes(&mut key, name.as_bytes());
            }
        }
        layers.retained_recorded_product("equipment graphic pools", 1, &key, |layers| Self::read(layers, names))
    }

    pub fn load(layers: &ResolvedLayers, names: &Names) -> io::Result<Self> {
        Self::load_shared(layers, names).map(|content| content.as_ref().clone())
    }

    fn read(layers: &ResolvedLayers, names: &Names) -> io::Result<Self> {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("equipment_graphics/pools_bin/v2");
        hasher.update_fixed(&layers.recorded_cache_digest());
        hasher.update_u8(u8::from(layers.shows_visual_mods()));
        for roster in [&names.countries, &names.continents] {
            hasher.update_u64(roster.len() as u64);
            for name in roster {
                hasher.update_str(name);
            }
        }
        let (buckets, pool_count) = layers.cached_bytes_lazy(
            "equipment_graphics",
            "pools_bin",
            2,
            hasher.finish(),
            |layers| {
                let paths = layers.directory_files("gfx/interface/equipmentdesigner/graphic_db", ".txt")?;
                let raw_paths: Vec<&[u8]> = paths.iter().map(|p| p.as_bytes()).collect();
                enum FastOrSlow {
                    Fast(Vec<(Bucket, Vec<(String, Vec<Pool>)>)>, usize),
                    Slow(Content),
                    Retry(content_reader_layers::content::Bytes),
                }
                let first: Vec<io::Result<FastOrSlow>> =
                    layers.scan_paths_uncovered_indexed(&raw_paths, |idx, bytes| {
                        let path = &paths[idx];
                        let path_text = path.text();
                        if let Some((entries, count)) = Self::try_read_fast_flat(bytes, names, &path_text) {
                            return Ok(FastOrSlow::Fast(entries, count));
                        }
                        match document(bytes, names, None) {
                            Ok(items) => {
                                let mut local = Self::default();
                                local
                                    .read_document(&items, names, &path_text)
                                    .map_err(|error| invalid(format!("{path}: {error}")))?;
                                Ok(FastOrSlow::Slow(local))
                            }
                            Err(_) => Ok(FastOrSlow::Retry(content_reader_layers::content::Bytes::from(bytes.to_vec()))),
                        }
                    })?;
                let mut partials: Vec<Option<FastOrSlow>> = Vec::with_capacity(paths.len());
                let mut retries: Vec<(usize, content_reader_layers::content::Bytes)> = Vec::new();
                for (idx, item) in first.into_iter().enumerate() {
                    match item? {
                        FastOrSlow::Retry(bytes) => {
                            partials.push(None);
                            retries.push((idx, bytes));
                        }
                        done => partials.push(Some(done)),
                    }
                }
                if !retries.is_empty() {
                    let kn = layers.key_names()?;
                    let retried: Vec<io::Result<(usize, Self)>> =
                        content_reader_layers::parallel::map(&retries, |(idx, bytes)| {
                            let path = &paths[*idx];
                            let items = document(bytes, names, Some(&kn))
                                .map_err(|error| invalid(format!("{path}: {error}")))?;
                            let mut local = Self::default();
                            local
                                .read_document(&items, names, &path.text())
                                .map_err(|error| invalid(format!("{path}: {error}")))?;
                            Ok((*idx, local))
                        });
                    for entry in retried {
                        let (idx, local) = entry?;
                        partials[idx] = Some(FastOrSlow::Slow(local));
                    }
                }
                let mut merged: BTreeMap<Bucket, BTreeMap<String, Vec<Pool>>> = BTreeMap::new();
                let mut pool_count = 0usize;
                for part in partials.into_iter().flatten() {
                    match part {
                        FastOrSlow::Fast(entries, count) => {
                            let base = pool_count;
                            pool_count += count;
                            for (bucket, eqs) in entries {
                                let dst = merged.entry(bucket).or_default();
                                for (eq, mut pools) in eqs {
                                    for pool in &mut pools {
                                        pool.id += base;
                                    }
                                    match dst.entry(eq) {
                                        std::collections::btree_map::Entry::Vacant(v) => {
                                            v.insert(pools);
                                        }
                                        std::collections::btree_map::Entry::Occupied(mut o) => {
                                            o.get_mut().extend(pools);
                                        }
                                    }
                                }
                            }
                        }
                        FastOrSlow::Slow(part) => {
                            let base = pool_count;
                            pool_count += part.pool_count;
                            let part_buckets = Arc::try_unwrap(part.buckets).unwrap_or_else(|arc| (*arc).clone());
                            for (bucket, eqs) in part_buckets {
                                let dst = merged.entry(bucket).or_default();
                                for (eq, mut pools) in eqs {
                                    for pool in &mut pools {
                                        pool.id += base;
                                    }
                                    match dst.entry(eq) {
                                        std::collections::btree_map::Entry::Vacant(v) => {
                                            v.insert(pools);
                                        }
                                        std::collections::btree_map::Entry::Occupied(mut o) => {
                                            o.get_mut().extend(pools);
                                        }
                                    }
                                }
                            }
                        }
                        FastOrSlow::Retry(_) => {}
                    }
                }
                Ok((Arc::new(merged), pool_count))
            },
            |(buckets, pool_count)| {
                let buckets = Arc::clone(buckets);
                let pool_count = *pool_count;
                Some(move || Some(encode_pools(&buckets, pool_count)))
            },
            |bytes| decode_pools(bytes).map(|(b, n)| (Arc::new(b), n)),
        )?;
        Ok(Self {
            buckets,
            pool_count,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_texts(texts: &[&[u8]], names: &Names) -> io::Result<Self> {
        let mut content = Self::default();
        let key_names = KeyNames {
            countries: names
                .countries
                .iter()
                .map(|tag| tag.as_bytes().to_vec())
                .collect(),
            ..KeyNames::default()
        };
        for text in texts {
            content.read_document(&document(text, names, Some(&key_names))?, names, "fixture")?;
        }
        Ok(content)
    }

    fn try_read_fast_flat(
        input: &[u8],
        names: &Names,
        file: &str,
    ) -> Option<(Vec<(Bucket, Vec<(String, Vec<Pool>)>)>, usize)> {
        if input.contains(&b'@') || input.contains(&b'$') {
            return None;
        }
        let bytes = input.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(input);
        let len = bytes.len();
        let mut pos = 0usize;

        #[inline]
        fn skip_ws(bytes: &[u8], pos: &mut usize) {
            let len = bytes.len();
            while *pos < len {
                let b = bytes[*pos];
                if b <= b' ' {
                    *pos += 1;
                } else if b == b'#' {
                    *pos += 1;
                    while *pos < len && bytes[*pos] != b'\n' {
                        *pos += 1;
                    }
                } else {
                    break;
                }
            }
        }

        #[inline]
        fn read_atom<'a>(bytes: &'a [u8], pos: &mut usize) -> Option<(&'a [u8], bool)> {
            skip_ws(bytes, pos);
            if *pos >= bytes.len() {
                return None;
            }
            let b = bytes[*pos];
            if b == b'"' {
                *pos += 1;
                let start = *pos;
                while *pos < bytes.len() {
                    let c = bytes[*pos];
                    if c == b'\\' {
                        return None;
                    }
                    if c == b'"' {
                        let slice = &bytes[start..*pos];
                        *pos += 1;
                        return Some((slice, true));
                    }
                    *pos += 1;
                }
                return None;
            }
            if matches!(b, b'{' | b'}' | b'=' | b'<' | b'>' | b'!') {
                return None;
            }
            let start = *pos;
            while *pos < bytes.len() {
                let c = bytes[*pos];
                if c <= b' ' || matches!(c, b'#' | b'{' | b'}' | b'=' | b'<' | b'>' | b'!' | b'"') {
                    break;
                }
                *pos += 1;
            }
            (*pos > start).then_some((&bytes[start..*pos], false))
        }

        #[inline]
        fn expect_eq(bytes: &[u8], pos: &mut usize) -> Option<()> {
            skip_ws(bytes, pos);
            if *pos < bytes.len() && bytes[*pos] == b'=' {
                *pos += 1;
                if *pos < bytes.len() && matches!(bytes[*pos], b'=' | b'?') {
                    return None;
                }
                Some(())
            } else {
                None
            }
        }

        #[inline]
        fn expect_byte(bytes: &[u8], pos: &mut usize, want: u8) -> Option<()> {
            skip_ws(bytes, pos);
            if *pos < bytes.len() && bytes[*pos] == want {
                *pos += 1;
                Some(())
            } else {
                None
            }
        }

        fn skip_block_body(bytes: &[u8], pos: &mut usize) -> Option<()> {
            let mut depth = 1usize;
            while *pos < bytes.len() {
                let b = bytes[*pos];
                if b == b'#' {
                    *pos += 1;
                    while *pos < bytes.len() && bytes[*pos] != b'\n' {
                        *pos += 1;
                    }
                } else if b == b'"' {
                    *pos += 1;
                    while *pos < bytes.len() {
                        let c = bytes[*pos];
                        if c == b'\\' {
                            return None;
                        }
                        *pos += 1;
                        if c == b'"' {
                            break;
                        }
                    }
                } else if b == b'{' {
                    depth += 1;
                    *pos += 1;
                } else if b == b'}' {
                    depth -= 1;
                    *pos += 1;
                    if depth == 0 {
                        return Some(());
                    }
                } else {
                    *pos += 1;
                }
            }
            None
        }

        fn skip_value(bytes: &[u8], pos: &mut usize) -> Option<()> {
            skip_ws(bytes, pos);
            if *pos >= bytes.len() {
                return None;
            }
            if bytes[*pos] == b'{' {
                *pos += 1;
                skip_block_body(bytes, pos)
            } else {
                let _ = read_atom(bytes, pos)?;
                Some(())
            }
        }

        fn read_string_list(bytes: &[u8], pos: &mut usize, fold: bool, out: &mut impl Extend<String>) -> Option<()> {
            expect_byte(bytes, pos, b'{')?;
            loop {
                skip_ws(bytes, pos);
                if *pos >= bytes.len() {
                    return None;
                }
                if bytes[*pos] == b'}' {
                    *pos += 1;
                    return Some(());
                }
                let (tok, _) = read_atom(bytes, pos)?;
                let s = std::str::from_utf8(parser::c_string(tok)).ok()?;
                if fold {
                    out.extend(std::iter::once(s.to_ascii_lowercase()));
                } else {
                    out.extend(std::iter::once(s.to_owned()));
                }
            }
        }

        let mut out_buckets: Vec<(Bucket, Vec<(String, Vec<Pool>)>)> = Vec::new();
        let mut pool_count = 0usize;
        loop {
            skip_ws(bytes, &mut pos);
            if pos >= len {
                return Some((out_buckets, pool_count));
            }
            let (bucket_tok, bucket_quoted) = read_atom(bytes, &mut pos)?;
            expect_eq(bytes, &mut pos)?;
            let Some(bucket) = names.bucket(
                bucket_tok,
                !bucket_quoted && bucket_tok.eq_ignore_ascii_case(b"default"),
            ) else {
                skip_value(bytes, &mut pos)?;
                continue;
            };
            expect_byte(bytes, &mut pos, b'{')?;
            let mut eqs: Vec<(String, Vec<Pool>)> = Vec::new();
            loop {
                skip_ws(bytes, &mut pos);
                if pos >= len {
                    return None;
                }
                if bytes[pos] == b'}' {
                    pos += 1;
                    break;
                }
                let (eq_tok, _) = read_atom(bytes, &mut pos)?;
                expect_eq(bytes, &mut pos)?;
                skip_ws(bytes, &mut pos);
                if pos >= len {
                    return None;
                }
                if bytes[pos] != b'{' {
                    let _ = read_atom(bytes, &mut pos)?;
                    continue;
                }
                pos += 1;
                let eq_key = std::str::from_utf8(parser::c_string(eq_tok)).ok()?.to_ascii_lowercase();
                let mut pools: Vec<Pool> = Vec::new();
                loop {
                    skip_ws(bytes, &mut pos);
                    if pos >= len {
                        return None;
                    }
                    if bytes[pos] == b'}' {
                        pos += 1;
                        break;
                    }
                    let (item_tok, item_quoted) = read_atom(bytes, &mut pos)?;
                    expect_eq(bytes, &mut pos)?;
                    if item_quoted || !item_tok.eq_ignore_ascii_case(b"pool") {
                        skip_value(bytes, &mut pos)?;
                        continue;
                    }
                    skip_ws(bytes, &mut pos);
                    if pos >= len {
                        return None;
                    }
                    if bytes[pos] != b'{' {
                        let _ = read_atom(bytes, &mut pos)?;
                        continue;
                    }
                    pos += 1;
                    let mut pool = Pool {
                        file: file.to_owned(),
                        ..Pool::default()
                    };
                    loop {
                        skip_ws(bytes, &mut pos);
                        if pos >= len {
                            return None;
                        }
                        if bytes[pos] == b'}' {
                            pos += 1;
                            break;
                        }
                        let (field_tok, field_quoted) = read_atom(bytes, &mut pos)?;
                        expect_eq(bytes, &mut pos)?;
                        if field_quoted {
                            skip_value(bytes, &mut pos)?;
                            continue;
                        }
                        if field_tok.eq_ignore_ascii_case(b"icons") {
                            skip_ws(bytes, &mut pos);
                            if pos < len && bytes[pos] == b'{' {
                                read_string_list(bytes, &mut pos, false, &mut pool.icons)?;
                            } else {
                                skip_value(bytes, &mut pos)?;
                            }
                        } else if field_tok.eq_ignore_ascii_case(b"models") {
                            skip_ws(bytes, &mut pos);
                            if pos < len && bytes[pos] == b'{' {
                                read_string_list(bytes, &mut pos, false, &mut pool.models)?;
                            } else {
                                skip_value(bytes, &mut pos)?;
                            }
                        } else if field_tok.eq_ignore_ascii_case(b"weight") {
                            let (val, _) = read_atom(bytes, &mut pos)?;
                            if let Some(v) = script_fixed5(val) {
                                pool.weight = v;
                            }
                        } else if field_tok.eq_ignore_ascii_case(b"models_weight") {
                            let (val, _) = read_atom(bytes, &mut pos)?;
                            if let Some(v) = script_fixed5(val) {
                                pool.models_weight = v;
                            }
                        } else if field_tok.eq_ignore_ascii_case(b"icons_weight") {
                            let (val, _) = read_atom(bytes, &mut pos)?;
                            if let Some(v) = script_fixed5(val) {
                                pool.icons_weight = v;
                            }
                        } else if field_tok.eq_ignore_ascii_case(b"sub_units") {
                            read_string_list(bytes, &mut pos, true, &mut pool.subunits)?;
                        } else if field_tok.eq_ignore_ascii_case(b"ideologies") {
                            read_string_list(bytes, &mut pos, true, &mut pool.ideologies)?;
                        } else if field_tok.eq_ignore_ascii_case(b"cultures") {
                            read_string_list(bytes, &mut pos, true, &mut pool.cultures)?;
                        } else if field_tok.eq_ignore_ascii_case(b"limit") {
                            expect_byte(bytes, &mut pos, b'{')?;
                            let inner_start = pos;
                            skip_block_body(bytes, &mut pos)?;
                            let inner_end = pos - 1;
                            let doc = parser::parse(&bytes[inner_start..inner_end]).ok()?;
                            pool.limit.extend(doc.items);
                        } else {
                            skip_value(bytes, &mut pos)?;
                        }
                    }
                    if !pool.models.is_empty() || !pool.icons.is_empty() {
                        pool.id = pool_count;
                        pool_count += 1;
                        pools.push(pool);
                    }
                }
                if !pools.is_empty() {
                    eqs.push((eq_key, pools));
                }
            }
            if !eqs.is_empty() {
                out_buckets.push((bucket, eqs));
            }
        }
    }

    fn read_document(&mut self, items: &[Item], names: &Names, file: &str) -> io::Result<()> {
        for root in items {
            let Some(bucket) = names.bucket(
                root.key.as_deref().unwrap_or_default(),
                root.keyword_is("default"),
            ) else {
                continue;
            };
            let definitions = Arc::make_mut(&mut self.buckets).entry(bucket).or_default();
            for equipment in root.value.items().unwrap_or_default() {
                let Some(items) = equipment.value.items() else {
                    continue;
                };
                let pools = definitions
                    .entry(key(equipment)?.to_ascii_lowercase())
                    .or_default();
                for item in items.iter().filter(|item| item.keyword_is("pool")) {
                    let Some(fields) = item.value.items() else {
                        continue;
                    };
                    let mut pool = Pool {
                        file: file.to_owned(),
                        ..Pool::default()
                    };
                    for field in fields {
                        let fixed = |slot: &mut i64| {
                            if let Some(value) =
                                script_fixed5(field.value.scalar().unwrap_or_default())
                            {
                                *slot = value;
                            }
                        };
                        match field.keyword().map(parser::Keyword::folded).as_deref() {
                            Some(b"weight") => fixed(&mut pool.weight),
                            Some(b"models_weight") => fixed(&mut pool.models_weight),
                            Some(b"icons_weight") => fixed(&mut pool.icons_weight),
                            Some(b"icons") if field.value.items().is_some() => {
                                pool.icons.extend(strings(&field.value)?)
                            }
                            Some(b"models") if field.value.items().is_some() => {
                                pool.models.extend(strings(&field.value)?)
                            }
                            Some(b"sub_units") => {
                                pool.subunits.extend(folded_strings(&field.value)?)
                            }
                            Some(b"ideologies") => {
                                pool.ideologies.extend(folded_strings(&field.value)?)
                            }
                            Some(b"cultures") => {
                                pool.cultures.extend(folded_strings(&field.value)?)
                            }
                            Some(b"limit") => {
                                pool.limit.extend(
                                    crate::triggers::body(&field.value).unwrap_or_default(),
                                );
                            }
                            _ => {}
                        }
                    }
                    if !pool.models.is_empty() || !pool.icons.is_empty() {
                        pool.id = self.pool_count;
                        self.pool_count += 1;
                        pools.push(pool);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn models(&self) -> impl Iterator<Item = PoolModel<'_>> {
        self.buckets.iter().flat_map(|(bucket, definitions)| {
            definitions.iter().flat_map(move |(equipment, pools)| {
                pools.iter().flat_map(move |pool| {
                    pool.models.iter().map(move |model| PoolModel {
                        bucket,
                        equipment,
                        file: &pool.file,
                        model,
                    })
                })
            })
        })
    }

    pub fn refusals(&self) -> Vec<(&str, String)> {
        fn walk<'a>(limits: &'a [Limit], path: &str, out: &mut Vec<(&'a str, String)>) {
            for (index, limit) in limits.iter().enumerate() {
                let (name, inner) = match limit {
                    Limit::Unsupported(name) => {
                        out.push((name, format!("{path}{name}[{}]", index + 1)));
                        continue;
                    }
                    Limit::All(inner) => ("AND", inner),
                    Limit::Any(inner) => ("OR", inner),
                    Limit::Not(inner) => ("NOT", inner),
                    Limit::Dlc(_) => continue,
                };
                walk(inner, &format!("{path}{name}[{}] > ", index + 1), out);
            }
        }
        let mut refusals = Vec::new();
        for (bucket, definitions) in self.buckets.iter() {
            for (equipment, pools) in definitions {
                for (index, pool) in pools.iter().enumerate() {
                    let subject = format!(
                        "{bucket:?} pool {} of {} for {equipment}",
                        index + 1,
                        pools.len()
                    );
                    let limits = match Limit::parse(&pool.limit) {
                        Ok(limits) => limits,
                        Err(error) => {
                            refusals.push((pool.file.as_str(), format!("{subject}: {error}")));
                            continue;
                        }
                    };
                    let mut names = Vec::new();
                    walk(&limits, "", &mut names);
                    for (name, path) in names {
                        refusals.push((
                            pool.file.as_str(),
                            format!(
                                "{subject}, limit {path}: unsupported empty-scope predicate {name}"
                            ),
                        ));
                    }
                }
            }
        }
        refusals
    }

    pub fn lookup(
        &self,
        context: &Context<'_>,
        has_dlc: impl Fn(&str) -> Option<bool>,
        entity_exists: impl Fn(&str) -> bool,
    ) -> Result<Vec<Candidate>, String> {
        self.lookup_with_limits(context, &has_dlc, entity_exists)
    }

    pub fn lookup_with_limits(
        &self,
        context: &Context<'_>,
        limits: &impl PoolLimits,
        entity_exists: impl Fn(&str) -> bool,
    ) -> Result<Vec<Candidate>, String> {
        let (mut matches, continent_cutoff) =
            self.matching_ranked(context, limits, |pool| !pool.models.is_empty(), Pool::weight)?;
        if let Some((_, why)) = continent_cutoff {
            return Err(why.to_owned());
        }
        matches.sort_by_key(|&(pool, _, _)| std::cmp::Reverse(pool.weight()));
        let mut seen = BTreeSet::new();
        let mut candidates = Vec::new();
        for (pool, _, _) in matches {
            for entity in pool.models.iter().rev() {
                if seen.insert(entity.as_str()) && entity_exists(entity) {
                    insert(
                        &mut candidates,
                        Candidate {
                            entity: entity.clone(),
                            weight: pool.weight(),
                        },
                        true,
                    );
                }
            }
        }
        Ok(candidates)
    }

    pub fn aircraft_override(
        &self,
        context: &Context<'_>,
        limits: &impl PoolLimits,
        declared: impl Fn(&str) -> bool,
    ) -> Result<Option<String>, String> {
        self.plan_single(
            context,
            limits,
            |pool| !pool.models.is_empty(),
            Pool::weight,
            |pool| pool.models.as_slice(),
        )?
        .resolve(declared)
    }

    pub fn lookup_icon(
        &self,
        context: &Context<'_>,
        has_dlc: impl Fn(&str) -> Option<bool>,
        exists: impl Fn(&str) -> bool,
    ) -> Result<Option<String>, String> {
        self.lookup_icon_plan(context, has_dlc)?.resolve(exists)
    }

    pub fn lookup_icon_plan(
        &self,
        context: &Context<'_>,
        has_dlc: impl Fn(&str) -> Option<bool>,
    ) -> Result<SinglePlan, String> {
        self.plan_single(
            context,
            &has_dlc,
            |pool| !pool.icons.is_empty(),
            Pool::icons_weight,
            |pool| pool.icons.as_slice(),
        )
    }

    pub fn find_icon_known_continent<T>(
        &self,
        context: &Context<'_>,
        has_dlc: impl Fn(&str) -> Option<bool>,
        mut accept: impl FnMut(&str) -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        let Ok(continent) = context.capital_continent else {
            return Ok(None);
        };
        let mut buckets: Vec<(Bucket, u8)> = Vec::with_capacity(4 + context.faction_tags.len());
        if let Some(country) = context.country {
            buckets.push((Bucket::Country(country.to_owned()), 0_u8));
            for tag in context.faction_tags {
                buckets.push((Bucket::Faction(tag.clone()), 0_u8));
            }
            if let Some(continent) = continent {
                buckets.push((Bucket::Continent(continent.to_ascii_lowercase()), 1_u8));
            }
        }
        buckets.push((Bucket::Default, 2_u8));
        let mut contexts: [Option<(&str, Option<&str>)>; 2] = [Some((context.equipment, context.archetype)), None];
        if let Some(family) = context.family
            && family.0 != context.equipment
        {
            contexts[1] = Some(family);
        }
        let mut known_pools: Vec<(&Pool, i64)> = Vec::new();
        for (equipment, archetype) in contexts.into_iter().flatten() {
            for (bucket, _) in &buckets {
                let Some(definitions) = self.buckets.get(bucket) else {
                    continue;
                };
                for name in [Some(equipment), archetype].into_iter().flatten() {
                    let Some(pools) = get_lower(definitions, name) else {
                        continue;
                    };
                    for pool in pools
                        .iter()
                        .rev()
                        .filter(|pool| !pool.icons.is_empty() && pool.matches(context))
                    {
                        if has_dlc.holds(pool.id, &pool.limit).map_err(|reason| {
                            format!(
                                "equipment graphics pool for {name} in {}: {reason}",
                                pool.file
                            )
                        })? {
                            known_pools.push((pool, pool.icons_weight()));
                        }
                    }
                }
            }
        }
        known_pools.sort_by_key(|&(_, weight)| std::cmp::Reverse(weight));
        for (pool, _) in known_pools {
            for item in pool.icons.iter().rev() {
                if let Some(found) = accept(item)? {
                    return Ok(Some(found));
                }
            }
        }
        Ok(None)
    }

    pub fn relevant_icon_continents(
        &self,
        context: &Context<'_>,
        has_dlc: impl Fn(&str) -> Option<bool>,
    ) -> Vec<String> {
        if context.country.is_none() {
            return Vec::new();
        }
        let mut contexts = vec![(context.equipment, context.archetype)];
        if let Some(family) = context.family
            && family.0 != context.equipment
        {
            contexts.push(family);
        }
        let mut continents = Vec::new();
        for (bucket, definitions) in self.buckets.iter() {
            let Bucket::Continent(continent) = bucket else {
                continue;
            };
            let mut relevant = false;
            'scan: for &(equipment, archetype) in &contexts {
                for name in [Some(equipment), archetype].into_iter().flatten() {
                    let Some(pools) = definitions.get(&name.to_ascii_lowercase()) else {
                        continue;
                    };
                    for pool in pools
                        .iter()
                        .rev()
                        .filter(|pool| !pool.icons.is_empty() && pool.matches(context))
                    {
                        if !matches!(has_dlc.holds(pool.id, &pool.limit), Ok(false)) {
                            relevant = true;
                            break 'scan;
                        }
                    }
                }
            }
            if relevant {
                continents.push(continent.clone());
            }
        }
        continents
    }

    pub fn lookup_icon_branch(
        &self,
        context: &Context<'_>,
        assumed_continent: Option<&str>,
        has_dlc: impl Fn(&str) -> Option<bool>,
    ) -> Result<CandidateBranch, String> {
        let mut buckets = Vec::new();
        if let Some(country) = context.country {
            buckets.push((Bucket::Country(country.to_owned()), 0_u8));
            buckets.extend(
                context
                    .faction_tags
                    .iter()
                    .cloned()
                    .map(|tag| (Bucket::Faction(tag), 0_u8)),
            );
        }
        buckets.push((Bucket::Default, 2_u8));
        let mut contexts = vec![(context.equipment, context.archetype)];
        if let Some(family) = context.family
            && family.0 != context.equipment
        {
            contexts.push(family);
        }
        let mut pools_out = Vec::new();
        let mut ordinal = 0_usize;
        for (context_index, &(equipment, archetype)) in contexts.iter().enumerate() {
            for (bucket, phase) in &buckets {
                let Some(definitions) = self.buckets.get(bucket) else {
                    continue;
                };
                for name in [Some(equipment), archetype].into_iter().flatten() {
                    let Some(pools) = definitions.get(&name.to_ascii_lowercase()) else {
                        continue;
                    };
                    for pool in pools
                        .iter()
                        .rev()
                        .filter(|pool| !pool.icons.is_empty() && pool.matches(context))
                    {
                        if has_dlc.holds(pool.id, &pool.limit).map_err(|reason| {
                            format!(
                                "equipment graphics pool for {name} in {}: {reason}",
                                pool.file
                            )
                        })? {
                            pools_out.push((pool, context_index, *phase, ordinal));
                            ordinal += 1;
                        }
                    }
                }
            }
        }
        let mut unknown_limit_cutoff: Option<(std::cmp::Reverse<i64>, usize, u8, usize)> = None;
        if context.country.is_some()
            && let Some(continent) = assumed_continent
            && let Some(definitions) = self
                .buckets
                .get(&Bucket::Continent(continent.to_ascii_lowercase()))
        {
            let mut continent_ordinal = 0_usize;
            for (context_index, &(equipment, archetype)) in contexts.iter().enumerate() {
                for name in [Some(equipment), archetype].into_iter().flatten() {
                    let Some(pools) = definitions.get(&name.to_ascii_lowercase()) else {
                        continue;
                    };
                    for pool in pools
                        .iter()
                        .rev()
                        .filter(|pool| !pool.icons.is_empty() && pool.matches(context))
                    {
                        let visit = continent_ordinal;
                        continent_ordinal += 1;
                        match has_dlc.holds(pool.id, &pool.limit) {
                            Ok(true) => {
                                pools_out.push((pool, context_index, 1_u8, visit));
                            }
                            Ok(false) => {}
                            Err(_) => {
                                let rank = (
                                    std::cmp::Reverse(pool.icons_weight()),
                                    context_index,
                                    1_u8,
                                    visit,
                                );
                                unknown_limit_cutoff = Some(match unknown_limit_cutoff {
                                    Some(current) => current.min(rank),
                                    None => rank,
                                });
                            }
                        }
                    }
                }
            }
        }
        pools_out.sort_by_key(|&(pool, context_index, phase, visit)| {
            (
                std::cmp::Reverse(pool.icons_weight()),
                context_index,
                phase,
                visit,
            )
        });
        let mut seen = BTreeSet::new();
        let mut items = Vec::new();
        for (pool, context_index, phase, visit) in pools_out {
            if unknown_limit_cutoff.is_some_and(|limit| {
                (
                    std::cmp::Reverse(pool.icons_weight()),
                    context_index,
                    phase,
                    visit,
                ) >= limit
            }) {
                break;
            }
            for item in pool.icons.iter().rev() {
                if seen.insert(item.as_str()) {
                    items.push(item.clone());
                }
            }
        }
        Ok(CandidateBranch {
            items,
            truncated: unknown_limit_cutoff.is_some(),
        })
    }

    fn plan_single(
        &self,
        context: &Context<'_>,
        limits: &impl PoolLimits,
        wanted: impl Fn(&Pool) -> bool,
        weight_of: impl Fn(&Pool) -> i64,
        items_of: impl Fn(&Pool) -> &[String],
    ) -> Result<SinglePlan, String> {
        let mut buckets = Vec::new();
        let unknown_continent = match (context.country, context.capital_continent) {
            (Some(country), Ok(continent)) => {
                buckets.push((Bucket::Country(country.to_owned()), 0_u8));
                buckets.extend(
                    context
                        .faction_tags
                        .iter()
                        .cloned()
                        .map(|tag| (Bucket::Faction(tag), 0_u8)),
                );
                if let Some(continent) = continent {
                    buckets.push((Bucket::Continent(continent.to_ascii_lowercase()), 1_u8));
                }
                None
            }
            (Some(country), Err(why)) => {
                buckets.push((Bucket::Country(country.to_owned()), 0_u8));
                buckets.extend(
                    context
                        .faction_tags
                        .iter()
                        .cloned()
                        .map(|tag| (Bucket::Faction(tag), 0_u8)),
                );
                Some(why)
            }
            (None, _) => None,
        };
        buckets.push((Bucket::Default, 2_u8));
        let mut contexts = vec![(context.equipment, context.archetype)];
        if let Some(family) = context.family
            && family.0 != context.equipment
        {
            contexts.push(family);
        }
        let mut known_pools = Vec::new();
        let mut ordinal = 0_usize;
        for (context_index, &(equipment, archetype)) in contexts.iter().enumerate() {
            for (bucket, phase) in &buckets {
                let Some(definitions) = self.buckets.get(bucket) else {
                    continue;
                };
                for name in [Some(equipment), archetype].into_iter().flatten() {
                    let Some(pools) = definitions.get(&name.to_ascii_lowercase()) else {
                        continue;
                    };
                    for pool in pools
                        .iter()
                        .rev()
                        .filter(|pool| wanted(pool) && pool.matches(context))
                    {
                        if limits.holds(pool.id, &pool.limit).map_err(|reason| {
                            format!(
                                "equipment graphics pool for {name} in {}: {reason}",
                                pool.file
                            )
                        })? {
                            known_pools.push((pool, context_index, *phase, ordinal));
                            ordinal += 1;
                        }
                    }
                }
            }
        }
        let Some(why) = unknown_continent else {
            known_pools.sort_by_key(|&(pool, _, _, _)| std::cmp::Reverse(weight_of(pool)));
            let items = known_pools
                .into_iter()
                .flat_map(|(pool, _, _, _)| items_of(pool).iter().rev().cloned())
                .collect();
            return Ok(SinglePlan {
                branches: vec![CandidateBranch {
                    items,
                    truncated: false,
                }],
                ambiguity: None,
            });
        };
        let unique_sequence = |pools: &[(&Pool, usize, u8, usize)],
                               cutoff: Option<(std::cmp::Reverse<i64>, usize, u8, usize)>|
         -> Vec<String> {
            let mut sorted: Vec<_> = pools.to_vec();
            sorted.sort_by_key(|&(pool, context_index, phase, visit)| {
                (std::cmp::Reverse(weight_of(pool)), context_index, phase, visit)
            });
            let mut seen = BTreeSet::new();
            let mut items = Vec::new();
            for (pool, context_index, phase, visit) in sorted {
                if cutoff.is_some_and(|limit| {
                    (std::cmp::Reverse(weight_of(pool)), context_index, phase, visit) >= limit
                }) {
                    break;
                }
                for item in items_of(pool).iter().rev() {
                    if seen.insert(item.as_str()) {
                        items.push(item.clone());
                    }
                }
            }
            items
        };
        let base_branch = CandidateBranch {
            items: unique_sequence(&known_pools, None),
            truncated: false,
        };
        let mut branches = vec![base_branch];
        for (bucket, definitions) in self.buckets.iter() {
            if !matches!(bucket, Bucket::Continent(_)) {
                continue;
            }
            let mut continent_pools = Vec::new();
            let mut unknown_limit_cutoff: Option<(std::cmp::Reverse<i64>, usize, u8, usize)> = None;
            let mut continent_ordinal = 0_usize;
            for (context_index, &(equipment, archetype)) in contexts.iter().enumerate() {
                for name in [Some(equipment), archetype].into_iter().flatten() {
                    let Some(pools) = definitions.get(&name.to_ascii_lowercase()) else {
                        continue;
                    };
                    for pool in pools
                        .iter()
                        .rev()
                        .filter(|pool| wanted(pool) && pool.matches(context))
                    {
                        let visit = continent_ordinal;
                        continent_ordinal += 1;
                        match limits.holds(pool.id, &pool.limit) {
                            Ok(true) => {
                                continent_pools.push((pool, context_index, 1_u8, visit));
                            }
                            Ok(false) => {}
                            Err(_) => {
                                let rank =
                                    (std::cmp::Reverse(weight_of(pool)), context_index, 1_u8, visit);
                                unknown_limit_cutoff = Some(match unknown_limit_cutoff {
                                    Some(current) => current.min(rank),
                                    None => rank,
                                });
                            }
                        }
                    }
                }
            }
            if continent_pools.is_empty() && unknown_limit_cutoff.is_none() {
                continue;
            }
            let mut combined = known_pools.clone();
            combined.extend(continent_pools);
            let branch = CandidateBranch {
                items: unique_sequence(&combined, unknown_limit_cutoff),
                truncated: unknown_limit_cutoff.is_some(),
            };
            if !branches.contains(&branch) {
                branches.push(branch);
            }
        }
        let ambiguity = (branches.len() > 1 || branches.iter().any(|branch| branch.truncated))
            .then(|| why.to_owned());
        Ok(SinglePlan {
            branches,
            ambiguity,
        })
    }

    fn matching_ranked<'a>(
        &self,
        context: &Context<'a>,
        limits: &impl PoolLimits,
        wanted: impl Fn(&Pool) -> bool,
        weight_of: impl Fn(&Pool) -> i64,
    ) -> Result<RankedPools<'_, 'a>, String> {
        let mut buckets = Vec::new();
        let unknown_continent = match (context.country, context.capital_continent) {
            (Some(country), Ok(continent)) => {
                buckets.push((Bucket::Country(country.to_owned()), 0_u8));
                buckets.extend(
                    context
                        .faction_tags
                        .iter()
                        .cloned()
                        .map(|tag| (Bucket::Faction(tag), 0_u8)),
                );
                if let Some(continent) = continent {
                    buckets.push((Bucket::Continent(continent.to_ascii_lowercase()), 1_u8));
                }
                None
            }
            (Some(country), Err(why)) => {
                buckets.push((Bucket::Country(country.to_owned()), 0_u8));
                buckets.extend(
                    context
                        .faction_tags
                        .iter()
                        .cloned()
                        .map(|tag| (Bucket::Faction(tag), 0_u8)),
                );
                Some(why)
            }
            (None, _) => None,
        };
        buckets.push((Bucket::Default, 2_u8));
        let mut contexts = vec![(context.equipment, context.archetype)];
        if let Some(family) = context.family
            && family.0 != context.equipment
        {
            contexts.push(family);
        }
        let continent_cutoff = unknown_continent.and_then(|why| {
            let mut best: Option<(std::cmp::Reverse<i64>, usize, u8)> = None;
            for (bucket, definitions) in self.buckets.iter() {
                if !matches!(bucket, Bucket::Continent(_)) {
                    continue;
                }
                for (context_index, &(equipment, archetype)) in contexts.iter().enumerate() {
                    for name in [Some(equipment), archetype].into_iter().flatten() {
                        let Some(pools) = definitions.get(&name.to_ascii_lowercase()) else {
                            continue;
                        };
                        for pool in pools.iter().filter(|pool| wanted(pool) && pool.matches(context))
                        {
                            if matches!(limits.holds(pool.id, &pool.limit), Ok(false)) {
                                continue;
                            }
                            let rank = (std::cmp::Reverse(weight_of(pool)), context_index, 1_u8);
                            best = Some(match best {
                                Some(current) => current.min(rank),
                                None => rank,
                            });
                        }
                    }
                }
            }
            best.map(|rank| (rank, why))
        });
        let mut matches = Vec::new();
        for (context_index, (equipment, archetype)) in contexts.into_iter().enumerate() {
            for (bucket, phase) in &buckets {
                let Some(definitions) = self.buckets.get(bucket) else {
                    continue;
                };
                for name in [Some(equipment), archetype].into_iter().flatten() {
                    let Some(pools) = definitions.get(&name.to_ascii_lowercase()) else {
                        continue;
                    };
                    for pool in pools
                        .iter()
                        .rev()
                        .filter(|pool| wanted(pool) && pool.matches(context))
                    {
                        if limits.holds(pool.id, &pool.limit).map_err(|reason| {
                            format!(
                                "equipment graphics pool for {name} in {}: {reason}",
                                pool.file
                            )
                        })? {
                            matches.push((pool, context_index, *phase));
                        }
                    }
                }
            }
        }
        Ok((matches, continent_cutoff))
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    content_reader_parser::fields::invalid(message)
}

fn key(item: &Item) -> io::Result<&str> {
    let bytes = item
        .key
        .as_deref()
        .ok_or_else(|| invalid("unnamed equipment graphics entry"))?;
    std::str::from_utf8(bytes).map_err(|_| invalid("equipment graphics key is not UTF-8"))
}

fn block(value: &Value) -> io::Result<&[Item]> {
    match value {
        Value::Block(items) => Ok(items),
        _ => Err(invalid("equipment graphics value is not an ordinary block")),
    }
}

fn strings(value: &Value) -> io::Result<Vec<String>> {
    block(value)?
        .iter()
        .map(|item| {
            item.value
                .c_str()
                .map(str::to_owned)
                .map_err(|error| invalid(format!("equipment graphics list: {error}")))
        })
        .collect()
}

pub use crate::fixed5::authored_fixed5;

fn folded_strings(value: &Value) -> io::Result<Vec<String>> {
    Ok(strings(value)?
        .into_iter()
        .map(|value| value.to_ascii_lowercase())
        .collect())
}

fn get_lower<'a, V>(map: &'a BTreeMap<String, V>, name: &str) -> Option<&'a V> {
    if name.bytes().all(|b| !b.is_ascii_uppercase()) {
        return map.get(name);
    }
    let bytes = name.as_bytes();
    if bytes.len() <= 128 {
        let mut buf = [0u8; 128];
        for (dst, &b) in buf.iter_mut().zip(bytes) {
            *dst = b.to_ascii_lowercase();
        }
        if let Ok(lower) = std::str::from_utf8(&buf[..bytes.len()]) {
            return map.get(lower);
        }
    }
    map.get(&name.to_ascii_lowercase())
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend(v.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_u32(out, b.len() as u32);
    out.extend_from_slice(b);
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_bytes(out, s.as_bytes());
}

fn put_str_list(out: &mut Vec<u8>, list: &[String]) {
    put_u32(out, list.len() as u32);
    for s in list {
        put_str(out, s);
    }
}

fn put_str_set(out: &mut Vec<u8>, set: &BTreeSet<String>) {
    put_u32(out, set.len() as u32);
    for s in set {
        put_str(out, s);
    }
}

fn put_item(out: &mut Vec<u8>, item: &Item) {
    match &item.key {
        Some(k) => {
            out.push(1);
            put_bytes(out, k);
        }
        None => out.push(0),
    }
    out.push(u8::from(item.key_quoted));
    out.push(match item.operator {
        Operator::Equals => 0,
        Operator::Less => 1,
        Operator::Greater => 2,
    });
    out.push(match item.kind {
        parser::Kind::Bare => 0,
        parser::Kind::Quoted => 1,
        parser::Kind::Equals => 2,
        parser::Kind::Less => 3,
        parser::Kind::Greater => 4,
        parser::Kind::Open => 5,
        parser::Kind::Close => 6,
        parser::Kind::Other => 7,
        parser::Kind::End => 8,
        parser::Kind::Comment => 9,
        parser::Kind::Code => 10,
    });
    match &item.value {
        Value::Scalar(b) => {
            out.push(0);
            put_bytes(out, b);
        }
        Value::Block(items) => {
            out.push(1);
            put_u32(out, items.len() as u32);
            for sub in items {
                put_item(out, sub);
            }
        }
        Value::Tagged { tag, items } => {
            out.push(2);
            put_bytes(out, tag);
            put_u32(out, items.len() as u32);
            for sub in items {
                put_item(out, sub);
            }
        }
    }
}

fn encode_pools(
    buckets: &BTreeMap<Bucket, BTreeMap<String, Vec<Pool>>>,
    pool_count: usize,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(pool_count.saturating_mul(160) + 1024);
    out.extend((pool_count as u64).to_le_bytes());
    put_u32(&mut out, buckets.len() as u32);
    for (bucket, eqs) in buckets {
        match bucket {
            Bucket::Default => out.push(0),
            Bucket::Country(s) => {
                out.push(1);
                put_str(&mut out, s);
            }
            Bucket::Faction(s) => {
                out.push(2);
                put_str(&mut out, s);
            }
            Bucket::Continent(s) => {
                out.push(3);
                put_str(&mut out, s);
            }
        }
        put_u32(&mut out, eqs.len() as u32);
        for (eq, pools) in eqs {
            put_str(&mut out, eq);
            put_u32(&mut out, pools.len() as u32);
            for pool in pools {
                out.extend((pool.id as u64).to_le_bytes());
                out.extend(pool.weight.to_le_bytes());
                out.extend(pool.models_weight.to_le_bytes());
                out.extend(pool.icons_weight.to_le_bytes());
                put_str_list(&mut out, &pool.icons);
                put_str_list(&mut out, &pool.models);
                put_str_set(&mut out, &pool.subunits);
                put_str_set(&mut out, &pool.ideologies);
                put_str_set(&mut out, &pool.cultures);
                put_u32(&mut out, pool.limit.len() as u32);
                for item in &pool.limit {
                    put_item(&mut out, item);
                }
                put_str(&mut out, &pool.file);
            }
        }
    }
    out
}

fn get_u8(bytes: &[u8], pos: &mut usize) -> Option<u8> {
    let v = *bytes.get(*pos)?;
    *pos += 1;
    Some(v)
}

fn get_u32(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    let raw: [u8; 4] = bytes.get(*pos..end)?.try_into().ok()?;
    *pos = end;
    Some(u32::from_le_bytes(raw))
}

fn get_u64(bytes: &[u8], pos: &mut usize) -> Option<u64> {
    let end = pos.checked_add(8)?;
    let raw: [u8; 8] = bytes.get(*pos..end)?.try_into().ok()?;
    *pos = end;
    Some(u64::from_le_bytes(raw))
}

fn get_i64(bytes: &[u8], pos: &mut usize) -> Option<i64> {
    Some(get_u64(bytes, pos)? as i64)
}

fn get_bytes(bytes: &[u8], pos: &mut usize) -> Option<Vec<u8>> {
    let len = get_u32(bytes, pos)? as usize;
    let end = pos.checked_add(len)?;
    let slice = bytes.get(*pos..end)?;
    *pos = end;
    Some(slice.to_vec())
}

fn get_str(bytes: &[u8], pos: &mut usize) -> Option<String> {
    let len = get_u32(bytes, pos)? as usize;
    let end = pos.checked_add(len)?;
    let slice = bytes.get(*pos..end)?;
    *pos = end;
    std::str::from_utf8(slice).ok().map(str::to_owned)
}

fn get_str_list(bytes: &[u8], pos: &mut usize) -> Option<Vec<String>> {
    let len = get_u32(bytes, pos)? as usize;
    let mut out = Vec::with_capacity(len.min(4096));
    for _ in 0..len {
        out.push(get_str(bytes, pos)?);
    }
    Some(out)
}

fn get_str_set(bytes: &[u8], pos: &mut usize) -> Option<BTreeSet<String>> {
    let len = get_u32(bytes, pos)? as usize;
    let mut out = BTreeSet::new();
    for _ in 0..len {
        out.insert(get_str(bytes, pos)?);
    }
    Some(out)
}

fn get_item(bytes: &[u8], pos: &mut usize) -> Option<Item> {
    let key = match get_u8(bytes, pos)? {
        0 => None,
        1 => Some(get_bytes(bytes, pos)?),
        _ => return None,
    };
    let key_quoted = get_u8(bytes, pos)? != 0;
    let operator = match get_u8(bytes, pos)? {
        0 => Operator::Equals,
        1 => Operator::Less,
        2 => Operator::Greater,
        _ => return None,
    };
    let kind = match get_u8(bytes, pos)? {
        0 => parser::Kind::Bare,
        1 => parser::Kind::Quoted,
        2 => parser::Kind::Equals,
        3 => parser::Kind::Less,
        4 => parser::Kind::Greater,
        5 => parser::Kind::Open,
        6 => parser::Kind::Close,
        7 => parser::Kind::Other,
        8 => parser::Kind::End,
        9 => parser::Kind::Comment,
        10 => parser::Kind::Code,
        _ => return None,
    };
    let value = match get_u8(bytes, pos)? {
        0 => Value::Scalar(get_bytes(bytes, pos)?),
        1 => {
            let len = get_u32(bytes, pos)? as usize;
            let mut items = Vec::with_capacity(len.min(1024));
            for _ in 0..len {
                items.push(get_item(bytes, pos)?);
            }
            Value::Block(items)
        }
        2 => {
            let tag = get_bytes(bytes, pos)?;
            let len = get_u32(bytes, pos)? as usize;
            let mut items = Vec::with_capacity(len.min(1024));
            for _ in 0..len {
                items.push(get_item(bytes, pos)?);
            }
            Value::Tagged { tag, items }
        }
        _ => return None,
    };
    Some(Item {
        key,
        key_quoted,
        operator,
        value,
        kind,
    })
}

fn decode_pools(
    bytes: &[u8],
) -> Option<(BTreeMap<Bucket, BTreeMap<String, Vec<Pool>>>, usize)> {
    let mut pos = 0;
    let pool_count = usize::try_from(get_u64(bytes, &mut pos)?).ok()?;
    let bucket_len = get_u32(bytes, &mut pos)? as usize;
    let mut buckets = BTreeMap::new();
    for _ in 0..bucket_len {
        let bucket = match get_u8(bytes, &mut pos)? {
            0 => Bucket::Default,
            1 => Bucket::Country(get_str(bytes, &mut pos)?),
            2 => Bucket::Faction(get_str(bytes, &mut pos)?),
            3 => Bucket::Continent(get_str(bytes, &mut pos)?),
            _ => return None,
        };
        let eq_len = get_u32(bytes, &mut pos)? as usize;
        let mut eqs = BTreeMap::new();
        for _ in 0..eq_len {
            let eq = get_str(bytes, &mut pos)?;
            let pools_len = get_u32(bytes, &mut pos)? as usize;
            let mut pools = Vec::with_capacity(pools_len.min(1024));
            for _ in 0..pools_len {
                let id = usize::try_from(get_u64(bytes, &mut pos)?).ok()?;
                let weight = get_i64(bytes, &mut pos)?;
                let models_weight = get_i64(bytes, &mut pos)?;
                let icons_weight = get_i64(bytes, &mut pos)?;
                let icons = get_str_list(bytes, &mut pos)?;
                let models = get_str_list(bytes, &mut pos)?;
                let subunits = get_str_set(bytes, &mut pos)?;
                let ideologies = get_str_set(bytes, &mut pos)?;
                let cultures = get_str_set(bytes, &mut pos)?;
                let limit_len = get_u32(bytes, &mut pos)? as usize;
                let mut limit = Vec::with_capacity(limit_len.min(1024));
                for _ in 0..limit_len {
                    limit.push(get_item(bytes, &mut pos)?);
                }
                let file = get_str(bytes, &mut pos)?;
                pools.push(Pool {
                    id,
                    weight,
                    models_weight,
                    icons_weight,
                    icons,
                    models,
                    subunits,
                    ideologies,
                    cultures,
                    limit,
                    file,
                });
            }
            eqs.insert(eq, pools);
        }
        buckets.insert(bucket, eqs);
    }
    if pos != bytes.len() {
        return None;
    }
    Some((buckets, pool_count))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        Names {
            countries: ["GER", "EN2"].map(str::to_owned).into(),
            continents: ["europe"].map(str::to_owned).into(),
        }
    }

    #[test]
    fn equipment_pools_share_only_within_the_same_recorded_stack() {
        use content_reader_layers::content::{Generation, visual::fixtures::Machine};

        content_reader_script::test_game::enter();
        let _generation = Generation::enter();
        let machine = Machine::new("equipment-pool-sharing");
        for (layer, model) in [("base", "first"), ("mod", "second")] {
            machine.write(
                &format!("{layer}/gfx/interface/equipmentdesigner/graphic_db/pools.txt"),
                format!("default = {{ tank = {{ pool = {{ models = {{ {model} }} }} }} }}\nGER = {{ tank = {{ pool = {{ models = {{ country }} }} }} }}").as_bytes(),
            );
        }
        let base = machine.recorded(&["base"]);
        let modded = machine.recorded(&["base", "mod"]);
        let first = Content::load(&base, &names()).unwrap();
        let repeated = Content::load(&machine.recorded(&["base"]), &names()).unwrap();
        let second = Content::load(&modded, &names()).unwrap();
        let mut without_ger = names();
        without_ger.countries.remove("GER");
        let without_country_pool = Content::load(&base, &without_ger).unwrap();
        let pool = |content: &Content| content.models().next().unwrap().model.as_ptr();
        assert_eq!(first.models().next().unwrap().model, "first");
        assert_eq!(second.models().next().unwrap().model, "second");
        assert_eq!(pool(&first), pool(&repeated));
        assert_ne!(pool(&first), pool(&second));
        assert_eq!(first.models().count(), 2);
        assert_eq!(without_country_pool.models().count(), 1);
    }

    fn content(text: &[u8]) -> io::Result<Content> {
        let mut content = Content::default();
        let key_names = KeyNames {
            countries: [b"AAA".to_vec()].into(),
            ..KeyNames::default()
        };
        content.read_document(
            &document(text, &names(), Some(&key_names))?,
            &names(),
            "graphic_db/a.txt",
        )?;
        Ok(content)
    }

    fn enter_pool_test_tables() {
        use content_reader_script::{test_game, trigger_keys::Reader};
        use engine_executable::executable_tables::{self, Tables};
        static TABLES: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
        let tables = TABLES.get_or_init(|| {
            test_game::executable()
                .trigger("tag", 0, Reader::Assign, 0)
                .build()
        });
        executable_tables::enter(Some(*tables));
    }

    #[test]
    fn the_graphic_db_trigger_reader_keeps_content_names() {
        content_reader_script::test_game::enter();
        let key_names = KeyNames {
            countries: [b"EST".to_vec()].into(),
            ..KeyNames::default()
        };
        let items = document(
            b"default = { plane = { pool = { limit = { EST = { always = yes } } } } }",
            &names(),
            Some(&key_names),
        )
        .unwrap();
        let mut fields = items.as_slice();
        for key in ["default", "plane", "pool", "limit", "EST"] {
            assert_eq!(fields[0].key.as_deref(), Some(key.as_bytes()));
            fields = fields[0].value.items().unwrap();
        }
        assert_eq!(fields[0].key.as_deref(), Some(b"always".as_slice()));
        assert_eq!(fields[0].value.scalar(), Some(b"yes".as_slice()));
    }

    fn context<'a>(country: Option<&'a str>, factions: &'a [String]) -> Context<'a> {
        Context {
            equipment: "tank_1",
            archetype: Some("tank"),
            family: None,
            subunit: Some("light_armor"),
            ideology: Some("fascism"),
            culture: Some("western_european_gfx"),
            country,
            faction_tags: factions,
            capital_continent: Ok(Some("Europe")),
        }
    }

    #[test]
    fn aircraft_override_keeps_pool_visit_ties_and_reverse_strings() {
        content_reader_script::test_game::enter();
        let names = Names {
            countries: ["AAA".to_owned()].into(),
            continents: ["europe".to_owned()].into(),
        };
        let pools = Content::from_texts(
            &[br#"
            AAA = {
                plane_1 = {
                    pool = { models = { shared country_first } }
                    pool = { models = { country_last_a country_last_b } }
                }
                plane = { pool = { models = { country_archetype } } }
            }
            FACTION_BBB = {
                plane_1 = { pool = { models = { faction } } }
                family_1 = { pool = { models = { family_faction } } }
            }
            europe = { plane_1 = { pool = { models = { continent } } } }
            default = {
                plane_1 = { pool = { models_weight = 3 models = { highest } } }
                plane = { pool = { models = { default_archetype shared } } }
                family_1 = { pool = { models = { family_default } } }
            }
        "#],
            &names,
        )
        .unwrap();
        let factions = ["BBB".to_owned()];
        let context = Context {
            equipment: "plane_1",
            archetype: Some("plane"),
            family: Some(("family_1", Some("family"))),
            subunit: None,
            ideology: None,
            culture: None,
            country: Some("AAA"),
            faction_tags: &factions,
            capital_continent: Ok(Some("Europe")),
        };
        let visited = std::cell::RefCell::new(Vec::new());
        assert_eq!(
            pools.aircraft_override(&context, &|_: &str| Some(true), |name| {
                visited.borrow_mut().push(name.to_owned());
                false
            }),
            Ok(None)
        );
        assert_eq!(
            *visited.borrow(),
            [
                "highest",
                "country_last_b",
                "country_last_a",
                "country_first",
                "shared",
                "country_archetype",
                "faction",
                "continent",
                "shared",
                "default_archetype",
                "family_faction",
                "family_default"
            ]
        );
        assert_eq!(
            pools.aircraft_override(&context, &|_: &str| Some(true), |name| {
                ["country_last_a", "country_first", "family_default"].contains(&name)
            }),
            Ok(Some("country_last_a".to_owned()))
        );
    }

    #[test]
    fn aircraft_override_refuses_unknown_relevant_limits_before_selecting() {
        enter_pool_test_tables();
        let pools = content(
            br#"default = { tank = {
            pool = { models_weight = 3 models = { declared } }
            pool = { models = { unknown } limit = { has_dlc = unresolved } }
            pool = { sub_units = { other } models = { irrelevant } limit = { tag = GER } }
            pool = { icons = { irrelevant_icon } limit = { tag = GER } }
        } }"#,
        )
        .unwrap();
        let error = pools
            .aircraft_override(&context(None, &[]), &|_: &str| None, |_| {
                panic!("all relevant pool limits are decided before any entity lookup")
            })
            .unwrap_err();
        assert!(error.contains("graphic_db/a.txt"));
        assert!(error.contains("DLC availability is unknown for unresolved"));
        assert_eq!(
            pools.aircraft_override(&context(None, &[]), &|_: &str| Some(false), |name| {
                name == "declared"
            }),
            Ok(Some("declared".to_owned()))
        );
        let unknown_continent = Context {
            capital_continent: Err("continent capture unavailable"),
            ..context(Some("GER"), &[])
        };
        assert_eq!(
            pools.aircraft_override(&unknown_continent, &|_: &str| Some(false), |name| {
                name == "declared"
            }),
            Ok(Some("declared".to_owned()))
        );
        assert_eq!(
            pools
                .lookup_with_limits(&unknown_continent, &|_: &str| Some(false), |name| {
                    name == "declared"
                })
                .unwrap()
                .len(),
            1
        );
        let with_continent = content(
            br#"default = { tank = { pool = { models = { declared } } } }
            europe = { tank = { pool = { models = { european } } } }"#,
        )
        .unwrap();
        assert!(
            with_continent
                .aircraft_override(&unknown_continent, &|_: &str| Some(true), |_| true)
                .unwrap_err()
                .contains("continent capture unavailable")
        );
        assert!(
            with_continent
                .lookup_with_limits(&unknown_continent, &|_: &str| Some(true), |_| true)
                .unwrap_err()
                .contains("continent capture unavailable")
        );
    }

    #[test]
    fn buckets_accept_declared_tags_factions_and_continents_and_skip_the_rest() {
        content_reader_script::test_game::enter();
        let factions = ["EN2".to_owned()];
        let pools = content(
            br#"
            default = { tank = { pool = { models = { base_a base_b } } } }
            GER = { tank_1 = { pool = { models_weight = 3 models = { ger } } } }
            FACTION_EN2 = { tank = { pool = { weight = 2 models = { allied } } } }
            europe = { tank = { pool = { weight = 0.5 models = { continental } } } }
        "#,
        )
        .unwrap();
        let found = pools
            .lookup(&context(Some("GER"), &factions), |_| Some(true), |_| true)
            .unwrap();
        let entities: Vec<_> = found.iter().map(|c| c.entity.as_str()).collect();
        assert_eq!(
            entities,
            ["ger", "allied", "base_b", "base_a", "continental"]
        );
        let found = pools
            .lookup(&context(None, &[]), |_| Some(true), |_| true)
            .unwrap();
        assert_eq!(found.len(), 2);
        let pools = content(
            br#"
            ger = { tank = { pool = { models = { lower } } } }
            NOPE = { tank = { pool = { models = { nope } } } }
            FACTION_XX = { tank = { pool = { models = { short } } } }
            "default" = { tank = { pool = { models = { quoted } } } }
            africa = { tank = { pool = { models = { africa } } } }
            FACTION_XYZ = { tank = { pool = { models = { unknown_faction } } } }
        "#,
        )
        .unwrap();
        let found = pools
            .lookup(&context(Some("GER"), &factions), |_| Some(true), |_| true)
            .unwrap();
        let entities: Vec<_> = found.iter().map(|c| c.entity.as_str()).collect();
        assert_eq!(entities, ["lower"]);
    }

    #[test]
    fn filters_and_dlc_limits_decide_pools_and_unknown_predicates_fail() {
        enter_pool_test_tables();
        let pools = content(
            br#"
            default = { tank = {
                pool = { sub_units = { medium_armor } models = { wrong_unit } }
                pool = { ideologies = { FASCISM } cultures = { western_european_gfx } models = { right } }
                pool = { limit = { has_dlc = "No Step Back" } models = { dlc } }
                pool = { limit = { NOT = { has_dlc = "No Step Back" } } models = { no_dlc } }
                pool = { limit = { OR = { has_dlc = a has_dlc = "No Step Back" } } models = { either } }
            } }
        "#,
        )
        .unwrap();
        let found = pools
            .lookup(
                &context(None, &[]),
                |name| Some(name == "No Step Back"),
                |_| true,
            )
            .unwrap();
        let entities: BTreeSet<_> = found.iter().map(|c| c.entity.as_str()).collect();
        assert_eq!(entities, BTreeSet::from(["right", "dlc", "either"]));
        let unknown = pools.lookup(&context(None, &[]), |_| None, |_| true);
        assert!(unknown.unwrap_err().contains("DLC availability is unknown"));
        let scoped =
            content(b"default = { tank = { pool = { limit = { tag = GER } models = { x } } } }")
                .unwrap();
        let quoted = content(
            br#"default = { tank = { pool = { limit = { "has_dlc" = x } models = { q } } } }"#,
        )
        .unwrap();
        assert!(
            quoted
                .lookup(&context(None, &[]), |_| Some(true), |_| true)
                .unwrap_err()
                .contains("quoted")
        );
        assert!(
            scoped
                .lookup(&context(None, &[]), |_| Some(true), |_| true)
                .is_err()
        );
        let nested = content(
            b"default = { tank = { pool = { limit = { has_dlc = a OR = { has_dlc = b \
                AND = { NOT = { has_dlc = c tag = GER } } } } models = { x } } } }",
        )
        .unwrap();
        assert_eq!(
            nested.refusals(),
            [(
                "graphic_db/a.txt",
                "Default pool 1 of 1 for tank, limit OR[2] > AND[2] > NOT[1] > tag[2]: unsupported empty-scope predicate tag".to_owned()
            )]
        );
        assert!(
            content(b"default = { tank = { pool = { models = { x } } } }")
                .unwrap()
                .refusals()
                .is_empty()
        );
    }

    #[test]
    fn refusals_identify_each_pool_and_repeated_predicate() {
        enter_pool_test_tables();
        let pools = content(
            br#"
            default = { plane = {
                pool = { icons = { first } limit = { OR = {
                    AAA = { has_cosmetic_tag = costume }
                    AAA = { has_cosmetic_tag = costume }
                } } }
                pool = { icons = { second } limit = { OR = {
                    AAA = { has_cosmetic_tag = costume }
                    AAA = { has_cosmetic_tag = costume }
                } } }
            } }
        "#,
        )
        .unwrap();
        let refusals = pools.refusals();
        assert_eq!(refusals.len(), 4);
        let distinct: BTreeSet<_> = refusals.iter().map(|(_, message)| message).collect();
        assert_eq!(distinct.len(), 4);
        for ((file, message), (pool, child)) in
            refusals.iter().zip([(1, 1), (1, 2), (2, 1), (2, 2)])
        {
            assert_eq!(*file, "graphic_db/a.txt");
            assert_eq!(
                message,
                &format!(
                    "Default pool {pool} of 2 for plane, limit OR[1] > AAA[{child}]: unsupported empty-scope predicate AAA"
                )
            );
        }
    }

    #[test]
    fn limit_parse_failure_refusals_identify_the_pool() {
        enter_pool_test_tables();
        let mut pools = content(
            b"default = { plane = { \
                pool = { icons = { first } limit = { tag = AAA } } \
                pool = { icons = { second } limit = { tag = AAA } } } }",
        )
        .unwrap();
        for pool in Arc::make_mut(&mut pools.buckets)
            .get_mut(&Bucket::Default)
            .unwrap()
            .get_mut("plane")
            .unwrap()
        {
            pool.limit[0].key = None;
        }
        assert_eq!(
            pools.refusals(),
            [
                (
                    "graphic_db/a.txt",
                    "Default pool 1 of 2 for plane: unnamed equipment graphics entry".to_owned()
                ),
                (
                    "graphic_db/a.txt",
                    "Default pool 2 of 2 for plane: unnamed equipment graphics entry".to_owned()
                )
            ]
        );
    }

    #[test]
    fn duplicates_keep_their_first_entry_and_legacy_inserts_before_equals() {
        let mut candidates = Vec::new();
        for (entity, weight) in [("a", 5), ("b", 5), ("a", 9)] {
            insert(
                &mut candidates,
                Candidate {
                    entity: entity.into(),
                    weight,
                },
                true,
            );
        }
        insert_legacy(
            &mut candidates,
            Candidate {
                entity: "c".into(),
                weight: 5,
            },
        );
        let order: Vec<_> = candidates.iter().map(|c| c.entity.as_str()).collect();
        assert_eq!(order, ["c", "a", "b"]);
    }

    #[test]
    fn pools_follow_the_field_readers() {
        content_reader_script::test_game::enter();
        let pools = content(
            br#"
            @weight = 4
            default = {
                tank = {
                    pool = { weight = 0.1234567 models = { @weight fixed } }
                    pool = { weight = bad models_weight = x models = kept_out unknown = { a } }
                    other = { models = { skipped } }
                    pool = { models = { equal } }
                }
                tank_1 = scalar
            }
        "#,
        )
        .unwrap();
        let found = pools
            .lookup(&context(None, &[]), |_| Some(true), |_| true)
            .unwrap();
        let found: Vec<_> = found
            .iter()
            .map(|c| (c.entity.as_str(), c.weight))
            .collect();
        assert_eq!(
            found,
            [("equal", 100_000), ("fixed", 12_345), ("4", 12_345)]
        );
    }
    #[test]
    fn icons_come_from_pools_without_a_sub_unit_filter_by_icon_weight_last_first() {
        enter_pool_test_tables();
        let pools = content(
            br#"
            default = { tank = {
                pool = { weight = 5 icons = { low_a low_b } }
                pool = { sub_units = { light_armor } weight = 9 icons = { hq_only } }
                pool = { icons_weight = 7 weight = 1 icons = { high_a high_b missing } }
                pool = { models = { model_only } }
            } }
        "#,
        )
        .unwrap();
        let mut icon_context = context(None, &[]);
        icon_context.subunit = None;
        let exists = |name: &str| name != "missing";
        assert_eq!(
            pools.lookup_icon(&icon_context, |_| Some(true), exists),
            Ok(Some("high_b".to_owned()))
        );
        assert_eq!(
            pools.lookup_icon(
                &icon_context,
                |_| Some(true),
                |name| name.starts_with("low")
            ),
            Ok(Some("low_b".to_owned()))
        );
        let models = pools
            .lookup(&context(None, &[]), |_| Some(true), |_| true)
            .unwrap();
        assert_eq!(
            models.iter().map(|c| c.entity.as_str()).collect::<Vec<_>>(),
            ["model_only"]
        );
        let limited =
            content(b"default = { tank = { pool = { limit = { tag = GER } icons = { x } } } }")
                .unwrap();
        assert!(
            limited
                .lookup_icon(&icon_context, |_| Some(true), |_| true)
                .is_err()
        );
        assert!(
            limited
                .lookup(&context(None, &[]), |_| Some(true), |_| true)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn null_equipment_names_do_not_match_authored_empty_pools() {
        content_reader_script::test_game::enter();
        let pools = content(
            br#"default = {
                "" = { pool = { weight = 9 models = { null_model } icons = { null_icon } } }
                tank_1 = { pool = { models = { own_model } icons = { own_icon } } }
            }"#,
        )
        .unwrap();
        let mut null_archetype = context(None, &[]);
        null_archetype.archetype = None;
        null_archetype.subunit = None;
        assert_eq!(
            pools.lookup_icon(&null_archetype, |_| Some(true), |_| true),
            Ok(Some("own_icon".to_owned()))
        );
        let models = pools
            .lookup(&null_archetype, |_| Some(true), |_| true)
            .unwrap();
        assert_eq!(
            models
                .iter()
                .map(|model| model.entity.as_str())
                .collect::<Vec<_>>(),
            ["own_model"]
        );
        null_archetype.archetype = Some("");
        assert_eq!(
            pools.lookup_icon(&null_archetype, |_| Some(true), |_| true),
            Ok(Some("null_icon".to_owned()))
        );
        null_archetype.archetype = None;
        null_archetype.family = Some(("", None));
        assert_eq!(
            pools.lookup_icon(&null_archetype, |_| Some(true), |_| true),
            Ok(Some("null_icon".to_owned()))
        );
        null_archetype.family = None;
        null_archetype.equipment = "";
        assert_eq!(
            pools.lookup_icon(&null_archetype, |_| Some(true), |_| true),
            Ok(Some("null_icon".to_owned()))
        );
    }

    #[test]
    fn unknown_continent_still_picks_higher_or_tied_country_winner_and_refuses_lower() {
        enter_pool_test_tables();
        let pools = content(
            br#"
            GER = {
                tank_1 = {
                    pool = { weight = 10 models = { ger_model } icons = { GFX_ger_icon } }
                }
            }
            europe = {
                tank_1 = {
                    pool = { weight = 1 models = { eur_model } icons = { GFX_eur_icon } }
                }
            }
            default = {
                tank_1 = {
                    pool = { weight = 1 models = { def_model } icons = { GFX_def_icon } }
                }
            }
        "#,
        )
        .unwrap();
        let mut unknown = context(Some("GER"), &[]);
        unknown.capital_continent = Err("continent unknown");
        unknown.subunit = None;
        assert_eq!(
            pools.lookup_icon(&unknown, |_| Some(true), |_| true),
            Ok(Some("GFX_ger_icon".to_owned()))
        );
        assert_eq!(
            pools.aircraft_override(&unknown, &(|_: &str| Some(true)), |_| true),
            Ok(Some("ger_model".to_owned()))
        );
        assert_eq!(
            pools.lookup_icon(&unknown, |_| Some(true), |name| name != "GFX_ger_icon"),
            Err("continent unknown".to_owned())
        );
        assert_eq!(
            pools.aircraft_override(
                &unknown,
                &(|_: &str| Some(true)),
                |name| name != "ger_model"
            ),
            Err("continent unknown".to_owned())
        );
        assert_eq!(
            pools.lookup(&unknown, |_| Some(true), |_| true),
            Err("continent unknown".to_owned())
        );

        let tied = content(
            br#"
            GER = { tank_1 = { pool = { weight = 10 icons = { GFX_ger_icon } } } }
            europe = { tank_1 = { pool = { weight = 10 icons = { GFX_eur_icon } } } }
            default = { tank_1 = { pool = { weight = 10 icons = { GFX_def_icon } } } }
        "#,
        )
        .unwrap();
        assert_eq!(
            tied.lookup_icon(&unknown, |_| Some(true), |_| true),
            Ok(Some("GFX_ger_icon".to_owned()))
        );
        let mut other = context(Some("FRA"), &[]);
        other.capital_continent = Err("continent unknown");
        other.subunit = None;
        assert_eq!(
            tied.lookup_icon(&other, |_| Some(true), |_| true),
            Err("continent unknown".to_owned())
        );

        let high_default = content(
            br#"
            europe = { tank_1 = { pool = { weight = 10 icons = { GFX_eur_icon } } } }
            default = { tank_1 = { pool = { weight = 20 icons = { GFX_def_icon } } } }
        "#,
        )
        .unwrap();
        assert_eq!(
            high_default.lookup_icon(&other, |_| Some(true), |_| true),
            Ok(Some("GFX_def_icon".to_owned()))
        );

        let high_continent = content(
            br#"
            GER = { tank_1 = { pool = { weight = 10 icons = { GFX_ger_icon } } } }
            europe = { tank_1 = { pool = { weight = 20 icons = { GFX_eur_icon } } } }
        "#,
        )
        .unwrap();
        assert_eq!(
            high_continent.lookup_icon(&unknown, |_| Some(true), |_| true),
            Err("continent unknown".to_owned())
        );

        let shared_winner = content(
            br#"
            GER = { tank_1 = { pool = { weight = 10 models = { shared_model } icons = { GFX_shared_icon } } } }
            europe = { tank_1 = { pool = { weight = 20 models = { shared_model } icons = { GFX_shared_icon } } } }
        "#,
        )
        .unwrap();
        assert_eq!(
            shared_winner.lookup_icon(&unknown, |_| Some(true), |_| true),
            Ok(Some("GFX_shared_icon".to_owned()))
        );
        assert_eq!(
            shared_winner.aircraft_override(&unknown, &(|_: &str| Some(true)), |_| true),
            Ok(Some("shared_model".to_owned()))
        );
        assert_eq!(
            shared_winner.lookup_icon(&unknown, |_| Some(true), |_| false),
            Ok(None)
        );
        assert_eq!(
            shared_winner.aircraft_override(&unknown, &(|_: &str| Some(true)), |_| false),
            Ok(None)
        );

        let shared_prefix = content(
            br#"
            GER = { tank_1 = { pool = { weight = 10 icons = { GFX_ger_fallback GFX_shared_icon } } } }
            europe = { tank_1 = { pool = { weight = 20 icons = { GFX_eur_fallback GFX_shared_icon } } } }
        "#,
        )
        .unwrap();
        assert_eq!(
            shared_prefix.lookup_icon(&unknown, |_| Some(true), |_| true),
            Ok(Some("GFX_shared_icon".to_owned()))
        );
        assert_eq!(
            shared_prefix.lookup_icon(&unknown, |_| Some(true), |name| name != "GFX_shared_icon"),
            Err("continent unknown".to_owned())
        );

        let missing_continent_asset = content(
            br#"
            GER = { tank_1 = { pool = { weight = 10 models = { shared_model } icons = { GFX_shared } } } }
            europe = { tank_1 = { pool = { weight = 20 models = { europe_model } icons = { GFX_europe } } } }
        "#,
        )
        .unwrap();
        assert_eq!(
            missing_continent_asset.lookup_icon(&unknown, |_| Some(true), |name| name == "GFX_shared"),
            Ok(Some("GFX_shared".to_owned()))
        );
        assert_eq!(
            missing_continent_asset.aircraft_override(
                &unknown,
                &(|_: &str| Some(true)),
                |name| name == "shared_model"
            ),
            Ok(Some("shared_model".to_owned()))
        );
        assert_eq!(
            missing_continent_asset.lookup_icon(&unknown, |_| Some(true), |_| true),
            Err("continent unknown".to_owned())
        );
        assert_eq!(
            missing_continent_asset.aircraft_override(&unknown, &(|_: &str| Some(true)), |_| true),
            Err("continent unknown".to_owned())
        );
        assert_eq!(
            missing_continent_asset.lookup_icon(&unknown, |_| Some(true), |_| false),
            Ok(None)
        );
        assert_eq!(
            missing_continent_asset.aircraft_override(&unknown, &(|_: &str| Some(true)), |_| false),
            Ok(None)
        );
    }

    #[test]
    fn two_files_assign_distinct_pool_ids_for_opposite_limits() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        content_reader_script::test_game::enter();
        let unique = format!(
            "bp-eq-gfx-pool-ids-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(unique);
        let dir = root.join("gfx/interface/equipmentdesigner/graphic_db");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("00_first.txt"),
            br#"
            GER = {
                tank_1 = {
                    pool = {
                        limit = { has_dlc = "dlc_a" }
                        models = { model_a }
                    }
                }
            }
            "#,
        )
        .unwrap();
        std::fs::write(
            dir.join("01_second.txt"),
            br#"
            GER = {
                tank_1 = {
                    pool = {
                        limit = { has_dlc = "dlc_b" }
                        models = { model_b }
                    }
                }
            }
            "#,
        )
        .unwrap();
        let layers = ResolvedLayers::from_folders(&[(root.as_path(), &[][..])]).unwrap();
        let names = Names {
            countries: ["GER".to_owned()].into(),
            continents: Default::default(),
        };
        let loaded = Content::load(&layers, &names).unwrap();
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(loaded.pool_count, 2);
        let pools = loaded
            .buckets
            .get(&Bucket::Country("GER".to_owned()))
            .and_then(|eqs| eqs.get("tank_1"))
            .expect("merged tank_1 pools");
        assert_eq!(pools.len(), 2);
        assert_ne!(pools[0].id, pools[1].id);
        assert_eq!(pools[0].id, 0);
        assert_eq!(pools[1].id, 1);
    }
}
