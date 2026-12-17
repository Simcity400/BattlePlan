use crate::{
    clock::qpc,
    country_input_changes::{self as changes, Changes, Table},
    slicing::{self, Changed, SliceFingerprints, SliceSelection},
    table_capture::{Arena, CaptureRows},
    table_conversion::{table, unavailable},
};
use engine_allocation::{SharedBox, copy_vec, owned_vec};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::ccountry;
use engine_stability::country_stability as native;
use replay_data::{
    cadence::SKIPPED_REASON, cadence::should_walk, rows::CountryStabilityInputRow,
    rows::CountryStabilityLineRow, rows::TableId, rows::tables,
};
use replay_frame::frame::TableView;
use std::sync::atomic::{AtomicU64, Ordering};

static BATCH_FALLBACKS: AtomicU64 = AtomicU64::new(0);

pub fn status() -> impl serde::Serialize {
    crate::status::status!({ "batch_fallbacks": BATCH_FALLBACKS.load(Ordering::Relaxed) })
}

pub const N: usize = 2;
pub const TABLES: [TableId; N] = [
    TableId::CountryStabilityInputs,
    TableId::CountryStabilityLines,
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    inputs: usize,
    lines: usize,
    bytes: usize,
    demand: native::Demand,
}

collector_primitives::capacity_max!(Capacities {
    inputs,
    lines,
    bytes,
    demand { inputs, lines, bytes, children, candidates, values },
});
impl Capacities {

    pub fn raise_for_countries(&mut self, slots: usize) {
        let inputs = crate::country_scale::rows(slots, 1);
        self.inputs = self.inputs.max(inputs);
    }

    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let demand = native::demand(memory, base, state)?;
        self.inputs = self.inputs.max(demand.inputs);
        self.lines = self.lines.max(demand.lines);
        self.bytes = self.bytes.max(demand.bytes);
        self.demand.children = self.demand.children.max(demand.children);
        self.demand.candidates = self.demand.candidates.max(demand.candidates);
        self.demand.values = self.demand.values.max(demand.values);
        Ok(())
    }
}

pub struct StabilityDispatch<'a> {
    pub lanes: usize,
    pub acquire: &'a mut dyn FnMut(Vec<StabilityPart>) -> Result<Vec<StabilityPart>, &'static str>,
}

#[expect(
    clippy::large_enum_variant,
    reason = "serial capture keeps Context inline without heap allocation while partitioned capture shares it via SharedBox"
)]
enum ContextSlot {
    Owned(native::Context),
    Shared(SharedBox<native::Context>),
}

impl std::ops::Deref for ContextSlot {
    type Target = native::Context;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Owned(context) => context,
            Self::Shared(context) => context,
        }
    }
}

pub struct StabilityPart {
    ordinal: usize,
    countries: Vec<(engine_native_memory::country_identity::Country, Option<u64>)>,
    context: Option<SharedBox<native::Context>>,
    memo: native::Memo,
    scratch: native::Scratch,
    inputs: Vec<native::InputRow>,
    lines: Vec<native::LineRow>,
    bytes: Vec<u8>,
    bytes_len: usize,
    bytes_required: usize,
    lines_outcome: Outcome,
    unread: Vec<u32>,
    carried: Vec<u32>,
    fingerprints: Vec<(u32, u64)>,
    error: Option<&'static str>,
    phase_ticks: [u64; 4],
    acquired: bool,
}

impl StabilityPart {
    fn new(demand: native::Demand) -> Self {
        Self {
            ordinal: 0,
            countries: Vec::new(),
            context: None,
            memo: native::Memo::default(),
            scratch: native::Scratch::with_demand(demand)
                .map_err(crate::allocation::io)
                .unwrap_or_else(|_| native::Scratch::vacant()),
            inputs: Vec::new(),
            lines: Vec::new(),
            bytes: Vec::new(),
            bytes_len: 0,
            bytes_required: 0,
            lines_outcome: Outcome::Rows { len: 0 },
            unread: Vec::new(),
            carried: Vec::new(),
            fingerprints: Vec::new(),
            error: None,
            phase_ticks: [0; 4],
            acquired: false,
        }
    }

