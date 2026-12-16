use content_reader_key_names::key_name_products::KeyNamesExt as _;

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

pub fn names(layers: &ResolvedLayers) -> io::Result<Names> {
    let paths = script_files::paths(layers, "common/scripted_localisation/", Some(".txt"))?;
    let key_names = layers.key_names()?;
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
}

impl OnDemandFile {
    fn contains(&self, name: &[u8]) -> bool {
        match self {
            Self::Lazy(spans) => spans.contains_key(name),
            Self::Eager { entries, .. } => entries.contains_key(name),
        }
    }

    fn unknown(&self) -> Option<&str> {
        match self {
            Self::Lazy(_) => None,
            Self::Eager { unknown, .. } => unknown.as_deref(),
        }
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
    tables: Option<content_reader_script::ExecutableTables>,
    trigger_names: OnceLock<Option<Arc<KeyNames>>>,
    files: Mutex<Vec<Option<Arc<OnDemandFile>>>>,
}

/// Splits a large scripted-localisation file (containing no `@` file variables) into up to
/// `max_chunks` balanced slices at depth-0 closing-brace boundaries, outside quotes and `#`
/// comments. Each slice is a self-contained sequence of top-level blocks that can be indexed in
/// parallel and merged with exact byte offsets.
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
            .get_or_init(|| self.layers.trigger_key_names().ok())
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
                let (bytes_opt, witnesses) = self.layers.witnessed(|layers| path.read(layers).ok());
                (bytes_opt?, witnesses)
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

