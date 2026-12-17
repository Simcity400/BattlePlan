use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Direct(usize),
    Provider(usize),
}
#[derive(Default)]
pub(super) struct Interests {
    pub(super) entries: HashMap<Key, (u32, bool)>,
    dirty_authors: std::collections::HashSet<u64>,
    pub(super) organisations: HashMap<u64, usize>,
    pub(super) organisation_pointers: HashMap<usize, u64>,
    any_dirty: bool,
}
impl Interests {
    pub fn prepare(&mut self, entries: usize) -> Result<(), &'static str> {
        engine_allocation::reserve_map(&mut self.entries, entries)
            .map_err(|_| "design source watch allocation failed")
    }
    pub fn insert(&mut self, key: Key, owner: u32) -> Result<(), &'static str> {
        if !self.entries.contains_key(&key) && self.entries.len() == self.entries.capacity() {
            grow_map(&mut self.entries)?;
        }
        self.entries.entry(key).or_insert((owner, false)).0 = owner;
        Ok(())
    }
    pub fn prepare_organisations(&mut self, count: usize) -> Result<(), &'static str> {
        engine_allocation::reserve_set(&mut self.dirty_authors, count)
            .map_err(|_| "design liveness watch allocation failed")?;
        engine_allocation::reserve_map(&mut self.organisations, count)
            .map_err(|_| "design liveness watch allocation failed")?;
        engine_allocation::reserve_map(&mut self.organisation_pointers, count)
            .map_err(|_| "design liveness watch allocation failed")?;
        Ok(())
    }
    pub fn organisation(
        &mut self,
        handle: u64,
        pointer: Option<usize>,
    ) -> Result<(), &'static str> {
        if !self.organisations.contains_key(&handle)
            && self.organisations.len() == self.organisations.capacity()
        {
            grow_map(&mut self.organisations)?;
        }
        if let Some(old) = self.organisations.get(&handle).copied()
            && old != pointer.unwrap_or(0)
            && old != 0
        {
            self.organisation_pointers.remove(&old);
        }
        if let Some(pointer) = pointer {
            if !self.organisation_pointers.contains_key(&pointer)
                && self.organisation_pointers.len() == self.organisation_pointers.capacity()
            {
                grow_map(&mut self.organisation_pointers)?;
            }
            if self
                .organisation_pointers
                .get(&pointer)
                .is_some_and(|old| *old != handle)
            {
                return Err("design organisation address reused without retirement");
            }
            self.organisation_pointers.insert(pointer, handle);
        }
        self.organisations.insert(handle, pointer.unwrap_or(0));
        liveness::demand(true);
        Ok(())
    }
    pub(super) fn changed(&mut self, key: Key) -> Option<u32> {
        let (owner, dirty) = self.entries.get_mut(&key)?;
        *dirty = true;
        self.any_dirty = true;
        Some(*owner)
    }
    pub(super) fn author_changed(&mut self, handle: u64) {
        if !self.dirty_authors.contains(&handle)
            && self.dirty_authors.len() == self.dirty_authors.capacity()
            && engine_allocation::advisory(|| {
                engine_allocation::reserve_set(&mut self.dirty_authors, 1)
            })
            .is_err()
        {
            unobserved!();
            return;
        }
        self.dirty_authors.insert(handle);
        self.any_dirty = true;
    }
    pub(super) fn is_clean(&self) -> bool {
        !self.any_dirty && self.dirty_authors.is_empty()
    }
}

fn grow_map<K: Eq + std::hash::Hash, V>(map: &mut HashMap<K, V>) -> Result<(), &'static str> {
    engine_allocation::advisory(|| engine_allocation::reserve_map(map, 1))
        .map_err(|_| STORAGE_FAILED)
}

#[derive(Clone, Default)]
struct Binding {
    author: u64,
    direct: Vec<usize>,
    provider: Option<(u32, usize)>,
    handles: Vec<u32>,
    references: rows::VariantSourceReferences,
}
static BINDINGS: OnceLock<Mutex<HashMap<u64, Binding>>> = OnceLock::new();
fn bindings() -> std::sync::MutexGuard<'static, HashMap<u64, Binding>> {
    BINDINGS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[derive(Default)]
