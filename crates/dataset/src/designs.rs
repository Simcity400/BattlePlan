use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock, Weak};

use game_model::equipment_names::{NamingCountry, naming_country, variant_suffix, with_suffix};
use replay_data::rows::TableId;
use widget_data::model::Cell;
use widget_data::{Art, Text, TextValue};

use crate::art::{self, EquipmentIcon};
use crate::categories::Category;
use crate::definitions::{Continent, ContinentFact, Definitions, IconDesigner, IconOwner, IconPlace, Picture, RecordedIcon, Shared, VariantIconQuery};
use crate::fold::{self, Holder, Holders, Hour, In, Input};
use crate::keyed::{NameKey, SharedKey};
use crate::names::Names;
use crate::rows::reason;
use crate::state::FastHash;
use crate::variant_icons::{self, HourFacts, Variant};

const VARIANT_FIELDS: [&str; 10] = ["equipment_token", "creator_link", "origin_link", "append_variant_name", "display_name", "variant_name", "icon_active", "icon_kind", "icon", "classifier_flags"];

pub const INPUTS: [Input; 12] = [
    Input { table: TableId::VariantDefinitions, columns: &VARIANT_FIELDS, keyed: true },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    Input { table: TableId::CountryAppearance, columns: &["name_tag"], keyed: false },
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    variant_icons::INPUTS[0],
    variant_icons::INPUTS[1],
    variant_icons::INPUTS[2],
    variant_icons::INPUTS[3],
    variant_icons::INPUTS[4],
    variant_icons::INPUTS[5],
    variant_icons::INPUTS[6],
    variant_icons::INPUTS[7],
];

const DEFINITIONS: usize = 0;
const LEXICAL: usize = 1;
const APPEARANCE: usize = 2;
pub const LINKS: usize = 3;
const ICONS: usize = 4;

pub const NOT_NAMED: &str = "The recording does not name this design at this hour";

pub fn no_picture(equipment: &str) -> String {
    format!("No picture in the installed interface matches this design's recorded icon, nor equipment {equipment}'s fallback sprite names or graphics pools at this hour")
}

fn usable(entry: &str) -> bool {
    !entry.is_empty() && !entry.contains('\0')
}

fn text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("This text is blank in the recording")), TextValue::Known)
}

fn not_recorded(why: &str) -> TextValue {
    TextValue::NotRecorded(reason(why))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    pub name: TextValue,
    pub art: Art,
    pub category: Result<Option<Category>, String>,
}

impl Design {
    fn missing(why: &str) -> Self {
        Design { name: not_recorded(why), art: art::equipment(EquipmentIcon::Unresolved(why), "Equipment"), category: Err(why.to_owned()) }
    }

    pub fn category_cells(&self, names: &Names) -> [Cell; 4] {
        crate::categories::cells(names, &self.category)
    }

    pub fn name_cell(&self) -> Cell {
        Cell::Text(self.name.clone())
    }

    pub fn art_cell(&self) -> Cell {
        Cell::Art(self.art.clone())
    }
}

fn shown_text(value: &TextValue) -> Option<&str> {
    match value {
        TextValue::Known(text) | TextValue::Partial { text, .. } => Some(text.as_str()),
        _ => None,
    }
}

fn suffixed(base: TextValue, suffix: &str) -> TextValue {
    match base {
        TextValue::Known(text) => Text::new(with_suffix(text.as_str(), suffix)).map_or(TextValue::Known(text), TextValue::Known),
        TextValue::Partial { text, reason, bound } => TextValue::Partial { text: Text::new(with_suffix(text.as_str(), suffix)).unwrap_or(text), reason, bound },
        other => other,
    }
}

pub struct Changed {
    pub all: bool,
    pub variants: Vec<u64>,
}

type FastMap<K, V> = HashMap<K, V, FastHash>;
type FastSet<K> = HashSet<K, FastHash>;

struct AltHasher(u64);

impl AltHasher {
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl std::hash::Hasher for AltHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        self.0 = h;
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0 ^ i).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write_u64(u64::from(i));
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
}

fn query_digest<T: std::hash::Hash>(query: &T) -> [u8; 16] {
    use std::hash::{BuildHasher as _, Hasher as _};
    let mut h1 = FastHash.build_hasher();
    query.hash(&mut h1);
    let a = h1.finish();
    let mut h2 = AltHasher::new();
    query.hash(&mut h2);
    let b = h2.finish();
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&a.to_le_bytes());
    out[8..].copy_from_slice(&b.to_le_bytes());
    out
}

pub(crate) struct ResolvedDesign {
    design: Design,
    shared: std::sync::OnceLock<Arc<SharedKey>>,
}

#[derive(Clone)]
pub struct HeldDesign(Arc<ResolvedDesign>);

impl std::ops::Deref for HeldDesign {
    type Target = Design;

    #[inline]
    fn deref(&self) -> &Design {
        &self.0.design
    }
}

impl ResolvedDesign {
    fn new(design: Design, shared: Arc<SharedKey>) -> Self {
        let cell = std::sync::OnceLock::new();
        let _ = cell.set(shared);
        Self { design, shared: cell }
    }

    fn without_key(design: Design) -> Self {
        Self { design, shared: std::sync::OnceLock::new() }
    }

    fn ensure_shared(&self, make: impl FnOnce() -> Arc<SharedKey>) -> &Arc<SharedKey> {
        self.shared.get_or_init(make)
    }
}

#[derive(Default)]
struct SharedFactsInner {
    originals_tick: u64,
    hour_originals: Option<Arc<Result<HashMap<u32, Vec<u8>>, String>>>,
    facts_tick: u64,
    hour_facts: Option<Arc<Result<HourFacts, String>>>,
    facts_owner: Option<Weak<Result<HourFacts, String>>>,
    designer_cache: FastMap<u32, (Result<Option<Shared<IconDesigner>>, String>, Option<NameKey>, [u8; 16])>,
    owner_cache: FastMap<(u32, u32), (Result<Option<Shared<IconOwner>>, String>, Option<NameKey>, [u8; 16])>,
}

impl SharedFactsInner {
    fn matches_facts(&self, facts: &Arc<Result<HourFacts, String>>) -> bool {
        self.facts_owner.as_ref().and_then(Weak::upgrade).is_some_and(|held| Arc::ptr_eq(&held, facts))
    }

    fn ensure_facts(&mut self, facts: &Arc<Result<HourFacts, String>>) {
        if !self.matches_facts(facts) {
            self.designer_cache.clear();
            self.owner_cache.clear();
            self.facts_owner = Some(Arc::downgrade(facts));
        }
    }
}

#[derive(Default)]
struct SharedFastInner {
    names: Option<Weak<Names>>,
    fast_resolved: FastMap<(u64, u128), (Arc<ResolvedDesign>, [u8; 16])>,
}

impl SharedFastInner {
    fn matches_names(&self, names: &Arc<Names>) -> bool {
        self.names.as_ref().and_then(Weak::upgrade).is_some_and(|held| Arc::ptr_eq(&held, names))
    }

    fn ensure_names(&mut self, names: &Arc<Names>) {
        if !self.matches_names(names) {
            self.fast_resolved.clear();
            self.names = Some(Arc::downgrade(names));
        }
    }
}

#[derive(Default)]
struct SharedNamesInner {
    names: Option<Weak<Names>>,
    name_cache: FastMap<NameQuery, TextValue>,
}

impl SharedNamesInner {
    fn matches_names(&self, names: &Arc<Names>) -> bool {
        self.names.as_ref().and_then(Weak::upgrade).is_some_and(|held| Arc::ptr_eq(&held, names))
    }

    fn ensure_names(&mut self, names: &Arc<Names>) {
        if !self.matches_names(names) {
            self.name_cache.clear();
            self.names = Some(Arc::downgrade(names));
        }
    }
}

#[derive(Default)]
struct SharedDesignInner {
    names: Option<Weak<Names>>,
    resolved: FastMap<DesignQuery, Arc<ResolvedDesign>>,
}

impl SharedDesignInner {
    fn matches_names(&self, names: &Arc<Names>) -> bool {
        self.names.as_ref().and_then(Weak::upgrade).is_some_and(|held| Arc::ptr_eq(&held, names))
    }

    fn ensure_names(&mut self, names: &Arc<Names>) {
        if !self.matches_names(names) {
            self.resolved.clear();
            self.names = Some(Arc::downgrade(names));
        }
    }
}

const RESOLVED_SHARDS: usize = 8;

#[inline]
fn hash_shard<T: std::hash::Hash>(value: &T) -> usize {
    use std::hash::{BuildHasher as _, Hasher as _};
    let mut h = FastHash.build_hasher();
    value.hash(&mut h);
    (h.finish() as usize) & (RESOLVED_SHARDS - 1)
}

#[inline]
fn query_shard(query: &DesignQuery) -> usize {
    hash_shard(query)
}

#[derive(Default)]
pub(crate) struct SharedDesignCache {
    facts: RwLock<SharedFactsInner>,
    fast: [RwLock<SharedFastInner>; RESOLVED_SHARDS],
    has_any_fast: std::sync::atomic::AtomicBool,
    aux_names: [RwLock<SharedNamesInner>; RESOLVED_SHARDS],
    has_any_names: std::sync::atomic::AtomicBool,
    aux_icons: [RwLock<FastMap<VariantIconQuery, Result<Option<Picture>, String>>>; RESOLVED_SHARDS],
    has_any_icons: std::sync::atomic::AtomicBool,
    aux_cats: RwLock<FastMap<(String, bool), Result<Option<Category>, String>>>,
    inner: [RwLock<SharedDesignInner>; RESOLVED_SHARDS],
    has_any_resolved: std::sync::atomic::AtomicBool,
}

fn design_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism().map_or(4, usize::from).clamp(4, 8);
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("design-resolve-{i}"))
            .build()
            .expect("design resolve thread pool")
    })
}

pub fn par_map_paired_chunks<T: Sync, U: Sync, R: Send>(
    a: &[T],
    b: &[U],
    chunk: usize,
    work: impl Fn(&[T], &[U]) -> R + Sync,
) -> Vec<R> {
    use rayon::prelude::*;
    let chunk = chunk.max(1);
    design_pool().install(|| {
        a.par_chunks(chunk)
            .zip(b.par_chunks(chunk))
            .map(|(sa, sb)| work(sa, sb))
            .collect()
    })
}

const SHARED_RESOLVED_LIMIT: usize = 16_384;
const SHARD_RESOLVED_LIMIT: usize = SHARED_RESOLVED_LIMIT / RESOLVED_SHARDS;

impl SharedDesignCache {
    pub(crate) fn clear(&self) {
        let should_clear = {
            let resolved_len: usize = self
                .inner
                .iter()
                .map(|s| s.read().unwrap_or_else(std::sync::PoisonError::into_inner).resolved.len())
                .sum();
            let aux_names_len: usize = self
                .aux_names
                .iter()
                .map(|s| s.read().unwrap_or_else(std::sync::PoisonError::into_inner).name_cache.len())
                .sum();
            resolved_len > 4_096 || aux_names_len > 4_096
        };
        if !should_clear {
            return;
        }
        for shard in &self.inner {
            let mut guard = shard.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.resolved.clear();
            guard.resolved.shrink_to(0);
        }
        self.has_any_resolved.store(false, std::sync::atomic::Ordering::Release);
        for shard in &self.aux_icons {
            let mut guard = shard.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.clear();
            guard.shrink_to(0);
        }
        self.has_any_icons.store(false, std::sync::atomic::Ordering::Release);
        for shard in &self.aux_names {
            let mut guard = shard.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.name_cache.clear();
            guard.name_cache.shrink_to(0);
        }
        self.has_any_names.store(false, std::sync::atomic::Ordering::Release);
        for shard in &self.fast {
            let mut guard = shard.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.fast_resolved.clear();
            guard.fast_resolved.shrink_to(0);
        }
        self.has_any_fast.store(false, std::sync::atomic::Ordering::Release);
        {
            let mut guard = self.facts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.hour_originals = None;
            guard.originals_tick = 0;
            guard.hour_facts = None;
            guard.facts_tick = 0;
            guard.facts_owner = None;
            guard.designer_cache.clear();
            guard.designer_cache.shrink_to(0);
            guard.owner_cache.clear();
            guard.owner_cache.shrink_to(0);
        }
    }

    fn originals_for_tick(&self, tick: u64, compute: impl FnOnce() -> Result<HashMap<u32, Vec<u8>>, String>) -> Arc<Result<HashMap<u32, Vec<u8>>, String>> {
        if tick == 0 {
            return Arc::new(compute());
        }
        {
            let guard = self.facts.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.originals_tick == tick
                && let Some(held) = &guard.hour_originals
            {
                return Arc::clone(held);
            }
        }
        let made = Arc::new(compute());
        let mut guard = self.facts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.originals_tick == tick
            && let Some(held) = &guard.hour_originals
        {
            return Arc::clone(held);
        }
        guard.originals_tick = tick;
        guard.hour_originals = Some(Arc::clone(&made));
        made
    }

    fn facts_for_tick(&self, tick: u64, compute: impl FnOnce() -> Result<HourFacts, String>) -> Arc<Result<HourFacts, String>> {
        if tick == 0 {
            return Arc::new(compute());
        }
        {
            let guard = self.facts.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.facts_tick == tick
                && let Some(held) = &guard.hour_facts
            {
                return Arc::clone(held);
            }
        }
        let made = Arc::new(compute());
        let mut guard = self.facts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.facts_tick == tick
            && let Some(held) = &guard.hour_facts
        {
            return Arc::clone(held);
        }
        guard.facts_tick = tick;
        guard.hour_facts = Some(Arc::clone(&made));
        made
    }

    fn ensure_designers_and_owners(&self, facts: &Arc<Result<HourFacts, String>>, creators: &[u32], pairs: &[(u32, u32)]) {
        let Ok(icon_facts) = facts.as_ref() else { return };
        let (miss_creators, miss_pairs) = {
            let guard = self.facts.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.matches_facts(facts) {
                let mc: Vec<u32> = creators.iter().copied().filter(|c| !guard.designer_cache.contains_key(c)).collect();
                let mp: Vec<(u32, u32)> = pairs.iter().copied().filter(|p| !guard.owner_cache.contains_key(p)).collect();
                (mc, mp)
            } else {
                (creators.to_vec(), pairs.to_vec())
            }
        };
        if miss_creators.is_empty() && miss_pairs.is_empty() {
            return;
        }
        let built_d: Vec<(u32, Result<Option<Shared<IconDesigner>>, String>, [u8; 16])> = miss_creators
            .into_iter()
            .map(|c| {
                let d = variant_icons::designer(icon_facts, c);
                let dd = query_digest(&d);
                (c, d, dd)
            })
            .collect();
        let built_o: Vec<((u32, u32), Result<Option<Shared<IconOwner>>, String>, [u8; 16])> = miss_pairs
            .into_iter()
            .map(|(c, o)| {
                let ov = variant_icons::owner_of(icon_facts, c, o);
                let od = query_digest(&ov);
                ((c, o), ov, od)
            })
            .collect();
        let mut guard = self.facts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.ensure_facts(facts);
        for (c, d, dd) in built_d {
            guard.designer_cache.entry(c).or_insert((d, None, dd));
        }
        for (pair, ov, od) in built_o {
            guard.owner_cache.entry(pair).or_insert((ov, None, od));
        }
    }

    fn designer_for(&self, facts: &Arc<Result<HourFacts, String>>, creator: u32) -> Result<Option<Shared<IconDesigner>>, String> {
        {
            let guard = self.facts.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.matches_facts(facts)
                && let Some((d, _, _)) = guard.designer_cache.get(&creator)
            {
                return d.clone();
            }
        }
        let Ok(icon_facts) = facts.as_ref() else { return Ok(None) };
        let d = variant_icons::designer(icon_facts, creator);
        let dd = query_digest(&d);
        let mut guard = self.facts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.ensure_facts(facts);
        guard.designer_cache.entry(creator).or_insert_with(|| (d.clone(), None, dd)).0.clone()
    }

    fn designer_key_for(&self, facts: &Arc<Result<HourFacts, String>>, creator: u32) -> Option<NameKey> {
        {
            let guard = self.facts.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !guard.matches_facts(facts) {
                return None;
            }
            if let Some((_, Some(k), _)) = guard.designer_cache.get(&creator) {
                return Some(k.clone());
            }
            if !guard.designer_cache.contains_key(&creator) {
                return None;
            }
        }
        let mut guard = self.facts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !guard.matches_facts(facts) {
            return None;
        }
        let (d, key_opt, _) = guard.designer_cache.get_mut(&creator)?;
        Some(key_opt.get_or_insert_with(|| designer_key(d)).clone())
    }

    fn owner_for(&self, facts: &Arc<Result<HourFacts, String>>, creator: u32, origin: u32) -> Result<Option<Shared<IconOwner>>, String> {
        let key = (creator, origin);
        {
            let guard = self.facts.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.matches_facts(facts)
                && let Some((o, _, _)) = guard.owner_cache.get(&key)
            {
                return o.clone();
            }
        }
        let Ok(icon_facts) = facts.as_ref() else { return Ok(None) };
        let o = variant_icons::owner_of(icon_facts, creator, origin);
        let od = query_digest(&o);
        let mut guard = self.facts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.ensure_facts(facts);
        guard.owner_cache.entry(key).or_insert_with(|| (o.clone(), None, od)).0.clone()
    }

    fn owner_key_for(&self, facts: &Arc<Result<HourFacts, String>>, key: (u32, u32)) -> Option<NameKey> {
        {
            let guard = self.facts.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !guard.matches_facts(facts) {
                return None;
            }
            if let Some((_, Some(k), _)) = guard.owner_cache.get(&key) {
                return Some(k.clone());
            }
            if !guard.owner_cache.contains_key(&key) {
                return None;
            }
        }
        let mut guard = self.facts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !guard.matches_facts(facts) {
            return None;
        }
        let (o, key_opt, _) = guard.owner_cache.get_mut(&key)?;
        Some(key_opt.get_or_insert_with(|| owner_key(o)).clone())
    }