    fn allocated_bytes(&self) -> usize {
        self.countries.capacity()
            * size_of::<(engine_native_memory::country_identity::Country, Option<u64>)>()
            + self.memo.allocated_bytes()
            + self.scratch.allocated_bytes()
            + self.inputs.capacity() * size_of::<native::InputRow>()
            + self.lines.capacity() * size_of::<native::LineRow>()
            + self.bytes.capacity()
            + self.unread.capacity() * size_of::<u32>()
            + self.carried.capacity() * size_of::<u32>()
            + self.fingerprints.capacity() * size_of::<(u32, u64)>()
    }

    fn reset(&mut self) {
        self.countries.clear();
        self.context = None;
        self.memo.clear();
        self.inputs.clear();
        self.lines.clear();
        self.bytes_len = 0;
        self.bytes_required = 0;
        self.lines_outcome = Outcome::Rows { len: 0 };
        self.unread.clear();
        self.carried.clear();
        self.fingerprints.clear();
        self.error = None;
        self.phase_ticks = [0; 4];
        self.acquired = false;
    }

    pub fn capture(&mut self, memory: &impl Memory, base: usize, game_state: usize) {
        let _reads = crate::read_accounting::table(TABLES[0]);
        let started = qpc();
        let mut timing = native::WalkTiming::new(started);
        self.acquired = false;
        self.error = None;
        self.memo.clear();
        self.inputs.clear();
        self.lines.clear();
        self.bytes_len = 0;
        self.bytes_required = 0;
        self.lines_outcome = Outcome::Rows { len: 0 };
        self.unread.clear();
        self.carried.clear();
        self.fingerprints.clear();
        let Some(context) = self.context.as_deref() else {
            self.error = Some("stability partition missing context");
            self.phase_ticks = timing.finish_at(qpc());
            return;
        };
        let countries = match ccountry::Reader::new(memory, base, game_state) {
            Ok(countries) => countries,
            Err(reason) => {
                self.error = Some(reason);
                self.phase_ticks = timing.finish_at(qpc());
                return;
            }
        };
        if engine_allocation::reserve(&mut self.inputs, self.countries.len()).is_err() {
            self.error = Some("stability input storage allocation failed");
            self.phase_ticks = timing.finish_at(qpc());
            return;
        }
        let mut lines = Outcome::Rows { len: 0 };
        for &(country, expected_line_fp) in &self.countries {
            let mut input = native::InputRow::default();
            let start = lines.len();
            let walk = native::walk_country_memo_timed_or_carry(
                memory,
                base,
                &countries,
                country,
                context,
                &mut self.memo,
                &mut self.scratch,
                &mut input,
                &mut self.lines,
                &mut self.bytes,
                start,
                self.bytes_len,
                expected_line_fp,
                &mut timing,
            );
            let fallbacks = self.scratch.batch_fallbacks();
            if fallbacks != 0 {
                BATCH_FALLBACKS.fetch_add(fallbacks, Ordering::Relaxed);
            }
            let carry = match walk {
                Ok(carry) => carry,
                Err(reason) => {
                    self.error = Some(reason);
                    self.phase_ticks = timing.finish_at(qpc());
                    return;
                }
            };
            if carry.carried_lines {
                if self.carried.len() == self.carried.capacity()
                    && engine_allocation::reserve(&mut self.carried, 1).is_err()
                {
                    self.error = Some("stability carried owner allocation failed");
                    self.phase_ticks = timing.finish_at(qpc());
                    return;
                }
                self.carried.push(country.id);
            } else {
                let walk = carry.walk;
                let offset = self.bytes_len;
                self.bytes_required = self
                    .bytes_required
                    .max(offset.saturating_add(walk.required_bytes));
                self.bytes_len += walk.bytes_len;
                lines = match combine(lines, walk.lines) {
                    Ok(lines) => lines,
                    Err(reason) => {
                        self.error = Some(reason);
                        self.phase_ticks = timing.finish_at(qpc());
                        return;
                    }
                };
                if matches!(walk.lines, Outcome::Rows { .. }) {
                    if self.fingerprints.len() == self.fingerprints.capacity()
                        && engine_allocation::reserve(&mut self.fingerprints, 1).is_err()
                    {
                        self.error = Some("stability line fingerprint allocation failed");
                        self.phase_ticks = timing.finish_at(qpc());
                        return;
                    }
                    self.fingerprints.push((country.id, carry.line_fingerprint));
                } else {
                    if self.unread.len() == self.unread.capacity()
                        && engine_allocation::reserve(&mut self.unread, 1).is_err()
                    {
                        self.error = Some("stability unread allocation failed");
                        self.phase_ticks = timing.finish_at(qpc());
                        return;
                    }
                    self.unread.push(country.id);
                }
            }
            self.inputs.push(input);
        }
        self.lines_outcome = lines;
        self.phase_ticks = timing.finish_at(qpc());
        self.acquired = true;
    }
}