struct ReverseIndex {
    direct: HashMap<usize, Vec<u64>>,
    provider: HashMap<usize, Vec<u64>>,
    author: HashMap<u64, Vec<u64>>,
    ready: bool,
}
impl ReverseIndex {
    fn clear(&mut self) {
        self.direct.clear();
        self.provider.clear();
        self.author.clear();
        self.ready = false;
    }
    fn ensure(&mut self, held: &HashMap<u64, Binding>) -> bool {
        if !REVERSE_DIRTY.load(Ordering::Acquire) && self.ready {
            return true;
        }
        self.clear();
        let ok = engine_allocation::advisory(|| {
            for (&id, binding) in held {
                for &pointer in &binding.direct {
                    if !self.direct.contains_key(&pointer)
                        && self.direct.len() == self.direct.capacity()
                    {
                        engine_allocation::reserve_map(&mut self.direct, 1)?;
                    }
                    let list = self.direct.entry(pointer).or_default();
                    if !list.contains(&id) {
                        engine_allocation::reserve(list, 1)?;
                        list.push(id);
                    }
                }
                if let Some((_, pointer)) = binding.provider {
                    if !self.provider.contains_key(&pointer)
                        && self.provider.len() == self.provider.capacity()
                    {
                        engine_allocation::reserve_map(&mut self.provider, 1)?;
                    }
                    let list = self.provider.entry(pointer).or_default();
                    engine_allocation::reserve(list, 1)?;
                    list.push(id);
                }
                if binding.author != 0 {
                    if !self.author.contains_key(&binding.author)
                        && self.author.len() == self.author.capacity()
                    {
                        engine_allocation::reserve_map(&mut self.author, 1)?;
                    }
                    let list = self.author.entry(binding.author).or_default();
                    engine_allocation::reserve(list, 1)?;
                    list.push(id);
                }
            }
            Ok::<_, std::io::Error>(())
        })
        .is_ok();
        if ok {
            self.ready = true;
            REVERSE_DIRTY.store(false, Ordering::Release);
        } else {
            self.clear();
        }
        ok
    }
}
static REVERSE_DIRTY: AtomicBool = AtomicBool::new(true);
static REVERSE: OnceLock<Mutex<ReverseIndex>> = OnceLock::new();
fn reverse_index() -> std::sync::MutexGuard<'static, ReverseIndex> {
    REVERSE
        .get_or_init(|| Mutex::new(ReverseIndex::default()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
pub(super) struct CertifiedBindings(std::sync::MutexGuard<'static, HashMap<u64, Binding>>);
impl CertifiedBindings {
    pub(super) fn unchanged(&self, id: u64, interests: &Interests) -> bool {
        let Some(binding) = self.0.get(&id) else {
            return false;
        };
        let clean = |key| interests.entries.get(&key).is_some_and(|(_, dirty)| !dirty);
        (binding.author == 0 || interests.organisations.contains_key(&binding.author))
            && !interests.dirty_authors.contains(&binding.author)
            && binding
                .direct
                .iter()
                .all(|pointer| clean(Key::Direct(*pointer)))
            && binding
                .provider
                .is_none_or(|(_, pointer)| clean(Key::Provider(pointer)))
    }
}
pub(super) fn certified_bindings() -> CertifiedBindings {
    CertifiedBindings(bindings())
}
pub(super) fn seed(variants: &Variants, interests: &mut Interests) -> Result<(), &'static str> {
    let mut held = bindings();
    let count = variants.definitions.outcome.len();
    let additional = count.saturating_sub(held.len());
    engine_allocation::reserve_map(&mut held, additional)
        .map_err(|_| "design source binding allocation failed")?;
    let demand = variants.definitions.rows[..count]
        .iter()
        .filter_map(|row| row.source_links.as_ref())
        .map(|links| links.direct.len() + usize::from(links.provider.is_some()))
        .sum::<usize>();
    interests.prepare(demand.saturating_mul(2).saturating_add(count))?;
    let mut live = std::collections::HashSet::new();
    engine_allocation::reserve_set(&mut live, count)
        .map_err(|_| "design source membership allocation failed")?;
    live.extend(
        variants.definitions.rows[..count]
            .iter()
            .map(|row| row.identity.id),
    );
    held.retain(|id, _| live.contains(id));
    interests.entries.clear();
    interests.dirty_authors.clear();
    let actual = held
        .values()
        .map(|binding| binding.direct.len() + usize::from(binding.provider.is_some()))
        .sum::<usize>();
    interests.prepare(actual.saturating_add(demand).saturating_add(count))?;
    for row in &variants.definitions.rows[..count] {
        track_in(&mut held, interests, row)?;
    }
    for binding in held.values() {
        for source in &binding.direct {
            interests.insert(Key::Direct(*source), 0)?;
        }
        if let Some((owner, provider)) = binding.provider {
            interests.insert(Key::Provider(provider), owner)?;
        }
    }
    REVERSE_DIRTY.store(true, Ordering::Release);
    Ok(())
}
fn track_in(
    held: &mut HashMap<u64, Binding>,
    interests: &mut Interests,
    row: &native::DefinitionRow<std::sync::Arc<rows::VariantDesignState>>,
) -> Result<bool, &'static str> {
    let Some(links) = &row.source_links else {
        return held
            .contains_key(&row.identity.id)
            .then_some(false)
            .ok_or("carried design lacks its source binding");
    };
    for source in &links.direct {
        interests.insert(Key::Direct(*source), 0)?;
    }
    if let Some((owner, provider)) = links.provider {
        interests.insert(Key::Provider(provider), owner)?;
    }
    bind(held, row)
}
fn bind(
    held: &mut HashMap<u64, Binding>,
    row: &native::DefinitionRow<std::sync::Arc<rows::VariantDesignState>>,
) -> Result<bool, &'static str> {
    if !held.contains_key(&row.identity.id)
        && let Some(binding) = suspended()
            .as_mut()
            .and_then(|suspended| suspended.remove(&row.identity.id))
    {
        engine_allocation::reserve_map(held, 1)
            .map_err(|_| "design source binding allocation failed")?;
        held.insert(row.identity.id, binding);
        REVERSE_DIRTY.store(true, Ordering::Release);
    }
    let Some(links) = &row.source_links else {
        return held
            .contains_key(&row.identity.id)
            .then_some(false)
            .ok_or("carried design lacks its source binding");
    };
    let state = row.design.as_ref();
    if held.get(&row.identity.id).is_some_and(|binding| {
        binding.author == state.design_team
            && binding.direct == links.direct
            && binding.provider == links.provider
            && binding.handles == state.named_bonuses
            && binding.references.direct == state.bonus_sources
            && binding.references.named == state.named_sources
    }) {
        return Ok(false);
    }
    let mut vacant = Binding::default();
    let (had_existing, binding) = match held.get_mut(&row.identity.id) {
        Some(binding) => (true, binding),
        None => (false, &mut vacant),
    };
    let lost_interest = had_existing
        && ((binding.author != 0 && binding.author != state.design_team)
            || (binding.provider.is_some() && binding.provider != links.provider)
            || binding
                .direct
                .iter()
                .any(|old| !links.direct.contains(old)));
    fn prepare<T>(target: &mut Vec<T>, source: &[T]) -> Result<(), &'static str> {
        engine_allocation::reserve(target, source.len().saturating_sub(target.len()))
            .map_err(|_| "design source binding allocation failed")
    }
    prepare(&mut binding.direct, &links.direct)?;
    prepare(&mut binding.handles, &state.named_bonuses)?;
    prepare(&mut binding.references.direct, &state.bonus_sources)?;
    prepare(&mut binding.references.named, &state.named_sources)?;
    binding.author = state.design_team;
    binding.provider = links.provider;
    binding.direct.clear();
    binding.direct.extend_from_slice(&links.direct);
    binding.handles.clear();
    binding.handles.extend_from_slice(&state.named_bonuses);
    binding.references.direct.clear();
    binding
        .references
        .direct
        .extend_from_slice(&state.bonus_sources);
    binding.references.named.clear();
    binding
        .references
        .named
        .extend_from_slice(&state.named_sources);
    if !had_existing {
        held.insert(row.identity.id, vacant);
    }
    REVERSE_DIRTY.store(true, Ordering::Release);
    Ok(lost_interest)
}
pub(super) fn track(
    row: &native::DefinitionRow<std::sync::Arc<rows::VariantDesignState>>,
) -> Result<(), &'static str> {
    let mut held = bindings();
    engine_allocation::reserve_map(&mut held, 1)
        .map_err(|_| "design source binding allocation failed")?;
    if bind(&mut held, row)? {
        TRIM.store(true, Ordering::Release);
    }
    Ok(())
}
pub(super) fn repair(
    row: &native::DefinitionRow<std::sync::Arc<rows::VariantDesignState>>,
    interests: &mut Interests,
) -> Result<(), &'static str> {
    interests.prepare(
        row.source_links
            .as_ref()
            .map_or(0, |links| links.direct.len() + 1),
    )?;
    let mut held = bindings();
    engine_allocation::reserve_map(&mut held, 1)
        .map_err(|_| "design source binding allocation failed")?;
    if track_in(&mut held, interests, row)? {
        TRIM.store(true, Ordering::Release);
    }
    Ok(())
}
static TRIM: AtomicBool = AtomicBool::new(false);
pub(super) fn prune_interests() -> Result<(), &'static str> {
    if !TRIM.load(Ordering::Acquire) {
        return Ok(());
    }
    let Some(store) = STORE.get() else {
        return Ok(());
    };
    let mut store = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if active() != 0
        || !store.batch.events.is_empty()
        || store.epoch != EPOCH.load(Ordering::Acquire)
    {
        return Ok(());
    }
    let held = bindings();
    let mut keys = std::collections::HashSet::new();
    let demand = held
        .values()
        .map(|binding| binding.direct.len() + usize::from(binding.provider.is_some()))
        .sum();
    engine_allocation::reserve_set(&mut keys, demand)
        .map_err(|_| "design source interest allocation failed")?;
    let mut authors = std::collections::HashSet::new();
    engine_allocation::reserve_set(&mut authors, held.len())
        .map_err(|_| "design author interest allocation failed")?;
    for binding in held.values() {
        keys.extend(binding.direct.iter().map(|pointer| Key::Direct(*pointer)));
        if let Some((_, pointer)) = binding.provider {
            keys.insert(Key::Provider(pointer));
        }
        if binding.author != 0 {
            authors.insert(binding.author);
        }
    }
    store.interests.entries.retain(|key, _| keys.contains(key));
    store
        .interests
        .organisations
        .retain(|handle, _| authors.contains(handle));
    store
        .interests
        .organisation_pointers
        .retain(|_, handle| authors.contains(handle));
    super::liveness::demand(!store.interests.organisations.is_empty());
    super::liveness::retain(&authors);
    TRIM.store(false, Ordering::Release);
    Ok(())
}
pub(super) fn author_designs(handle: u64) -> Result<Vec<u64>, &'static str> {
    let held = bindings();
    let mut reverse = reverse_index();
    if reverse.ensure(&held) {
        let Some(ids) = reverse.author.get(&handle) else {
            return Ok(Vec::new());
        };
        return engine_allocation::copy_vec(ids)
            .map_err(|_| "variant author dependency allocation failed");
    }
    let mut designs = engine_allocation::vec(held.len())
        .map_err(|_| "variant author dependency allocation failed")?;
    designs.extend(
        held.iter()
            .filter(|(_, binding)| binding.author == handle)
            .map(|(id, _)| *id),
    );
    Ok(designs)
}
pub(super) fn remove(variant: u64) {
    if bindings().remove(&variant).is_some() {
        REVERSE_DIRTY.store(true, Ordering::Release);
        TRIM.store(true, Ordering::Release);
    }
}
static SUSPENDED: Mutex<Option<HashMap<u64, Binding>>> = Mutex::new(None);
fn suspended() -> std::sync::MutexGuard<'static, Option<HashMap<u64, Binding>>> {
    SUSPENDED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
