use crate::local_subunit_changes::{Changes, Counts, equipment_content_quiet};
use engine_allocation as allocation;
use engine_deployment::{
    cdeployment_status as native, cdeployment_status::Deployment,
    cdeployment_status::HeldLocalSubunits, cdeployment_status::LocalRequirement,
    cdeployment_status::LocalSelection, cdeployment_status::LocalSubunitRow,
    cdeployment_status::LocalSubunitWalk,
    subunit_designs,
    unit_bonuses,
};
use engine_native_memory::walk::Outcome;
use std::{
    cell::Cell,
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT_DESIGN_GROUP_ID: AtomicU64 = AtomicU64::new(1);
static COLD_DESIGN_ZSTD: allocation::zstd::Holder =
    allocation::zstd::Holder::new("cold subunit design group");
const COLD_DESIGN_MIN_BYTES: usize = 16 * 1024;
const DESIGN_FREEZE_THRESHOLD_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
struct HeldCountry {
    pointer: usize,
    slot: u32,
    id: u32,
    deployment: Deployment,
    certificate: Option<(u64, u64)>,
    rows: Range<usize>,
}

#[derive(Default)]
struct DesignStore {
    quiet: Option<(u64, u64)>,
    equipment_quiet: Option<(u64, u64)>,
    has_rows: bool,
    countries: Vec<HeldCountry>,
    groups: Option<DesignGroups>,
}

pub(super) type DesignGroups = allocation::SharedBox<Vec<allocation::SharedBox<DesignGroup>>>;

#[derive(Default)]
struct HotDesign {
    rows: Vec<subunit_designs::Row>,
    values: Vec<i64>,
    requirements: Vec<LocalRequirement>,
    tokens: Vec<u32>,
    grants: Vec<unit_bonuses::Grant>,
    grant_stats: Vec<unit_bonuses::Stat>,
    module_needs: Vec<subunit_designs::ModuleNeed>,
}

impl HotDesign {
    fn equals(&self, other: &Self) -> bool {
        if self.rows.len() != other.rows.len()
            || self.values != other.values
            || self.tokens != other.tokens
            || self.requirements.len() != other.requirements.len()
            || self.grants.len() != other.grants.len()
            || self.grant_stats.len() != other.grant_stats.len()
            || self.module_needs.len() != other.module_needs.len()
        {
            return false;
        }
        self.rows.iter().zip(&other.rows).all(|(a, b)| {
            a.scope == b.scope
                && a.token == b.token
                && a.stats == b.stats
                && a.transport == b.transport
                && a.fuel_factor == b.fuel_factor
                && a.combat_width == b.combat_width
                && a.group == b.group
                && a.types == b.types
                && a.affects_speed == b.affects_speed
                && a.requirements == b.requirements
                && a.essentials == b.essentials
                && a.categories == b.categories
                && a.battalion_mults == b.battalion_mults
                && a.weights == b.weights
                && a.ordinal == b.ordinal
                && a.unlocked == b.unlocked
                && a.module_needs == b.module_needs
                && a.cost_modifier == b.cost_modifier
                && a.adjusters == b.adjusters
        }) && self
            .requirements
            .iter()
            .zip(&other.requirements)
            .all(|(a, b)| {
                a.archetype_token == b.archetype_token && a.amount_raw == b.amount_raw
            })
            && self.grants.iter().zip(&other.grants).all(|(a, b)| {
                a.category_token == b.category_token
                    && a.add == b.add
                    && a.display_as_percentage == b.display_as_percentage
                    && a.stats == b.stats
            })
            && self
                .grant_stats
                .iter()
                .zip(&other.grant_stats)
                .all(|(a, b)| a.selector == b.selector && a.value_raw == b.value_raw)
            && self
                .module_needs
                .iter()
                .zip(&other.module_needs)
                .all(|(a, b)| a.group == b.group && a.token == b.token && a.amount == b.amount)
    }

    fn view(&self) -> subunit_designs::HeldDesigns<'_> {
        subunit_designs::HeldDesigns {
            rows: &self.rows,
            values: &self.values,
            requirements: &self.requirements,
            tokens: &self.tokens,
            grants: &self.grants,
            grant_stats: &self.grant_stats,
            module_needs: &self.module_needs,
        }
    }

    fn allocated_bytes(&self) -> usize {
        self.rows.capacity() * size_of::<subunit_designs::Row>()
            + self.values.capacity() * size_of::<i64>()
            + self.requirements.capacity() * size_of::<LocalRequirement>()
            + self.tokens.capacity() * size_of::<u32>()
            + self.grants.capacity() * size_of::<unit_bonuses::Grant>()
            + self.grant_stats.capacity() * size_of::<unit_bonuses::Stat>()
            + self.module_needs.capacity() * size_of::<subunit_designs::ModuleNeed>()
    }

    fn encode(&self) -> std::io::Result<Vec<u8>> {
        fn put_u32(out: &mut Vec<u8>, v: u32) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        fn put_i32(out: &mut Vec<u8>, v: i32) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        fn put_u64(out: &mut Vec<u8>, v: u64) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        fn put_i64(out: &mut Vec<u8>, v: i64) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        fn put_span(out: &mut Vec<u8>, span: engine_native::creferenced_division_template::Span) -> std::io::Result<()> {
            let start = u32::try_from(span.start).map_err(|_| std::io::ErrorKind::InvalidData)?;
            let len = u32::try_from(span.len).map_err(|_| std::io::ErrorKind::InvalidData)?;
            put_u32(out, start);
            put_u32(out, len);
            Ok(())
        }
        let approx = 28
            + self.rows.len() * 115
            + self.values.len() * 8
            + self.requirements.len() * 12
            + self.tokens.len() * 4
            + self.grants.len() * 14
            + self.grant_stats.len() * 12
            + self.module_needs.len() * 12;
        let mut out = allocation::vec(approx)?;
        for len in [
            self.rows.len(),
            self.values.len(),
            self.requirements.len(),
            self.tokens.len(),
            self.grants.len(),
            self.grant_stats.len(),
            self.module_needs.len(),
        ] {
            put_u32(&mut out, u32::try_from(len).map_err(|_| std::io::ErrorKind::InvalidData)?);
        }
        for row in &self.rows {
            put_u32(&mut out, row.scope);
            put_u32(&mut out, row.token);
            put_span(&mut out, row.stats)?;
            put_u32(&mut out, row.transport);
            put_i64(&mut out, row.fuel_factor);
            put_i64(&mut out, row.combat_width);
            put_u32(&mut out, row.group);
            put_u64(&mut out, row.types);
            out.push(row.affects_speed);
            put_span(&mut out, row.requirements)?;
            put_span(&mut out, row.essentials)?;
            put_span(&mut out, row.categories)?;
            put_span(&mut out, row.battalion_mults)?;
            put_span(&mut out, row.weights)?;
            put_u32(&mut out, row.ordinal);
            out.push(row.unlocked);
            put_span(&mut out, row.module_needs)?;
            put_u32(&mut out, row.cost_modifier);
            match row.adjusters {
                Some(span) => {
                    out.push(1);
                    put_span(&mut out, span)?;
                }
                None => out.push(0),
            }
        }
        for &v in &self.values {
            put_i64(&mut out, v);
        }
        for req in &self.requirements {
            put_u32(&mut out, req.archetype_token);
            put_i64(&mut out, req.amount_raw);
        }
        for &t in &self.tokens {
            put_u32(&mut out, t);
        }
        for grant in &self.grants {
            put_u32(&mut out, grant.category_token);
            out.push(grant.add);
            out.push(grant.display_as_percentage);
            put_span(&mut out, grant.stats)?;
        }
        for stat in &self.grant_stats {
            put_u32(&mut out, stat.selector);
            put_i64(&mut out, stat.value_raw);
        }
        for need in &self.module_needs {
            put_u32(&mut out, need.group);
            put_u32(&mut out, need.token);
            put_i32(&mut out, need.amount);
        }
        Ok(out)
    }

    fn decode(bytes: &[u8]) -> std::io::Result<Self> {
        fn take<'a>(cursor: &mut &'a [u8], n: usize) -> std::io::Result<&'a [u8]> {
            if cursor.len() < n {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            let (head, tail) = cursor.split_at(n);
            *cursor = tail;
            Ok(head)
        }
        fn get_u8(c: &mut &[u8]) -> std::io::Result<u8> {
            Ok(take(c, 1)?[0])
        }
        fn get_u32(c: &mut &[u8]) -> std::io::Result<u32> {
            Ok(u32::from_le_bytes(take(c, 4)?.try_into().unwrap()))
        }
        fn get_i32(c: &mut &[u8]) -> std::io::Result<i32> {
            Ok(i32::from_le_bytes(take(c, 4)?.try_into().unwrap()))
        }
        fn get_u64(c: &mut &[u8]) -> std::io::Result<u64> {
            Ok(u64::from_le_bytes(take(c, 8)?.try_into().unwrap()))
        }
        fn get_i64(c: &mut &[u8]) -> std::io::Result<i64> {
            Ok(i64::from_le_bytes(take(c, 8)?.try_into().unwrap()))
        }
        fn get_span(c: &mut &[u8]) -> std::io::Result<engine_native::creferenced_division_template::Span> {
            let start = get_u32(c)? as usize;
            let len = get_u32(c)? as usize;
            Ok(engine_native::creferenced_division_template::Span { start, len })
        }
        let mut cursor = bytes;
        let n_rows = get_u32(&mut cursor)? as usize;
        let n_values = get_u32(&mut cursor)? as usize;
        let n_requirements = get_u32(&mut cursor)? as usize;
        let n_tokens = get_u32(&mut cursor)? as usize;
        let n_grants = get_u32(&mut cursor)? as usize;
        let n_grant_stats = get_u32(&mut cursor)? as usize;
        let n_module_needs = get_u32(&mut cursor)? as usize;
        let mut rows = allocation::vec(n_rows)?;
        for _ in 0..n_rows {
            rows.push(subunit_designs::Row {
                scope: get_u32(&mut cursor)?,
                token: get_u32(&mut cursor)?,
                stats: get_span(&mut cursor)?,
                transport: get_u32(&mut cursor)?,
                fuel_factor: get_i64(&mut cursor)?,
                combat_width: get_i64(&mut cursor)?,
                group: get_u32(&mut cursor)?,
                types: get_u64(&mut cursor)?,
                affects_speed: get_u8(&mut cursor)?,
                requirements: get_span(&mut cursor)?,
                essentials: get_span(&mut cursor)?,
                categories: get_span(&mut cursor)?,
                battalion_mults: get_span(&mut cursor)?,
                weights: get_span(&mut cursor)?,
                ordinal: get_u32(&mut cursor)?,
                unlocked: get_u8(&mut cursor)?,
                module_needs: get_span(&mut cursor)?,
                cost_modifier: get_u32(&mut cursor)?,
                adjusters: match get_u8(&mut cursor)? {
                    0 => None,
                    1 => Some(get_span(&mut cursor)?),
                    _ => return Err(std::io::ErrorKind::InvalidData.into()),
                },
            });
        }
        let mut values = allocation::vec(n_values)?;
        for _ in 0..n_values {
            values.push(get_i64(&mut cursor)?);
        }
        let mut requirements = allocation::vec(n_requirements)?;
        for _ in 0..n_requirements {
            requirements.push(LocalRequirement {
                archetype_token: get_u32(&mut cursor)?,
                amount_raw: get_i64(&mut cursor)?,
            });
        }
        let mut tokens = allocation::vec(n_tokens)?;
        for _ in 0..n_tokens {
            tokens.push(get_u32(&mut cursor)?);
        }
        let mut grants = allocation::vec(n_grants)?;
        for _ in 0..n_grants {
            grants.push(unit_bonuses::Grant {
                category_token: get_u32(&mut cursor)?,
                add: get_u8(&mut cursor)?,
                display_as_percentage: get_u8(&mut cursor)?,
                stats: get_span(&mut cursor)?,
            });
        }
        let mut grant_stats = allocation::vec(n_grant_stats)?;
        for _ in 0..n_grant_stats {
            grant_stats.push(unit_bonuses::Stat {
                selector: get_u32(&mut cursor)?,
                value_raw: get_i64(&mut cursor)?,
            });
        }
        let mut module_needs = allocation::vec(n_module_needs)?;
        for _ in 0..n_module_needs {
            module_needs.push(subunit_designs::ModuleNeed {
                group: get_u32(&mut cursor)?,
                token: get_u32(&mut cursor)?,
                amount: get_i32(&mut cursor)?,
            });
        }
        if !cursor.is_empty() {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            rows,
            values,
            requirements,
            tokens,
            grants,
            grant_stats,
            module_needs,
        })
    }
}