pub type PartsHome = SharedBox<std::sync::Mutex<Vec<StabilityPart>>>;

pub fn new_parts_home() -> std::io::Result<PartsHome> {
    engine_allocation::shared(std::sync::Mutex::new(Vec::new()))
}

pub fn home_allocated_bytes(home: &PartsHome) -> usize {
    let guard = home
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard.capacity() * size_of::<StabilityPart>()
        + guard.iter().map(StabilityPart::allocated_bytes).sum::<usize>()
}


fn take_part(home: &Option<PartsHome>, demand: native::Demand) -> StabilityPart {
    home.as_ref()
        .and_then(|pool| pool.try_lock().ok())
        .and_then(|mut guard| guard.pop())
        .unwrap_or_else(|| StabilityPart::new(demand))
}

fn return_parts(home: &Option<PartsHome>, returned: Vec<StabilityPart>) {
    if let Some(pool) = home.as_ref()
        && let Ok(mut guard) = pool.lock()
    {
        for mut part in returned {
            part.reset();
            if guard.len() < 6
                && (guard.len() < guard.capacity()
                    || engine_allocation::reserve(&mut guard, 1).is_ok())
            {
                guard.push(part);
            }
        }
    }
}

pub struct Captured {
    inputs: CaptureRows<native::InputRow>,
    lines: CaptureRows<native::LineRow>,
    bytes: Arena<u8>,
    scratch: native::Scratch,
    memo: native::Memo,
    selection: SliceSelection,
    changed: Changed,
    lines_changed: Changed,
    lines_carried: Vec<u32>,
    keys: Option<native::Keys>,
    context: Option<ContextSlot>,
    phase_ticks: [u64; 4],
    demand: native::Demand,
    selected_countries: Vec<(engine_native_memory::country_identity::Country, Option<u64>)>,
    parts_home: Option<PartsHome>,
}