    fn get_resolved(&self, names: &Arc<Names>, query: &DesignQuery) -> Option<Arc<ResolvedDesign>> {
        let guard = self.inner[query_shard(query)].read().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.matches_names(names).then(|| guard.resolved.get(query).cloned()).flatten()
    }

    fn put_resolved(&self, names: &Arc<Names>, query: DesignQuery, entry: Arc<ResolvedDesign>) -> Arc<ResolvedDesign> {
        let mut guard = self.inner[query_shard(&query)].write().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.ensure_names(names);
        if let Some(existing) = guard.resolved.get(&query) {
            return Arc::clone(existing);
        }
        if guard.resolved.len() >= SHARD_RESOLVED_LIMIT {
            guard.resolved.clear();
        }
        guard.resolved.insert(query, Arc::clone(&entry));
        entry
    }

    fn name(&self, names: &Arc<Names>, query: &NameQuery) -> TextValue {
        let sh = hash_shard(query);
        if self.has_any_names.load(std::sync::atomic::Ordering::Acquire) {
            let guard = self.aux_names[sh].read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.matches_names(names)
                && let Some(cached) = guard.name_cache.get(query)
            {
                return cached.clone();
            }
        }
        let made = query.text(names);
        let mut guard = self.aux_names[sh].write().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.ensure_names(names);
        if guard.name_cache.len() >= SHARD_RESOLVED_LIMIT {
            guard.name_cache.clear();
        }
        let out = guard.name_cache.entry(query.clone()).or_insert_with(|| made.clone()).clone();
        self.has_any_names.store(true, std::sync::atomic::Ordering::Release);
        out
    }

    fn category(&self, definitions: &Definitions, equipment: &str, capital: bool) -> Result<Option<Category>, String> {
        if capital {
            return Ok(Some(Category::CapitalShips));
        }
        let key = (equipment.to_owned(), false);
        {
            let guard = self.aux_cats.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(cached) = guard.get(&key) {
                return cached.clone();
            }
        }
        let made = definitions.equipment_category(equipment).and_then(|token| Category::of_type(token.as_deref(), false));
        let mut guard = self.aux_cats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.entry(key).or_insert_with(|| made.clone()).clone()
    }

    fn icon(&self, definitions: &Definitions, query: &VariantIconQuery) -> Result<Option<Picture>, String> {
        let sh = hash_shard(query);
        if self.has_any_icons.load(std::sync::atomic::Ordering::Acquire) {
            let guard = self.aux_icons[sh].read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(cached) = guard.get(query) {
                return cached.clone();
            }
        }
        let made = definitions.variant_icon(query);
        let mut guard = self.aux_icons[sh].write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.len() >= SHARD_RESOLVED_LIMIT {
            guard.clear();
        }
        let out = guard.entry(query.clone()).or_insert_with(|| made.clone()).clone();
        self.has_any_icons.store(true, std::sync::atomic::Ordering::Release);
        out
    }
}

fn push_unique(list: &mut Vec<u64>, value: u64) {
    match list.last() {
        Some(&last) if last < value => list.push(value),
        Some(&last) if last == value => {}
        None => list.push(value),
        _ => {
            if let Err(pos) = list.binary_search(&value) {
                list.insert(pos, value);
            }
        }
    }
}

pub struct Designs {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    first: usize,
    variant: [usize; 10],
    literal: usize,
    name_tag: usize,
    link: usize,
    originals: Arc<Result<HashMap<u32, Vec<u8>>, String>>,
    icon_columns: variant_icons::Columns,
    facts: Arc<Result<HourFacts, String>>,
    memo: FastMap<u64, (Arc<ResolvedDesign>, [u8; 16])>,
    unread: Option<Arc<ResolvedDesign>>,
    name_memo: FastMap<u64, (TextValue, [u8; 16])>,
    by_lexical: FastMap<u32, Vec<u64>>,
    by_slot: FastMap<u32, Vec<u64>>,
    unlinked: FastSet<u64>,
    stale: bool,
}