pub(super) fn suspend_all(watches: &[Watch]) -> Result<(), &'static str> {
    suspend_ids(watches.iter().map(|watch| watch.id), watches.len())
}
pub(super) fn suspend_ids(
    ids: impl Iterator<Item = u64>,
    hint: usize,
) -> Result<(), &'static str> {
    if hint == 0 {
        return Ok(());
    }
    let mut held = bindings();
    let mut suspended = suspended();
    let suspended = suspended.get_or_insert_with(HashMap::new);
    engine_allocation::reserve_map(suspended, hint)
        .map_err(|_| "design source binding allocation failed")?;
    for id in ids {
        if let Some(binding) = held.remove(&id) {
            REVERSE_DIRTY.store(true, Ordering::Release);
            suspended.insert(id, binding);
        }
    }
    Ok(())
}
pub(super) fn resume_all(ids: impl Iterator<Item = u64>) -> Result<(), &'static str> {
    let mut suspended = suspended();
    let Some(suspended) = suspended.as_mut() else {
        return Ok(());
    };
    if suspended.is_empty() {
        return Ok(());
    }
    let mut held = bindings();
    for variant in ids {
        let Some(binding) = suspended.remove(&variant) else {
            continue;
        };
        engine_allocation::reserve_map(&mut held, 1)
            .map_err(|_| "design source binding allocation failed")?;
        held.insert(variant, binding);
        REVERSE_DIRTY.store(true, Ordering::Release);
    }
    Ok(())
}
pub(super) fn drop_suspended() {
    if let Some(suspended) = suspended().as_mut()
        && !suspended.is_empty()
    {
        suspended.clear();
        TRIM.store(true, Ordering::Release);
    }
}
pub(super) fn release() {
    drop(suspended().take());
    bindings().clear();
    reverse_index().clear();
    REVERSE_DIRTY.store(true, Ordering::Release);
}