enum DesignGroupBody {
    Hot(HotDesign),
    Cold(Vec<u8>),
}

impl Default for DesignGroupBody {
    fn default() -> Self {
        Self::Hot(HotDesign::default())
    }
}

#[derive(Default)]
pub(super) struct DesignGroup {
    id: u64,
    uniform_scope: Option<u32>,
    row_count: usize,
    body: std::sync::Mutex<DesignGroupBody>,
}

impl DesignGroup {
    fn matches_hot(&self, uniform_scope: Option<u32>, candidate: &HotDesign) -> bool {
        if self.row_count != candidate.rows.len() || self.uniform_scope != uniform_scope {
            return false;
        }
        let Ok(guard) = self.body.lock() else {
            return false;
        };
        match &*guard {
            DesignGroupBody::Hot(existing) => existing.equals(candidate),
            DesignGroupBody::Cold(compressed) => {
                let Some(raw_len) = allocation::zstd::content_size(compressed)
                    .and_then(|n| usize::try_from(n).ok())
                else {
                    return false;
                };
                let Ok(mut decompressor) = allocation::zstd::Decompressor::new(&COLD_DESIGN_ZSTD)
                else {
                    return false;
                };
                let Ok(mut raw) = allocation::vec(raw_len) else {
                    return false;
                };
                if decompressor.decompress_append(compressed, &mut raw).is_err() {
                    return false;
                }
                drop(decompressor);
                HotDesign::decode(&raw)
                    .map(|decoded| decoded.equals(candidate))
                    .unwrap_or(false)
            }
        }
    }