impl Designs {
    pub fn memory_bytes(&self) -> usize {
        let mut total = size_of::<Self>()
            .saturating_add(self.memo.capacity().saturating_mul(size_of::<u64>() + size_of::<(Arc<ResolvedDesign>, [u8; 16])>() + 1))
            .saturating_add(self.name_memo.capacity().saturating_mul(size_of::<u64>() + size_of::<(TextValue, [u8; 16])>() + 1))
            .saturating_add(self.by_lexical.capacity().saturating_mul(size_of::<u32>() + size_of::<Vec<u64>>() + 1))
            .saturating_add(self.by_slot.capacity().saturating_mul(size_of::<u32>() + size_of::<Vec<u64>>() + 1))
            .saturating_add(self.unlinked.capacity().saturating_mul(size_of::<u64>() + 1));
        for v in self.by_lexical.values() {
            total = total.saturating_add(v.capacity().saturating_mul(size_of::<u64>()));
        }
        for v in self.by_slot.values() {
            total = total.saturating_add(v.capacity().saturating_mul(size_of::<u64>()));
        }
        if let Ok(originals) = self.originals.as_ref() {
            total = total.saturating_add(originals.capacity().saturating_mul(size_of::<u32>() + size_of::<Vec<u8>>() + 1));
            for v in originals.values() {
                total = total.saturating_add(v.capacity());
            }
        }
        total
    }

    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>, first: usize) -> Self {
        Self {
            names,
            definitions,
            first,
            variant: VARIANT_FIELDS.map(|field| fold::column(TableId::VariantDefinitions, field)),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            name_tag: fold::column(TableId::CountryAppearance, "name_tag"),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            originals: Arc::new(Ok(HashMap::new())),
            icon_columns: variant_icons::Columns::default(),
            facts: Arc::new(Err("The hour's country facts for equipment icons are not read yet".to_owned())),
            memo: HashMap::with_hasher(FastHash),
            unread: None,
            name_memo: HashMap::with_hasher(FastHash),
            by_lexical: HashMap::with_hasher(FastHash),
            by_slot: HashMap::with_hasher(FastHash),
            unlinked: HashSet::with_hasher(FastHash),
            stale: true,
        }
    }

    fn input<'a>(&self, at: &Hour<'a>, which: usize) -> In<'a> {
        at.input(self.first + which)
    }

    pub fn forget(&mut self) {
        self.memo.clear();
        self.name_memo.clear();
        self.by_lexical.clear();
        self.by_slot.clear();
        self.unlinked.clear();
        self.stale = true;
    }

    pub fn variant_fields(&self) -> &[usize; 10] {
        &self.variant
    }

    pub fn reset_for_full(&mut self, at: &Hour<'_>) {
        let _ = self.reset_for_full_changed(at);
    }

    /// Refreshes originals and icon facts for a full/fresh hour and clears per-instance memo.
    /// Returns `None` if all country slots must be treated as invalidated (first load or error),
    /// or `Some(dirty_slots)` containing only the canonical country slots whose originals or
    /// icon facts actually changed since the previous hour.
    pub fn reset_for_full_changed(&mut self, at: &Hour<'_>) -> Option<HashSet<u32>> {
        let (lexical, appearance, links) = (self.input(at, LEXICAL), self.input(at, APPEARANCE), self.input(at, LINKS));
        let changed = |input: &In<'_>| input.whole || input.moved || !input.quiet();
        let was_stale = self.stale;
        let mut dirty_slots: Option<HashSet<u32>> = (!was_stale).then(HashSet::new);
        if was_stale || changed(&appearance) || changed(&links) {
            let next = self.definitions.design_cache().originals_for_tick(at.tick, || self.originals(&appearance, &links));
            let differed = was_stale || (!Arc::ptr_eq(&self.originals, &next) && *next != *self.originals);
            if differed && !was_stale {
                match (self.originals.as_ref(), next.as_ref()) {
                    (Ok(a), Ok(b)) => {
                        if let Some(slots) = dirty_slots.as_mut() {
                            for (&slot, val) in a {
                                if b.get(&slot) != Some(val) {
                                    slots.insert(slot);
                                }
                            }
                            for (&slot, val) in b {
                                if a.get(&slot) != Some(val) {
                                    slots.insert(slot);
                                }
                            }
                        }
                    }
                    _ => dirty_slots = None,
                }
            }
            self.originals = next;
        }
        let tables = self.icon_tables(at);
        if was_stale
            || match self.facts.as_ref() {
                Ok(held) => held.relevant_change(&tables, &self.icon_columns),
                Err(_) => changed(&links) || lexical.whole || lexical.moved || tables.changed(),
            }
        {
            let next = self.definitions.design_cache().facts_for_tick(at.tick, || HourFacts::read(&tables, &self.icon_columns));
            let differed = was_stale || (!Arc::ptr_eq(&self.facts, &next) && *next != *self.facts);
            if differed && !was_stale {
                match (self.facts.as_ref(), next.as_ref()) {
                    (Ok(a), Ok(b)) => match a.changed_slots(b) {
                        Some(changed) => {
                            if let Some(slots) = dirty_slots.as_mut() {
                                slots.extend(changed);
                            }
                        }
                        None => dirty_slots = None,
                    },
                    _ => dirty_slots = None,
                }
            }
            self.facts = next;
        }
        self.stale = false;
        self.memo.clear();
        self.name_memo.clear();
        self.by_lexical.clear();
        self.by_slot.clear();
        self.unlinked.clear();
        dirty_slots
    }

    pub fn changes(&mut self, at: &Hour<'_>, holders_changed: bool) -> Changed {
        let (definitions, lexical, appearance, links) = (self.input(at, DEFINITIONS), self.input(at, LEXICAL), self.input(at, APPEARANCE), self.input(at, LINKS));
        let changed = |input: &In<'_>| input.whole || input.moved || !input.quiet();
        let was_stale = self.stale;
        let mut dirty_slots: Option<HashSet<u32>> = Some(HashSet::new());
        let originals_changed = if was_stale || changed(&appearance) || changed(&links) {
            let next = self.definitions.design_cache().originals_for_tick(at.tick, || self.originals(&appearance, &links));
            let differed = was_stale || (!Arc::ptr_eq(&self.originals, &next) && *next != *self.originals);
            if differed && !was_stale {
                match (self.originals.as_ref(), next.as_ref()) {
                    (Ok(a), Ok(b)) => {
                        if let Some(slots) = dirty_slots.as_mut() {
                            for (&slot, val) in a {
                                if b.get(&slot) != Some(val) {
                                    slots.insert(slot);
                                }
                            }
                            for (&slot, val) in b {
                                if a.get(&slot) != Some(val) {
                                    slots.insert(slot);
                                }
                            }
                        }
                    }
                    _ => dirty_slots = None,
                }
            }
            self.originals = next;
            differed
        } else {
            false
        };
        let tables = self.icon_tables(at);
        let facts_changed = if was_stale
            || match self.facts.as_ref() {
                Ok(held) => held.relevant_change(&tables, &self.icon_columns),
                Err(_) => changed(&links) || lexical.whole || lexical.moved || tables.changed(),
            }
        {
            let next = self.definitions.design_cache().facts_for_tick(at.tick, || HourFacts::read(&tables, &self.icon_columns));
            let differed = was_stale || (!Arc::ptr_eq(&self.facts, &next) && *next != *self.facts);
            if differed && !was_stale {
                match (self.facts.as_ref(), next.as_ref()) {
                    (Ok(a), Ok(b)) => match a.changed_slots(b) {
                        Some(changed) => {
                            if let Some(slots) = dirty_slots.as_mut() {
                                slots.extend(changed);
                            }
                        }
                        None => dirty_slots = None,
                    },
                    _ => dirty_slots = None,
                }
            }
            self.facts = next;
            differed
        } else {
            false
        };
        let lexical_moved = lexical.whole || lexical.moved;
        let hard_all = was_stale || lexical_moved || definitions.whole || definitions.moved;
        let soft_all = originals_changed || facts_changed || holders_changed;
        self.stale = false;
        if hard_all {
            self.memo.clear();
            self.name_memo.clear();
            self.by_lexical.clear();
            self.by_slot.clear();
            self.unlinked.clear();
            return Changed { all: true, variants: Vec::new() };
        }
        let mut variants: Vec<u64> = definitions.deleted().iter().map(|&(_, key)| key as u64).chain(definitions.touched().into_iter().map(|(_, key)| key as u64)).collect();
        if !lexical.quiet() {
            for (_, key) in lexical.deleted().iter().copied().chain(lexical.touched()) {
                if let Some(hit) = self.by_lexical.get(&(key as u32)) {
                    variants.extend(hit.iter().copied());
                }
            }
        }
        if soft_all {
            let Some(holders) = at.try_holders() else {
                self.memo.clear();
                self.name_memo.clear();
                self.by_lexical.clear();
                self.by_slot.clear();
                self.unlinked.clear();
                return Changed { all: true, variants: Vec::new() };
            };
            if holders_changed {
                if holders.whole() || (holders.renamed() && holders.changed().is_empty()) {
                    dirty_slots = None;
                } else if let Some(slots) = dirty_slots.as_mut() {
                    slots.extend(holders.changed().iter().copied());
                }
            }
            let candidates: Vec<u64> = match dirty_slots {
                None => {
                    let mut list: Vec<u64> = self.memo.keys().copied().chain(self.name_memo.keys().copied()).collect();
                    list.sort_unstable();
                    list.dedup();
                    list
                }
                Some(slots) => {
                    let mut list = if changed(&links) || facts_changed { self.unlinked.iter().copied().collect() } else { Vec::new() };
                    for slot in slots {
                        if let Some(hit) = self.by_slot.get(&slot) {
                            list.extend(hit.iter().copied());
                        }
                    }
                    list.sort_unstable();
                    list.dedup();
                    list
                }
            };
            for variant in candidates {
                if let Some(&(_, old_digest)) = self.memo.get(&variant) {
                    let (next_query, token, slots, _, _) = self.query(at, holders, variant);
                    self.index_variant(variant, token, slots);
                    if old_digest != query_digest(&next_query) {
                        variants.push(variant);
                    }
                } else if let Some(&(_, old_digest)) = self.name_memo.get(&variant) {
                    let (next_name, token, slots) = self.name_query(at, holders, variant);
                    self.index_variant(variant, token, slots);
                    if old_digest != query_digest(&next_name) {
                        variants.push(variant);
                    }
                }
            }
        }
        variants.sort_unstable();
        variants.dedup();
        for variant in &variants {
            self.memo.remove(variant);
            self.name_memo.remove(variant);
        }
        Changed { all: false, variants }
    }

    fn icon_tables<'a>(&self, at: &Hour<'a>) -> variant_icons::Tables<'a> {
        let icon = |which: usize| self.input(at, ICONS + which);
        variant_icons::Tables {
            links: self.input(at, LINKS),
            lexical: self.input(at, LEXICAL),
            countries: icon(0),
            appearance: icon(1),
            reserved: icon(2),
            parties: icon(3),
            politics: icon(4),
            factions: icon(5),
            members: icon(6),
            states: icon(7),
        }
    }

    fn originals(&self, appearance: &In<'_>, links: &In<'_>) -> Result<HashMap<u32, Vec<u8>>, String> {
        if !appearance.complete() {
            return Err(format!("{}, so the equipment creator's original tag is unknown", appearance.refusal()));
        }
        if !links.complete() {
            return Err(format!("{}, so the equipment creator's original tag is unknown", links.refusal()));
        }
        let mut rows = appearance.rows();
        rows.sort_unstable_by_key(|&(_, key)| key);
        let mut originals = HashMap::with_capacity(rows.len());
        for (slot, key) in rows {
            if let Some(canonical) = links.find(key).and_then(|at| links.number(self.link, at)) {
                originals.insert(canonical as u32, appearance.text(self.name_tag, slot).unwrap_or_default().to_vec());
            }
        }
        Ok(originals)
    }

    pub fn slot(&self, at: &Hour<'_>, raw: u32) -> Result<u32, String> {
        linked(&self.input(at, LINKS), self.link, raw)
    }

    pub fn design(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> Design {
        self.held(at, holders, variant).design.clone()
    }

    fn index_variant(&mut self, variant: u64, token: Option<u32>, slots: Option<(Option<u32>, Option<u32>)>) {
        if let Some(token) = token {
            push_unique(self.by_lexical.entry(token).or_default(), variant);
        }
        match slots {
            Some((a, b)) => {
                for slot in a.into_iter().chain(b) {
                    push_unique(self.by_slot.entry(slot).or_default(), variant);
                }
            }
            None => {
                self.unlinked.insert(variant);
            }
        }
    }

    fn name_query(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> (NameQuery, Option<u32>, Option<(Option<u32>, Option<u32>)>) {
        let definitions = self.input(at, DEFINITIONS);
        if !definitions.complete() {
            return (NameQuery::Failed(definitions.refusal().to_string()), None, None);
        }
        let Some(slot) = definitions.find(u128::from(variant)) else {
            return (NameQuery::Failed(NOT_NAMED.to_owned()), None, None);
        };
        let variant_cols = self.variant;
        let token = definitions.number(variant_cols[0], slot).unwrap_or(0) as u32;
        let creator = definitions.number(variant_cols[1], slot).unwrap_or(0) as u32;
        let origin = definitions.number(variant_cols[2], slot).unwrap_or(0) as u32;
        let equipment = self.token_cached(at, token);
        let name_query = self.name_with(at, holders, &definitions, slot, &equipment);
        let links = self.input(at, LINKS);
        let resolve_slot = |raw: u32| -> Result<Option<u32>, ()> {
            if (raw as i32) <= 0 {
                Ok(None)
            } else {
                linked(&links, self.link, raw).map(Some).map_err(|_| ())
            }
        };
        let slots = match (resolve_slot(creator), resolve_slot(origin)) {
            (Ok(a), Ok(b)) => Some((a, b)),
            _ => None,
        };
        (name_query, Some(token), slots)
    }

    pub fn design_name(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> TextValue {
        if let Some((entry, _)) = self.memo.get(&variant) {
            return entry.design.name.clone();
        }
        if let Some((name, _)) = self.name_memo.get(&variant) {
            return name.clone();
        }
        let (name_query, token, slots) = self.name_query(at, holders, variant);
        let digest = query_digest(&name_query);
        let name = self.definitions.design_cache().name(&self.names, &name_query);
        self.index_variant(variant, token, slots);
        self.name_memo.insert(variant, (name.clone(), digest));
        name
    }

    pub fn design_keyed(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> (Design, NameKey) {
        let (design, shared) = self.design_shared(at, holders, variant);
        (design, shared.key())
    }

    pub fn design_shared(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> (Design, Arc<SharedKey>) {
        if let Some((entry, _)) = self.memo.get(&variant)
            && let Some(shared) = entry.shared.get()
        {
            return (entry.design.clone(), Arc::clone(shared));
        }
        let (entry, digest, token, slots, unread) = self.resolve_entry(at, holders, variant);
        let shared = Arc::clone(entry.shared.get().expect("resolve_entry initializes shared key"));
        let design = entry.design.clone();
        if !unread {
            self.index_variant(variant, token, slots);
            self.memo.insert(variant, (entry, digest));
        }
        (design, shared)
    }

    fn resolve_design(&self, query: &DesignQuery) -> Design {
        let (name_query, picked) = match query {
            DesignQuery::Missing(why) => return Design::missing(why),
            DesignQuery::Read { name, picture } => (name, picture),
        };
        let cache = self.definitions.design_cache();
        let name = cache.name(&self.names, name_query);
        let short = shown_text(&name).unwrap_or("Equipment").to_owned();
        let (picture, entry) = match picked {
            Picked::Asked(query) => (cache.icon(&self.definitions, query).map(|picture| picture.ok_or_else(|| no_picture(&query.equipment))), &query.entry),
            Picked::Unasked { why, entry } | Picked::Unpictured { why, entry, .. } => (Err(why.clone()), entry),
        };
        let category = match picked {
            Picked::Asked(query) => cache.category(&self.definitions, &query.equipment, query.capital),
            Picked::Unpictured { equipment, capital, .. } => cache.category(&self.definitions, equipment, *capital),
            Picked::Unasked { why, .. } => Err(why.clone()),
        };
        let art = match picture {
            Ok(Ok(Picture::Sprite(name))) => art::equipment(EquipmentIcon::Sprite(&name), short),
            Ok(Ok(Picture::Path(path))) => art::equipment(EquipmentIcon::Path(&path), short),
            Ok(Err(none)) => art::equipment(EquipmentIcon::Unresolved(&none), short),
            Err(why) => match entry {
                RecordedIcon::Sprite(name) if usable(name) => art::equipment(EquipmentIcon::Sprite(name), short),
                RecordedIcon::Path(path) if usable(path) => art::equipment(EquipmentIcon::Path(path), short),
                _ => art::equipment(EquipmentIcon::Unresolved(&why), short),
            },
        };
        Design { name, art, category }
    }

    fn resolve_entry(&self, at: &Hour<'_>, holders: &Holders, variant: u64) -> (Arc<ResolvedDesign>, [u8; 16], Option<u32>, Option<(Option<u32>, Option<u32>)>, bool) {
        let (query, token, slots, designer_id, owner_id) = self.query(at, holders, variant);
        if let DesignQuery::Missing(why) = &query
            && why != NOT_NAMED
        {
            let shared = SharedKey::new(query.key_with(None, None));
            let entry = Arc::new(ResolvedDesign::new(Design::missing(why), shared));
            return (entry, [0; 16], None, None, true);
        }
        let digest = query_digest(&query);
        let cache = self.definitions.design_cache();
        let entry = match cache.get_resolved(&self.names, &query) {
            Some(entry) => {
                entry.ensure_shared(|| {
                    let designer_k = designer_id.and_then(|id| cache.designer_key_for(&self.facts, id));
                    let owner_k = owner_id.and_then(|id| cache.owner_key_for(&self.facts, id));
                    SharedKey::new(query.key_with(designer_k, owner_k))
                });
                entry
            }
            None => {
                let design = self.resolve_design(&query);
                let designer_k = designer_id.and_then(|id| cache.designer_key_for(&self.facts, id));
                let owner_k = owner_id.and_then(|id| cache.owner_key_for(&self.facts, id));
                let shared = SharedKey::new(query.key_with(designer_k, owner_k));
                let fresh = Arc::new(ResolvedDesign::new(design, shared));
                cache.put_resolved(&self.names, query, fresh)
            }
        };
        (entry, digest, token, slots, false)
    }

    #[expect(clippy::too_many_arguments, reason = "fast fingerprint borrows pre-snapshotted per-batch maps and scratch caches")]
    fn raw_fingerprint_fast<'a>(
        &self,
        definitions: &In<'a>,
        lexical: &In<'a>,
        holders: &Holders,
        slot: Option<u32>,
        links_map: Option<&FastMap<u32, u32>>,
        designer_digests: &FastMap<u32, [u8; 16]>,
        owner_digests: &FastMap<(u32, u32), [u8; 16]>,
        token_bytes: &mut FastMap<u32, Option<&'a [u8]>>,
    ) -> Option<(u128, u32, Option<(Option<u32>, Option<u32>)>)> {
        let links_map = links_map?;
        if !definitions.complete() || !lexical.complete() {
            return None;
        }
        let slot = slot?;
        let variant_cols = self.variant;
        let number = |field: usize| definitions.number(variant_cols[field], slot).unwrap_or(0);
        let bytes = |field: usize| definitions.text(variant_cols[field], slot).unwrap_or_default();
        let token = number(0) as u32;
        let equip_bytes = *token_bytes
            .entry(token)
            .or_insert_with(|| lexical.find(u128::from(token)).and_then(|s| lexical.text(self.literal, s)).filter(|b| !b.is_empty()));
        let equip_bytes = equip_bytes?;
        let creator = number(1) as u32;
        let origin = number(2) as u32;
        let append = number(3) != 0;
        let own = bytes(4);
        let suffix = bytes(5);
        let active = number(6) as u8;
        let kind = number(7) as u32;
        let icon = bytes(8);
        let capital = (number(9) as u64 & variant_icons::CAPITAL_FLAG) != 0;
        let resolve_slot = |raw: u32| -> Option<Option<u32>> {
            if (raw as i32) <= 0 {
                Some(None)
            } else {
                links_map.get(&raw).copied().map(Some)
            }
        };
        let slot_a = resolve_slot(creator)?;
        let slot_b = resolve_slot(origin)?;
        let slots = Some((slot_a, slot_b));
        let naming_tag_bytes: Option<&[u8]> = if own.is_empty() {
            match naming_country(creator, origin) {
                NamingCountry::Origin(_) => {
                    let s = slot_b?;
                    match holders.holding().holder(s) {
                        Some(Holder::One { tag, .. }) => Some(tag.as_bytes()),
                        _ => return None,
                    }
                }
                NamingCountry::Creator(0) => None,
                NamingCountry::Creator(_) => {
                    let s = slot_a?;
                    let originals = self.originals.as_ref().as_ref().ok()?;
                    match originals.get(&s) {
                        Some(tag) if !tag.is_empty() => Some(tag.as_slice()),
                        Some(_) => match holders.holding().holder(s) {
                            Some(Holder::One { tag, .. }) => Some(tag.as_bytes()),
                            _ => return None,
                        },
                        None => return None,
                    }
                }
            }
        } else {
            None
        };
        use std::hash::{BuildHasher as _, Hash as _, Hasher as _};
        let mut h1 = FastHash.build_hasher();
        let mut h2 = AltHasher::new();
        macro_rules! feed {
            ($val:expr) => {
                ($val).hash(&mut h1);
                ($val).hash(&mut h2);
            };
        }
        feed!(equip_bytes);
        feed!(own);
        feed!(naming_tag_bytes);
        feed!(append);
        feed!(suffix);
        feed!(active);
        feed!(kind);
        feed!(icon);
        feed!(capital);
        if self.facts.is_ok() {
            feed!(1u8);
            let pool = kind == 1 && icon == b".";
            if pool {
                feed!(designer_digests.get(&creator)?);
            }
            feed!(owner_digests.get(&(creator, origin))?);
        } else {
            feed!(0u8);
        }
        let fp = (u128::from(h1.finish()) << 64) | u128::from(h2.finish());
        Some((fp, token, slots))
    }

    #[expect(clippy::too_many_arguments, clippy::type_complexity, reason = "fast query builder reuses pre-snapshotted per-batch maps and thread-local caches")]
    fn query_fast(
        &self,
        at: &Hour<'_>,
        definitions: &In<'_>,
        holders: &Holders,
        variant: u64,
        slot: Option<u32>,
        links_map: Option<&FastMap<u32, u32>>,
        designer_map: &FastMap<u32, Result<Option<Shared<IconDesigner>>, String>>,
        owner_map: &FastMap<(u32, u32), Result<Option<Shared<IconOwner>>, String>>,
        token_local: &mut FastMap<u32, Result<String, String>>,
        naming_tag_local: &mut FastMap<(u32, u32), Result<Option<String>, String>>,
    ) -> (DesignQuery, Option<u32>, Option<(Option<u32>, Option<u32>)>, Option<u32>, Option<(u32, u32)>) {
        if !definitions.complete() {
            return (DesignQuery::Missing(definitions.refusal().to_string()), None, None, None, None);
        }
        let Some(slot) = slot else {
            return (DesignQuery::Missing(NOT_NAMED.to_owned()), None, None, None, None);
        };
        let variant_cols = self.variant;
        let number = |field: usize| definitions.number(variant_cols[field], slot).unwrap_or(0);
        let bytes = |field: usize| definitions.text(variant_cols[field], slot).unwrap_or_default();
        let token = number(0) as u32;
        let creator = number(1) as u32;
        let origin = number(2) as u32;
        let equipment = token_local.entry(token).or_insert_with(|| self.token_cached(at, token)).clone();
        let own = bytes(4);
        let name = 'name: {
            let base = if own.is_empty() {
                let token_str = match &equipment {
                    Ok(t) => t.clone(),
                    Err(why) => break 'name NameQuery::Failed(why.clone()),
                };
                let tag_res = naming_tag_local.entry((creator, origin)).or_insert_with(|| match links_map {
                    Some(map) => match naming_country(creator, origin) {
                        NamingCountry::Origin(raw) => {
                            let canonical = map.get(&raw).copied().ok_or_else(|| "This country is not known at this hour".to_owned())?;
                            tag_of(holders, canonical).map(Some)
                        }
                        NamingCountry::Creator(0) => Ok(None),
                        NamingCountry::Creator(raw) => {
                            let canonical = map.get(&raw).copied().ok_or_else(|| "This country is not known at this hour".to_owned())?;
                            let originals = self.originals.as_ref().as_ref().map_err(Clone::clone)?;
                            match originals.get(&canonical) {
                                Some(tag) if !tag.is_empty() => std::str::from_utf8(tag)
                                    .map(|tag| Some(tag.to_owned()))
                                    .map_err(|_| "The equipment creator's original tag is not UTF-8".to_owned()),
                                Some(_) => tag_of(holders, canonical).map(Some),
                                None => Err(format!("Country appearance lacks the equipment creator's row (country slot {canonical})")),
                            }
                        }
                    },
                    None => self.naming_tag(at, holders, creator, origin),
                });
                match tag_res {
                    Ok(tag) => Base::Localised { tag: tag.clone(), token: token_str },
                    Err(why) => break 'name NameQuery::Failed(why.clone()),
                }
            } else {
                match std::str::from_utf8(own) {
                    Ok(own) => Base::Own(own.to_owned()),
                    Err(_) => break 'name NameQuery::Failed("The design's own name is not UTF-8".to_owned()),
                }
            };
            let Ok(suffix) = std::str::from_utf8(bytes(5)) else {
                break 'name NameQuery::Failed("The design's variant name is not UTF-8".to_owned());
            };
            NameQuery::Made { base, append: number(3) != 0, suffix: suffix.to_owned() }
        };
        let resolve_slot = |raw: u32| -> Result<Option<u32>, ()> {
            if (raw as i32) <= 0 {
                Ok(None)
            } else if let Some(map) = links_map {
                map.get(&raw).copied().map(Some).ok_or(())
            } else {
                Err(())
            }
        };
        let slots = match (resolve_slot(creator), resolve_slot(origin)) {
            (Ok(a), Ok(b)) => Some((a, b)),
            _ => None,
        };
        let active = number(6) as u8;
        let kind = number(7) as u32;
        let icon = bytes(8);
        let flags = number(9) as u64;
        let entry = variant_icons::recorded_icon(variant, active, kind, icon);
        let (picture, designer_id, owner_id) = match equipment {
            Err(why) => (Picked::Unasked { why, entry }, None, None),
            Ok(equipment) => match self.facts.as_ref() {
                Ok(_) => {
                    let pool = entry == RecordedIcon::Pool;
                    let (designer, designer_id) = if pool {
                        let d = designer_map
                            .get(&creator)
                            .cloned()
                            .unwrap_or_else(|| self.definitions.design_cache().designer_for(&self.facts, creator));
                        (d, Some(creator))
                    } else {
                        (Ok(None), None)
                    };
                    let owner_key_id = (creator, origin);
                    let owner = owner_map
                        .get(&owner_key_id)
                        .cloned()
                        .unwrap_or_else(|| self.definitions.design_cache().owner_for(&self.facts, creator, origin));
                    let query = VariantIconQuery {
                        equipment,
                        entry,
                        capital: flags & variant_icons::CAPITAL_FLAG != 0,
                        designer,
                        owner,
                    };
                    (Picked::Asked(Box::new(query)), designer_id, Some(owner_key_id))
                }
                Err(_) => (
                    Picked::Unpictured {
                        why: "Equipment icons are not known at this hour".to_owned(),
                        entry,
                        equipment,
                        capital: flags & variant_icons::CAPITAL_FLAG != 0,
                    },
                    None,
                    None,
                ),
            },
        };
        (DesignQuery::Read { name, picture }, Some(token), slots, designer_id, owner_id)
    }

    pub fn design_batch(&mut self, at: &Hour<'_>, holders: &Holders, variants: &[u64]) -> Vec<Design> {
        if variants.len() < 128 {
            return variants.iter().map(|&v| self.design(at, holders, v)).collect();
        }
        let missing: Vec<u64> = variants.iter().copied().filter(|v| !self.memo.contains_key(v)).collect();
        if !missing.is_empty() {
            let defs = self.input(at, DEFINITIONS);
            let defs_complete = defs.complete();
            let missing_slots: Vec<(u64, Option<u32>)> = if defs_complete {
                use rayon::prelude::*;
                design_pool().install(|| missing.par_iter().map(|&v| (v, defs.find(u128::from(v)))).collect())
            } else {
                missing.iter().map(|&v| (v, None)).collect()
            };
            self.resolve_missing_slots(at, holders, missing_slots);
        }
        variants.iter().map(|v| self.memo[v].0.design.clone()).collect()
    }

    pub fn design_batch_held_with_slots(&mut self, at: &Hour<'_>, holders: &Holders, pairs: &[(u64, u32)]) -> Vec<HeldDesign> {
        if pairs.len() < 128 {
            return pairs.iter().map(|&(v, _)| HeldDesign(Arc::clone(&self.held_arc(at, holders, v)))).collect();
        }
        let defs_complete = self.input(at, DEFINITIONS).complete();
        let missing_slots: Vec<(u64, Option<u32>)> = pairs
            .iter()
            .filter(|&&(v, _)| !self.memo.contains_key(&v))
            .map(|&(v, s)| (v, defs_complete.then_some(s)))
            .collect();
        if !missing_slots.is_empty() {
            self.resolve_missing_slots(at, holders, missing_slots);
        }
        pairs.iter().map(|&(v, _)| HeldDesign(Arc::clone(&self.memo[&v].0))).collect()
    }

    pub fn design_batch_with_slots(&mut self, at: &Hour<'_>, holders: &Holders, pairs: &[(u64, u32)]) -> Vec<Design> {
        self.design_batch_held_with_slots(at, holders, pairs)
            .into_iter()
            .map(|h| h.0.design.clone())
            .collect()
    }

    fn resolve_missing_slots(&mut self, at: &Hour<'_>, holders: &Holders, missing_slots: Vec<(u64, Option<u32>)>) {
            let prof_rm = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
            let rm_t0 = prof_rm.then(std::time::Instant::now);
            let rm_n = missing_slots.len();
            // Snapshot links and lightweight designer/owner digests ONCE before spawning workers.
            let defs = self.input(at, DEFINITIONS);
            let lexical = self.input(at, LEXICAL);
            let links = self.input(at, LINKS);
            let links_map: Option<FastMap<u32, u32>> = if links.complete() {
                let rows = links.rows();
                let mut map = HashMap::with_capacity_and_hasher(rows.len(), FastHash);
                for (slot, key) in rows {
                    if let (Ok(raw), Some(canon)) = (u32::try_from(key), links.number(self.link, slot).and_then(|n| u32::try_from(n).ok())) {
                        map.insert(raw, canon);
                    }
                }
                Some(map)
            } else {
                None
            };
            let cache = self.definitions.design_cache();
            let mut designer_digests: FastMap<u32, [u8; 16]> = HashMap::with_hasher(FastHash);
            let mut owner_digests: FastMap<(u32, u32), [u8; 16]> = HashMap::with_hasher(FastHash);
            let mut has_fast = false;
            if self.facts.is_ok() {
                let mut creators = HashSet::with_hasher(FastHash);
                let mut pairs = HashSet::with_hasher(FastHash);
                let mut creator_list = Vec::new();
                let mut pair_list = Vec::new();
                for &(_, slot_opt) in &missing_slots {
                    if let Some(slot) = slot_opt {
                        let creator = defs.number(self.variant[1], slot).unwrap_or(0) as u32;
                        let origin = defs.number(self.variant[2], slot).unwrap_or(0) as u32;
                        if creators.insert(creator) {
                            creator_list.push(creator);
                        }
                        if pairs.insert((creator, origin)) {
                            pair_list.push((creator, origin));
                        }
                    }
                }
                cache.ensure_designers_and_owners(&self.facts, &creator_list, &pair_list);
                if cache.has_any_fast.load(std::sync::atomic::Ordering::Acquire) {
                    let mut fast_total = 0usize;
                    for shard in &cache.fast {
                        let guard = shard.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                        if guard.matches_names(&self.names) {
                            fast_total += guard.fast_resolved.len();
                        }
                    }
                    has_fast = fast_total * 2 >= missing_slots.len();
                }
                {
                    let guard = cache.facts.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if guard.matches_facts(&self.facts) {
                        designer_digests.reserve(guard.designer_cache.len());
                        for (&creator, (_, _, digest)) in &guard.designer_cache {
                            designer_digests.insert(creator, *digest);
                        }
                        owner_digests.reserve(guard.owner_cache.len());
                        for (&pair, (_, _, digest)) in &guard.owner_cache {
                            owner_digests.insert(pair, *digest);
                        }
                    }
                }
            } else if cache.has_any_fast.load(std::sync::atomic::Ordering::Acquire) {
                let mut fast_total = 0usize;
                for shard in &cache.fast {
                    let guard = shard.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if guard.matches_names(&self.names) {
                        fast_total += guard.fast_resolved.len();
                    }
                }
                has_fast = fast_total * 2 >= missing_slots.len();
            }
            use rayon::prelude::*;
            let chunk = missing_slots.len().div_ceil(12).max(64);
            let this: &Self = self;
            let links_map_ref = links_map.as_ref();
            let designer_digests_ref = &designer_digests;
            let owner_digests_ref = &owner_digests;
            type BatchItem = (u64, Option<DesignQuery>, Option<u128>, Arc<ResolvedDesign>, [u8; 16], Option<u32>, Option<(Option<u32>, Option<u32>)>);
            type MissedItem = (u64, Option<u128>, DesignQuery, [u8; 16], Option<u32>, Option<(Option<u32>, Option<u32>)>, Option<u32>, Option<(u32, u32)>);
            let mut resolved = Vec::with_capacity(missing_slots.len());
            let mut all_slow: Vec<(u64, Option<u32>, Option<u128>)> = Vec::new();
            if has_fast {
                let fast_phase: Vec<(Vec<BatchItem>, Vec<(u64, Option<u32>, Option<u128>)>)> = design_pool().install(|| {
                    missing_slots
                        .par_chunks(chunk)
                        .map(|slice| {
                            let cache = this.definitions.design_cache();
                            let mut out = Vec::with_capacity(slice.len());
                            let mut slow_variants: Vec<(u64, Option<u32>, Option<u128>)> = Vec::new();
                            let mut token_bytes_local: FastMap<u32, Option<&[u8]>> = HashMap::with_hasher(FastHash);
                            let guards: Vec<_> = cache
                                .fast
                                .iter()
                                .map(|s| s.read().unwrap_or_else(std::sync::PoisonError::into_inner))
                                .collect();
                            for &(variant, slot) in slice {
                                let fp_info = this.raw_fingerprint_fast(&defs, &lexical, holders, slot, links_map_ref, designer_digests_ref, owner_digests_ref, &mut token_bytes_local);
                                let guard = &guards[(variant as usize) & (RESOLVED_SHARDS - 1)];
                                if guard.matches_names(&this.names)
                                    && let Some((fp, token, slots)) = fp_info
                                    && let Some((hit, digest)) = guard.fast_resolved.get(&(variant, fp))
                                {
                                    out.push((variant, None, None, Arc::clone(hit), *digest, Some(token), slots));
                                } else {
                                    slow_variants.push((variant, slot, fp_info.map(|(fp, ..)| fp)));
                                }
                            }
                            (out, slow_variants)
                        })
                        .collect()
                });
                for (o, s) in fast_phase {
                    resolved.extend(o);
                    all_slow.extend(s);
                }
            } else {
                all_slow = missing_slots.into_iter().map(|(v, s)| (v, s, None)).collect();
            }
            let rm_t1 = prof_rm.then(std::time::Instant::now);
            let mut all_missed: Vec<MissedItem> = Vec::new();
            if !all_slow.is_empty() {
                let mut designer_map: FastMap<u32, Result<Option<Shared<IconDesigner>>, String>> = HashMap::with_hasher(FastHash);
                let mut owner_map: FastMap<(u32, u32), Result<Option<Shared<IconOwner>>, String>> = HashMap::with_hasher(FastHash);
                if self.facts.is_ok() {
                    let guard = cache.facts.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if guard.matches_facts(&self.facts) {
                        designer_map.reserve(guard.designer_cache.len());
                        for (&creator, (d, _, _)) in &guard.designer_cache {
                            designer_map.insert(creator, d.clone());
                        }
                        owner_map.reserve(guard.owner_cache.len());
                        for (&pair, (o, _, _)) in &guard.owner_cache {
                            owner_map.insert(pair, o.clone());
                        }
                    }
                }
                let designer_map_ref = &designer_map;
                let owner_map_ref = &owner_map;
                let slow_chunk = all_slow.len().div_ceil(8).max(64);
                let slow_phase: Vec<(Vec<BatchItem>, Vec<MissedItem>)> = design_pool().install(|| {
                    all_slow
                        .par_chunks(slow_chunk)
                        .map(|slice| {
                            let cache = this.definitions.design_cache();
                            let mut out = Vec::new();
                            let mut missed = Vec::new();
                            let mut token_bytes_local: FastMap<u32, Option<&[u8]>> = HashMap::with_hasher(FastHash);
                            let mut token_local: FastMap<u32, Result<String, String>> = HashMap::with_hasher(FastHash);
                            let mut naming_tag_local: FastMap<(u32, u32), Result<Option<String>, String>> = HashMap::with_hasher(FastHash);
                            let queries: Vec<_> = slice
                                .iter()
                                .map(|&(variant, slot, fp_in)| {
                                    let fp_opt = if has_fast {
                                        fp_in
                                    } else {
                                        this.raw_fingerprint_fast(&defs, &lexical, holders, slot, links_map_ref, designer_digests_ref, owner_digests_ref, &mut token_bytes_local)
                                            .map(|(fp, ..)| fp)
                                    };
                                    let (query, token, slots, designer_id, owner_id) = this.query_fast(
                                        at,
                                        &defs,
                                        holders,
                                        variant,
                                        slot,
                                        links_map_ref,
                                        designer_map_ref,
                                        owner_map_ref,
                                        &mut token_local,
                                        &mut naming_tag_local,
                                    );
                                    let digest = query_digest(&query);
                                    (variant, fp_opt, query, digest, token, slots, designer_id, owner_id)
                                })
                                .collect();
                            if !cache.has_any_resolved.load(std::sync::atomic::Ordering::Acquire) {
                                missed.extend(queries);
                            } else {
                                let guards: Vec<_> = cache
                                    .inner
                                    .iter()
                                    .map(|s| s.read().unwrap_or_else(std::sync::PoisonError::into_inner))
                                    .collect();
                                for (variant, fp_opt, query, digest, token, slots, designer_id, owner_id) in queries {
                                    let guard = &guards[(digest[0] as usize) & (RESOLVED_SHARDS - 1)];
                                    if guard.matches_names(&this.names)
                                        && let Some(hit) = guard.resolved.get(&query)
                                    {
                                        out.push((variant, None, fp_opt, Arc::clone(hit), digest, token, slots));
                                    } else {
                                        missed.push((variant, fp_opt, query, digest, token, slots, designer_id, owner_id));
                                    }
                                }
                            }
                            (out, missed)
                        })
                        .collect()
                });
                for (o, m) in slow_phase {
                    resolved.extend(o);
                    all_missed.extend(m);
                }
            }
            let rm_t2 = prof_rm.then(std::time::Instant::now);
            let mut made_names_vec: Vec<(NameQuery, TextValue)> = Vec::new();
            let mut made_cats_vec: Vec<(String, Result<Option<Category>, String>)> = Vec::new();
            let mut made_icons_vec: Vec<(VariantIconQuery, Result<Option<Picture>, String>)> = Vec::new();
            if !all_missed.is_empty() {
                // Deduplicate and compute unique NameQuery, equipment category, and VariantIconQuery
                // in parallel lanes so dedup + resolution overlap completely.
                let prof_dm = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
                let dm_t0 = prof_dm.then(std::time::Instant::now);
                let dm_n_miss = all_missed.len();
                let all_missed_ref = &all_missed;
                let (
                    (name_refs, hit_names, made_names, dm_n_names, dm_names_ms),
                    (cat_refs, hit_cats, made_cats, dm_n_cats, dm_cats_ms),
                    (icon_refs, hit_icons, made_icons, dm_n_icons, dm_icons_ms),
                ) = std::thread::scope(|scope| {
                    let t_nc = scope.spawn(|| {
                        design_pool().install(|| {
                            rayon::join(
                                || {
                                    let t = prof_dm.then(std::time::Instant::now);
                                    let mut hit_names: Vec<TextValue> = Vec::new();
                                    let mut need_names: Vec<NameQuery> = Vec::new();
                                    let mut seen_names: FastMap<&NameQuery, (bool, u32)> = HashMap::with_capacity_and_hasher(all_missed_ref.len(), FastHash);
                                    let mut name_refs: Vec<Option<(bool, u32)>> = Vec::with_capacity(all_missed_ref.len());
                                    if !cache.has_any_names.load(std::sync::atomic::Ordering::Acquire) {
                                        for (_, _, query, ..) in all_missed_ref {
                                            if let DesignQuery::Read { name, .. } = query {
                                                let n_ref = *seen_names.entry(name).or_insert_with(|| {
                                                    let idx = need_names.len() as u32;
                                                    need_names.push(name.clone());
                                                    (true, idx)
                                                });
                                                name_refs.push(Some(n_ref));
                                            } else {
                                                name_refs.push(None);
                                            }
                                        }
                                    } else {
                                        let names_guards: Vec<_> = cache
                                            .aux_names
                                            .iter()
                                            .map(|s| s.read().unwrap_or_else(std::sync::PoisonError::into_inner))
                                            .collect();
                                        for (_, _, query, ..) in all_missed_ref {
                                            if let DesignQuery::Read { name, .. } = query {
                                                let n_ref = if let Some(&slot) = seen_names.get(name) {
                                                    slot
                                                } else {
                                                    let g = &names_guards[hash_shard(name)];
                                                    let slot = if g.matches_names(&this.names)
                                                        && let Some(hit) = g.name_cache.get(name)
                                                    {
                                                        let idx = hit_names.len() as u32;
                                                        hit_names.push(hit.clone());
                                                        (false, idx)
                                                    } else {
                                                        let idx = need_names.len() as u32;
                                                        need_names.push(name.clone());
                                                        (true, idx)
                                                    };
                                                    seen_names.insert(name, slot);
                                                    slot
                                                };
                                                name_refs.push(Some(n_ref));
                                            } else {
                                                name_refs.push(None);
                                            }
                                        }
                                    }
                                    drop(seen_names);
                                    let n_names = need_names.len();
                                    let made_names = need_names
                                        .into_par_iter()
                                        .map(|q| {
                                            let v = q.text(&this.names);
                                            (q, v)
                                        })
                                        .collect::<Vec<_>>();
                                    (name_refs, hit_names, made_names, n_names, t.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0))
                                },
                                || {
                                    let t = prof_dm.then(std::time::Instant::now);
                                    let mut hit_cats: Vec<Result<Option<Category>, String>> = Vec::new();
                                    let mut need_cats: Vec<String> = Vec::new();
                                    let mut seen_cats: FastMap<&str, (bool, u32)> = HashMap::with_capacity_and_hasher(64, FastHash);
                                    let mut cat_refs: Vec<Option<(bool, u32)>> = Vec::with_capacity(all_missed_ref.len());
                                    {
                                        let cats_guard = cache.aux_cats.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                                        let cats_ok = !cats_guard.is_empty();
                                        for (_, _, query, ..) in all_missed_ref {
                                            let equip_opt = match query {
                                                DesignQuery::Read { picture: Picked::Asked(icon_q), .. } if !icon_q.capital => Some(icon_q.equipment.as_str()),
                                                DesignQuery::Read { picture: Picked::Unpictured { equipment, capital, .. }, .. } if !*capital => Some(equipment.as_str()),
                                                _ => None,
                                            };
                                            let c_ref = equip_opt.map(|equip| {
                                                if let Some(&slot) = seen_cats.get(equip) {
                                                    slot
                                                } else {
                                                    let slot = if cats_ok
                                                        && let Some(hit) = cats_guard.get(&(equip.to_owned(), false))
                                                    {
                                                        let idx = hit_cats.len() as u32;
                                                        hit_cats.push(hit.clone());
                                                        (false, idx)
                                                    } else {
                                                        let idx = need_cats.len() as u32;
                                                        need_cats.push(equip.to_owned());
                                                        (true, idx)
                                                    };
                                                    seen_cats.insert(equip, slot);
                                                    slot
                                                }
                                            });
                                            cat_refs.push(c_ref);
                                        }
                                    }
                                    drop(seen_cats);
                                    let n_cats = need_cats.len();
                                    let made_cats = need_cats
                                        .into_par_iter()
                                        .map(|equip| {
                                            let v = category_of(&this.definitions, &equip, false);
                                            (equip, v)
                                        })
                                        .collect::<Vec<_>>();
                                    (cat_refs, hit_cats, made_cats, n_cats, t.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0))
                                },
                            )
                        })
                    });
                    let t_i = prof_dm.then(std::time::Instant::now);
                    let mut hit_icons: Vec<Result<Option<Picture>, String>> = Vec::new();
                    let mut need_icons: Vec<VariantIconQuery> = Vec::new();
                    let mut seen_icons: FastMap<&VariantIconQuery, (bool, u32)> = HashMap::with_capacity_and_hasher(all_missed_ref.len(), FastHash);
                    let mut icon_refs: Vec<Option<(bool, u32)>> = Vec::with_capacity(all_missed_ref.len());
                    if !cache.has_any_icons.load(std::sync::atomic::Ordering::Acquire) {
                        for (_, _, query, ..) in all_missed_ref {
                            let i_ref = if let DesignQuery::Read { picture: Picked::Asked(icon_q), .. } = query {
                                let ir = *seen_icons.entry(icon_q.as_ref()).or_insert_with(|| {
                                    let idx = need_icons.len() as u32;
                                    need_icons.push(icon_q.as_ref().clone());
                                    (true, idx)
                                });
                                Some(ir)
                            } else {
                                None
                            };
                            icon_refs.push(i_ref);
                        }
                    } else {
                        let icons_guards: Vec<_> = cache
                            .aux_icons
                            .iter()
                            .map(|s| s.read().unwrap_or_else(std::sync::PoisonError::into_inner))
                            .collect();
                        for (_, _, query, ..) in all_missed_ref {
                            let i_ref = if let DesignQuery::Read { picture: Picked::Asked(icon_q), .. } = query {
                                let ir = if let Some(&slot) = seen_icons.get(icon_q.as_ref()) {
                                    slot
                                } else {
                                    let g = &icons_guards[hash_shard(icon_q.as_ref())];
                                    let slot = if let Some(hit) = g.get(icon_q.as_ref()) {
                                        let idx = hit_icons.len() as u32;
                                        hit_icons.push(hit.clone());
                                        (false, idx)
                                    } else {
                                        let idx = need_icons.len() as u32;
                                        need_icons.push(icon_q.as_ref().clone());
                                        (true, idx)
                                    };
                                    seen_icons.insert(icon_q.as_ref(), slot);
                                    slot
                                };
                                Some(ir)
                            } else {
                                None
                            };
                            icon_refs.push(i_ref);
                        }
                    }
                    drop(seen_icons);
                    let n_icons = need_icons.len();
                    let icons_res = if need_icons.is_empty() {
                        Vec::new()
                    } else {
                        // Warm one icon on the caller thread outside design_pool so no pool worker
                        // ever blocks on RecordedIcons::full() OnceLock, preserving original indices.
                        let first_idx = need_icons
                            .iter()
                            .position(|q| matches!(q.entry, RecordedIcon::Pool | RecordedIcon::Refused(_)))
                            .unwrap_or(0);
                        let first_v = this.definitions.variant_icon(&need_icons[first_idx]);
                        let mut first_slot = Some(first_v);
                        if need_icons.len() == 1 {
                            vec![(need_icons.pop().expect("len 1"), first_slot.take().expect("computed"))]
                        } else {
                            let first_v_ref = first_slot.take().expect("computed");
                            let mut all_out: Vec<(VariantIconQuery, Result<Option<Picture>, String>)> = Vec::with_capacity(need_icons.len());
                            let mut iter = need_icons.into_iter();
                            let head: Vec<VariantIconQuery> = iter.by_ref().take(first_idx).collect();
                            let first_q = iter.next().expect("first_idx in bounds");
                            let tail: Vec<VariantIconQuery> = iter.collect();
                            let (head_out, tail_out) = design_pool().install(|| {
                                rayon::join(
                                    || head.into_par_iter().map(|q| { let v = this.definitions.variant_icon(&q); (q, v) }).collect::<Vec<_>>(),
                                    || tail.into_par_iter().map(|q| { let v = this.definitions.variant_icon(&q); (q, v) }).collect::<Vec<_>>(),
                                )
                            });
                            all_out.extend(head_out);
                            all_out.push((first_q, first_v_ref));
                            all_out.extend(tail_out);
                            all_out
                        }
                    };
                    let icons_ms = t_i.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
                    let (names_res, cats_res) = t_nc.join().expect("design names/cats");
                    (names_res, cats_res, (icon_refs, hit_icons, icons_res, n_icons, icons_ms))
                });
                if let Some(t0) = dm_t0 {
                    let tot = t0.elapsed().as_secs_f64() * 1000.0;
                    if tot >= 10.0 {
                        eprintln!(
                            "[PROF designs-miss] {:.1}ms (names={:.1}[n={}] cats={:.1}[n={}] icons={:.1}[n={}]) miss={}",
                            tot, dm_names_ms, dm_n_names, dm_cats_ms, dm_n_cats, dm_icons_ms, dm_n_icons, dm_n_miss
                        );
                    }
                }
                made_names_vec = made_names;
                made_cats_vec = made_cats;
                made_icons_vec = made_icons;
                let hit_names_ref = &hit_names;
                let made_names_ref = &made_names_vec;
                let hit_cats_ref = &hit_cats;
                let made_cats_ref = &made_cats_vec;
                let hit_icons_ref = &hit_icons;
                let made_icons_ref = &made_icons_vec;
                let name_refs_ref = &name_refs;
                let cat_refs_ref = &cat_refs;
                let icon_refs_ref = &icon_refs;
                let built_missed: Vec<BatchItem> = design_pool().install(|| {
                    all_missed
                        .into_par_iter()
                        .enumerate()
                        .map(|(idx, (variant, fp_opt, query, digest, token, slots, _designer_id, _owner_id))| {
                            let (n_ref, c_ref, i_ref) = (name_refs_ref[idx], cat_refs_ref[idx], icon_refs_ref[idx]);
                            let design = match &query {
                                DesignQuery::Missing(why) => Design::missing(why),
                                DesignQuery::Read { name: name_query, picture: picked } => {
                                    let name = match n_ref {
                                        Some((false, idx)) => hit_names_ref[idx as usize].clone(),
                                        Some((true, idx)) => made_names_ref[idx as usize].1.clone(),
                                        None => name_query.text(&this.names),
                                    };
                                    let short = shown_text(&name).unwrap_or("Equipment").to_owned();
                                    let (picture, entry) = match picked {
                                        Picked::Asked(q) => {
                                            let pic = match i_ref {
                                                Some((false, idx)) => hit_icons_ref[idx as usize].clone(),
                                                Some((true, idx)) => made_icons_ref[idx as usize].1.clone(),
                                                None => this.definitions.variant_icon(q),
                                            };
                                            (pic.map(|p| p.ok_or_else(|| no_picture(&q.equipment))), &q.entry)
                                        }
                                        Picked::Unasked { why, entry } | Picked::Unpictured { why, entry, .. } => (Err(why.clone()), entry),
                                    };
                                    let category = match picked {
                                        Picked::Asked(q) => {
                                            if q.capital {
                                                Ok(Some(Category::CapitalShips))
                                            } else {
                                                match c_ref {
                                                    Some((false, idx)) => hit_cats_ref[idx as usize].clone(),
                                                    Some((true, idx)) => made_cats_ref[idx as usize].1.clone(),
                                                    None => category_of(&this.definitions, &q.equipment, false),
                                                }
                                            }
                                        }
                                        Picked::Unpictured { equipment, capital, .. } => {
                                            if *capital {
                                                Ok(Some(Category::CapitalShips))
                                            } else {
                                                match c_ref {
                                                    Some((false, idx)) => hit_cats_ref[idx as usize].clone(),
                                                    Some((true, idx)) => made_cats_ref[idx as usize].1.clone(),
                                                    None => category_of(&this.definitions, equipment, false),
                                                }
                                            }
                                        }
                                        Picked::Unasked { why, .. } => Err(why.clone()),
                                    };
                                    let art = match picture {
                                        Ok(Ok(Picture::Sprite(name))) => art::equipment(EquipmentIcon::Sprite(&name), short),
                                        Ok(Ok(Picture::Path(path))) => art::equipment(EquipmentIcon::Path(&path), short),
                                        Ok(Err(none)) => art::equipment(EquipmentIcon::Unresolved(&none), short),
                                        Err(why) => match entry {
                                            RecordedIcon::Sprite(name) if usable(name) => art::equipment(EquipmentIcon::Sprite(name), short),
                                            RecordedIcon::Path(path) if usable(path) => art::equipment(EquipmentIcon::Path(path), short),
                                            _ => art::equipment(EquipmentIcon::Unresolved(&why), short),
                                        },
                                    };
                                    Design { name, art, category }
                                }
                            };
                            let entry = Arc::new(ResolvedDesign::without_key(design));
                            (variant, Some(query), fp_opt, entry, digest, token, slots)
                        })
                        .collect()
                });
                resolved.extend(built_missed);
            }
            let rm_t3 = prof_rm.then(std::time::Instant::now);
            let any_aux = !made_cats_vec.is_empty() || !made_names_vec.is_empty() || !made_icons_vec.is_empty();
            let any_resolved = resolved.iter().any(|(_, q, ..)| q.is_some());
            let any_fast = resolved.iter().any(|(_, _, fp, ..)| fp.is_some());
            let mut buckets: [Vec<(DesignQuery, Arc<ResolvedDesign>)>; RESOLVED_SHARDS] =
                std::array::from_fn(|_| Vec::new());
            let mut fast_buckets: [Vec<((u64, u128), (Arc<ResolvedDesign>, [u8; 16]))>; RESOLVED_SHARDS] =
                std::array::from_fn(|_| Vec::new());
            if any_resolved || any_fast {
                for (variant, query_opt, fp_opt, entry, digest, _, _) in &mut resolved {
                    if let Some(query) = query_opt.take() {
                        let sh = (digest[0] as usize) & (RESOLVED_SHARDS - 1);
                        buckets[sh].push((query, Arc::clone(entry)));
                    }
                    if let Some(fp) = *fp_opt {
                        let sh = (*variant as usize) & (RESOLVED_SHARDS - 1);
                        fast_buckets[sh].push(((*variant, fp), (Arc::clone(entry), *digest)));
                    }
                }
            }
            let names_ref = &self.names;
            let memo_ref = &mut self.memo;
            let by_lexical_ref = &mut self.by_lexical;
            let by_slot_ref = &mut self.by_slot;
            let unlinked_ref = &mut self.unlinked;
            design_pool().install(|| {
                rayon::join(
                    || {
                        if !(any_aux || any_resolved || any_fast) {
                            return;
                        }
                        rayon::join(
                            || {
                                if !any_resolved {
                                    return;
                                }
                                use rayon::prelude::*;
                                buckets.into_par_iter().enumerate().for_each(|(sh, items)| {
                                    if items.is_empty() {
                                        return;
                                    }
                                    let mut guard = cache.inner[sh].write().unwrap_or_else(std::sync::PoisonError::into_inner);
                                    guard.ensure_names(names_ref);
                                    if guard.resolved.len() + items.len() > SHARD_RESOLVED_LIMIT {
                                        guard.resolved.clear();
                                    }
                                    guard.resolved.reserve(items.len().min(SHARD_RESOLVED_LIMIT));
                                    for (query, entry) in items {
                                        if guard.resolved.len() >= SHARD_RESOLVED_LIMIT {
                                            guard.resolved.clear();
                                        }
                                        guard.resolved.entry(query).or_insert(entry);
                                    }
                                });
                                cache.has_any_resolved.store(true, std::sync::atomic::Ordering::Release);
                            },
                            || {
                                rayon::join(
                                    || {
                                        rayon::join(
                                            || {
                                                if !made_cats_vec.is_empty() {
                                                    let mut guard = cache.aux_cats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                                                    guard.reserve(made_cats_vec.len());
                                                    for (k, v) in made_cats_vec {
                                                        guard.entry((k, false)).or_insert(v);
                                                    }
                                                }
                                                if !made_icons_vec.is_empty() {
                                                    use rayon::prelude::*;
                                                    let mut icon_buckets: [Vec<(VariantIconQuery, Result<Option<Picture>, String>)>; RESOLVED_SHARDS] =
                                                        std::array::from_fn(|_| Vec::new());
                                                    for (k, v) in made_icons_vec {
                                                        icon_buckets[hash_shard(&k)].push((k, v));
                                                    }
                                                    icon_buckets.into_par_iter().enumerate().for_each(|(sh, items)| {
                                                        if items.is_empty() {
                                                            return;
                                                        }
                                                        let mut guard = cache.aux_icons[sh].write().unwrap_or_else(std::sync::PoisonError::into_inner);
                                                        let icon_room = SHARD_RESOLVED_LIMIT.saturating_sub(guard.len());
                                                        if icon_room > 0 {
                                                            guard.reserve(items.len().min(icon_room));
                                                            for (k, v) in items {
                                                                if guard.len() < SHARD_RESOLVED_LIMIT {
                                                                    guard.entry(k).or_insert(v);
                                                                }
                                                            }
                                                        }
                                                    });
                                                    cache.has_any_icons.store(true, std::sync::atomic::Ordering::Release);
                                                }
                                            },
                                            || {
                                                if !made_names_vec.is_empty() {
                                                    use rayon::prelude::*;
                                                    let mut name_buckets: [Vec<(NameQuery, TextValue)>; RESOLVED_SHARDS] =
                                                        std::array::from_fn(|_| Vec::new());
                                                    for (k, v) in made_names_vec {
                                                        name_buckets[hash_shard(&k)].push((k, v));
                                                    }
                                                    name_buckets.into_par_iter().enumerate().for_each(|(sh, items)| {
                                                        if items.is_empty() {
                                                            return;
                                                        }
                                                        let mut guard = cache.aux_names[sh].write().unwrap_or_else(std::sync::PoisonError::into_inner);
                                                        guard.ensure_names(names_ref);
                                                        let name_room = SHARD_RESOLVED_LIMIT.saturating_sub(guard.name_cache.len());
                                                        if name_room > 0 {
                                                            guard.name_cache.reserve(items.len().min(name_room));
                                                            for (k, v) in items {
                                                                if guard.name_cache.len() < SHARD_RESOLVED_LIMIT {
                                                                    guard.name_cache.entry(k).or_insert(v);
                                                                }
                                                            }
                                                        }
                                                    });
                                                    cache.has_any_names.store(true, std::sync::atomic::Ordering::Release);
                                                }
                                            },
                                        );
                                    },
                                    || {
                                        if !any_fast {
                                            return;
                                        }
                                        use rayon::prelude::*;
                                        fast_buckets.into_par_iter().enumerate().for_each(|(sh, items)| {
                                            if items.is_empty() {
                                                return;
                                            }
                                            let mut guard = cache.fast[sh].write().unwrap_or_else(std::sync::PoisonError::into_inner);
                                            guard.ensure_names(names_ref);
                                            if guard.fast_resolved.len() + items.len() > SHARD_RESOLVED_LIMIT {
                                                guard.fast_resolved.clear();
                                            }
                                            guard.fast_resolved.reserve(items.len().min(SHARD_RESOLVED_LIMIT));
                                            for (key, val) in items {
                                                if guard.fast_resolved.len() >= SHARD_RESOLVED_LIMIT {
                                                    guard.fast_resolved.clear();
                                                }
                                                guard.fast_resolved.entry(key).or_insert(val);
                                            }
                                        });
                                        cache.has_any_fast.store(true, std::sync::atomic::Ordering::Release);
                                    },
                                );
                            },
                        );
                    },
                    || {
                        resolved.sort_unstable_by_key(|(v, ..)| *v);
                        memo_ref.reserve(resolved.len());
                        for (variant, _, _, entry, digest, token, slots) in resolved {
                            if let Some(token) = token {
                                push_unique(by_lexical_ref.entry(token).or_default(), variant);
                            }
                            match slots {
                                Some((a, b)) => {
                                    for slot in [a, b].into_iter().flatten() {
                                        push_unique(by_slot_ref.entry(slot).or_default(), variant);
                                    }
                                }
                                None => {
                                    unlinked_ref.insert(variant);
                                }
                            }
                            memo_ref.insert(variant, (entry, digest));
                        }
                    },
                );
            });
            let rm_t4 = prof_rm.then(std::time::Instant::now);
            if let (Some(t0), Some(t1), Some(t2), Some(t3), Some(t4)) = (rm_t0, rm_t1, rm_t2, rm_t3, rm_t4) {
                let tot = t0.elapsed().as_secs_f64() * 1000.0;
                if tot >= 8.0 {
                    eprintln!(
                        "[PROF resolve-missing] {:.1}ms (prep/fast={:.1} slow={:.1} miss={:.1} wlock={:.1} memo={:.1}) n={} has_fast={}",
                        tot,
                        t1.duration_since(t0).as_secs_f64() * 1000.0,
                        t2.duration_since(t1).as_secs_f64() * 1000.0,
                        t3.duration_since(t2).as_secs_f64() * 1000.0,
                        t4.duration_since(t3).as_secs_f64() * 1000.0,
                        t4.elapsed().as_secs_f64() * 1000.0,
                        rm_n,
                        has_fast,
                    );
                }
            }
    }

    fn held_arc(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> &Arc<ResolvedDesign> {
        if !self.memo.contains_key(&variant) {
            let (entry, digest, token, slots, unread) = self.resolve_entry(at, holders, variant);
            if unread {
                return self.unread.insert(entry);
            }
            self.index_variant(variant, token, slots);
            self.memo.insert(variant, (entry, digest));
        }
        &self.memo[&variant].0
    }

    fn held(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> &ResolvedDesign {
        self.held_arc(at, holders, variant)
    }

    fn query(&self, at: &Hour<'_>, holders: &Holders, variant: u64) -> (DesignQuery, Option<u32>, Option<(Option<u32>, Option<u32>)>, Option<u32>, Option<(u32, u32)>) {
        let definitions = self.input(at, DEFINITIONS);
        if !definitions.complete() {
            return (DesignQuery::Missing(definitions.refusal().to_string()), None, None, None, None);
        }
        let Some(slot) = definitions.find(u128::from(variant)) else { return (DesignQuery::Missing(NOT_NAMED.to_owned()), None, None, None, None) };
        let variant_cols = self.variant;
        let number = |field: usize| definitions.number(variant_cols[field], slot).unwrap_or(0);
        let bytes = |field: usize| definitions.text(variant_cols[field], slot).unwrap_or_default();
        let token = number(0) as u32;
        let creator = number(1) as u32;
        let origin = number(2) as u32;
        let equipment = self.token_cached(at, token);
        let name = self.name_with(at, holders, &definitions, slot, &equipment);
        let links = self.input(at, LINKS);
        let resolve_slot = |raw: u32| -> Result<Option<u32>, ()> {
            if (raw as i32) <= 0 {
                Ok(None)
            } else {
                linked(&links, self.link, raw).map(Some).map_err(|_| ())
            }
        };
        let slots = match (resolve_slot(creator), resolve_slot(origin)) {
            (Ok(a), Ok(b)) => Some((a, b)),
            _ => None,
        };
        let facts = Variant { id: variant, creator, origin, active: number(6) as u8, kind: number(7) as u32, icon: bytes(8), flags: number(9) as u64 };
        let (picture, designer_id, owner_id) = self.picture_with(equipment, &facts);
        (DesignQuery::Read { name, picture }, Some(token), slots, designer_id, owner_id)
    }

    fn picture_with(&self, equipment: Result<String, String>, variant: &Variant<'_>) -> (Picked, Option<u32>, Option<(u32, u32)>) {
        let entry = variant_icons::recorded_icon(variant.id, variant.active, variant.kind, variant.icon);
        let equipment = match equipment {
            Ok(equipment) => equipment,
            Err(why) => return (Picked::Unasked { why, entry }, None, None),
        };
        match self.facts.as_ref() {
            Ok(_) => {
                let cache = self.definitions.design_cache();
                let pool = entry == RecordedIcon::Pool;
                let (designer, designer_id) = if pool {
                    (cache.designer_for(&self.facts, variant.creator), Some(variant.creator))
                } else {
                    (Ok(None), None)
                };
                let owner_key_id = (variant.creator, variant.origin);
                let owner = cache.owner_for(&self.facts, variant.creator, variant.origin);
                let query = VariantIconQuery {
                    equipment,
                    entry,
                    capital: variant.flags & variant_icons::CAPITAL_FLAG != 0,
                    designer,
                    owner,
                };
                (Picked::Asked(Box::new(query)), designer_id, Some(owner_key_id))
            }
            Err(_) => (
                Picked::Unpictured {
                    why: "Equipment icons are not known at this hour".to_owned(),
                    entry,
                    equipment,
                    capital: variant.flags & variant_icons::CAPITAL_FLAG != 0,
                },
                None,
                None,
            ),
        }
    }

    fn name_with(&self, at: &Hour<'_>, holders: &Holders, definitions: &In<'_>, slot: u32, equipment: &Result<String, String>) -> NameQuery {
        let variant_cols = self.variant;
        let number = |field: usize| definitions.number(variant_cols[field], slot).unwrap_or(0);
        let bytes = |field: usize| definitions.text(variant_cols[field], slot).unwrap_or_default();
        let own = bytes(4);
        let base = if own.is_empty() {
            let token = match equipment {
                Ok(token) => token.clone(),
                Err(why) => return NameQuery::Failed(why.clone()),
            };
            match self.naming_tag(at, holders, number(1) as u32, number(2) as u32) {
                Ok(tag) => Base::Localised { tag, token },
                Err(why) => return NameQuery::Failed(why),
            }
        } else {
            match std::str::from_utf8(own) {
                Ok(own) => Base::Own(own.to_owned()),
                Err(_) => return NameQuery::Failed("The design's own name is not UTF-8".to_owned()),
            }
        };
        let Ok(suffix) = std::str::from_utf8(bytes(5)) else { return NameQuery::Failed("The design's variant name is not UTF-8".to_owned()) };
        NameQuery::Made { base, append: number(3) != 0, suffix: suffix.to_owned() }
    }

    fn token_cached(&self, at: &Hour<'_>, token: u32) -> Result<String, String> {
        let lexical = self.input(at, LEXICAL);
        if !lexical.complete() {
            return Err(lexical.refusal().to_string());
        }
        let literal = lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.literal, slot)).filter(|literal| !literal.is_empty());
        match literal {
            Some(literal) => std::str::from_utf8(literal).map(str::to_owned).map_err(|_| "This equipment type's name could not be read from the recording".to_owned()),
            None => Err("This equipment type's name was not recorded".to_owned()),
        }
    }

    fn naming_tag(&self, at: &Hour<'_>, holders: &Holders, creator: u32, origin: u32) -> Result<Option<String>, String> {
        let links = self.input(at, LINKS);
        match naming_country(creator, origin) {
            NamingCountry::Origin(raw) => tag_of(holders, linked(&links, self.link, raw)?).map(Some),
            NamingCountry::Creator(0) => Ok(None),
            NamingCountry::Creator(raw) => {
                let slot = linked(&links, self.link, raw)?;
                let originals = self.originals.as_ref().as_ref().map_err(Clone::clone)?;
                match originals.get(&slot) {
                    Some(tag) if !tag.is_empty() => std::str::from_utf8(tag).map(|tag| Some(tag.to_owned())).map_err(|_| "The equipment creator's original tag is not UTF-8".to_owned()),
                    Some(_) => tag_of(holders, slot).map(Some),
                    None => Err(format!("Country appearance lacks the equipment creator's row (country slot {slot})")),
                }
            }
        }
    }
}