pub(super) fn decode(
    event: &Event,
    memory: &impl Memory,
    base: usize,
    output: &mut Vec<rows::VariantChangeRow>,
) -> Result<(), &'static str> {
    let mut held = bindings();
    let mut reverse = reverse_index();
    let index = reverse.ensure(&held).then_some(&*reverse);
    decode_in_indexed(&mut held, index, event, memory, base, output)
}
fn decode_in_indexed(
    held: &mut HashMap<u64, Binding>,
    index: Option<&ReverseIndex>,
    event: &Event,
    memory: &impl Memory,
    base: usize,
    output: &mut Vec<rows::VariantChangeRow>,
) -> Result<(), &'static str> {
    let mut affected = Vec::new();
    match event.kind {
        Kind::Source => {
            let source = native::read_bonus_source(memory, base, event.pointer)?;
            let snapshot = super::super::bonus_snapshots::intern_source(&source)?;
            let mut apply = |id: u64, binding: &mut Binding| -> Result<(), &'static str> {
                let mut changed = false;
                for (pointer, reference) in
                    binding.direct.iter().zip(&mut binding.references.direct)
                {
                    if *pointer == event.pointer && *reference != snapshot {
                        *reference = snapshot;
                        changed = true;
                    }
                }
                if changed {
                    engine_allocation::reserve(&mut affected, 1)
                        .map_err(|_| "design source change allocation failed")?;
                    affected.push(id);
                }
                Ok(())
            };
            if let Some(index) = index {
                if let Some(ids) = index.direct.get(&event.pointer) {
                    for &id in ids {
                        if let Some(binding) = held.get_mut(&id) {
                            apply(id, binding)?;
                        }
                    }
                }
            } else {
                for (&id, binding) in held.iter_mut() {
                    apply(id, binding)?;
                }
            }
        }
        Kind::SourceRemoved => {
            let still_referenced = if let Some(index) = index {
                index.direct.get(&event.pointer).is_some_and(|ids| !ids.is_empty())
            } else {
                held.values()
                    .any(|binding| binding.direct.contains(&event.pointer))
            };
            if still_referenced {
                return Err("applied design source destroyed while still referenced");
            }
        }
        Kind::Provider(owner) | Kind::ProviderReset(owner) => {
            let mut sources = HashMap::new();
            if matches!(event.kind, Kind::Provider(_)) {
                let roster = Array::read(
                    memory,
                    event.pointer + native::COUNTRY_NAMED_BONUSES,
                    native::NAMED_BONUS_STRIDE,
                )
                .ok_or("design source provider roster unreadable")?;
                engine_allocation::reserve_map(&mut sources, roster.count as usize)
                    .map_err(|_| "design source provider allocation failed")?;
                for ordinal in 0..roster.count {
                    let pointer = roster
                        .element(ordinal, native::NAMED_BONUS_STRIDE)
                        .ok_or("design source provider address overflow")?;
                    let handle =
                        engine_native_memory::read::<u32>(memory, pointer + native::NAMED_BONUS_HANDLE)
                            .ok_or("design source handle unreadable")?;
                    if sources.contains_key(&handle) {
                        continue;
                    }
                    let source =
                        native::read_named_bonus_source(memory, base, pointer, owner, handle)?;
                    sources.insert(handle, source);
                }
            }
            let mut apply = |id: u64, binding: &mut Binding| -> Result<(), &'static str> {
                if !binding
                    .provider
                    .is_some_and(|(_, pointer)| pointer == event.pointer)
                {
                    return Ok(());
                }
                let mut named = engine_allocation::vec(binding.handles.len())
                    .map_err(|_| "design source reference allocation failed")?;
                for handle in &binding.handles {
                    if *handle != u32::MAX
                        && let Some(source) = sources.get(handle)
                    {
                        let mut source = rows::NativeValue::try_clone(source)
                            .map_err(|_| "design source clone allocation failed")?;
                        source.named.as_mut().unwrap().owner = binding.provider.unwrap().0;
                        named.push(super::super::bonus_snapshots::intern_source(&source)?);
                    }
                }
                if named != binding.references.named {
                    binding.references.named = named;
                    engine_allocation::reserve(&mut affected, 1)
                        .map_err(|_| "design source change allocation failed")?;
                    affected.push(id);
                }
                Ok(())
            };
            if let Some(index) = index {
                if let Some(ids) = index.provider.get(&event.pointer) {
                    for &id in ids {
                        if let Some(binding) = held.get_mut(&id) {
                            apply(id, binding)?;
                        }
                    }
                }
            } else {
                for (&id, binding) in held.iter_mut() {
                    apply(id, binding)?;
                }
            }
        }
        Kind::Design | Kind::Organisation(_) => return Ok(()),
    }
    affected.sort_unstable();
    for id in affected {
        engine_allocation::reserve(output, 1)
            .map_err(|_| "design source event allocation failed")?;
        output.push(rows::VariantChangeRow {
            sequence: OUTPUT_SEQUENCE.fetch_add(1, Ordering::Relaxed),
            hour: event.hour,
            variant: id,
            sources: Some(rows::VariantSourceReferences {
                direct: engine_allocation::copy_vec(&held[&id].references.direct)
                    .map_err(|_| "design source reference allocation failed")?,
                named: engine_allocation::copy_vec(&held[&id].references.named)
                    .map_err(|_| "design source reference allocation failed")?,
            }),
            ..Default::default()
        });
    }
    Ok(())
}