    fn capture_or_reuse(
        source: subunit_designs::HeldDesigns<'_>,
        previous: Option<&allocation::SharedBox<Self>>,
    ) -> std::io::Result<allocation::SharedBox<Self>> {
        let Some((first, last)) = source.rows.first().zip(source.rows.last()) else {
            if let Some(prev) = previous
                && prev.is_empty()
            {
                return Ok(prev.clone());
            }
            return allocation::shared(Self::default());
        };
        let scope = first.scope;
        let uniform_scope = source
            .rows
            .iter()
            .all(|row| row.scope == scope)
            .then_some(scope);
        let row_count = source.rows.len();
        let mut rows = allocation::copy_vec(source.rows)?;
        let values_end = last
            .adjusters
            .map_or(last.stats.start + last.stats.len, |a| {
                (last.stats.start + last.stats.len).max(a.start + a.len)
            });
        let values = allocation::copy_vec(&source.values[first.stats.start..values_end])?;
        let requirements = allocation::copy_vec(
            &source.requirements[first.requirements.start..last.weights.start + last.weights.len],
        )?;
        let tokens = allocation::copy_vec(
            &source.tokens[first.essentials.start..last.categories.start + last.categories.len],
        )?;
        let mut grants = allocation::copy_vec(
            &source.grants[first.battalion_mults.start..last.battalion_mults.start + last.battalion_mults.len],
        )?;
        let grant_stats = if let Some((head, tail)) = grants.first().zip(grants.last()) {
            let start = head.stats.start;
            let stats = allocation::copy_vec(&source.grant_stats[start..tail.stats.start + tail.stats.len])?;
            for grant in &mut grants {
                grant.stats.start -= start;
            }
            stats
        } else {
            Vec::new()
        };
        let module_needs = allocation::copy_vec(
            &source.module_needs[first.module_needs.start..last.module_needs.start + last.module_needs.len],
        )?;
        for row in &mut rows {
            row.stats.start -= first.stats.start;
            row.requirements.start -= first.requirements.start;
            row.weights.start -= first.requirements.start;
            row.essentials.start -= first.essentials.start;
            row.categories.start -= first.essentials.start;
            row.battalion_mults.start -= first.battalion_mults.start;
            row.module_needs.start -= first.module_needs.start;
            if let Some(adjusters) = &mut row.adjusters {
                adjusters.start -= first.stats.start;
            }
        }
        let hot = HotDesign {
            rows,
            values,
            requirements,
            tokens,
            grants,
            grant_stats,
            module_needs,
        };
        if let Some(prev) = previous
            && prev.matches_hot(uniform_scope, &hot)
        {
            return Ok(prev.clone());
        }
        let id = NEXT_DESIGN_GROUP_ID.fetch_add(1, Ordering::Relaxed);
        allocation::shared(Self {
            id,
            uniform_scope,
            row_count,
            body: std::sync::Mutex::new(DesignGroupBody::Hot(hot)),
        })
    }