impl Captured {
    pub fn fail_capture(&mut self, hour: i32, force_full: bool, reason: &'static str) {
        self.inputs
            .fail(super::failed_capture(TABLES[0], hour, force_full, reason));
        self.lines
            .fail(super::failed_capture(TABLES[1], hour, force_full, reason));
        self.selection.reset(hour, force_full);
        self.lines_carried.clear();
        self.phase_ticks = [0; 4];
    }
    pub fn vacant() -> Self {
        Self {
            inputs: CaptureRows::new(0),
            lines: CaptureRows::new(0),
            bytes: Arena::new(0),
            scratch: native::Scratch::vacant(),
            memo: native::Memo::default(),
            selection: SliceSelection::new(),
            changed: Changed::default(),
            lines_changed: Changed::default(),
            lines_carried: Vec::new(),
            keys: None,
            context: None,
            phase_ticks: [0; 4],
            demand: native::Demand::default(),
            selected_countries: Vec::new(),
            parts_home: None,
        }
    }
    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            inputs: CaptureRows::new(capacity.inputs),
            lines: CaptureRows::new(capacity.lines),
            bytes: Arena::new(capacity.bytes),
            scratch: native::Scratch::with_demand(capacity.demand)
                .map_err(crate::allocation::io)
                .unwrap_or_else(|_| native::Scratch::vacant()),
            memo: native::Memo::default(),
            selection: SliceSelection::new(),
            changed: Changed::default(),
            lines_changed: Changed::default(),
            lines_carried: Vec::new(),
            keys: None,
            context: None,
            phase_ticks: [0; 4],
            demand: capacity.demand,
            selected_countries: Vec::new(),
            parts_home: None,
        }
    }
    pub fn share_parts_home(&mut self, home: &PartsHome) {
        self.parts_home = Some(SharedBox::clone(home));
    }
    pub fn reset(&mut self) {
        self.inputs.reset();
        self.lines.reset();
        self.bytes.reset();
        self.lines_carried.clear();
        self.context = None;
        self.memo.clear();
        self.phase_ticks = [0; 4];
    }
    pub fn allocated_bytes(&self) -> usize {
        self.inputs.allocated_bytes()
            + self.lines.allocated_bytes()
            + self.bytes.allocated_bytes()
            + self.scratch.allocated_bytes()
            + self.memo.allocated_bytes()
            + self.lines_carried.capacity() * size_of::<u32>()
            + self.context.as_ref().map_or(0, |context| {
                context.language.capacity()
                    + usize::from(matches!(context, ContextSlot::Shared(_)))
                        * SharedBox::<native::Context>::BYTES
            })
            + self.selected_countries.capacity()
                * size_of::<(engine_native_memory::country_identity::Country, Option<u64>)>()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        self.inputs.grow(&mut capacity.inputs);
        self.lines.grow(&mut capacity.lines);
        self.bytes.grow(&mut capacity.bytes);
    }

    pub fn selection(&self) -> &SliceSelection {
        &self.selection
    }

    pub fn lines_carried_owners(&self) -> Option<&[u32]> {
        (!self.lines_carried.is_empty()).then_some(self.lines_carried.as_slice())
    }

    pub fn phase_ticks(&self) -> [u64; 4] {
        self.phase_ticks
    }

    pub fn prepare_hour(&mut self, hour: i32, force_full: bool) {
        self.selection.reset(hour, force_full);
        self.lines_carried.clear();
        self.phase_ticks = [0; 4];
    }


    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
        fingerprints: Option<&mut SliceFingerprints>,
    ) -> [u64; N] {
        self.capture_changed_partitioned(
            memory,
            base,
            game_state,
            hour,
            force_full,
            fingerprints,
            &changes::Observer,
            None,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the hourly capture operands travel beside fingerprints and worker dispatch"
    )]
    pub fn capture_partitioned(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
        fingerprints: Option<&mut SliceFingerprints>,
        dispatch: Option<StabilityDispatch<'_>>,
    ) -> [u64; N] {
        self.capture_changed_partitioned(
            memory,
            base,
            game_state,
            hour,
            force_full,
            fingerprints,
            &changes::Observer,
            dispatch,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the hourly capture operands (memory, base, game state, hour, full flag) travel beside the fingerprints and change source"
    )]
    pub fn capture_changed(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
        fingerprints: Option<&mut SliceFingerprints>,
        changes: &dyn Changes,
    ) -> [u64; N] {
        self.capture_changed_partitioned(
            memory,
            base,
            game_state,
            hour,
            force_full,
            fingerprints,
            changes,
            None,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the hourly capture operands travel beside fingerprints, change source and worker dispatch"
    )]
    pub fn capture_changed_partitioned(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
        mut fingerprints: Option<&mut SliceFingerprints>,
        changes: &dyn Changes,
        dispatch: Option<StabilityDispatch<'_>>,
    ) -> [u64; N] {
        self.reset();
        self.selection.reset(hour, force_full);
        if !should_walk(TABLES[0], hour, force_full) {
            for rows in [&mut self.inputs.outcome, &mut self.lines.outcome] {
                *rows = Outcome::Unavailable {
                    reason: SKIPPED_REASON,
                };
            }
            return [0; N];
        }
        let _reads = crate::read_accounting::table(TABLES[0]);
        let started = qpc();
        let mut timing = native::WalkTiming::new(started);
        let result = self.walk(
            memory,
            base,
            game_state,
            fingerprints.as_deref_mut(),
            changes,
            dispatch,
            &mut timing,
        );
        if let Err(reason) = result {
            self.lines_carried.clear();
            if let Some(fingerprints) = fingerprints {
                fingerprints.forget_all_secondary();
            }
            self.inputs.outcome = Outcome::Unavailable { reason };
            self.lines.outcome = Outcome::Unavailable { reason };
        }
        let ended = qpc();
        let serial_ticks = timing.finish_at(ended);
        for (dst, src) in self.phase_ticks.iter_mut().zip(serial_ticks) {
            *dst = dst.saturating_add(src);
        }
        [ended.saturating_sub(started).max(0) as u64, 0]
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "walk carries memory, game state, fingerprints, change source, worker dispatch and timing"
    )]
    fn walk(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        mut fingerprints: Option<&mut SliceFingerprints>,
        changes: &dyn Changes,
        dispatch: Option<StabilityDispatch<'_>>,
        timing: &mut native::WalkTiming,
    ) -> Result<(), &'static str> {
        let cached = match self.keys {
            Some(keys) => keys.current(memory, base)?.then_some(keys),
            None => None,
        };
        let keys = match cached {
            Some(keys) => keys,
            None => {
                self.keys = None;
                let keys = native::Keys::resolve(memory, base)?;
                self.keys = Some(keys);
                keys
            }
        };
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut context = native::Context::read(memory, base, game_state, keys)?;
        let mut manpower_observed = false;
        self.changed.reset();
        self.lines_changed.reset();
        let mut ids = None;
        if let Some(fingerprints) = fingerprints.as_deref_mut() {
            let started = qpc();
            let mut census = true;
            let mut bound = 0_usize;
            for slot in 1..countries.count() {
                match countries.at(slot) {
                    Ok(Some(country)) => {
                        bound = bound.max(country.id as usize + 1);
                        self.selection.scan(fingerprints, country.id, Some(0));
                    }
                    Ok(None) => {}
                    Err(_) => census = false,
                }
            }
            fingerprints.finish_scan();
            if census {
                self.selection.finish_census(fingerprints);
                ids = Some(bound.max(countries.arrays()[1].count as usize));
            }
            let digest = context.digest();
            slicing::select_changed(
                &mut self.selection,
                fingerprints,
                &mut self.changed,
                |visit| {
                    let epoch = changes.take(Table::Stability, visit);
                    manpower_observed = epoch.is_some();
                    epoch
                },
                digest,
            );
            fingerprints.certify_secondary(
                &mut self.lines_changed,
                |visit| changes.take(Table::StabilityLines, visit),
                digest,
            );
            self.selection.scan_ticks = qpc().saturating_sub(started).max(0) as u64;
        }
        context.manpower_enabled = manpower_observed;
        self.selected_countries.clear();
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            if !self.selection.contains(country.id) {
                continue;
            }
            let expected_line_fp = (!self.selection.force_full
                && self.lines_changed.carries(country.id))
            .then(|| {
                fingerprints
                    .as_deref()
                    .and_then(|fp| fp.secondary_held(country.id))
            })
            .flatten();
            if self.selected_countries.len() == self.selected_countries.capacity() {
                engine_allocation::reserve(&mut self.selected_countries, 1)
                    .map_err(|_| "stability country selection allocation failed")?;
            }
            self.selected_countries.push((country, expected_line_fp));
        }
        let full_walks = self
            .selected_countries
            .iter()
            .filter(|(_, fp)| fp.is_none())
            .count();
        if let Some(dispatch) = dispatch.filter(|d| d.lanes > 1 && full_walks >= 2) {
            let context = engine_allocation::shared(context)
                .map_err(|_| "stability context allocation failed")?;
            let count = dispatch.lanes.min(full_walks).min(6);
            let target_full = full_walks.div_ceil(count);
            let prepared = engine_allocation::advisory(|| {
                let mut parts = engine_allocation::vec(count).ok()?;
                let mut start = 0;
                let total = self.selected_countries.len();
                for ordinal in 0..count {
                    if start >= total {
                        break;
                    }
                    let end = if ordinal + 1 == count {
                        total
                    } else {
                        let mut full_in_chunk = 0;
                        let mut i = start;
                        while i < total {
                            if self.selected_countries[i].1.is_none() {
                                full_in_chunk += 1;
                                if full_in_chunk >= target_full {
                                    i += 1;
                                    break;
                                }
                            }
                            i += 1;
                        }
                        i
                    };
                    let chunk = &self.selected_countries[start..end];
                    start = end;
                    let mut part = take_part(&self.parts_home, self.demand);
                    part.reset();
                    part.ordinal = ordinal;
                    part.context = Some(SharedBox::clone(&context));
                    engine_allocation::reserve(&mut part.countries, chunk.len()).ok()?;
                    part.countries.extend_from_slice(chunk);
                    parts.push(part);
                }
                Some(parts)
            });
            if let Some(parts) = prepared {
                let expected = parts.len();
                let mut returned = (dispatch.acquire)(parts)?;
                returned.sort_unstable_by_key(|part| part.ordinal);
                let result = (|| -> Result<(), &'static str> {
                    if returned.len() != expected
                        || returned
                            .iter()
                            .enumerate()
                            .any(|(i, part)| part.ordinal != i || !part.acquired)
                    {
                        if let Some(reason) = returned.iter().find_map(|part| part.error) {
                            return Err(reason);
                        }
                        return Err("stability partition acquisition incomplete");
                    }
                    if let Some(reason) = returned.iter().find_map(|part| part.error) {
                        return Err(reason);
                    }
                    let total_inputs: usize = returned.iter().map(|part| part.inputs.len()).sum();
                    let total_lines: usize =
                        returned.iter().map(|part| part.lines_outcome.len()).sum();
                    let total_bytes: usize = returned.iter().map(|part| part.bytes_len).sum();
                    let total_carried: usize =
                        returned.iter().map(|part| part.carried.len()).sum();
                    if self.inputs.rows.len() < total_inputs {
                        engine_allocation::resize_default(&mut self.inputs.rows, total_inputs)
                            .map_err(|_| "stability input storage allocation failed")?;
                    }
                    if self.lines.rows.len() < total_lines {
                        engine_allocation::resize_default(&mut self.lines.rows, total_lines)
                            .map_err(|_| "stability line storage allocation failed")?;
                    }
                    if self.bytes.first.len() < total_bytes {
                        engine_allocation::resize_default(&mut self.bytes.first, total_bytes)
                            .map_err(|_| "stability byte storage allocation failed")?;
                    }
                    if total_carried != 0 {
                        engine_allocation::reserve(&mut self.lines_carried, total_carried)
                            .map_err(|_| "stability carried owner allocation failed")?;
                    }
                    let mut input_at = 0_usize;
                    let mut line_at = 0_usize;
                    let mut byte_at = 0_usize;
                    let mut lines = Outcome::Rows { len: 0 };
                    for part in &returned {
                        let n_inputs = part.inputs.len();
                        self.inputs.rows[input_at..input_at + n_inputs]
                            .copy_from_slice(&part.inputs);
                        input_at += n_inputs;
                        let n_lines = part.lines_outcome.len();
                        for (dst, src) in self.lines.rows[line_at..line_at + n_lines]
                            .iter_mut()
                            .zip(&part.lines[..n_lines])
                        {
                            *dst = native::LineRow {
                                identity: native::Span {
                                    start: src.identity.start + byte_at,
                                    len: src.identity.len,
                                },
                                text: native::Span {
                                    start: src.text.start + byte_at,
                                    len: src.text.len,
                                },
                                ..*src
                            };
                        }
                        line_at += n_lines;
                        self.bytes.first[byte_at..byte_at + part.bytes_len]
                            .copy_from_slice(&part.bytes[..part.bytes_len]);
                        self.bytes.required = self
                            .bytes
                            .required
                            .max(byte_at.saturating_add(part.bytes_required));
                        byte_at += part.bytes_len;
                        lines = combine(lines, part.lines_outcome)?;
                        self.lines_carried.extend_from_slice(&part.carried);
                        if let Some(fingerprints) = fingerprints.as_deref_mut() {
                            for &(id, fp) in &part.fingerprints {
                                fingerprints.hold_secondary(id, fp);
                            }
                            for &id in &part.unread {
                                self.changed.unread(fingerprints, id);
                                fingerprints.forget_secondary(id);
                            }
                        }
                        for (dst, src) in self.phase_ticks.iter_mut().zip(part.phase_ticks) {
                            *dst = dst.saturating_add(src);
                        }
                    }
                    self.lines_carried.sort_unstable();
                    self.bytes.len = byte_at;
                    self.inputs.outcome = Outcome::Rows { len: input_at };
                    self.lines.outcome = lines;
                    self.context = Some(ContextSlot::Shared(context));
                    if fingerprints.is_some() {
                        let carried = self.lines_carried.len() as u64;
                        changes::record(
                            Table::Stability,
                            &changes::Counts {
                                marked: self.changed.marked() as u64,
                                read: input_at as u64,
                                full: !self.changed.certified,
                            },
                            ids,
                        );
                        changes::record(
                            Table::StabilityLines,
                            &changes::Counts {
                                marked: self.lines_changed.marked() as u64,
                                read: (input_at as u64).saturating_sub(carried),
                                full: !self.lines_changed.certified || self.selection.force_full,
                            },
                            None,
                        );
                        changes::record_carried(Table::StabilityLines, carried);
                    }
                    Ok(())
                })();
                return_parts(&self.parts_home, returned);
                return result;
            }
            return self.walk_serial(
                memory,
                base,
                &countries,
                ContextSlot::Shared(context),
                fingerprints,
                ids,
                timing,
            );
        }
        self.walk_serial(
            memory,
            base,
            &countries,
            ContextSlot::Owned(context),
            fingerprints,
            ids,
            timing,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "serial stability walk receives memory, country reader, context slot, fingerprints and timing"
    )]
    fn walk_serial<M: Memory>(
        &mut self,
        memory: &M,
        base: usize,
        countries: &ccountry::Reader<'_, M>,
        context: ContextSlot,
        mut fingerprints: Option<&mut SliceFingerprints>,
        ids: Option<usize>,
        timing: &mut native::WalkTiming,
    ) -> Result<(), &'static str> {
        let mut read = 0_u64;
        let mut inputs = 0;
        let mut lines = Outcome::Rows { len: 0 };
        for index in 0..self.selected_countries.len() {
            let (country, expected_line_fp) = self.selected_countries[index];
            let mut input = native::InputRow::default();
            let start = lines.len();
            let walk = native::walk_country_memo_timed_or_carry(
                memory,
                base,
                countries,
                country,
                &context,
                &mut self.memo,
                &mut self.scratch,
                &mut input,
                &mut self.lines.rows,
                &mut self.bytes.first,
                start,
                self.bytes.len,
                expected_line_fp,
                timing,
            );
            let fallbacks = self.scratch.batch_fallbacks();
            if fallbacks != 0 {
                BATCH_FALLBACKS.fetch_add(fallbacks, Ordering::Relaxed);
            }
            let carry = walk?;
            if carry.carried_lines {
                if self.lines_carried.len() == self.lines_carried.capacity() {
                    engine_allocation::reserve(&mut self.lines_carried, 1)
                        .map_err(|_| "stability carried owner allocation failed")?;
                }
                self.lines_carried.push(country.id);
            } else {
                let walk = carry.walk;
                let offset = self.bytes.len;
                self.bytes.required = self
                    .bytes
                    .required
                    .max(offset.saturating_add(walk.required_bytes));
                self.bytes.len += walk.bytes_len;
                lines = combine(lines, walk.lines)?;
                if let Some(fingerprints) = fingerprints.as_deref_mut() {
                    if matches!(walk.lines, Outcome::Rows { .. }) {
                        fingerprints.hold_secondary(country.id, carry.line_fingerprint);
                    } else {
                        self.changed.unread(fingerprints, country.id);
                        fingerprints.forget_secondary(country.id);
                    }
                }
            }
            read += 1;
            if self.inputs.rows.len() <= inputs {
                engine_allocation::resize_default(
                    &mut self.inputs.rows,
                    inputs
                        .checked_add(1)
                        .ok_or("stability input count overflow")?,
                )
                .map_err(|_| "stability input storage allocation failed")?;
            }
            self.inputs.rows[inputs] = input;
            inputs += 1;
        }
        self.lines_carried.sort_unstable();
        self.inputs.outcome = Outcome::Rows { len: inputs };
        self.lines.outcome = lines;
        self.context = Some(context);
        if fingerprints.is_some() {
            let carried = self.lines_carried.len() as u64;
            changes::record(
                Table::Stability,
                &changes::Counts {
                    marked: self.changed.marked() as u64,
                    read,
                    full: !self.changed.certified,
                },
                ids,
            );
            changes::record(
                Table::StabilityLines,
                &changes::Counts {
                    marked: self.lines_changed.marked() as u64,
                    read: read.saturating_sub(carried),
                    full: !self.lines_changed.certified || self.selection.force_full,
                },
                None,
            );
            changes::record_carried(Table::StabilityLines, carried);
        }
        Ok(())
    }

    pub fn outcomes(&self) -> [Outcome; N] {
        [self.inputs.outcome, self.lines.outcome]
    }

    pub fn tables(&self) -> [TableView; N] {
        let Some(context) = self.context.as_ref() else {
            return self.outcomes().map(|outcome| match outcome {
                Outcome::Unavailable { reason } => unavailable(reason),
                _ => unavailable("stability rows without their read's globals"),
            });
        };
        let keys = context.keys.keys.map(|key| key.unwrap_or(u32::MAX));
        let language = context.language.as_slice();
        let d = context.defines;
        let inputs = table::<tables::CountryStabilityInputs, _>(
            self.inputs.outcome,
            &self.inputs.rows,
            |row| {
                let t = row.totals;
                CountryStabilityInputRow {
                    country: row.country,
                    recruitment_ratio: replay_data::rows::Recorded::Value(row.manpower.ratio),
                    exile_host: replay_data::rows::Recorded::Value(row.manpower.host),
                    exile_legitimacy: replay_data::rows::Recorded::Value(row.manpower.legitimacy),
                    exile_leaders: replay_data::rows::Recorded::Value(row.manpower.leaders),
                    exile_manpower: replay_data::rows::Recorded::Value(row.manpower.exile_pool),
                    exile_manpower_cap: replay_data::rows::Recorded::Value(row.manpower.exile_cap),
                    stability_raw: row.stability_raw,
                    war_support_raw: row.war_support_raw,
                    at_war: u8::from(row.at_war),
                    offensive_war: u8::from(row.offensive_war),
                    defensive_war: u8::from(row.defensive_war),
                    ruling_party_popularity_raw: row.ruling_party_popularity_raw,
                    propaganda_stability_q15: row.propaganda_stability_q15,
                    coastal_protection_stability_raw: row.coastal_protection_stability_raw,
                    bombing_war_support_q15: row.bombing_q15,
                    heroes_war_support_q15: row.heroes_q15,
                    convoys_war_support_q15: row.convoys_q15,
                    propaganda_war_support_q15: row.propaganda_war_support_q15,
                    interception_sum_raw: row.interception_sum_raw,
                    world_tension_raw: context.world_tension_raw,
                    base_stability_war_factor: d[0],
                    base_stability_party_popularity_factor: d[1],
                    min_stability: d[2],
                    max_stability: d[3],
                    war_support_offensive_war: d[4],
                    war_support_defensive_war: d[5],
                    war_support_tension_impact: d[6],
                    min_war_support: d[7],
                    max_war_support: d[8],
                    interception_war_support_scale_q15: d[9],
                    interception_bombing_war_support_impact: d[10],
                    base_max_command_power: d[11],
                    stability_factor: t[0],
                    party_popularity_stability_factor: t[1],
                    war_stability_factor: t[2],
                    offensive_war_stability_factor: t[3],
                    defensive_war_stability_factor: t[4],
                    war_support_factor: t[5],
                    stability_weekly: t[6],
                    war_support_weekly: t[7],
                    keys: owned_vec(copy_vec(&keys)),
                    children: row.children,
                    language: owned_vec(copy_vec(language)),
                }
            },
        );
        let Some(bytes) = self.bytes.first.get(..self.bytes.len) else {
            return [inputs, unavailable("stability line arena invalid")];
        };
        let text = |span: native::Span| {
            span.start
                .checked_add(span.len)
                .and_then(|end| bytes.get(span.start..end))
        };
        let Some(rows) = self.lines.rows.get(..self.lines.outcome.len()) else {
            return [inputs, unavailable("stability line row count invalid")];
        };
        if rows
            .iter()
            .any(|row| text(row.identity).is_none() || text(row.text).is_none())
        {
            return [
                inputs,
                unavailable("stability line strings outside captured arena"),
            ];
        }
        let lines = table::<tables::CountryStabilityLines, _>(self.lines.outcome, rows, |row| {
            CountryStabilityLineRow {
                country: row.country,
                line: row.line,
                key: row.key,
                kind: kind(row.kind),
                identity: owned_vec(copy_vec(text(row.identity).unwrap())),
                identity_id: row.identity_id,
                secondary: row.secondary,
                value: row.value,
                text: owned_vec(copy_vec(text(row.text).unwrap())),
            }
        });
        [inputs, lines]
    }
}

