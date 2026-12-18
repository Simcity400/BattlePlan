use std::{
    collections::{BTreeMap, HashMap},
    io,
    sync::{Arc, Mutex, OnceLock, PoisonError, RwLock},
};

use content_reader_script::{
    native::{self, Kind, Misread, Shape},
    triggers::{Bodies, Body},
};
use crate::{
    ResolvedLayers,
    key_names::KeyNames,
    parser::{
        self, Item,
    },
    script_files,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Top,
    Localization,
    Text,
    RandomList,
    Member,
    Trigger(content_reader_script::trigger_grammar::Node),
}

struct File {
    entries: Vec<(Vec<u8>, Entry)>,
    misreads: Vec<Misread>,
    unknown: Option<Misread>,
}

struct Parsed {
    items: Vec<Item>,
    item_spans: Vec<(usize, usize)>,
    has_variables: bool,
    known: usize,
    misreads: Vec<Misread>,
    unknown: Option<Misread>,
}

fn read_file(input: &[u8], names: &KeyNames) -> File {
    read_file_opt(input, Some(names)).0
}

fn read_file_opt(input: &[u8], names: Option<&KeyNames>) -> (File, bool) {
    let (parsed, needs_names) = parse_with_opt(input, names, false);
    let items = &parsed.items[..parsed.known];
    let bodies = Bodies::new(items);
    (
        File {
            entries: items
                .iter()
                .map(|item| (name(item), entry(item, &bodies)))
                .collect(),
            misreads: parsed.misreads,
            unknown: parsed.unknown,
        },
        needs_names,
    )
}

enum IndexedFile {
    Lazy {
        spans: Vec<(Vec<u8>, usize, usize)>,
    },
    Eager(File),
}

fn index_file(input: &[u8], names: &KeyNames) -> IndexedFile {
    index_file_opt(input, Some(names)).0
}

fn index_file_opt(input: &[u8], names: Option<&KeyNames>) -> (IndexedFile, bool) {
    let (parsed, needs_names) = parse_with_opt(input, names, true);
    if needs_names && names.is_none() {
        return (IndexedFile::Lazy { spans: Vec::new() }, true);
    }
    if !parsed.misreads.is_empty()
        || parsed.unknown.is_some()
        || parsed.has_variables
        || parsed.item_spans.len() != parsed.items.len()
        || parsed.item_spans.iter().any(|&(start, end)| start > end || end > input.len())
    {
        let (file, more) = read_file_opt(input, names);
        return (IndexedFile::Eager(file), needs_names || more);
    }
    let spans = parsed.items[..parsed.known]
        .iter()
        .zip(&parsed.item_spans[..parsed.known])
        .map(|(item, &(start, end))| (name(item), start, end))
        .collect();
    (IndexedFile::Lazy { spans }, needs_names)
}

fn parse_with_opt(input: &[u8], names: Option<&KeyNames>, discard_triggers: bool) -> (Parsed, bool) {
    let mut entries = 0;
    let mut holds = false;
    let mut untraced: Option<(usize, Misread)> = None;
    let mut shaper = content_reader_script::trigger_grammar::Shaper::new(names);
    let mut needs_names = false;
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::Top),
        names,
        &mut |node, field| match node {
            Node::Top => {
                entries += 1;
                Shape::Object(Node::Localization)
            }
            Node::Localization => {
                if field.keyword_is("name") {
                    Shape::One
                } else if field.keyword_is("text") {
                    holds = false;
                    if discard_triggers {
                        Shape::DiscardBody(Node::Text)
                    } else {
                        Shape::Object(Node::Text)
                    }
                } else {
                    Shape::Skip
                }
            }
            Node::Text => {
                if field.keyword_is("localization_key") {
                    if holds {
                        Shape::Skip
                    } else {
                        holds = true;
                        if discard_triggers {
                            Shape::Skip
                        } else {
                            Shape::One
                        }
                    }
                } else if field.keyword_is("random_list") {
                    if holds {
                        Shape::Skip
                    } else {
                        holds = true;
                        if discard_triggers {
                            Shape::DiscardBody(Node::RandomList)
                        } else {
                            Shape::Object(Node::RandomList)
                        }
                    }
                } else if field.keyword_is("trigger") {
                    let target = Node::Trigger(content_reader_script::trigger_grammar::Node::Trigger);
                    if discard_triggers {
                        Shape::DiscardBody(target)
                    } else {
                        Shape::Body(target)
                    }
                } else {
                    Shape::Skip
                }
            }
            Node::RandomList
                if field.key.kind == Kind::Bare && parser::number_token(&field.key.text, false) =>
            {
                if discard_triggers {
                    Shape::DiscardBody(Node::Member)
                } else {
                    Shape::Object(Node::Member)
                }
            }
            Node::RandomList if field.keyword_is("seed") => {
                if discard_triggers {
                    Shape::Skip
                } else {
                    Shape::One
                }
            }
            Node::RandomList => Shape::Skip,
            Node::Member => {
                if field.keyword_is("localization_key") {
                    if field.opens() {
                        untraced.get_or_insert_with(|| {
                            (
                                entries - 1,
                                Misread {
                                    kind: crate::DiagnosticKind::Unsettled,
                                    count: None,
                                    line: field.key.line,
                                    what: "a random list member's `localization_key` block, whose bound localisation reader is unsupported".into(),
                                },
                            )
                        });
                        Shape::SkipIfOpen
                    } else if discard_triggers {
                        Shape::Skip
                    } else {
                        Shape::One
                    }
                } else if field.keyword_is("modifier") {
                    let target = Node::Trigger(content_reader_script::trigger_grammar::Node::Modifier);
                    if discard_triggers {
                        Shape::DiscardBody(target)
                    } else {
                        Shape::Body(target)
                    }
                } else {
                    Shape::Skip
                }
            }
            Node::Trigger(node) => {
                if names.is_none()
                    && (!discard_triggers
                        || matches!(
                            node,
                            content_reader_script::trigger_grammar::Node::Limit(_)
                                | content_reader_script::trigger_grammar::Node::Class(..)
                        )
                        || field.opens()
                        || field.skips_block())
                    && shaper.needs_names(node, field)
                {
                    needs_names = true;
                }
                shaper.shape(node, field).map(Node::Trigger)
            }
        },
    );
    let (known, unknown, misreads) = match (untraced, read.unsettled) {
        (Some((entry, unknown)), _) => {
            let misreads = read
                .misreads
                .into_iter()
                .filter(|misread| misread.line < unknown.line)
                .collect();
            (entry, Some(unknown), misreads)
        }
        (None, Some(unsettled)) => (
            read.items.len().saturating_sub(1),
            Some(unsettled),
            read.misreads,
        ),
        (None, None) => (read.items.len(), None, read.misreads),
    };
    (
        Parsed {
            items: read.items,
            item_spans: read.item_spans,
            has_variables: read.has_variables,
            known,
            misreads,
            unknown,
        },
        needs_names,
    )
}