    #[cfg(test)]
    fn capture(source: subunit_designs::HeldDesigns<'_>) -> std::io::Result<allocation::SharedBox<Self>> {
        Self::capture_or_reuse(source, None)
    }

    pub(super) fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn uniform_scope(&self) -> Option<u32> {
        self.uniform_scope
    }

    pub(super) fn is_empty(&self) -> bool {
        self.row_count == 0
    }

    pub(super) fn row_count(&self) -> usize {
        self.row_count
    }

    pub(super) fn with_view<R>(&self, f: impl FnOnce(subunit_designs::HeldDesigns<'_>) -> R) -> Option<R> {
        let guard = self.body.lock().ok()?;
        match &*guard {
            DesignGroupBody::Hot(hot) => Some(f(hot.view())),
            DesignGroupBody::Cold(compressed) => {
                let raw_len = allocation::zstd::content_size(compressed)
                    .and_then(|n| usize::try_from(n).ok())?;
                let mut decompressor = allocation::zstd::Decompressor::new(&COLD_DESIGN_ZSTD).ok()?;
                let mut raw = allocation::vec(raw_len).ok()?;
                decompressor.decompress_append(compressed, &mut raw).ok()?;
                drop(decompressor);
                let hot = HotDesign::decode(&raw).ok()?;
                drop(raw);
                Some(f(hot.view()))
            }
        }
    }

    pub(super) fn freeze_cold(&self) {
        let Ok(mut guard) = self.body.lock() else {
            return;
        };
        let DesignGroupBody::Hot(hot) = &*guard else {
            return;
        };
        let live_bytes = hot.allocated_bytes();
        if live_bytes < COLD_DESIGN_MIN_BYTES {
            return;
        }
        let compressed = allocation::advisory(|| -> Option<Vec<u8>> {
            let raw = hot.encode().ok()?;
            let mut compressor = allocation::zstd::Compressor::new(&COLD_DESIGN_ZSTD, -1).ok()?;
            let mut out = Vec::new();
            compressor.compress_stream(&raw, &mut out).ok()?;
            drop(compressor);
            drop(raw);
            if out.len().saturating_mul(2) >= live_bytes {
                return None;
            }
            if out.capacity() > out.len().saturating_add(1024)
                && let Ok(compact) = allocation::copy_vec(&out)
            {
                out = compact;
            }
            Some(out)
        });
        if let Some(bytes) = compressed {
            *guard = DesignGroupBody::Cold(bytes);
        }
    }

    fn allocated_bytes(&self) -> usize {
        let body_bytes = self
            .body
            .lock()
            .map(|guard| match &*guard {
                DesignGroupBody::Hot(hot) => hot.allocated_bytes(),
                DesignGroupBody::Cold(bytes) => bytes.capacity(),
            })
            .unwrap_or(0);
        allocation::SharedBox::<Self>::BYTES + body_bytes
    }
}

pub(super) fn freeze_groups_if_large(groups: &DesignGroups) {
    let total: usize = groups.iter().map(|group| group.allocated_bytes()).sum();
    if total <= DESIGN_FREEZE_THRESHOLD_BYTES {
        return;
    }
    for group in groups.iter() {
        group.freeze_cold();
    }
}

impl DesignStore {
    fn allocated_bytes(&self) -> usize {
        self.countries.capacity() * size_of::<HeldCountry>()
            + self.groups.as_ref().map_or(0, |groups| {
                DesignGroups::BYTES
                    + groups.capacity() * size_of::<allocation::SharedBox<DesignGroup>>()
                    + groups.iter().map(|group| group.allocated_bytes()).sum::<usize>()
            })
    }
}

#[derive(Default)]
pub struct LocalStore {
    quiet: Option<(u64, u64)>,
    countries: Vec<HeldCountry>,
    rows: Vec<LocalSubunitRow>,
    requirements: Vec<LocalRequirement>,
    next: Vec<HeldCountry>,
    designs: DesignStore,
    modules: EquipmentModules,
}

#[derive(Default)]
pub(super) struct EquipmentModules {
    pub(super) memo: engine_native::cproduction_status::equipment_modules::Memo,
    pub(super) published: Option<std::sync::Arc<replay_data::rows::TableRows>>,
}

impl EquipmentModules {
    pub(super) fn forget(&mut self) {
        self.memo.forget();
        self.published = None;
    }