fn linked(links: &In<'_>, column: usize, raw: u32) -> Result<u32, String> {
    if !links.complete() {
        return Err(links.refusal().to_string());
    }
    links.find(u128::from(raw)).and_then(|slot| links.number(column, slot)).and_then(|slot| u32::try_from(slot).ok()).ok_or_else(|| "This country is not known at this hour".to_owned())
}

fn tag_of(holders: &Holders, slot: u32) -> Result<String, String> {
    match holders.holding().holder(slot) {
        Some(Holder::One { tag, .. }) => Ok(tag.to_owned()),
        Some(Holder::Many(tags)) => Err(format!("Slot {slot} holds {} at this hour, so the equipment's naming country is not one tag", tags.join(" and "))),
        None => Err(format!("No country holds slot {slot} at this hour, so the equipment's naming country has no tag")),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DesignQuery {
    Missing(String),
    Read { name: NameQuery, picture: Picked },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NameQuery {
    Failed(String),
    Made { base: Base, append: bool, suffix: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Base {
    Own(String),
    Localised { tag: Option<String>, token: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Picked {
    Asked(Box<VariantIconQuery>),
    Unasked { why: String, entry: RecordedIcon },
    Unpictured { why: String, entry: RecordedIcon, equipment: String, capital: bool },
}

fn localised(names: &Names, tag: Option<&str>, token: &str) -> TextValue {
    if let Some(tag) = tag
        && let Ok(Some(name)) = names.get(&format!("{tag}_{token}"))
        && let Ok(name) = Text::new(name)
    {
        return TextValue::Known(name);
    }
    names.text(token)
}

impl NameQuery {
    fn text(&self, names: &Names) -> TextValue {
        match self {
            NameQuery::Failed(why) => not_recorded(why),
            NameQuery::Made { base, append, suffix } => {
                let base = match base {
                    Base::Own(own) => text(own),
                    Base::Localised { tag, token } => localised(names, tag.as_deref(), token),
                };
                match variant_suffix(*append, suffix) {
                    Some(suffix) => suffixed(base, suffix),
                    None => base,
                }
            }
        }
    }
}

pub fn design_of(names: &Names, definitions: &Definitions, query: &DesignQuery) -> Design {
    let (name, picked) = match query {
        DesignQuery::Missing(why) => return Design::missing(why),
        DesignQuery::Read { name, picture } => (name.text(names), picture),
    };
    let short = shown_text(&name).unwrap_or("Equipment").to_owned();
    let (picture, entry) = match picked {
        Picked::Asked(query) => (definitions.variant_icon(query).map(|picture| picture.ok_or_else(|| no_picture(&query.equipment))), &query.entry),
        Picked::Unasked { why, entry } | Picked::Unpictured { why, entry, .. } => (Err(why.clone()), entry),
    };
    let category = match picked {
        Picked::Asked(query) => category_of(definitions, &query.equipment, query.capital),
        Picked::Unpictured { equipment, capital, .. } => category_of(definitions, equipment, *capital),
        Picked::Unasked { why, .. } => Err(why.clone()),
    };
    let art = match picture {
        Ok(Ok(Picture::Sprite(name))) => art::equipment(EquipmentIcon::Sprite(&name), short),
        Ok(Ok(Picture::Path(path))) => art::equipment(EquipmentIcon::Path(&path), short),
        Ok(Err(none)) => art::equipment(EquipmentIcon::Unresolved(&none), short),
        Err(why) => match entry {
            RecordedIcon::Sprite(name) if usable(name) => art::equipment(EquipmentIcon::Sprite(name), short),
            RecordedIcon::Path(path) if usable(path) => art::equipment(EquipmentIcon::Path(path), short),
            _ => art::equipment(EquipmentIcon::Unresolved(&why), short),
        },
    };
    Design { name, art, category }
}

fn category_of(definitions: &Definitions, equipment: &str, capital: bool) -> Result<Option<Category>, String> {
    if capital {
        return Ok(Some(Category::CapitalShips));
    }
    definitions.equipment_category(equipment).and_then(|token| Category::of_type(token.as_deref(), false))
}

pub fn design_of_cached(names: &Arc<Names>, definitions: &Definitions, query: &DesignQuery) -> Design {
    let shared_cache = definitions.design_cache();
    if let Some(hit) = shared_cache.get_resolved(names, query) {
        return hit.design.clone();
    }
    let (name_query, picked) = match query {
        DesignQuery::Missing(why) => return Design::missing(why),
        DesignQuery::Read { name, picture } => (name, picture),
    };
    let name = shared_cache.name(names, name_query);
    let short = shown_text(&name).unwrap_or("Equipment").to_owned();
    let (picture, entry) = match picked {
        Picked::Asked(icon_q) => (shared_cache.icon(definitions, icon_q).map(|picture| picture.ok_or_else(|| no_picture(&icon_q.equipment))), &icon_q.entry),
        Picked::Unasked { why, entry } | Picked::Unpictured { why, entry, .. } => (Err(why.clone()), entry),
    };
    let category = match picked {
        Picked::Asked(icon_q) => shared_cache.category(definitions, &icon_q.equipment, icon_q.capital),
        Picked::Unpictured { equipment, capital, .. } => shared_cache.category(definitions, equipment, *capital),
        Picked::Unasked { why, .. } => Err(why.clone()),
    };
    let art = match picture {
        Ok(Ok(Picture::Sprite(name))) => art::equipment(EquipmentIcon::Sprite(&name), short),
        Ok(Ok(Picture::Path(path))) => art::equipment(EquipmentIcon::Path(&path), short),
        Ok(Err(none)) => art::equipment(EquipmentIcon::Unresolved(&none), short),
        Err(why) => match entry {
            RecordedIcon::Sprite(name) if usable(name) => art::equipment(EquipmentIcon::Sprite(name), short),
            RecordedIcon::Path(path) if usable(path) => art::equipment(EquipmentIcon::Path(path), short),
            _ => art::equipment(EquipmentIcon::Unresolved(&why), short),
        },
    };
    let design = Design { name, art, category };
    shared_cache.put_resolved(names, query.clone(), Arc::new(ResolvedDesign::without_key(design.clone())));
    design
}

pub fn design_of_key(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<Design> {
    DesignQuery::of_key(key).map(|query| design_of(names, definitions, &query))
}

pub fn design_of_key_cached(names: &Arc<Names>, definitions: &Definitions, key: &NameKey) -> Option<Design> {
    DesignQuery::of_key(key).map(|query| design_of_cached(names, definitions, &query))
}

pub fn warm_design_keys(names: &Arc<Names>, definitions: &Definitions, keys: &[NameKey]) {
    if keys.is_empty() {
        return;
    }
    let cache = definitions.design_cache();
    let mut queries: Vec<DesignQuery> = Vec::with_capacity(keys.len());
    let mut seen_q: HashSet<DesignQuery, FastHash> = HashSet::with_hasher(FastHash);
    {
        let guards: Vec<_> = cache
            .inner
            .iter()
            .map(|s| s.read().unwrap_or_else(std::sync::PoisonError::into_inner))
            .collect();
        for key in keys {
            if let Some(q) = DesignQuery::of_key(key) {
                let guard = &guards[query_shard(&q)];
                if !(guard.matches_names(names) && guard.resolved.contains_key(&q))
                    && seen_q.insert(q.clone())
                {
                    queries.push(q);
                }
            }
        }
    }
    if queries.is_empty() {
        return;
    }
    let mut hit_names: Vec<TextValue> = Vec::new();
    let mut hit_cats: Vec<Result<Option<Category>, String>> = Vec::new();
    let mut hit_icons: Vec<Result<Option<Picture>, String>> = Vec::new();
    let mut need_names: Vec<NameQuery> = Vec::new();
    let mut seen_names: FastMap<&NameQuery, (bool, u32)> = HashMap::with_capacity_and_hasher(queries.len(), FastHash);
    let mut need_cats: Vec<String> = Vec::new();
    let mut seen_cats: FastMap<&str, (bool, u32)> = HashMap::with_capacity_and_hasher(64, FastHash);
    let mut need_icons: Vec<VariantIconQuery> = Vec::new();
    let mut seen_icons: FastMap<&VariantIconQuery, (bool, u32)> = HashMap::with_capacity_and_hasher(queries.len(), FastHash);
    let mut refs: Vec<(Option<(bool, u32)>, Option<(bool, u32)>, Option<(bool, u32)>)> = Vec::with_capacity(queries.len());
    {
        let names_guards: Vec<_> = if cache.has_any_names.load(std::sync::atomic::Ordering::Acquire) {
            cache
                .aux_names
                .iter()
                .map(|s| s.read().unwrap_or_else(std::sync::PoisonError::into_inner))
                .collect()
        } else {
            Vec::new()
        };
        let icons_guards: Vec<_> = if cache.has_any_icons.load(std::sync::atomic::Ordering::Acquire) {
            cache
                .aux_icons
                .iter()
                .map(|s| s.read().unwrap_or_else(std::sync::PoisonError::into_inner))
                .collect()
        } else {
            Vec::new()
        };
        let cats_guard = cache.aux_cats.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        for query in &queries {
            if let DesignQuery::Read { name, picture } = query {
                let n_ref = if let Some(&slot) = seen_names.get(name) {
                    slot
                } else {
                    let slot = if let Some(g) = names_guards.get(hash_shard(name))
                        && g.matches_names(names)
                        && let Some(hit) = g.name_cache.get(name)
                    {
                        let idx = hit_names.len() as u32;
                        hit_names.push(hit.clone());
                        (false, idx)
                    } else {
                        let idx = need_names.len() as u32;
                        need_names.push(name.clone());
                        (true, idx)
                    };
                    seen_names.insert(name, slot);
                    slot
                };
                let (i_ref, c_ref) = match picture {
                    Picked::Asked(icon_q) => {
                        let ir = if let Some(&slot) = seen_icons.get(icon_q.as_ref()) {
                            slot
                        } else {
                            let slot = if !icons_guards.is_empty()
                                && let Some(hit) = icons_guards[hash_shard(icon_q.as_ref())].get(icon_q.as_ref())
                            {
                                let idx = hit_icons.len() as u32;
                                hit_icons.push(hit.clone());
                                (false, idx)
                            } else {
                                let idx = need_icons.len() as u32;
                                need_icons.push(icon_q.as_ref().clone());
                                (true, idx)
                            };
                            seen_icons.insert(icon_q.as_ref(), slot);
                            slot
                        };
                        let cr = if icon_q.capital {
                            None
                        } else if let Some(&slot) = seen_cats.get(icon_q.equipment.as_str()) {
                            Some(slot)
                        } else {
                            let key = (icon_q.equipment.clone(), false);
                            let slot = if let Some(hit) = cats_guard.get(&key) {
                                let idx = hit_cats.len() as u32;
                                hit_cats.push(hit.clone());
                                (false, idx)
                            } else {
                                let idx = need_cats.len() as u32;
                                need_cats.push(key.0);
                                (true, idx)
                            };
                            seen_cats.insert(icon_q.equipment.as_str(), slot);
                            Some(slot)
                        };
                        (Some(ir), cr)
                    }
                    Picked::Unpictured { equipment, capital, .. } if !*capital => {
                        let cr = if let Some(&slot) = seen_cats.get(equipment.as_str()) {
                            Some(slot)
                        } else {
                            let key = (equipment.clone(), false);
                            let slot = if let Some(hit) = cats_guard.get(&key) {
                                let idx = hit_cats.len() as u32;
                                hit_cats.push(hit.clone());
                                (false, idx)
                            } else {
                                let idx = need_cats.len() as u32;
                                need_cats.push(key.0);
                                (true, idx)
                            };
                            seen_cats.insert(equipment.as_str(), slot);
                            Some(slot)
                        };
                        (None, cr)
                    }
                    _ => (None, None),
                };
                refs.push((Some(n_ref), c_ref, i_ref));
            } else {
                refs.push((None, None, None));
            }
        }
    }
    drop(seen_names);
    drop(seen_cats);
    drop(seen_icons);
    use rayon::prelude::*;
    let (made_names, made_cats, made_icons) = std::thread::scope(|scope| {
        let t_nc = scope.spawn(|| {
            design_pool().install(|| {
                rayon::join(
                    || need_names.into_par_iter().map(|q| { let v = q.text(names); (q, v) }).collect::<Vec<_>>(),
                    || need_cats.into_par_iter().map(|equip| { let v = category_of(definitions, &equip, false); (equip, v) }).collect::<Vec<_>>(),
                )
            })
        });
        let icons = if need_icons.is_empty() {
            Vec::new()
        } else {
            let first_idx = need_icons
                .iter()
                .position(|q| matches!(q.entry, RecordedIcon::Pool | RecordedIcon::Refused(_)))
                .unwrap_or(0);
            let first_v = definitions.variant_icon(&need_icons[first_idx]);
            if need_icons.len() == 1 {
                vec![(need_icons.pop().expect("len 1"), first_v)]
            } else {
                let mut all_out = Vec::with_capacity(need_icons.len());
                let mut iter = need_icons.into_iter();
                let head: Vec<VariantIconQuery> = iter.by_ref().take(first_idx).collect();
                let first_q = iter.next().expect("first_idx in bounds");
                let tail: Vec<VariantIconQuery> = iter.collect();
                let (head_out, tail_out) = design_pool().install(|| {
                    rayon::join(
                        || head.into_par_iter().map(|q| { let v = definitions.variant_icon(&q); (q, v) }).collect::<Vec<_>>(),
                        || tail.into_par_iter().map(|q| { let v = definitions.variant_icon(&q); (q, v) }).collect::<Vec<_>>(),
                    )
                });
                all_out.extend(head_out);
                all_out.push((first_q, first_v));
                all_out.extend(tail_out);
                all_out
            }
        };
        let (n, c) = t_nc.join().expect("warm design names/cats");
        (n, c, icons)
    });
    let hit_names_ref = &hit_names;
    let made_names_ref = &made_names;
    let hit_cats_ref = &hit_cats;
    let made_cats_ref = &made_cats;
    let hit_icons_ref = &hit_icons;
    let made_icons_ref = &made_icons;
    let built: Vec<(DesignQuery, Arc<ResolvedDesign>)> = design_pool().install(|| {
        queries
            .into_par_iter()
            .zip(refs.into_par_iter())
            .map(|(query, (n_ref, c_ref, i_ref))| {
                let design = match &query {
                    DesignQuery::Missing(why) => Design::missing(why),
                    DesignQuery::Read { name: name_query, picture: picked } => {
                        let name = match n_ref {
                            Some((false, idx)) => hit_names_ref[idx as usize].clone(),
                            Some((true, idx)) => made_names_ref[idx as usize].1.clone(),
                            None => name_query.text(names),
                        };
                        let short = shown_text(&name).unwrap_or("Equipment").to_owned();
                        let (picture, entry) = match picked {
                            Picked::Asked(q) => {
                                let pic = match i_ref {
                                    Some((false, idx)) => hit_icons_ref[idx as usize].clone(),
                                    Some((true, idx)) => made_icons_ref[idx as usize].1.clone(),
                                    None => definitions.variant_icon(q),
                                };
                                (pic.map(|p| p.ok_or_else(|| no_picture(&q.equipment))), &q.entry)
                            }
                            Picked::Unasked { why, entry } | Picked::Unpictured { why, entry, .. } => (Err(why.clone()), entry),
                        };
                        let category = match picked {
                            Picked::Asked(q) => {
                                if q.capital {
                                    Ok(Some(Category::CapitalShips))
                                } else {
                                    match c_ref {
                                        Some((false, idx)) => hit_cats_ref[idx as usize].clone(),
                                        Some((true, idx)) => made_cats_ref[idx as usize].1.clone(),
                                        None => category_of(definitions, &q.equipment, false),
                                    }
                                }
                            }
                            Picked::Unpictured { equipment, capital, .. } => {
                                if *capital {
                                    Ok(Some(Category::CapitalShips))
                                } else {
                                    match c_ref {
                                        Some((false, idx)) => hit_cats_ref[idx as usize].clone(),
                                        Some((true, idx)) => made_cats_ref[idx as usize].1.clone(),
                                        None => category_of(definitions, equipment, false),
                                    }
                                }
                            }
                            Picked::Unasked { why, .. } => Err(why.clone()),
                        };
                        let art = match picture {
                            Ok(Ok(Picture::Sprite(name))) => art::equipment(EquipmentIcon::Sprite(&name), short),
                            Ok(Ok(Picture::Path(path))) => art::equipment(EquipmentIcon::Path(&path), short),
                            Ok(Err(none)) => art::equipment(EquipmentIcon::Unresolved(&none), short),
                            Err(why) => match entry {
                                RecordedIcon::Sprite(name) if usable(name) => art::equipment(EquipmentIcon::Sprite(name), short),
                                RecordedIcon::Path(path) if usable(path) => art::equipment(EquipmentIcon::Path(path), short),
                                _ => art::equipment(EquipmentIcon::Unresolved(&why), short),
                            },
                        };
                        Design { name, art, category }
                    }
                };
                (query, Arc::new(ResolvedDesign::without_key(design)))
            })
            .collect()
    });
    design_pool().install(|| {
        rayon::join(
            || {
                let mut buckets: [Vec<(DesignQuery, Arc<ResolvedDesign>)>; RESOLVED_SHARDS] =
                    std::array::from_fn(|_| Vec::new());
                for (query, entry) in built {
                    let sh = query_shard(&query);
                    buckets[sh].push((query, entry));
                }
                use rayon::prelude::*;
                buckets.into_par_iter().enumerate().for_each(|(sh, items)| {
                    if items.is_empty() {
                        return;
                    }
                    let mut guard = cache.inner[sh].write().unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.ensure_names(names);
                    if guard.resolved.len() + items.len() > SHARD_RESOLVED_LIMIT {
                        guard.resolved.clear();
                    }
                    guard.resolved.reserve(items.len().min(SHARD_RESOLVED_LIMIT));
                    for (query, entry) in items {
                        if guard.resolved.len() >= SHARD_RESOLVED_LIMIT {
                            guard.resolved.clear();
                        }
                        guard.resolved.entry(query).or_insert(entry);
                    }
                });
                cache.has_any_resolved.store(true, std::sync::atomic::Ordering::Release);
            },
            || {
                rayon::join(
                    || {
                        if !made_cats.is_empty() {
                            let mut guard = cache.aux_cats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                            guard.reserve(made_cats.len());
                            for (k, v) in made_cats {
                                guard.entry((k, false)).or_insert(v);
                            }
                        }
                        if !made_icons.is_empty() {
                            use rayon::prelude::*;
                            let mut icon_buckets: [Vec<(VariantIconQuery, Result<Option<Picture>, String>)>; RESOLVED_SHARDS] =
                                std::array::from_fn(|_| Vec::new());
                            for (k, v) in made_icons {
                                icon_buckets[hash_shard(&k)].push((k, v));
                            }
                            icon_buckets.into_par_iter().enumerate().for_each(|(sh, items)| {
                                if items.is_empty() {
                                    return;
                                }
                                let mut guard = cache.aux_icons[sh].write().unwrap_or_else(std::sync::PoisonError::into_inner);
                                let icon_room = SHARD_RESOLVED_LIMIT.saturating_sub(guard.len());
                                if icon_room > 0 {
                                    guard.reserve(items.len().min(icon_room));
                                    for (k, v) in items {
                                        if guard.len() < SHARD_RESOLVED_LIMIT {
                                            guard.entry(k).or_insert(v);
                                        }
                                    }
                                }
                            });
                            cache.has_any_icons.store(true, std::sync::atomic::Ordering::Release);
                        }
                    },
                    || {
                        if !made_names.is_empty() {
                            use rayon::prelude::*;
                            let mut name_buckets: [Vec<(NameQuery, TextValue)>; RESOLVED_SHARDS] =
                                std::array::from_fn(|_| Vec::new());
                            for (k, v) in made_names {
                                name_buckets[hash_shard(&k)].push((k, v));
                            }
                            name_buckets.into_par_iter().enumerate().for_each(|(sh, items)| {
                                if items.is_empty() {
                                    return;
                                }
                                let mut guard = cache.aux_names[sh].write().unwrap_or_else(std::sync::PoisonError::into_inner);
                                guard.ensure_names(names);
                                let name_room = SHARD_RESOLVED_LIMIT.saturating_sub(guard.name_cache.len());
                                if name_room > 0 {
                                    guard.name_cache.reserve(items.len().min(name_room));
                                    for (k, v) in items {
                                        if guard.name_cache.len() < SHARD_RESOLVED_LIMIT {
                                            guard.name_cache.entry(k).or_insert(v);
                                        }
                                    }
                                }
                            });
                            cache.has_any_names.store(true, std::sync::atomic::Ordering::Release);
                        }
                    },
                );
            },
        );
    });
}

pub fn design_and_equipment_of_key(names: &Arc<Names>, definitions: &Definitions, key: &NameKey) -> Option<(Design, TextValue)> {
    let query = DesignQuery::of_key(key)?;
    let equipment = match &query {
        DesignQuery::Missing(why) | DesignQuery::Read { picture: Picked::Unasked { why, .. }, .. } => not_recorded(why),
        DesignQuery::Read { picture: Picked::Asked(query), .. } => names.text(&query.equipment),
        DesignQuery::Read { picture: Picked::Unpictured { equipment, .. }, .. } => names.text(equipment),
    };
    let design = design_of_cached(names, definitions, &query);
    Some((design, equipment))
}

pub fn equipment_of_key(names: &Names, key: &NameKey) -> Option<TextValue> {
    Some(match DesignQuery::of_key(key)? {
        DesignQuery::Missing(why) | DesignQuery::Read { picture: Picked::Unasked { why, .. }, .. } => not_recorded(&why),
        DesignQuery::Read { picture: Picked::Asked(query), .. } => names.text(&query.equipment),
        DesignQuery::Read { picture: Picked::Unpictured { equipment, .. }, .. } => names.text(&equipment),
    })
}

const MISSING: u8 = 0;
const READ: u8 = 1;
const OK: u8 = 0;
const ERR: u8 = 1;

fn words(text: &str) -> NameKey {
    NameKey::Recorded(Arc::from(text))
}

fn word(key: &NameKey) -> Option<String> {
    match key {
        NameKey::Recorded(text) => Some(text.to_string()),
        _ => None,
    }
}

fn optional(key: Option<NameKey>) -> NameKey {
    NameKey::List(key.into_iter().collect())
}

fn optional_of<T>(key: &NameKey, read: impl FnOnce(&NameKey) -> Option<T>) -> Option<Option<T>> {
    match key {
        NameKey::List(keys) => match keys.as_slice() {
            [] => Some(None),
            [held] => read(held).map(Some),
            _ => None,
        },
        _ => None,
    }
}

fn result<T>(value: &Result<T, String>, put: impl FnOnce(&T) -> NameKey) -> NameKey {
    match value {
        Ok(value) => NameKey::List(vec![NameKey::Code(OK), put(value)]),
        Err(why) => NameKey::List(vec![NameKey::Code(ERR), words(why)]),
    }
}

fn result_of<T>(key: &NameKey, read: impl FnOnce(&NameKey) -> Option<T>) -> Option<Result<T, String>> {
    match key.list() {
        [NameKey::Code(OK), held] => read(held).map(Ok),
        [NameKey::Code(ERR), why] => word(why).map(Err),
        _ => None,
    }
}

fn flag(value: bool) -> NameKey {
    NameKey::Code(u8::from(value))
}

fn flag_of(key: &NameKey) -> Option<bool> {
    match key {
        NameKey::Code(0) => Some(false),
        NameKey::Code(1) => Some(true),
        _ => None,
    }
}

fn number(value: u32) -> NameKey {
    NameKey::Id(u64::from(value))
}

fn number_of(key: &NameKey) -> Option<u32> {
    key.id().and_then(|id| u32::try_from(id).ok())
}

fn entry_key(entry: &RecordedIcon) -> NameKey {
    match entry {
        RecordedIcon::Pool => NameKey::List(vec![NameKey::Code(0)]),
        RecordedIcon::Sprite(name) => NameKey::List(vec![NameKey::Code(1), words(name)]),
        RecordedIcon::Path(path) => NameKey::List(vec![NameKey::Code(2), words(path)]),
        RecordedIcon::Inactive => NameKey::List(vec![NameKey::Code(3)]),
        RecordedIcon::Refused(why) => NameKey::List(vec![NameKey::Code(4), words(why)]),
    }
}

fn entry_of(key: &NameKey) -> Option<RecordedIcon> {
    Some(match key.list() {
        [NameKey::Code(0)] => RecordedIcon::Pool,
        [NameKey::Code(1), name] => RecordedIcon::Sprite(word(name)?),
        [NameKey::Code(2), path] => RecordedIcon::Path(word(path)?),
        [NameKey::Code(3)] => RecordedIcon::Inactive,
        [NameKey::Code(4), why] => RecordedIcon::Refused(word(why)?),
        _ => return None,
    })
}

fn continent_key(continent: &Continent) -> NameKey {
    match continent {
        Continent::Known(token) => NameKey::List(vec![NameKey::Code(0), optional(token.as_deref().map(words))]),
        Continent::OfState(state) => NameKey::List(vec![NameKey::Code(1), number(*state)]),
        Continent::Unknown(why) => NameKey::List(vec![NameKey::Code(2), words(why)]),
    }
}

fn continent_of(key: &NameKey) -> Option<Continent> {
    Some(match key.list() {
        [NameKey::Code(0), token] => Continent::Known(optional_of(token, word)?),
        [NameKey::Code(1), state] => Continent::OfState(number_of(state)?),
        [NameKey::Code(2), why] => Continent::Unknown(word(why)?),
        _ => return None,
    })
}

fn fact_key(fact: &ContinentFact) -> NameKey {
    let (code, value) = match fact {
        ContinentFact::Token(value) => (0, value),
        ContinentFact::State(value) => (1, value),
        ContinentFact::Slot(value) => (2, value),
    };
    NameKey::List(vec![NameKey::Code(code), number(*value)])
}

fn fact_of(key: &NameKey) -> Option<ContinentFact> {
    Some(match key.list() {
        [NameKey::Code(0), value] => ContinentFact::Token(number_of(value)?),
        [NameKey::Code(1), value] => ContinentFact::State(number_of(value)?),
        [NameKey::Code(2), value] => ContinentFact::Slot(number_of(value)?),
        _ => return None,
    })
}

fn place_key(place: &Result<Option<IconPlace>, String>) -> NameKey {
    result(place, |place| {
        optional(place.as_ref().map(|place| {
            NameKey::List(vec![
                words(&place.tag),
                NameKey::List(place.faction_tags.iter().map(|tag| words(tag)).collect()),
                continent_key(&place.capital_continent),
                optional(place.continent_fact.as_ref().map(fact_key)),
            ])
        }))
    })
}

fn place_of(key: &NameKey) -> Option<Result<Option<IconPlace>, String>> {
    result_of(key, |held| {
        optional_of(held, |place| {
            let [tag, faction_tags, capital_continent, continent_fact] = place.list() else { return None };
            let NameKey::List(faction_tags) = faction_tags else { return None };
            Some(IconPlace {
                tag: word(tag)?,
                faction_tags: faction_tags.iter().map(word).collect::<Option<_>>()?,
                capital_continent: continent_of(capital_continent)?,
                continent_fact: optional_of(continent_fact, fact_of)?,
            })
        })
    })
}

fn designer_key(designer: &Result<Option<Shared<IconDesigner>>, String>) -> NameKey {
    result(designer, |designer| {
        optional(designer.as_deref().map(|designer| NameKey::List(vec![place_key(&designer.place), optional(designer.ideology.as_deref().map(words)), words(&designer.culture)])))
    })
}

fn owner_key(owner: &Result<Option<Shared<IconOwner>>, String>) -> NameKey {
    result(owner, |owner| {
        optional(owner.as_deref().map(|owner| {
            NameKey::List(vec![
                place_key(&owner.place),
                result(&owner.tag, |tag| words(tag)),
                result(&owner.technology_tag, |tag| words(tag)),
                result(&owner.culture_2d, |culture| optional(culture.as_deref().map(words))),
            ])
        }))
    })
}

fn icon_key_with(query: &VariantIconQuery, cached_designer: Option<NameKey>, cached_owner: Option<NameKey>) -> NameKey {
    let designer = cached_designer.unwrap_or_else(|| designer_key(&query.designer));
    let owner = cached_owner.unwrap_or_else(|| owner_key(&query.owner));
    NameKey::List(vec![words(&query.equipment), entry_key(&query.entry), flag(query.capital), designer, owner])
}

fn icon_of(key: &NameKey) -> Option<VariantIconQuery> {
    let [equipment, entry, capital, designer, owner] = key.list() else { return None };
    let designer = result_of(designer, |held| {
        optional_of(held, |designer| {
            let [place, ideology, culture] = designer.list() else { return None };
            Some(Shared::new(IconDesigner { place: place_of(place)?, ideology: optional_of(ideology, word)?, culture: word(culture)? }))
        })
    })?;
    let owner = result_of(owner, |held| {
        optional_of(held, |owner| {
            let [place, tag, technology_tag, culture_2d] = owner.list() else { return None };
            Some(Shared::new(IconOwner { place: place_of(place)?, tag: result_of(tag, word)?, technology_tag: result_of(technology_tag, word)?, culture_2d: result_of(culture_2d, |culture| optional_of(culture, word))? }))
        })
    })?;
    Some(VariantIconQuery { equipment: word(equipment)?, entry: entry_of(entry)?, capital: flag_of(capital)?, designer, owner })
}

impl DesignQuery {
    pub fn key(&self) -> NameKey {
        self.key_with(None, None)
    }

    fn key_with(&self, cached_designer: Option<NameKey>, cached_owner: Option<NameKey>) -> NameKey {
        match self {
            DesignQuery::Missing(why) => NameKey::List(vec![NameKey::Code(MISSING), words(why)]),
            DesignQuery::Read { name, picture } => {
                let name = match name {
                    NameQuery::Failed(why) => NameKey::List(vec![NameKey::Code(ERR), words(why)]),
                    NameQuery::Made { base, append, suffix } => {
                        let base = match base {
                            Base::Own(own) => NameKey::List(vec![NameKey::Code(0), words(own)]),
                            Base::Localised { tag, token } => NameKey::List(vec![NameKey::Code(1), optional(tag.as_deref().map(words)), words(token)]),
                        };
                        NameKey::List(vec![NameKey::Code(OK), base, flag(*append), words(suffix)])
                    }
                };
                let picture = match picture {
                    Picked::Asked(query) => NameKey::List(vec![NameKey::Code(0), icon_key_with(query, cached_designer, cached_owner)]),
                    Picked::Unasked { why, entry } => NameKey::List(vec![NameKey::Code(1), words(why), entry_key(entry)]),
                    Picked::Unpictured { why, entry, equipment, capital } => NameKey::List(vec![NameKey::Code(2), words(why), entry_key(entry), words(equipment), flag(*capital)]),
                };
                NameKey::List(vec![NameKey::Code(READ), name, picture])
            }
        }
    }

    pub fn of_key(key: &NameKey) -> Option<DesignQuery> {
        Some(match key.list() {
            [NameKey::Code(MISSING), why] => DesignQuery::Missing(word(why)?),
            [NameKey::Code(READ), name, picture] => {
                let name = match name.list() {
                    [NameKey::Code(ERR), why] => NameQuery::Failed(word(why)?),
                    [NameKey::Code(OK), base, append, suffix] => {
                        let base = match base.list() {
                            [NameKey::Code(0), own] => Base::Own(word(own)?),
                            [NameKey::Code(1), tag, token] => Base::Localised { tag: optional_of(tag, word)?, token: word(token)? },
                            _ => return None,
                        };
                        NameQuery::Made { base, append: flag_of(append)?, suffix: word(suffix)? }
                    }
                    _ => return None,
                };
                let picture = match picture.list() {
                    [NameKey::Code(0), query] => Picked::Asked(Box::new(icon_of(query)?)),
                    [NameKey::Code(1), why, entry] => Picked::Unasked { why: word(why)?, entry: entry_of(entry)? },
                    [NameKey::Code(2), why, entry, equipment, capital] => Picked::Unpictured { why: word(why)?, entry: entry_of(entry)?, equipment: word(equipment)?, capital: flag_of(capital)? },
                    _ => return None,
                };
                DesignQuery::Read { name, picture }
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use replay_data::rows::{CountryAppearanceRow, CountryLinkRow, CountryRow, FactionMemberRow, FactionRow, LexicalTokenRow, PoliticalPartyRow, PoliticsRow, Recorded, StateRow, TagNameRow, VariantDefinitionRow};
    use widget_data::model::Paint;

    use super::*;
    use crate::fold::HOLDER_TABLES;
    use crate::testing::{holder, recording, snapshot};
    use crate::definitions::{Continent, ContinentFact, Decision, DefinitionSource, Focus, Goal, Hasher, IconDesigner, IconOwner, IconPlace, Idea, LeaderTrait, Operation, TokenOf, VariantIconQuery};
    use crate::{Identities, Identity};

    const KRR: u32 = 100;
    const MNN: u32 = 101;
    const PQQ: u32 = 102;
    const TWIN: u32 = 103;

    const SUFFIXED: u64 = 1001;
    const OWN_NAME: u64 = 1002;
    const ORIGIN: u64 = 1003;
    const NO_TOKEN: u64 = 1004;
    const UNDEFINED: u64 = 1005;
    const ORIGINAL_TAG: u64 = 1006;
    const NO_APPEARANCE: u64 = 1007;
    const RENAMED: u32 = 3;
    const HOURS: u32 = 5;

    type Read = (Changed, Vec<(u64, Design)>);

    fn names() -> Names {
        let mut names = Names::default();
        names.insert("zq_rifle_kit", "Zeqq rifle kit");
        names.insert("KRR_zq_rifle_kit", "Korr pattern rifle");
        names.insert("PQQ_zq_rifle_kit", "Peqq pattern rifle");
        names.insert("zq_field_gun", "Zeqq field gun");
        names
    }

    fn variants(hour: u32) -> Vec<VariantDefinitionRow> {
        let own = if hour >= RENAMED { "Lancer II" } else { "Lancer" };
        vec![
            VariantDefinitionRow { id: SUFFIXED, equipment_token: 7, creator_link: KRR, append_variant_name: 1, variant_name: b"Mk 2".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_rifle".to_vec(), ..Default::default() },
            VariantDefinitionRow { id: OWN_NAME, equipment_token: 7, creator_link: KRR, display_name: own.as_bytes().to_vec(), icon_active: 1, icon_kind: 1, icon: b".".to_vec(), ..Default::default() },
            VariantDefinitionRow { id: ORIGIN, equipment_token: 8, creator_link: KRR, origin_link: PQQ, icon_active: 0, ..Default::default() },
            VariantDefinitionRow { id: NO_TOKEN, equipment_token: 9, creator_link: KRR, icon_active: 0, ..Default::default() },
            VariantDefinitionRow { id: ORIGINAL_TAG, equipment_token: 7, creator_link: MNN, icon_active: 0, ..Default::default() },
            VariantDefinitionRow { id: NO_APPEARANCE, equipment_token: 7, creator_link: PQQ, icon_active: 0, classifier_flags: variant_icons::CAPITAL_FLAG, ..Default::default() },
        ]
    }

    fn designs_by_hour(twin_rows: bool) -> Vec<Read> {
        designs_with(twin_rows, false, Arc::new(Definitions::default()))
    }

    const CONTINENT: u32 = 31;
    const CAPITAL: u32 = 7;

    fn designs_with(twin_rows: bool, icon_facts: bool, definitions: Arc<Definitions>) -> Vec<Read> {
        let held = recording(1, |synthetic, hour| {
            snapshot(synthetic, TableId::TagNames, &["KRR", "MNN", "PQQ"].iter().zip(0..).map(|(tag, number)| TagNameRow { number, tag: tag.as_bytes().to_vec() }).collect::<Vec<_>>());
            snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN), holder("PQQ", 2, 2, PQQ)]);
            let mut links = vec![CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }, CountryLinkRow { id: PQQ, canonical_slot: 2 }];
            let mut appearance = vec![CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, name_tag: b"KRR".to_vec(), ..Default::default() }];
            if twin_rows {
                links.push(CountryLinkRow { id: TWIN, canonical_slot: 1 });
                appearance.push(CountryAppearanceRow { country: TWIN, name_tag: b"PQQ".to_vec(), ..Default::default() });
            }
            if icon_facts {
                appearance[0] = CountryAppearanceRow { country: KRR, graphical_culture: b"zq_west_gfx".to_vec(), graphical_culture_2d: b"zq_west_2d".to_vec(), original_tag_reference: Recorded::Value(Some(0)), ..Default::default() };
                snapshot(synthetic, TableId::Countries, &[("KRR", KRR, 0), ("MNN", MNN, 1), ("PQQ", PQQ, 2)].map(|(tag, id, canonical_slot)| CountryRow { id, canonical_slot, tag: tag.as_bytes().to_vec(), ..Default::default() }));
                snapshot(synthetic, TableId::PoliticalParties, &[
                    PoliticalPartyRow { country: KRR, id: 1, is_ruling: 1, token: b"zq_red".to_vec(), ..Default::default() },
                    PoliticalPartyRow { country: KRR, id: 2, is_ruling: 0, token: b"zq_blue".to_vec(), ..Default::default() },
                ]);
                snapshot(synthetic, TableId::Politics, &[(KRR, CAPITAL as i32), (MNN, 0), (PQQ, 0)].map(|(country, capital)| PoliticsRow { country, capital, ..Default::default() }));
                snapshot(synthetic, TableId::Factions, &[FactionRow { id: 9, ..Default::default() }]);
                snapshot(synthetic, TableId::FactionMembers, &[FactionMemberRow { country: KRR, faction: 9, ordinal: 0 }, FactionMemberRow { country: MNN, faction: 9, ordinal: 1 }]);
                snapshot(synthetic, TableId::States, &[StateRow { id: CAPITAL, continent: Recorded::Value(Some(CONTINENT)), ..Default::default() }]);
            }
            snapshot(synthetic, TableId::CountryLinks, &links);
            snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_rifle_kit".to_vec() }, LexicalTokenRow { token: 8, literal: b"zq_field_gun".to_vec() }, LexicalTokenRow { token: CONTINENT, literal: b"Zq_North".to_vec() }]);
            snapshot(synthetic, TableId::CountryAppearance, &appearance);
            snapshot(synthetic, TableId::VariantDefinitions, &variants(hour));
        });
        let inputs: Vec<Input> = HOLDER_TABLES.into_iter().chain(INPUTS).collect();
        let mut cursor = held.cursor(0, &inputs);
        let mut identities = Identities::default();
        identities.known(0, 1_000);
        for (index, tag) in (0..).zip(["KRR", "MNN", "PQQ"]) {
            identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(tag).unwrap()), paint: Paint::Series(index), art: None });
        }
        let mut holders = Holders::default();
        let mut designs = Designs::new(Arc::new(names()), Arc::clone(&definitions), HOLDER_TABLES.len());
        let mut out = Vec::new();
        for hour in 0..HOURS {
            let at = cursor.at(hour as i32, hour == 0);
            holders.update(&at.input(0), &at.input(1), at.hour, &identities);
            let changed = designs.changes(&at, hour == 0);
            let read = [SUFFIXED, OWN_NAME, ORIGIN, NO_TOKEN, UNDEFINED, ORIGINAL_TAG, NO_APPEARANCE].map(|variant| {
                let (design, key) = designs.design_keyed(&at, &holders, variant);
                assert_eq!(design_of_key(&names(), &definitions, &NameKey::of(&key.bytes()).unwrap()).as_ref(), Some(&design), "design {variant} at hour {hour} reads back from its stored key");
                (variant, design)
            });
            out.push((changed, read.to_vec()));
        }
        out
    }

    fn design(hour: &Read, variant: u64) -> &Design {
        &hour.1.iter().find(|(id, _)| *id == variant).unwrap().1
    }

    fn known(text: &str) -> TextValue {
        TextValue::Known(Text::new(text).unwrap())
    }

    fn unresolved(design: &Design, part: &str) -> bool {
        matches!(art::parse(&design.art.handle), Ok(art::Handle::Equipment(EquipmentIcon::Unresolved(why))) if why.contains(part))
    }

    fn says(value: &TextValue, part: &str) -> bool {
        matches!(value, TextValue::NotRecorded(why) if why.as_str().contains(part))
    }

    #[test]
    fn a_design_is_named_by_its_own_name_or_its_naming_countrys_localisation_and_never_by_the_generic_name_when_that_country_is_unknown() {
        let hours = designs_by_hour(false);
        let h0 = &hours[0];
        assert_eq!(design(h0, SUFFIXED).name, known("Korr pattern rifle Mk 2"), "the creator's tag picks the localised name, and the variant name is appended");
        assert_eq!(design(h0, SUFFIXED).art, art::equipment(EquipmentIcon::Sprite("GFX_zq_rifle"), "Korr pattern rifle Mk 2"));
        assert_eq!(design(h0, OWN_NAME).name, known("Lancer"), "a design's own name wins");
        assert!(unresolved(design(h0, OWN_NAME), "Equipment icons are not known at this hour"), "a pool icon without the hour's country facts is a named placeholder: {:?}", design(h0, OWN_NAME).art);
        assert!(says(&design(h0, UNDEFINED).name, "does not name this design"));
        assert_eq!(design(h0, UNDEFINED).art, art::equipment(EquipmentIcon::Unresolved(NOT_NAMED), "Equipment"));
        assert_eq!(design(h0, ORIGINAL_TAG).name, known("Korr pattern rifle"), "the creator's original tag names the design");
        assert!(says(&design(h0, NO_TOKEN).name, "This equipment type's name was not recorded"));
        assert_eq!(design(h0, ORIGIN).name, known("Zeqq field gun"), "an origin without its own localisation falls back to the generic name");
        assert!(unresolved(design(h0, ORIGIN), "Equipment icons are not known at this hour"), "{:?}", design(h0, ORIGIN).art);
        assert!(says(&design(h0, NO_APPEARANCE).name, "Country appearance lacks the equipment creator's row"), "never the generic name when the naming country is unknown");

        assert!(h0.0.all);
        let renamed = &hours[RENAMED as usize];
        assert_eq!((renamed.0.all, renamed.0.variants.as_slice()), (false, [OWN_NAME].as_slice()), "a changed definition names only its own design as changed");
        assert_eq!(design(&hours[RENAMED as usize - 1], OWN_NAME).name, known("Lancer"));
        assert_eq!(design(renamed, OWN_NAME).name, known("Lancer II"), "a changed design definition is read again");
    }

    #[test]
    fn of_two_appearance_rows_naming_one_slot_the_higher_country_id_gives_the_original_tag() {
        let hours = designs_by_hour(true);
        assert_eq!(design(&hours[0], ORIGINAL_TAG).name, known("Peqq pattern rifle"), "country {TWIN} outranks {MNN} for slot 1");
    }

    struct Pictures(std::sync::Mutex<Vec<(u64, VariantIconQuery)>>);

    impl DefinitionSource for Pictures {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn variant_icon(&self, query: &VariantIconQuery) -> Result<Option<Picture>, String> {
            let mut asked = self.0.lock().unwrap();
            let variant = match (&query.entry, query.equipment.as_str()) {
                (RecordedIcon::Pool, _) => OWN_NAME,
                (RecordedIcon::Sprite(_), _) => SUFFIXED,
                (_, "zq_field_gun") => ORIGIN,
                _ => 0,
            };
            asked.push((variant, query.clone()));
            Ok(match (&query.entry, &query.designer) {
                (RecordedIcon::Pool, Ok(Some(designer))) if designer.ideology.as_deref() == Some("zq_red") => Some(Picture::Sprite("GFX_zq_rifle_red_west".to_owned())),
                (RecordedIcon::Sprite(name), _) => Some(Picture::Sprite(name.clone())),
                _ => None,
            })
        }
        fn equipment_category(&self, token: &str) -> Result<Option<String>, String> {
            Ok(match token {
                "zq_rifle_kit" => Some("interface_category_land".to_owned()),
                "zq_field_gun" => Some("interface_category_upgrading".to_owned()),
                _ => None,
            })
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"pictures");
        }
    }

    #[test]
    fn a_design_s_category_is_its_type_s_unless_classified_a_capital_ship_with_or_without_icon_facts() {
        for icon_facts in [true, false] {
            let definitions = Arc::new(Definitions::with_source(Arc::new(Pictures(std::sync::Mutex::new(Vec::new()))) as Arc<dyn DefinitionSource>));
            let h0 = &designs_with(false, icon_facts, definitions)[0];
            assert_eq!(design(h0, SUFFIXED).category, Ok(Some(Category::Land)), "icon facts {icon_facts}");
            assert_eq!(design(h0, NO_APPEARANCE).category, Ok(Some(Category::CapitalShips)), "a capital-classified design is a capital ship whatever its type");
            assert!(design(h0, ORIGIN).category.as_ref().is_err_and(|why| why.contains("not one the production screen groups by")), "a category outside the six is refused by name");
            assert!(design(h0, NO_TOKEN).category.is_err(), "a design whose type is not recorded has no category");
        }
    }

    #[test]
    fn a_pool_icon_is_chosen_from_the_creators_recorded_ideology_culture_faction_and_capital_continent_at_the_hour() {
        let pictures = Arc::new(Pictures(std::sync::Mutex::new(Vec::new())));
        let definitions = Arc::new(Definitions::with_source(Arc::clone(&pictures) as Arc<dyn DefinitionSource>));
        let hours = designs_with(false, true, definitions);
        let h0 = &hours[0];
        assert_eq!(design(h0, OWN_NAME).art, art::equipment(EquipmentIcon::Sprite("GFX_zq_rifle_red_west"), "Lancer"), "the content's answer for the recorded facts is drawn");
        assert_eq!(design(h0, SUFFIXED).art, art::equipment(EquipmentIcon::Sprite("GFX_zq_rifle"), "Korr pattern rifle Mk 2"));
        assert!(unresolved(design(h0, ORIGIN), "zq_field_gun"), "no picture in the content is a named placeholder naming the equipment: {:?}", design(h0, ORIGIN).art);
        let place = IconPlace {
            tag: "KRR".to_owned(),
            faction_tags: vec!["KRR".to_owned(), "MNN".to_owned()],
            capital_continent: Continent::Known(Some("zq_north".to_owned())),
            continent_fact: Some(ContinentFact::Token(CONTINENT)),
        };
        let asked = pictures.0.lock().unwrap();
        let (_, pool) = asked.iter().find(|(variant, _)| *variant == OWN_NAME).expect("the pool design was asked about");
        assert_eq!(
            *pool,
            VariantIconQuery {
                equipment: "zq_rifle_kit".to_owned(),
                entry: RecordedIcon::Pool,
                capital: false,
                designer: Ok(Some(Shared::new(IconDesigner { place: Ok(Some(place.clone())), ideology: Some("zq_red".to_owned()), culture: "zq_west_gfx".to_owned() }))),
                owner: Ok(Some(Shared::new(IconOwner { place: Ok(Some(place)), tag: Ok("KRR".to_owned()), technology_tag: Ok("KRR".to_owned()), culture_2d: Ok(Some("zq_west_2d".to_owned())) }))),
            },
            "the creator's ruling party, graphical culture, faction roster in member order and capital continent are read from the hour's tables"
        );
        let (_, origin) = asked.iter().find(|(variant, _)| *variant == ORIGIN).expect("the fallback design was asked about");
        assert_eq!(origin.entry, RecordedIcon::Inactive);
        assert_eq!(origin.designer, Ok(None), "only a pool entry asks about its designer");
        assert!(matches!(&origin.owner, Ok(Some(owner)) if owner.tag.as_deref() == Ok("PQQ") && owner.culture_2d.as_ref().is_err_and(|why| why.contains("PQQ has no recorded appearance"))), "the fallback names the origin country, and its missing appearance is named: {:?}", origin.owner);
    }

    #[test]
    fn design_name_invalidates_when_only_country_appearance_name_tag_changes() {
        let held = recording(1, |synthetic, hour| {
            let (slot, tag) = match hour {
                0 => (1, b"KRR".to_vec()),
                1 => (2, b"KRR".to_vec()),
                _ => (2, b"PQQ".to_vec()),
            };
            snapshot(synthetic, TableId::TagNames, &["KRR", "MNN", "PQQ"].iter().zip(0..).map(|(tag, number)| TagNameRow { number, tag: tag.as_bytes().to_vec() }).collect::<Vec<_>>());
            snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN), holder("PQQ", 2, 2, PQQ)]);
            snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: MNN, canonical_slot: slot }]);
            snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_rifle_kit".to_vec() }]);
            snapshot(synthetic, TableId::CountryAppearance, &[CountryAppearanceRow { country: MNN, name_tag: tag, ..Default::default() }]);
            snapshot(synthetic, TableId::VariantDefinitions, &[VariantDefinitionRow {
                id: ORIGINAL_TAG,
                equipment_token: 7,
                creator_link: MNN,
                icon_active: 0,
                ..Default::default()
            }]);
        });
        let inputs: Vec<Input> = HOLDER_TABLES.into_iter().chain(INPUTS).collect();
        let mut cursor = held.cursor(0, &inputs);
        let mut identities = Identities::default();
        identities.known(0, 1_000);
        for (index, tag) in (0..).zip(["KRR", "MNN", "PQQ"]) {
            identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(tag).unwrap()), paint: Paint::Series(index), art: None });
        }
        let mut holders = Holders::default();
        let mut designs = Designs::new(Arc::new(names()), Arc::new(Definitions::default()), HOLDER_TABLES.len());

        let at0 = cursor.at(0, true);
        holders.update(&at0.input(0), &at0.input(1), at0.hour, &identities);
        let at0 = at0.lending(&holders);
        let c0 = designs.changes(&at0, true);
        assert!(c0.all);
        assert_eq!(designs.design_name(&at0, &holders, ORIGINAL_TAG), known("Korr pattern rifle"));

        let at1 = cursor.at(1, false);
        holders.update(&at1.input(0), &at1.input(1), at1.hour, &identities);
        let at1 = at1.lending(&holders);
        let c1 = designs.changes(&at1, false);
        assert!(!c1.all && c1.variants.is_empty(), "moving slot with unchanged name keeps the name equal while re-indexing slot 2");
        assert_eq!(designs.design_name(&at1, &holders, ORIGINAL_TAG), known("Korr pattern rifle"));

        let at2 = cursor.at(2, false);
        holders.update(&at2.input(0), &at2.input(1), at2.hour, &identities);
        let at2 = at2.lending(&holders);
        let c2 = designs.changes(&at2, false);
        assert!(!c2.all && c2.variants == [ORIGINAL_TAG], "design_name must track moved slot invalidation: all={}, variants={:?}", c2.all, c2.variants);
        assert_eq!(designs.design_name(&at2, &holders, ORIGINAL_TAG), known("Peqq pattern rifle"));
    }
}