fn name(item: &Item) -> Vec<u8> {
    item.value
        .items()
        .and_then(|fields| fields.iter().rev().find(|field| field.keyword_is("name")))
        .and_then(|field| field.value.read_string())
        .unwrap_or_default()
        .to_vec()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub texts: Vec<Text>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub value: Option<TextValue>,
    pub trigger: Body,
    pub trigger_present: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextValue {
    Key(Vec<u8>),
    RandomList(RandomList),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RandomList {
    pub seed: Vec<Item>,
    pub members: Vec<RandomMember>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RandomMember {
    pub weight: i64,
    pub modifiers: Vec<Body>,
    pub key: Vec<u8>,
}

fn random_list(item: &Item, bodies: &Bodies<'_>) -> RandomList {
    let mut list = RandomList::default();
    for field in item.value.items().unwrap_or_default() {
        if field.keyword_is("seed") {
            list.seed.push(field.clone());
        } else if !field.key_quoted
            && field
                .key
                .as_deref()
                .is_some_and(|key| parser::number_token(key, false))
        {
            let fields = field.value.items().unwrap_or_default();
            list.members.push(RandomMember {
                weight: i64::from(crate::fixed5::decimal_i32(field.key.as_deref().unwrap()))
                    * 100_000,
                modifiers: fields
                    .iter()
                    .filter(|f| f.keyword_is("modifier"))
                    .map(|f| bodies.body(f.value.items().unwrap_or_default()))
                    .collect(),
                key: fields
                    .iter()
                    .rev()
                    .find(|f| f.keyword_is("localization_key"))
                    .and_then(|f| f.value.scalar())
                    .unwrap_or_default()
                    .to_vec(),
            });
        }
    }
    list
}

fn entry(item: &Item, bodies: &Bodies<'_>) -> Entry {
    let mut texts = Vec::new();
    for text in item
        .value
        .items()
        .unwrap_or_default()
        .iter()
        .filter(|f| f.keyword_is("text"))
    {
        let mut value = None;
        let mut trigger = None;
        let mut trigger_present = false;
        for field in text.value.items().unwrap_or_default() {
            if field.keyword_is("localization_key") && value.is_none() {
                value = Some(TextValue::Key(
                    field.value.scalar().unwrap_or_default().to_vec(),
                ));
            } else if field.keyword_is("random_list") && value.is_none() {
                value = Some(TextValue::RandomList(random_list(field, bodies)));
            } else if field.keyword_is("trigger") {
                trigger_present = true;
                trigger = Some(field.value.items().unwrap_or_default());
            }
        }
        texts.push(Text {
            value,
            trigger: bodies.body(trigger.unwrap_or_default()),
            trigger_present,
        });
    }
    texts.shrink_to_fit();
    Entry { texts }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub entries: BTreeMap<Vec<u8>, Entry>,
    pub unknown: Vec<String>,
    pub warnings: Vec<crate::Diagnostic>,
    defined_in: BTreeMap<Vec<u8>, usize>,
    unknown_in: Vec<usize>,
}

impl Names {
    pub fn uncertain(&self, name: &[u8]) -> Option<String> {
        let defined = self.defined_in.get(name).copied();
        let unknown: Vec<&str> = self
            .unknown
            .iter()
            .zip(&self.unknown_in)
            .filter(|&(_, &file)| defined.is_none_or(|defined| file >= defined))
            .map(|(unknown, _)| unknown.as_str())
            .collect();
        (!unknown.is_empty()).then(|| unknown.join("; "))
    }
}

pub fn names(layers: &ResolvedLayers, source: content_reader_script::key_names::KeyNamesSource<'_, ResolvedLayers>) -> io::Result<Names> {
    let paths = script_files::paths(layers, "common/scripted_localisation/", Some(".txt"))?;
    let key_names = source(layers)?;
    let raw: Vec<io::Result<(usize, content_reader_layers::content::Bytes, String)>> =
        content_reader_layers::parallel::map(
            &(0..paths.len()).collect::<Vec<_>>(),
            |&index| {
                let path = &paths[index];
                Ok((index, path.read(layers)?, path.to_string()))
            },
        );
    let mut loaded: Vec<(usize, content_reader_layers::content::Bytes, String)> =
        raw.into_iter().collect::<io::Result<_>>()?;
    loaded.sort_unstable_by(|a, b| b.1.len().cmp(&a.1.len()));
    let parsed: Vec<(usize, File, String)> =
        content_reader_layers::parallel::map(&loaded, |(index, bytes, path)| {
            (*index, read_file(bytes, &key_names), path.clone())
        });
    let mut ordered: Vec<Option<(File, String)>> = Vec::with_capacity(paths.len());
    ordered.resize_with(paths.len(), || None);
    for (index, file, path) in parsed {
        ordered[index] = Some((file, path));
    }
    let mut names = Names::default();
    for (index, item) in ordered.into_iter().enumerate() {
        let (file, path) = item.expect("every scripted localisation file is parsed");
        names.warnings.extend(file.misreads.iter().map(|misread| {
            (
                misread.kind,
                format!("Scripted localisation in {path}: {misread}."),
            )
        }));
        if let Some(unknown) = &file.unknown {
            let unknown = format!("{path} is unknown from {unknown}");
            names.warnings.push((
                crate::DiagnosticKind::Unsettled,
                format!(
                    "Scripted localisation in {unknown}; a name defined in the rest of it is unknown."
                ),
            ));
            names.unknown.push(unknown);
            names.unknown_in.push(index);
        }
        for (name, entry) in file.entries {
            names.defined_in.insert(name.clone(), index);
            names.entries.insert(name, entry);
        }
    }
    Ok(names)
}

#[derive(Clone)]
enum LazySource {
    Bytes(content_reader_layers::content::Bytes),
    Path(script_files::ScriptPath),
}

enum OnDemandFile {
    Lazy(HashMap<Vec<u8>, (usize, usize)>),
    Eager {
        entries: HashMap<Vec<u8>, Arc<Entry>>,
        unknown: Option<String>,
    },
    Unreadable(String),
}

impl OnDemandFile {
    fn contains(&self, name: &[u8]) -> bool {
        match self {
            Self::Lazy(spans) => spans.contains_key(name),
            Self::Eager { entries, .. } => entries.contains_key(name),
            Self::Unreadable(_) => false,
        }
    }

    fn unknown(&self) -> Option<&str> {
        match self {
            Self::Lazy(_) => None,
            Self::Eager { unknown, .. } => unknown.as_deref(),
            Self::Unreadable(reason) => Some(reason.as_str()),
        }
    }

    fn unreadable(&self) -> bool {
        matches!(self, Self::Unreadable(_))
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    let Some(&first) = needle.first() else {
        return true;
    };
    if needle.len() > haystack.len() {
        return false;
    }
    let last = haystack.len() - needle.len();
    let mut i = 0;
    while i <= last {
        if haystack[i] == first && &haystack[i..i + needle.len()] == needle {
            return true;
        }
        i += 1;
    }
    false
}

struct OnDemand {
    paths: Vec<script_files::ScriptPath>,
    layers: ResolvedLayers,
    trigger_source: content_reader_script::key_names::TriggerNamesRead<ResolvedLayers>,
    tables: Option<content_reader_script::ExecutableTables>,
    trigger_names: OnceLock<Option<Arc<KeyNames>>>,
    files: Mutex<Vec<Option<Arc<OnDemandFile>>>>,
}

fn split_top_level_chunks(bytes: &[u8], max_chunks: usize) -> Option<Vec<(usize, usize)>> {
    if bytes.len() < 256 * 1024 || max_chunks <= 1 || bytes.contains(&b'@') {
        return None;
    }
    let target = (bytes.len() / max_chunks).max(128 * 1024);
    let mut chunks = Vec::with_capacity(max_chunks);
    let mut start = 0usize;
    let mut depth: u32 = 0;
    let mut seen_block = false;
    let mut i = 0usize;
    let len = bytes.len();
    while i < len {
        let b = bytes[i];
        if b == b'#' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'"' {
            i += 1;
            while i < len {
                let c = bytes[i];
                if c == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if c == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'{' {
            depth = depth.saturating_add(1);
            seen_block = true;
        } else if b == b'}' {
            if depth == 0 {
                return None;
            }
            depth -= 1;
            if depth == 0 && seen_block && (i + 1 - start) >= target {
                chunks.push((start, i + 1));
                start = i + 1;
                seen_block = false;
            }
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    if start < len {
        chunks.push((start, len));
    }
    (chunks.len() > 1).then_some(chunks)
}

fn index_file_parallel_opt(
    bytes: &[u8],
    tables: Option<content_reader_script::ExecutableTables>,
    trigger_names: impl FnOnce() -> Option<Arc<KeyNames>>,
) -> Option<IndexedFile> {
    let ranges = split_top_level_chunks(bytes, 16)?;
    let mut results: Vec<(usize, usize, IndexedFile, bool)> = content_reader_layers::parallel::map(&ranges, |&(start, end)| {
        let (res, needs) = content_reader_script::scope_tables(tables.clone(), || {
            index_file_opt(&bytes[start..end], None)
        });
        (start, end, res, needs)
    });
    if results.iter().any(|(_, _, _, needs)| *needs) {
        let names = trigger_names()?;
        let retry_indices: Vec<usize> = results
            .iter()
            .enumerate()
            .filter_map(|(i, (_, _, _, needs))| needs.then_some(i))
            .collect();
        let retried: Vec<(usize, IndexedFile)> = content_reader_layers::parallel::map(&retry_indices, |&i| {
            let (start, end, _, _) = results[i];
            let res = content_reader_script::scope_tables(tables.clone(), || {
                index_file(&bytes[start..end], &names)
            });
            (i, res)
        });
        for (i, res) in retried {
            results[i].2 = res;
            results[i].3 = false;
        }
    }
    if results.iter().any(|(_, _, res, _)| !matches!(res, IndexedFile::Lazy { .. })) {
        return None;
    }
    let total: usize = results
        .iter()
        .map(|(_, _, res, _)| match res {
            IndexedFile::Lazy { spans } => spans.len(),
            IndexedFile::Eager(_) => 0,
        })
        .sum();
    let mut merged = Vec::with_capacity(total);
    for (offset, _, res, _) in results {
        if let IndexedFile::Lazy { spans } = res {
            for (name, s, e) in spans {
                merged.push((name, offset + s, offset + e));
            }
        }
    }
    Some(IndexedFile::Lazy { spans: merged })
}

fn encode_lazy_spans(spans: &[(Vec<u8>, usize, usize)]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(spans.len() * 40 + 8);
    out.extend((spans.len() as u64).to_le_bytes());
    for (name, start, end) in spans {
        out.extend(u32::try_from(name.len()).ok()?.to_le_bytes());
        out.extend_from_slice(name);
        out.extend(u32::try_from(*start).ok()?.to_le_bytes());
        out.extend(u32::try_from(*end).ok()?.to_le_bytes());
    }
    Some(out)
}

fn decode_lazy_spans(bytes: &[u8]) -> Option<HashMap<Vec<u8>, (usize, usize)>> {
    if bytes.len() < 8 {
        return None;
    }
    let count = usize::try_from(u64::from_le_bytes(bytes[0..8].try_into().ok()?)).ok()?;
    let mut at = 8usize;
    let mut map = HashMap::with_capacity(count);
    for _ in 0..count {
        let len = usize::try_from(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?)).ok()?;
        at += 4;
        let name = bytes.get(at..at + len)?.to_vec();
        at += len;
        let start = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4;
        let end = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4;
        map.insert(name, (start, end));
    }
    (at == bytes.len()).then_some(map)
}

impl OnDemand {
    fn trigger_names(&self) -> Option<Arc<KeyNames>> {
        self.trigger_names
            .get_or_init(|| (self.trigger_source)(&self.layers).ok())
            .as_ref()
            .map(Arc::clone)
    }

    fn index_at(&self, index: usize) -> Option<Arc<OnDemandFile>> {
        self.index_at_with_prefetched(index, None, true)
    }

    fn index_at_with_prefetched(
        &self,
        index: usize,
        prefetched: Option<(
            content_reader_layers::content::Bytes,
            content_reader_layers::disk_cache::Witnesses,
        )>,
        release_after: bool,
    ) -> Option<Arc<OnDemandFile>> {
        {
            let guard = self.files.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(file) = guard.get(index).and_then(Option::as_ref) {
                return Some(Arc::clone(file));
            }
        }
        let path = self.paths.get(index)?;
        let path_str = path.to_string();
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("scripted_loc_spans/v1");
        hasher.update_fixed(&self.layers.context_digest());
        hasher.update_str(&path_str);
        let key = hasher.finish();
        let cache_name = format!("spans_{index:04}");
        if let Some(map) = self.layers.cached_entry("scripted_loc", &cache_name, 1, key, |bytes, at| {
            decode_lazy_spans(&bytes[at..])
        }) {
            let built = Arc::new(OnDemandFile::Lazy(map));
            let mut guard = self.files.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(slot) = guard.get_mut(index) {
                return Some(Arc::clone(slot.get_or_insert_with(|| Arc::clone(&built))));
            }
            return Some(built);
        }
        let (bytes, witnesses) = match prefetched {
            Some(pair) => pair,
            None => {
                let (bytes_res, witnesses) = self.layers.witnessed(|layers| path.read(layers));
                match bytes_res {
                    Ok(bytes) => (bytes, witnesses),
                    Err(err) => {
                        let built = Arc::new(OnDemandFile::Unreadable(format!("{path_str}: {err}")));
                        let mut guard = self.files.lock().unwrap_or_else(PoisonError::into_inner);
                        if let Some(slot) = guard.get_mut(index) {
                            return Some(Arc::clone(slot.get_or_insert_with(|| Arc::clone(&built))));
                        }
                        return Some(built);
                    }
                }
            }
        };
        let indexed = if let Some(fast) = index_file_parallel_opt(&bytes, self.tables.clone(), || self.trigger_names()) {
            fast
        } else {
            content_reader_script::scope_tables(self.tables.clone(), || {
                let (first, needs_names) = index_file_opt(&bytes, None);
                if needs_names {
                    if let Some(names) = self.trigger_names() {
                        index_file(&bytes, &names)
                    } else {
                        first
                    }
                } else {
                    first
                }
            })
        };
        let _ = release_after;
        let built = Arc::new(match indexed {
            IndexedFile::Lazy { spans } => {
                if let Some(cache_path) = self.layers.cache_entry_path("scripted_loc", &cache_name) {
                    let mut map = HashMap::with_capacity(spans.len());
                    for (name, start, end) in &spans {
                        map.insert(name.clone(), (*start, *end));
                    }
                    content_reader_layers::disk_cache::write_witnessed_lazy(
                        cache_path,
                        1,
                        key,
                        witnesses,
                        move || encode_lazy_spans(&spans),
                    );
                    OnDemandFile::Lazy(map)
                } else {
                    let mut map = HashMap::with_capacity(spans.len());
                    for (name, start, end) in spans {
                        map.insert(name, (start, end));
                    }
                    OnDemandFile::Lazy(map)
                }
            }
            IndexedFile::Eager(file) => {
                let unknown = file
                    .unknown
                    .as_ref()
                    .map(|u| format!("{path_str} is unknown from {u}"));
                let mut entries = HashMap::with_capacity(file.entries.len());
                for (name, entry) in file.entries {
                    entries.insert(name, Arc::new(entry));
                }
                OnDemandFile::Eager { entries, unknown }
            }
        });
        let mut guard = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = guard.get_mut(index) {
            return Some(Arc::clone(slot.get_or_insert_with(|| Arc::clone(&built))));
        }
        Some(built)
    }

    fn load_cached_index(&self, index: usize) -> Option<Arc<OnDemandFile>> {
        {
            let guard = self.files.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(file) = guard.get(index).and_then(Option::as_ref) {
                return Some(Arc::clone(file));
            }
        }
        let path = self.paths.get(index)?;
        let path_str = path.to_string();
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("scripted_loc_spans/v1");
        hasher.update_fixed(&self.layers.context_digest());
        hasher.update_str(&path_str);
        let key = hasher.finish();
        let cache_name = format!("spans_{index:04}");
        let map = self.layers.cached_entry("scripted_loc", &cache_name, 1, key, |bytes, at| {
            decode_lazy_spans(&bytes[at..])
        })?;
        let built = Arc::new(OnDemandFile::Lazy(map));
        let mut guard = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = guard.get_mut(index) {
            return Some(Arc::clone(slot.get_or_insert_with(|| Arc::clone(&built))));
        }
        Some(built)
    }

    fn locate(&self, name: &[u8]) -> (Option<usize>, Option<String>) {
        let mut cursor = self.paths.len();
        let mut defined = None;
        let mut unknowns_rev: Vec<String> = Vec::new();
        while cursor > 0 {
            let idx = cursor - 1;
            if let Some(file) = self.load_cached_index(idx) {
                if let Some(u) = file.unknown() {
                    unknowns_rev.push(u.to_owned());
                }
                if file.unreadable() {
                    break;
                }
                if file.contains(name) {
                    defined = Some(idx);
                    break;
                }
                cursor -= 1;
                continue;
            }
            const SCAN_BATCH: usize = 16;
            enum ScannedEntry {
                Indexed(IndexedFile, Option<content_reader_layers::disk_cache::Witnesses>),
                NeedsNames(
                    content_reader_layers::content::Bytes,
                    content_reader_layers::disk_cache::Witnesses,
                ),
                Unreadable(String),
            }
            let mut floor = 0usize;
            let mut scan_hi = idx + 1;
            let mut prefetched_map: HashMap<usize, ScannedEntry> = HashMap::new();
            while scan_hi > 0 {
                let scan_lo = scan_hi.saturating_sub(SCAN_BATCH);
                let batch_len = scan_hi - scan_lo;
                let mut results: Vec<(bool, Option<ScannedEntry>)> =
                    (0..batch_len).map(|_| (false, None)).collect();
                let mut to_read: Vec<(usize, usize, Vec<u8>)> = Vec::with_capacity(batch_len);
                for offset in 0..batch_len {
                    let i = scan_lo + offset;
                    if let Some(f) = self.load_cached_index(i) {
                        results[offset].0 = f.unreadable() || f.contains(name);
                    } else if let Some(path) = self.paths.get(i) {
                        to_read.push((offset, i, path.as_bytes().to_vec()));
                    }
                }
                if !to_read.is_empty() {
                    let raw_paths: Vec<&[u8]> = to_read.iter().map(|(_, _, p)| p.as_slice()).collect();
                    let tables = &self.tables;
                    let (batch_res, batch_witnesses) = self.layers.witnessed(|layers| {
                        layers.scan_paths_uncovered_indexed(&raw_paths, |_, bytes| {
                            let hit = contains_bytes(bytes, name);
                            let indexed = content_reader_script::scope_tables(tables.clone(), || {
                                if let Some(Some(key_names)) = self.trigger_names.get() {
                                    index_file(bytes, key_names)
                                } else {
                                    let (first, needs_names) = index_file_opt(bytes, None);
                                    if needs_names {
                                        if let Some(key_names) = self.trigger_names() {
                                            index_file(bytes, &key_names)
                                        } else {
                                            first
                                        }
                                    } else {
                                        first
                                    }
                                }
                            });
                            (hit, indexed)
                        })
                    });
                    if let Ok(scanned) = batch_res {
                        let mut by_path = batch_witnesses.split_by_lower_path();
                        for ((offset, _, raw_p), (hit, indexed)) in to_read.into_iter().zip(scanned) {
                            let w = by_path.remove(&raw_p.to_ascii_lowercase());
                            results[offset] = (hit, Some(ScannedEntry::Indexed(indexed, w)));
                        }
                    } else {
                        let fallback: Vec<(usize, bool, Option<ScannedEntry>)> =
                            content_reader_layers::parallel::map(&to_read, |&(offset, i, _)| {
                                let Some(path) = self.paths.get(i) else {
                                    return (offset, false, None);
                                };
                                let (bytes_res, witnesses) =
                                    self.layers.witnessed(|layers| path.read(layers));
                                match bytes_res {
                                    Ok(bytes) => {
                                        let hit = contains_bytes(&bytes, name);
                                        (offset, hit, Some(ScannedEntry::NeedsNames(bytes, witnesses)))
                                    }
                                    Err(err) => (
                                        offset,
                                        true,
                                        Some(ScannedEntry::Unreadable(format!("{path}: {err}"))),
                                    ),
                                }
                            });
                        for (offset, hit, pre) in fallback {
                            results[offset] = (hit, pre);
                        }
                    }
                }
                let hit_pos = results.iter().rposition(|(h, _)| *h);
                let keep_from = hit_pos.unwrap_or(0);
                for (offset, (_, pre)) in results.into_iter().enumerate() {
                    if offset >= keep_from
                        && let Some(entry) = pre
                    {
                        prefetched_map.insert(scan_lo + offset, entry);
                    }
                }
                if let Some(pos) = hit_pos {
                    floor = scan_lo + pos;
                    break;
                }
                scan_hi = scan_lo;
            }
            let mut to_index: Vec<(
                usize,
                Option<(
                    content_reader_layers::content::Bytes,
                    content_reader_layers::disk_cache::Witnesses,
                )>,
            )> = Vec::new();
            let mut ready_indexed: Vec<(usize, Arc<OnDemandFile>)> = Vec::new();
            let unindexed: Vec<usize> = {
                let guard = self.files.lock().unwrap_or_else(PoisonError::into_inner);
                (floor..=idx)
                    .filter(|&i| guard.get(i).is_some_and(Option::is_none))
                    .collect()
            };
            for i in unindexed {
                match prefetched_map.remove(&i) {
                    Some(ScannedEntry::Indexed(indexed, witnesses_opt)) => {
                        let Some(path) = self.paths.get(i) else { continue };
                        let path_str = path.to_string();
                        let built = Arc::new(match indexed {
                            IndexedFile::Lazy { spans } => {
                                let cache_name = format!("spans_{i:04}");
                                if let (Some(witnesses), Some(cache_path)) = (
                                    witnesses_opt,
                                    self.layers.cache_entry_path("scripted_loc", &cache_name),
                                ) {
                                    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
                                    hasher.update_str("scripted_loc_spans/v1");
                                    hasher.update_fixed(&self.layers.context_digest());
                                    hasher.update_str(&path_str);
                                    let key = hasher.finish();
                                    let mut map = HashMap::with_capacity(spans.len());
                                    for (name, start, end) in &spans {
                                        map.insert(name.clone(), (*start, *end));
                                    }
                                    content_reader_layers::disk_cache::write_witnessed_lazy(
                                        cache_path,
                                        1,
                                        key,
                                        witnesses,
                                        move || encode_lazy_spans(&spans),
                                    );
                                    OnDemandFile::Lazy(map)
                                } else {
                                    let mut map = HashMap::with_capacity(spans.len());
                                    for (name, start, end) in spans {
                                        map.insert(name, (start, end));
                                    }
                                    OnDemandFile::Lazy(map)
                                }
                            }
                            IndexedFile::Eager(file) => {
                                let unknown = file
                                    .unknown
                                    .as_ref()
                                    .map(|u| format!("{path_str} is unknown from {u}"));
                                let mut entries = HashMap::with_capacity(file.entries.len());
                                for (name, entry) in file.entries {
                                    entries.insert(name, Arc::new(entry));
                                }
                                OnDemandFile::Eager { entries, unknown }
                            }
                        });
                        ready_indexed.push((i, built));
                    }
                    Some(ScannedEntry::NeedsNames(bytes, witnesses)) => {
                        to_index.push((i, Some((bytes, witnesses))));
                    }
                    Some(ScannedEntry::Unreadable(reason)) => {
                        ready_indexed.push((i, Arc::new(OnDemandFile::Unreadable(reason))));
                    }
                    None => {
                        to_index.push((i, None));
                    }
                }
            }
            drop(prefetched_map);
            if !ready_indexed.is_empty() {
                let mut guard = self.files.lock().unwrap_or_else(PoisonError::into_inner);
                for (i, built) in ready_indexed {
                    if let Some(slot) = guard.get_mut(i) {
                        slot.get_or_insert(built);
                    }
                }
            }
            if !to_index.is_empty() {
                let _ = content_reader_layers::parallel::map(&to_index, |(i, pre)| {
                    let _ = self.index_at_with_prefetched(*i, pre.clone(), false);
                });
            }
            let mut blocked = false;
            for i in (floor..=idx).rev() {
                let Some(file) = self.index_at(i) else {
                    continue;
                };
                if let Some(u) = file.unknown() {
                    unknowns_rev.push(u.to_owned());
                }
                if file.unreadable() {
                    blocked = true;
                    break;
                }
                if file.contains(name) {
                    defined = Some(i);
                    break;
                }
            }
            if defined.is_some() || blocked {
                break;
            }
            cursor = floor;
        }
        let uncertain = if unknowns_rev.is_empty() {
            None
        } else {
            unknowns_rev.reverse();
            Some(unknowns_rev.join("; "))
        };
        (defined, uncertain)
    }

    fn get(&self, name: &[u8]) -> Option<Arc<Entry>> {
        let (defined, _) = self.locate(name);
        let index = defined?;
        let file = self.index_at(index)?;
        match &*file {
            OnDemandFile::Unreadable(_) => None,
            OnDemandFile::Eager { entries, .. } => entries.get(name).cloned(),
            OnDemandFile::Lazy(spans) => {
                let &(start, end) = spans.get(name)?;
                let path = self.paths.get(index)?;
                let bytes = path.read(&self.layers).ok()?;
                let slice = bytes.get(start..end)?;
                let parsed = content_reader_script::scope_tables(self.tables.clone(), || {
                    if let Some(Some(names)) = self.trigger_names.get() {
                        read_file(slice, names)
                    } else {
                        let (first, needs_names) = read_file_opt(slice, None);
                        if needs_names {
                            if let Some(names) = self.trigger_names() {
                                read_file(slice, &names)
                            } else {
                                first
                            }
                        } else {
                            first
                        }
                    }
                });
                drop(bytes);
                parsed
                    .entries
                    .into_iter()
                    .rev()
                    .find(|(n, _)| n.as_slice() == name)
                    .map(|(_, e)| Arc::new(e))
            }
        }
    }
}

#[derive(Default)]
pub struct LazyNames {
    pub unknown: Vec<String>,
    pub warnings: Vec<crate::Diagnostic>,
    defined_in: BTreeMap<Vec<u8>, usize>,
    unknown_in: Vec<usize>,
    eager: BTreeMap<Vec<u8>, Arc<Entry>>,
    spans: BTreeMap<Vec<u8>, (usize, usize, usize)>,
    sources: Vec<Option<LazySource>>,
    layers: Option<ResolvedLayers>,
    trigger_source: Option<content_reader_script::key_names::TriggerNamesRead<ResolvedLayers>>,
    key_names: OnceLock<Option<Arc<KeyNames>>>,
    tables: Option<content_reader_script::ExecutableTables>,
    cache: RwLock<HashMap<Vec<u8>, Arc<Entry>>>,
    on_demand: Option<Arc<OnDemand>>,
}

impl LazyNames {
    fn load_trigger_names(&self) -> Option<Arc<KeyNames>> {
        self.key_names
            .get_or_init(|| (self.trigger_source?)(self.layers.as_ref()?).ok())
            .as_ref()
            .map(Arc::clone)
    }

    pub fn uncertain(&self, name: &[u8]) -> Option<String> {
        if let Some(od) = &self.on_demand {
            return od.locate(name).1;
        }
        let defined = self.defined_in.get(name).copied();
        let unknown: Vec<&str> = self
            .unknown
            .iter()
            .zip(&self.unknown_in)
            .filter(|&(_, &file)| defined.is_none_or(|defined| file >= defined))
            .map(|(unknown, _)| unknown.as_str())
            .collect();
        (!unknown.is_empty()).then(|| unknown.join("; "))
    }

    pub fn contains_key(&self, name: &[u8]) -> bool {
        if let Some(od) = &self.on_demand {
            return od.locate(name).0.is_some();
        }
        self.defined_in.contains_key(name)
    }

    pub fn get(&self, name: &[u8]) -> Option<Arc<Entry>> {
        if let Some(entry) = self.eager.get(name) {
            return Some(Arc::clone(entry));
        }
        if let Some(entry) = self.cache.read().ok().and_then(|c| c.get(name).cloned()) {
            return Some(entry);
        }
        if let Some(od) = &self.on_demand {
            let entry = od.get(name)?;
            if let Ok(mut cache) = self.cache.write() {
                cache.insert(name.to_vec(), Arc::clone(&entry));
            }
            return Some(entry);
        }
        let &(file_idx, start, end) = self.spans.get(name)?;
        let source = self.sources.get(file_idx)?.as_ref()?;
        let (bytes, _release_layers) = match source {
            LazySource::Bytes(bytes) => (bytes.clone(), false),
            LazySource::Path(path) => {
                let layers = self.layers.as_ref()?;
                (path.read(layers).ok()?, true)
            }
        };
        let slice = bytes.get(start..end)?;
        let parsed = content_reader_script::scope_tables(self.tables.clone(), || {
            if let Some(Some(key_names)) = self.key_names.get() {
                read_file(slice, key_names)
            } else {
                let (first, needs_names) = read_file_opt(slice, None);
                if needs_names {
                    if let Some(key_names) = self.load_trigger_names() {
                        read_file(slice, &key_names)
                    } else {
                        first
                    }
                } else {
                    first
                }
            }
        });
        drop(bytes);
        let entry = parsed
            .entries
            .into_iter()
            .rev()
            .find(|(n, _)| n.as_slice() == name)
            .map(|(_, e)| Arc::new(e))?;
        if let Ok(mut cache) = self.cache.write() {
            cache.insert(name.to_vec(), Arc::clone(&entry));
        }
        Some(entry)
    }
}

enum CachedFileIndex {
    Lazy(Vec<(Vec<u8>, u32, u32)>),
    NeedsEager,
}

fn decode_lazy_index(bytes: &[u8]) -> Option<Vec<CachedFileIndex>> {
    use content_reader_layers::kept::Input;
    let mut input = Input::new(bytes, 0);
    let count = usize::try_from(input.u64().ok()?).ok()?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        match input.take(1).ok()?[0] {
            0 => {
                let n = usize::try_from(input.u64().ok()?).ok()?;
                let mut spans = Vec::with_capacity(n);
                for _ in 0..n {
                    let name = input.bytes().ok()?.to_vec();
                    let start = u32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
                    let end = u32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
                    spans.push((name, start, end));
                }
                out.push(CachedFileIndex::Lazy(spans));
            }
            1 => out.push(CachedFileIndex::NeedsEager),
            _ => return None,
        }
    }
    (input.at() == bytes.len()).then_some(out)
}

pub fn lazy_names(layers: &ResolvedLayers, trigger_source: content_reader_script::key_names::TriggerNamesRead<ResolvedLayers>) -> io::Result<LazyNames> {
    let paths = script_files::paths(layers, "common/scripted_localisation/", Some(".txt"))?;
    let carried = layers.all_carried();
    if carried {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("scripted_loc_lazy_index/v1");
        hasher.update_fixed(&layers.context_digest());
        hasher.update_u64(paths.len() as u64);
        let key = hasher.finish();
        if let Some(cached_files) = layers.cached_entry("scripted-loc", "lazy_index", 1, key, |bytes, at| {
            decode_lazy_index(&bytes[at..]).filter(|files| files.len() == paths.len())
        }) {
            let mut names = LazyNames {
                tables: content_reader_script::current_tables(),
                sources: vec![None; paths.len()],
                layers: Some(layers.clone()),
                trigger_source: Some(trigger_source),
                ..LazyNames::default()
            };
            let eager_indices: Vec<usize> = cached_files
                .iter()
                .enumerate()
                .filter_map(|(i, f)| matches!(f, CachedFileIndex::NeedsEager).then_some(i))
                .collect();
            let eager_key_names = (!eager_indices.is_empty())
                .then(|| trigger_source(layers))
                .transpose()?;
            let eager_parsed: Vec<io::Result<(usize, File, String)>> =
                content_reader_layers::parallel::map(&eager_indices, |&idx| {
                    let bytes = paths[idx].read(layers)?;
                    let kn = eager_key_names.as_ref().expect("loaded when eager_indices non-empty");
                    Ok((idx, read_file(&bytes, kn), paths[idx].to_string()))
                });
            let mut eager_map: HashMap<usize, (File, String)> = HashMap::with_capacity(eager_indices.len());
            for item in eager_parsed {
                let (idx, file, path) = item?;
                eager_map.insert(idx, (file, path));
            }
            for (index, (entry, script_path)) in cached_files.into_iter().zip(paths).enumerate() {
                match entry {
                    CachedFileIndex::Lazy(spans) => {
                        if !spans.is_empty() {
                            names.sources[index] = Some(LazySource::Path(script_path));
                        }
                        for (name, start, end) in spans {
                            names.eager.remove(&name);
                            names.defined_in.insert(name.clone(), index);
                            names.spans.insert(name, (index, start as usize, end as usize));
                        }
                    }
                    CachedFileIndex::NeedsEager => {
                        let (file, path) = eager_map.remove(&index).expect("eager file parsed above");
                        names.warnings.extend(file.misreads.iter().map(|misread| {
                            (
                                misread.kind,
                                format!("Scripted localisation in {path}: {misread}."),
                            )
                        }));
                        if let Some(unknown) = &file.unknown {
                            let unknown = format!("{path} is unknown from {unknown}");
                            names.warnings.push((
                                crate::DiagnosticKind::Unsettled,
                                format!(
                                    "Scripted localisation in {unknown}; a name defined in the rest of it is unknown."
                                ),
                            ));
                            names.unknown.push(unknown);
                            names.unknown_in.push(index);
                        }
                        for (name, entry) in file.entries {
                            names.spans.remove(&name);
                            names.defined_in.insert(name.clone(), index);
                            names.eager.insert(name, Arc::new(entry));
                        }
                    }
                }
            }
            return Ok(names);
        }
        let file_count = paths.len();
        let on_demand = Arc::new(OnDemand {
            paths,
            layers: layers.clone(),
            trigger_source,
            tables: content_reader_script::current_tables(),
            trigger_names: OnceLock::new(),
            files: Mutex::new(vec![None; file_count]),
        });
        return Ok(LazyNames {
            on_demand: Some(on_demand),
            ..LazyNames::default()
        });
    }
    let key_names = trigger_source(layers)?;
    let (ordered_res, _witnesses) = layers.witnessed(|layers| {
        let raw: Vec<io::Result<(usize, content_reader_layers::content::Bytes, String)>> =
            content_reader_layers::parallel::map(
                &(0..paths.len()).collect::<Vec<_>>(),
                |&index| {
                    let path = &paths[index];
                    Ok((index, path.read(layers)?, path.to_string()))
                },
            );
        let mut loaded: Vec<(usize, content_reader_layers::content::Bytes, String)> =
            raw.into_iter().collect::<io::Result<_>>()?;
        loaded.sort_unstable_by(|a, b| b.1.len().cmp(&a.1.len()));
        let indexed: Vec<(usize, IndexedFile, Option<content_reader_layers::content::Bytes>, String)> =
            content_reader_layers::parallel::map(&loaded, |(index, bytes, path)| {
                let file = index_file(bytes, &key_names);
                let kept = (!carried && matches!(file, IndexedFile::Lazy { .. })).then(|| bytes.clone());
                (*index, file, kept, path.clone())
            });
        drop(loaded);
        let mut ordered: Vec<Option<(IndexedFile, Option<content_reader_layers::content::Bytes>, String)>> =
            Vec::with_capacity(paths.len());
        ordered.resize_with(paths.len(), || None);
        for (index, file, kept, path) in indexed {
            ordered[index] = Some((file, kept, path));
        }
        Ok::<_, io::Error>(ordered)
    });
    let ordered = ordered_res?;
    let kn_lock = OnceLock::new();
    let _ = kn_lock.set(Some(key_names));
    let mut names = LazyNames {
        key_names: kn_lock,
        tables: content_reader_script::current_tables(),
        sources: vec![None; paths.len()],
        layers: carried.then(|| layers.clone()),
        ..LazyNames::default()
    };
    for (index, (item, script_path)) in ordered.into_iter().zip(paths).enumerate() {
        let (file, kept, path) = item.expect("every scripted localisation file is indexed");
        match file {
            IndexedFile::Lazy { spans } => {
                if !spans.is_empty() {
                    names.sources[index] = Some(match kept {
                        Some(bytes) => LazySource::Bytes(bytes),
                        None => LazySource::Path(script_path),
                    });
                }
                for (name, start, end) in spans {
                    names.eager.remove(&name);
                    names.defined_in.insert(name.clone(), index);
                    names.spans.insert(name, (index, start, end));
                }
            }
            IndexedFile::Eager(file) => {
                names.warnings.extend(file.misreads.iter().map(|misread| {
                    (
                        misread.kind,
                        format!("Scripted localisation in {path}: {misread}."),
                    )
                }));
                if let Some(unknown) = &file.unknown {
                    let unknown = format!("{path} is unknown from {unknown}");
                    names.warnings.push((
                        crate::DiagnosticKind::Unsettled,
                        format!(
                            "Scripted localisation in {unknown}; a name defined in the rest of it is unknown."
                        ),
                    ));
                    names.unknown.push(unknown);
                    names.unknown_in.push(index);
                }
                for (name, entry) in file.entries {
                    names.spans.remove(&name);
                    names.defined_in.insert(name.clone(), index);
                    names.eager.insert(name, Arc::new(entry));
                }
            }
        }
    }
    Ok(names)
}