    /// Scans files from highest index downward until `name` is found (or index 0 is reached).
    /// Returns `(defined_file_index, uncertain_messages_at_or_after_defined)`.
    fn locate(&self, name: &[u8]) -> (Option<usize>, Option<String>) {
        // Check already-indexed files from the top first; if we hit an unindexed gap before
        // finding `name`, locate the highest file whose raw bytes contain `name` and index
        // all unindexed files from that candidate upward in parallel so huge files like
        // `FR_SCRIPTING_FULL_AUTOMATED.txt` run concurrently with smaller files.
        let mut cursor = self.paths.len();
        let mut defined = None;
        let mut unknowns_rev: Vec<String> = Vec::new();
        while cursor > 0 {
            let idx = cursor - 1;
            if let Some(file) = self.load_cached_index(idx) {
                if let Some(u) = file.unknown() {
                    unknowns_rev.push(u.to_owned());
                }
                if file.contains(name) {
                    defined = Some(idx);
                    break;
                }
                cursor -= 1;
                continue;
            }
            // Find the highest unindexed file <= idx whose raw bytes contain `name`,
            // scanning and indexing top-down in parallel batches in one pass (avoiding
            // copying file bytes and running a second parallel pass + redundant disk stats).
            let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
            const SCAN_BATCH: usize = 16;
            enum ScannedEntry {
                Indexed(IndexedFile, Option<content_reader_layers::disk_cache::Witnesses>),
                NeedsNames(
                    content_reader_layers::content::Bytes,
                    content_reader_layers::disk_cache::Witnesses,
                ),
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
                        results[offset].0 = f.contains(name);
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
                                let (bytes_opt, witnesses) =
                                    self.layers.witnessed(|layers| path.read(layers).ok());
                                let Some(bytes) = bytes_opt else {
                                    return (offset, false, None);
                                };
                                let hit = contains_bytes(&bytes, name);
                                (offset, hit, Some(ScannedEntry::NeedsNames(bytes, witnesses)))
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
            let prof_t1 = prof_t0.map(|_| std::time::Instant::now());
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
            let to_index_len = to_index.len();
            if !to_index.is_empty() {
                let _ = content_reader_layers::parallel::map(&to_index, |(i, pre)| {
                    let _ = self.index_at_with_prefetched(*i, pre.clone(), false);
                });
            }
            if let (Some(t0), Some(t1)) = (prof_t0, prof_t1) {
                let total = t0.elapsed().as_secs_f64() * 1000.0;
                if total >= 5.0 {
                    eprintln!(
                        "[PROF sloc-locate] {:.1}ms (scan={:.1}ms index={:.1}ms) floor={} idx={} to_index={} name={}",
                        total,
                        t1.duration_since(t0).as_secs_f64() * 1000.0,
                        t1.elapsed().as_secs_f64() * 1000.0,
                        floor,
                        idx,
                        to_index_len,
                        String::from_utf8_lossy(name),
                    );
                }
            }
            for i in (floor..=idx).rev() {
                let Some(file) = self.index_at(i) else {
                    continue;
                };
                if let Some(u) = file.unknown() {
                    unknowns_rev.push(u.to_owned());
                }
                if file.contains(name) {
                    defined = Some(i);
                    break;
                }
            }
            if defined.is_some() {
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
    key_names: OnceLock<Option<Arc<KeyNames>>>,
    tables: Option<content_reader_script::ExecutableTables>,
    cache: RwLock<HashMap<Vec<u8>, Arc<Entry>>>,
    on_demand: Option<Arc<OnDemand>>,
}

impl LazyNames {
    fn load_trigger_names(&self) -> Option<Arc<KeyNames>> {
        self.key_names
            .get_or_init(|| self.layers.as_ref()?.trigger_key_names().ok())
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

pub fn lazy_names(layers: &ResolvedLayers) -> io::Result<LazyNames> {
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
                ..LazyNames::default()
            };
            let eager_indices: Vec<usize> = cached_files
                .iter()
                .enumerate()
                .filter_map(|(i, f)| matches!(f, CachedFileIndex::NeedsEager).then_some(i))
                .collect();
            let eager_key_names = (!eager_indices.is_empty())
                .then(|| layers.trigger_key_names())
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
        // Carried recording pack with cold disk cache: index files lazily on demand from
        // last to first so lookups only parse files at or after their defining file instead
        // of parsing tens of megabytes of unrelated scripted localisation files upfront.
        let file_count = paths.len();
        let on_demand = Arc::new(OnDemand {
            paths,
            layers: layers.clone(),
            tables: content_reader_script::current_tables(),
            trigger_names: OnceLock::new(),
            files: Mutex::new(vec![None; file_count]),
        });
        return Ok(LazyNames {
            on_demand: Some(on_demand),
            ..LazyNames::default()
        });
    }
    let key_names = layers.trigger_key_names()?;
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

#[cfg(test)]
fn read_files<B: AsRef<[u8]>>(files: &[(B, String)], key_names: &KeyNames) -> Names {
    let mut names = Names::default();
    for (index, (bytes, path)) in files.iter().enumerate() {
        let file = read_file(bytes.as_ref(), key_names);
        names.warnings.extend(file.misreads.iter().map(|misread| {
            (
                misread.kind,
                format!("Scripted localisation in {path}: {misread}."),
            )
        }));
        if let Some(unknown) = &file.unknown {
            let unknown = format!("{path} is unknown from {unknown}");
            names.warnings.push((crate::DiagnosticKind::Unsettled, format!(
                "Scripted localisation in {unknown}; a name defined in the rest of it is unknown."
            )));
            names.unknown.push(unknown);
            names.unknown_in.push(index);
        }
        for (name, entry) in file.entries {
            names.defined_in.insert(name.clone(), index);
            names.entries.insert(name, entry);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_name_warning_keeps_unsettled_kind() {
        content_reader_script::test_game::enter();
        let files = vec![(
            b"a = { name = Pick text = { random_list = { 1 = { localization_key = { bad = x } } } } }".to_vec(),
            "common/scripted_localisation/a.txt".to_owned(),
        )];
        let names = read_files(&files, &KeyNames::default());
        assert!(
            names
                .warnings
                .iter()
                .any(|(kind, _)| *kind == crate::DiagnosticKind::Unsettled),
            "{:?}",
            names.warnings
        );
    }

    #[test]
    fn random_lists_keep_weights_seeds_and_modifier_bodies() {
        content_reader_script::test_game::enter();
        let names = read(&[(
            "common/scripted_localisation/a.txt",
            r#"
            a = { name = Pick text = { random_list = {
                seed = 7 seed = 8
                010 = { localization_key = A modifier = { factor = 2 add = 0.5 always = no } }
                -2.9 = { localization_key = B localization_key = C }
                "4" = { localization_key = SKIPPED }
                nested = { random_list = { 1 = { localization_key = SKIPPED } } }
                0 = { }
            } localization_key = SKIPPED trigger = {} } }
        "#,
        )]);
        assert!(names.unknown.is_empty(), "{:?}", names.unknown);
        let text = &names.entries[b"Pick".as_slice()].texts[0];
        let Some(TextValue::RandomList(list)) = &text.value else {
            panic!("not a random list")
        };
        assert_eq!(
            list.members.iter().map(|m| m.weight).collect::<Vec<_>>(),
            [1_000_000, -200_000, 0]
        );
        assert_eq!(list.members[0].key, b"A");
        assert_eq!(list.members[1].key, b"C");
        assert!(list.members[2].key.is_empty());
        assert_eq!(list.members[0].modifiers[0].items().len(), 3);
        assert_eq!(list.seed.len(), 2);
        assert!(text.trigger_present);
    }

    #[test]
    fn every_body_formats_on_demand_as_it_was_read() {
        content_reader_script::test_game::enter();
        let files = [
            (
                "common/scripted_localisation/a.txt",
                r#"
                defined_text = { name = Always text = { trigger = { always = yes } localization_key = TITLE } }
                defined_text = { name = Political text = { trigger = { has_government = mod_group } localization_key = POLITICAL } }
                defined_text = { name = Neighbors text = { trigger = { any_neighbor_state = { always = yes } } localization_key = NEIGHBORS } }
                defined_text = { name = Nested
                    text = { trigger = { if = { limit = { tag = SYN } always = yes } else_if = { limit = { NOT = { tag = ABC } } OR = { always = no "tag" = "SYN" } } else = { always = no } } localization_key = IF }
                    text = { trigger = { a > 2 b < @[ 1 + 2 ] "c" = yes d = "quoted" has_country_flag = flag_a } localization_key = CHECKS }
                    text = { trigger = { } localization_key = EMPTY }
                    text = { localization_key = PLAIN }
                }
                "#,
            ),
            (
                "common/scripted_localisation/b.txt",
                r#"
                defined_text = { name = Pick text = { random_list = {
                    seed = 7
                    10 = { localization_key = A modifier = { factor = 2 add = 0.5 tag = SYN } modifier = { factor = 0 always = no } }
                    5 = { localization_key = B }
                } trigger = { AND = { always = yes NOT = { tag = ABC } } } } }
                defined_text = { name = Twice text = { trigger = { always = no } trigger = { always = yes } localization_key = LAST } }
                "#,
            ),
        ];
        let names = read(&files);
        assert!(names.unknown.is_empty(), "{:?}", names.unknown);
        let mut compared = 0;
        let mut shapes = std::collections::BTreeSet::new();
        for (_, text) in files {
            let (parsed, _) = parse_with_opt(text.as_bytes(), Some(&KeyNames::default()), false);
            let items = &parsed.items[..parsed.known];
            let bodies = Bodies::new(items);
            fn blocks<'a>(items: &'a [Item], found: &mut Vec<&'a [Item]>) {
                found.push(items);
                for item in items {
                    if let parser::Value::Block(nested) | parser::Value::Tagged { items: nested, .. } = &item.value {
                        blocks(nested, found);
                    }
                }
            }
            let mut found = Vec::new();
            blocks(items, &mut found);
            for block in found {
                assert_eq!(bodies.body(block).items(), block);
                shapes.extend(block.iter().map(|item| (item.operator, item.key_quoted, item.kind)));
                compared += 1;
            }
            for item in items {
                let entry = &names.entries[name(item).as_slice()];
                let texts = item.value.items().unwrap_or_default().iter().filter(|field| field.keyword_is("text"));
                for (eager, read) in texts.zip(&entry.texts) {
                    let fields = eager.value.items().unwrap_or_default();
                    let trigger = fields.iter().rev().find(|field| field.keyword_is("trigger")).and_then(|field| field.value.items()).unwrap_or_default();
                    assert_eq!(read.trigger.items(), trigger);
                    let modifiers: Vec<&[Item]> = fields
                        .iter()
                        .filter(|field| field.keyword_is("random_list"))
                        .flat_map(|list| list.value.items().unwrap_or_default())
                        .flat_map(|member| member.value.items().unwrap_or_default())
                        .filter(|field| field.keyword_is("modifier"))
                        .map(|field| field.value.items().unwrap_or_default())
                        .collect();
                    let on_demand: Vec<_> = match &read.value {
                        Some(TextValue::RandomList(list)) => list.members.iter().flat_map(|member| &member.modifiers).map(Body::items).collect(),
                        _ => Vec::new(),
                    };
                    assert_eq!(on_demand, modifiers);
                    compared += 1 + modifiers.len();
                }
            }
        }
        assert!(compared > 20, "{compared}");
        for wanted in [
            |shape: &(parser::Operator, bool, parser::Kind)| shape.0 == parser::Operator::Less,
            |shape: &(parser::Operator, bool, parser::Kind)| shape.0 == parser::Operator::Greater,
            |shape: &(parser::Operator, bool, parser::Kind)| shape.1,
            |shape: &(parser::Operator, bool, parser::Kind)| shape.2 == parser::Kind::Quoted,
        ] {
            assert!(shapes.iter().any(wanted), "{shapes:?}");
        }
    }

    fn read(files: &[(&str, &str)]) -> Names {
        let files: Vec<_> = files
            .iter()
            .map(|(path, text)| (text.as_bytes().to_vec(), (*path).to_owned()))
            .collect();
        read_files(&files, &KeyNames::default())
    }

    fn listed(names: &Names) -> Vec<String> {
        names
            .entries
            .keys()
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect()
    }

    #[test]
    fn a_text_trigger_skips_a_later_limit() {
        content_reader_script::test_game::enter();
        let names = read(&[(
            "common/scripted_localisation/a.txt",
            "defined_text = { name = T text = { trigger = { if = { limit = { always = yes } limit = { @v = yes always = yes } always = @v } } localization_key = X } }",
        )]);
        let trigger = names.entries[&b"T"[..]].texts[0].trigger.items();
        let body = trigger[0].value.items().unwrap();
        assert_eq!(body[1].value.items(), Some(&[][..]));
        assert_ne!(body[2].value.scalar(), Some(&b"yes"[..]));
        assert!(names.unknown.is_empty(), "{:?}", names.unknown);
    }

    #[test]
    fn every_entry_of_the_file_loop_is_read_by_keyword() {
        content_reader_script::test_game::enter();
        let names = read(&[(
            "common/scripted_localisation/mod.txt",
            "defined_text = { name = GetTitle text = { trigger = { always = yes } localization_key = X } } \
             DEFINED_TEXT = { Name = GetOther } \"defined_text\" = { name = Quoted } \
             other = { name = AnyKey } unnamed = { \"name\" = NotAName }",
        )]);
        assert_eq!(
            listed(&names),
            ["", "AnyKey", "GetOther", "GetTitle", "Quoted"]
        );
        assert!(names.entries.contains_key(b"GetOther".as_slice()));
        assert!(!names.entries.contains_key(b"getother".as_slice()));
        assert!(!names.entries.contains_key(b"NotAName".as_slice()));
    }

    #[test]
    fn text_blocks_are_read_by_their_own_readers() {
        content_reader_script::test_game::enter();
        let names = read(&[(
            "common/scripted_localisation/mod.txt",
            "a = { name = A TEXT = { Unknown = { @one = Defined } } } \
             b = { name = @one } \
             c = { name = C text = { Localization_Key = K random_list = { @two = Defined } } } \
             d = { name = @two } \
             e = { name = E text = { Random_List = { 10 = { localization_key = K Modifier = { factor = 2 } } Seed = 5 other = { @three = Defined } } } } \
             f = { name = @three }",
        )]);
        assert_eq!(listed(&names), ["@one", "@three", "@two", "A", "C", "E"]);
        assert!(names.unknown.is_empty(), "{:?}", names.unknown);
    }

    #[test]
    fn a_file_ending_in_a_definition_registers_the_empty_name() {
        content_reader_script::test_game::enter();
        let names = read(&[(
            "common/scripted_localisation/mod.txt",
            "a = { name = A } @x = 1",
        )]);
        assert_eq!(listed(&names), ["", "A"]);
    }

    #[test]
    fn names_are_stored_as_read_string_into_stores_them() {
        content_reader_script::test_game::enter();
        let names = read(&[(
            "common/scripted_localisation/mod.txt",
            "a = { name = \"Two\nLines\" } @n = Named b = { name = @n } c = { name = { name = Inner } }",
        )]);
        assert_eq!(listed(&names), ["", "Inner", "Named", "Unreadable String"]);
        assert!(names.warnings[0].1.contains("field `name` is a block"));
    }

    #[test]
    fn an_untraced_reader_leaves_the_rest_of_its_file_unknown() {
        content_reader_script::test_game::enter();
        let names = read(&[
            (
                "common/scripted_localisation/a.txt",
                "a = { name = Before } b = { name = Inside text = { random_list = { 1 = { localization_key = { key = K } } } } } c = { name = After }",
            ),
            ("common/scripted_localisation/b.txt", "d = { name = Other }"),
        ]);
        assert_eq!(listed(&names), ["Before", "Other"]);
        let unknown = names.unknown.join("; ");
        assert!(
            unknown.contains("common/scripted_localisation/a.txt is unknown from line 1")
                && unknown.contains("bound localisation reader is unsupported"),
            "{unknown}"
        );
    }

    #[test]
    fn a_later_file_settles_the_names_it_defines() {
        content_reader_script::test_game::enter();
        let names = read(&[
            (
                "common/scripted_localisation/a.txt",
                "a = { name = Early } b = { name = Inside text = { random_list = { 1 = { localization_key = { key = K } } } } }",
            ),
            (
                "common/scripted_localisation/b.txt",
                "a = { name = Pick text = { localization_key = GOOD } }",
            ),
        ]);
        assert_eq!(names.uncertain(b"Pick"), None);
        for name in ["Early", "Inside", "Undefined"] {
            assert!(
                names
                    .uncertain(name.as_bytes())
                    .is_some_and(|why| why.contains("common/scripted_localisation/a.txt is unknown")),
                "{name}"
            );
        }
    }

    #[test]
    fn the_end_of_the_text_closes_the_entry() {
        content_reader_script::test_game::enter();
        let names = read(&[("common/scripted_localisation/mod.txt", "a = { name = Open ")]);
        assert_eq!(listed(&names), ["Open"]);
        assert!(names.warnings.is_empty(), "{:?}", names.warnings);
    }

    #[test]
    fn lazy_names_matches_eager_names_including_vars_overwrites_and_uncertain() {
        content_reader_script::test_game::enter();
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "bp_lazy_sloc_test_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let sloc = dir.join("common/scripted_localisation");
        std::fs::create_dir_all(&sloc).unwrap();
        std::fs::write(
            sloc.join("01_clean.txt"),
            r#"
            defined_text = { name = Alpha text = { trigger = { always = yes } localization_key = A_KEY } }
            defined_text = { name = Overwritten text = { trigger = { NOT = { tag = GER } } localization_key = OLD_KEY } }
            defined_text = { name = DupInFile text = { localization_key = FIRST } }
            defined_text = { name = DupInFile text = { trigger = { always = yes } localization_key = SECOND } }
            "#,
        )
        .unwrap();
        std::fs::write(
            sloc.join("02_vars.txt"),
            r#"
            @chosen = VAR_KEY
            defined_text = { name = WithVar text = { trigger = { always = yes } localization_key = @chosen } }
            defined_text = { name = Overwritten text = { localization_key = FROM_VARS } }
            "#,
        )
        .unwrap();
        std::fs::write(
            sloc.join("03_unsettled.txt"),
            "defined_text = { name = Early text = { localization_key = E } } \
             defined_text = { name = Broken text = { random_list = { 1 = { localization_key = { key = K } } } } }",
        )
        .unwrap();
        std::fs::write(
            sloc.join("04_settler.txt"),
            "defined_text = { name = Overwritten text = { trigger = { always = yes } localization_key = FINAL_KEY } }",
        )
        .unwrap();
        std::fs::write(
            sloc.join("05_eof_seed.txt"),
            "defined_text = { name = EofSeed text = { random_list = { seed = X ",
        )
        .unwrap();
        let layers = ResolvedLayers::from_folders(&[(&dir, &[][..])]).unwrap();
        let eager = names(&layers).unwrap();
        let lazy = Arc::new(lazy_names(&layers).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(lazy.unknown, eager.unknown);
        assert_eq!(lazy.warnings, eager.warnings);
        let lazy_bg = Arc::clone(&lazy);
        let from_other_thread = std::thread::spawn(move || lazy_bg.get(b"Alpha")).join().unwrap();
        assert_eq!(from_other_thread.as_deref(), eager.entries.get(b"Alpha".as_slice()));
        for (key, expected) in &eager.entries {
            assert!(lazy.contains_key(key), "missing key {:?}", String::from_utf8_lossy(key));
            let got = lazy.get(key).expect("entry materialized");
            assert_eq!(&*got, expected, "mismatch for {:?}", String::from_utf8_lossy(key));
            assert_eq!(lazy.uncertain(key), eager.uncertain(key));
        }
        assert!(!lazy.contains_key(b"Missing"));
        assert!(lazy.get(b"Missing").is_none());
        assert_eq!(lazy.uncertain(b"Missing"), eager.uncertain(b"Missing"));
        assert_eq!(lazy.uncertain(b"Overwritten"), None);
    }
}