fn kind(kind: native::Kind) -> u8 {
    use native::Kind;
    match kind {
        Kind::Unpaired => CountryStabilityLineRow::UNPAIRED,
        Kind::Idea => CountryStabilityLineRow::IDEA,
        Kind::CountryLeader => CountryStabilityLineRow::COUNTRY_LEADER,
        Kind::Ideology => CountryStabilityLineRow::IDEOLOGY,
        Kind::Advisor => CountryStabilityLineRow::ADVISOR,
        Kind::Static => CountryStabilityLineRow::STATIC,
        Kind::StaticScaled => CountryStabilityLineRow::STATIC_SCALED,
        Kind::DynamicModifier => CountryStabilityLineRow::DYNAMIC_MODIFIER,
        Kind::DynamicModifierValues => CountryStabilityLineRow::DYNAMIC_MODIFIER_VALUES,
    }
}

fn combine(total: Outcome, next: Outcome) -> Result<Outcome, &'static str> {
    let unread = |outcome| match outcome {
        Outcome::Truncated { unread_rows, .. } => unread_rows,
        _ => 0,
    };
    let len = total.len() + next.len();
    Ok(
        match unread(total)
            .checked_add(unread(next))
            .ok_or("stability line count overflow")?
        {
            0 => Outcome::Rows { len },
            unread_rows => Outcome::Truncated { len, unread_rows },
        },
    )
}