    fn allocated_bytes(&self) -> usize {
        self.memo.allocated_bytes()
            + self.published.as_ref().map_or(0, |rows| rows.allocated_bytes() + rows.heap_bytes())
    }
}

impl LocalStore {
    pub fn forget(&mut self) {
        self.quiet = None;
        self.countries.clear();
        self.rows.clear();
        self.requirements.clear();
        self.next.clear();
        self.forget_designs();
        self.modules.forget();
    }

    pub(super) fn equipment_modules(&mut self) -> &mut EquipmentModules {
        &mut self.modules
    }

    pub(super) fn forget_designs(&mut self) {
        self.designs = DesignStore::default();
    }

    pub fn allocated_bytes(&self) -> usize {
        (self.countries.capacity() + self.next.capacity()) * size_of::<HeldCountry>()
            + self.rows.capacity() * size_of::<LocalSubunitRow>()
            + self.requirements.capacity() * size_of::<LocalRequirement>()
            + self.designs.allocated_bytes()
            + self.modules.allocated_bytes()
    }

    fn hold(
        &mut self,
        quiet: (u64, u64),
        rows: &[LocalSubunitRow],
        requirements: &[LocalRequirement],
    ) {
        let copied = allocation::advisory(|| {
            self.rows.clear();
            self.requirements.clear();
            allocation::reserve(&mut self.rows, rows.len())?;
            allocation::reserve(&mut self.requirements, requirements.len())
        });
        if copied.is_err() {
            self.forget();
            return;
        }
        self.rows.extend_from_slice(rows);
        self.requirements.extend_from_slice(requirements);
        std::mem::swap(&mut self.countries, &mut self.next);
        self.next.clear();
        self.quiet = Some(quiet);
    }
}

fn held<'a>(
    country: &HeldCountry,
    rows: &'a [LocalSubunitRow],
    requirements: &'a [LocalRequirement],
) -> HeldLocalSubunits<'a> {
    HeldLocalSubunits {
        rows: &rows[country.rows.clone()],
        requirements,
    }
}

pub fn capture(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    store: &mut LocalStore,
    changes: &dyn Changes,
    rows: &mut Vec<LocalSubunitRow>,
    requirements: &mut Vec<LocalRequirement>,
) -> LocalSubunitWalk {
    let before = changes.quiet();
    let quiet = before.is_some() && before == store.quiet;
    let mut counts = Counts {
        quiet,
        ..Counts::default()
    };
    let LocalStore {
        countries: held_countries,
        rows: held_rows,
        requirements: held_requirements,
        next,
        ..
    } = &mut *store;
    let (held_countries, held_rows, held_requirements) =
        (&*held_countries, &*held_rows, &*held_requirements);
    next.clear();
    let cursor = Cell::new(0);
    let current = Cell::new(None::<usize>);
    let mut stored = Ok(());
    let walk = native::walk_local_subunits_selected(
        memory,
        base,
        game_state,
        rows,
        requirements,
        |country| {
            let mut index = cursor.get();
            while held_countries
                .get(index)
                .is_some_and(|entry| entry.slot < country.canonical_slot)
            {
                index += 1;
            }
            cursor.set(index);
            current.set(None);
            let Some(entry) = held_countries.get(index).filter(|entry| {
                (entry.pointer, entry.slot, entry.id)
                    == (country.pointer, country.canonical_slot, country.id)
            }) else {
                return LocalSelection::Read;
            };
            current.set(Some(index));
            let certified = entry.certificate.is_some()
                && (quiet || entry.certificate == changes.sequence(entry.deployment.status));
            let kept = held(entry, held_rows, held_requirements);
            match (certified, quiet) {
                (false, _) => LocalSelection::Read,
                (true, true) => LocalSelection::Carry(kept),
                (true, false) => LocalSelection::Confirm {
                    deployment: entry.deployment,
                    held: kept,
                },
            }
        },
        |visit| {
            let entry = current.get().map(|index| &held_countries[index]);
            let Some(deployment) = visit.deployment.or(entry.map(|entry| entry.deployment)) else {
                unreachable!("only a held country is carried");
            };
            let certificate = if visit.read {
                counts.read += 1;
                counts.read_rows += visit.rows.len() as u64;
                changes.sequence(deployment.status)
            } else {
                counts.reused += 1;
                counts.reused_rows += visit.rows.len() as u64;
                entry.and_then(|entry| entry.certificate)
            };
            if stored.is_ok() {
                stored = allocation::advisory(|| allocation::reserve(next, 1));
                if stored.is_ok() {
                    next.push(HeldCountry {
                        pointer: visit.country.pointer,
                        slot: visit.country.canonical_slot,
                        id: visit.country.id,
                        deployment,
                        certificate,
                        rows: visit.rows,
                    });
                }
            }
        },
    );
    let complete = match walk.outcome {
        Outcome::Rows { len } => rows
            .get(..len)
            .zip(requirements.get(..walk.requirements_len)),
        _ => None,
    };
    match (complete, before) {
        (Some((walked, walked_requirements)), Some(before))
            if stored.is_ok() && changes.quiet() == Some(before) =>
        {
            store.hold(before, walked, walked_requirements)
        }
        _ => store.forget(),
    }
    crate::local_subunit_changes::record(
        &counts,
        complete.map(|_| (counts.read + counts.reused) as usize),
    );
    walk
}

pub(super) fn capture_designs(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    force_full: bool,
    store: &mut LocalStore,
    changes: &dyn Changes,
    frame: &mut super::Captured,
) -> subunit_designs::Walk {
    frame.design_groups = None;
    let held = &mut store.designs;
    let (Some(before), Some(equipment)) = (changes.quiet(), equipment_content_quiet()) else {
        *held = DesignStore::default();
        return subunit_designs::walk(memory, base, game_state, frame.design_buffers());
    };
    let same_equipment = held.equipment_quiet == Some(equipment);
    let quiet = same_equipment && held.quiet == Some(before);
    let still_valid = || changes.quiet() == Some(before) && equipment_content_quiet() == Some(equipment);
    if !force_full
        && quiet
        && held.has_rows
        && subunit_designs::countries_match(
            memory,
            base,
            game_state,
            held.countries.len(),
            |i, country| {
                let entry = &held.countries[i];
                (entry.pointer, entry.slot, entry.id)
                    == (country.pointer, country.canonical_slot, country.id)
            },
        )
        && still_valid()
    {
        return subunit_designs::Walk {
            outcome: Outcome::Unavailable {
                reason: replay_data::cadence::SKIPPED_REASON,
            },
            written: subunit_designs::Counts::default(),
            required: subunit_designs::Counts::default(),
        };
    }
    let cursor = Cell::new(0);
    let current = Cell::new(None::<usize>);
    let mut globals = 0..0;
    let mut visits = Vec::new();
    let mut stored = Ok(());
    let mut walk = subunit_designs::walk_selected(
        memory,
        base,
        game_state,
        frame.design_buffers(),
        None,
        |range| globals = range,
        |country| {
            current.set(None);
            if !same_equipment || held.groups.is_none() {
                return subunit_designs::DesignSelection::Read;
            }
            let mut index = cursor.get();
            while held.countries.get(index).is_some_and(|entry| entry.slot < country.canonical_slot) {
                index += 1;
            }
            cursor.set(index);
            let Some(entry) = held.countries.get(index).filter(|entry| {
                (entry.pointer, entry.slot, entry.id)
                    == (country.pointer, country.canonical_slot, country.id)
            }) else {
                return subunit_designs::DesignSelection::Read;
            };
            if entry.certificate.is_none()
                || (!quiet && entry.certificate != changes.sequence(entry.deployment.status))
            {
                return subunit_designs::DesignSelection::Read;
            }
            current.set(Some(index));
            subunit_designs::DesignSelection::Share {
                confirm: (!quiet).then_some(entry.deployment),
            }
        },
        |visit| {
            if stored.is_err() {
                return;
            }
            let reused = current.get().filter(|_| !visit.read);
            let (deployment, certificate) = match reused {
                Some(index) => {
                    let entry = &held.countries[index];
                    (entry.deployment, entry.certificate)
                }
                None => {
                    let deployment = visit.deployment.expect("a fresh country has a deployment");
                    (deployment, changes.sequence(deployment.status))
                }
            };
            stored = allocation::advisory(|| allocation::reserve(&mut visits, 1));
            if stored.is_ok() {
                let country = HeldCountry {
                    pointer: visit.country.pointer,
                    slot: visit.country.canonical_slot,
                    id: visit.country.id,
                    deployment,
                    certificate,
                    rows: visit.rows,
                };
                visits.push((country, reused));
            }
        },
    );
    if matches!(walk.outcome, Outcome::Unavailable { .. }) {
        *held = DesignStore::default();
        return walk;
    }
    if matches!(walk.outcome, Outcome::Rows { .. }) && stored.is_ok() && still_valid() {
        let snapshot = allocation::advisory(|| -> std::io::Result<DesignGroups> {
            let prev_groups = held.groups.as_deref();
            let capture = |range: Range<usize>, previous: Option<&allocation::SharedBox<DesignGroup>>| {
                DesignGroup::capture_or_reuse(
                    subunit_designs::HeldDesigns {
                        rows: &frame.designs.rows[range],
                        values: &frame.design_values.first[..walk.written.values],
                        requirements: &frame.design_requirements.first[..walk.written.requirements],
                        tokens: &frame.design_tokens.first[..walk.written.tokens],
                        grants: &frame.design_grants.first[..walk.written.grants],
                        grant_stats: &frame.design_grant_stats.first[..walk.written.grant_stats],
                        module_needs: &frame.design_module_needs.first[..walk.written.module_needs],
                    },
                    previous,
                )
            };
            let mut groups = allocation::vec(visits.len() + 1)?;
            groups.push(capture(globals, prev_groups.and_then(|g| g.first()))?);
            let mut prev_cursor = 0usize;
            for (country, reused) in &visits {
                groups.push(match reused {
                    Some(index) => held.groups.as_ref().expect("a certified country has a snapshot")[index + 1].clone(),
                    None => {
                        let previous = prev_groups.and_then(|prev_groups| {
                            while held
                                .countries
                                .get(prev_cursor)
                                .is_some_and(|entry| entry.slot < country.slot)
                            {
                                prev_cursor += 1;
                            }
                            held.countries
                                .get(prev_cursor)
                                .filter(|entry| {
                                    (entry.pointer, entry.slot, entry.id)
                                        == (country.pointer, country.slot, country.id)
                                })
                                .and_then(|_| prev_groups.get(prev_cursor + 1))
                        });
                        capture(country.rows.clone(), previous)?
                    }
                });
            }
            let groups = allocation::shared(groups)?;
            held.countries.clear();
            allocation::reserve(&mut held.countries, visits.len())?;
            held.countries.extend(visits.into_iter().map(|(country, _)| country));
            Ok(groups)
        });
        if let Ok(groups) = snapshot {
            let total_rows: usize = groups.iter().map(|group| group.row_count()).sum();
            walk.outcome = Outcome::Rows { len: total_rows };
            held.quiet = Some(before);
            held.equipment_quiet = Some(equipment);
            held.has_rows = total_rows > 0;
            held.groups = Some(groups.clone());
            frame.design_groups = Some(groups);
            return walk;
        }
    }
    *held = DesignStore::default();
    subunit_designs::walk(memory, base, game_state, frame.design_buffers())
}

#[cfg(test)]
mod tests;
