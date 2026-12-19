use crate::entries::{CompactEntry, CompactPayload, NO_NAME, RootData};
#[cfg(windows)]
use crate::fuel_awards;
use collector_primitives::table_capture::Drained;
#[cfg(windows)]
use collector_primitives::table_capture::{grow_capacity, grow_vec};
use engine_allocation::{copy_vec, default_vec, owned_vec, reserve_map};
use replay_data::{
    BranchId, rows::FuelAwardDay, rows::FuelAwardDayHour, rows::FuelAwardDayRecipient,
    rows::FuelAwardRecipientRow, rows::Recorded, rows::Retired, rows::RowCodec, rows::TableId,
    rows::TableRows,
};
use replay_frame::{frame::TableInput, frame::TableView};
use std::{
    cmp::Ordering as CmpOrdering,
    collections::{HashMap, VecDeque},
    hash::{BuildHasherDefault, Hasher},
    io,
};

#[derive(Default)]
struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0 ^ u64::from(i)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0 ^ i).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0 ^ (i as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

#[derive(Clone, Copy)]
struct CompactRecipient {
    kind: u32,
    reference: u64,
    owner: u32,
    host: u64,
    amount_raw: i64,
    name_start: u32,
    name_len: u32,
    name_reason: Option<&'static str>,
}

struct HourRecord {
    hour: i32,
    gains_raw: [i64; 4],
    own_gain_raw: i64,
    transfers_raw: [i64; 4],
    consumed_raw: i64,
    received_raw: [i64; 3],
    recipients: Vec<CompactRecipient>,
    names: Vec<u8>,
}

#[derive(Clone, Copy)]
struct DayReceipt {
    kind: u32,
    reference: u64,
    owner: u32,
    host: u64,
    hour_index: u8,
    name_start: u32,
    name_len: u32,
    name_reason: Option<&'static str>,
    hour: i32,
    amount_raw: i64,
}

impl DayReceipt {
    #[inline]
    fn name<'a>(&self, hours: &'a VecDeque<HourRecord>) -> Option<&'a [u8]> {
        (self.name_start != NO_NAME).then(|| {
            let start = self.name_start as usize;
            let end = start + self.name_len as usize;
            &hours[usize::from(self.hour_index)].names[start..end]
        })
    }

    #[inline]
    fn cmp_identity(&self, other: &Self, hours: &VecDeque<HourRecord>) -> CmpOrdering {
        self.kind
            .cmp(&other.kind)
            .then_with(|| self.reference.cmp(&other.reference))
            .then_with(|| self.owner.cmp(&other.owner))
            .then_with(|| self.host.cmp(&other.host))
            .then_with(|| self.name(hours).cmp(&other.name(hours)))
            .then_with(|| {
                self.name_reason
                    .unwrap_or("")
                    .as_bytes()
                    .cmp(other.name_reason.unwrap_or("").as_bytes())
            })
    }

    #[inline]
    fn same_identity(&self, other: &Self, hours: &VecDeque<HourRecord>) -> bool {
        self.kind == other.kind
            && self.reference == other.reference
            && self.owner == other.owner
            && self.host == other.host
            && self.name_reason.unwrap_or("") == other.name_reason.unwrap_or("")
            && self.name(hours) == other.name(hours)
    }
}

pub const TABLES: [TableId; 1] = [TableId::FuelAwardRecipients];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    pub entries: usize,
    pub names: usize,
}

collector_primitives::capacity_max!(Capacities { entries, names });
pub struct Captured {
    entries: Vec<CompactEntry>,
    roots: Vec<RootData>,
    names: Vec<u8>,
    drained: Option<Result<(Drained, usize, usize), &'static str>>,
}
impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities::default())
    }
    pub fn fail(&mut self, reason: &'static str) {
        #[cfg(windows)]
        fuel_awards::lost_drain();
        self.drained = Some(Err(reason));
    }
    #[cfg(not(windows))]
    pub fn from_entries(
        cursor: &mut u64,
        entries: Vec<crate::fuel_awards::Entry>,
        names: Vec<u8>,
    ) -> io::Result<Self> {
        let mut roots = Vec::new();
        let mut compact = Vec::new();
        engine_allocation::reserve(&mut compact, entries.len())?;
        for entry in entries {
            compact.push(CompactEntry::from_entry(entry, &mut roots)?);
        }
        let first = *cursor;
        *cursor = first
            .checked_add(compact.len() as u64)
            .ok_or_else(|| io::Error::other("fuel award cursor overflow"))?;
        let drained = Drained {
            first,
            cursor: *cursor,
            pending: compact.len(),
            copied: compact.len(),
            ..Default::default()
        };
        Ok(Self {
            entries: compact,
            roots,
            drained: Some(Ok((drained, names.len(), names.len()))),
            names,
        })
    }
    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            entries: owned_vec(default_vec(capacity.entries)),
            roots: Vec::new(),
            names: owned_vec(engine_allocation::filled(capacity.names, 0)),
            drained: None,
        }
    }
    pub fn reset(&mut self) {
        self.roots.clear();
        self.drained = None;
    }
    pub fn allocated_bytes(&self) -> usize {
        self.entries.capacity() * size_of::<CompactEntry>()
            + self.roots.capacity() * size_of::<RootData>()
            + self.names.capacity()
    }
    #[cfg(windows)]
    pub fn grow(&mut self, capacity: &mut Capacities) {
        let (entries, names) = fuel_awards::drained_capacities();
        grow_capacity(&mut capacity.entries, entries);
        grow_capacity(&mut capacity.names, names);
        if let Some(Ok((drained, _, required))) = self.drained {
            grow_capacity(&mut capacity.entries, drained.pending);
            grow_capacity(&mut capacity.names, required);
        }
        grow_vec(&mut self.entries, capacity.entries);
        grow_vec(&mut self.names, capacity.names);
    }
    #[cfg(windows)]
    pub fn drain(&mut self) {
        self.drained = Some(fuel_awards::drain_compact(
            &mut self.entries,
            &mut self.roots,
            &mut self.names,
        ));
    }
}

pub const TRUNCATED_RECIPIENTS: &str =
    "fuel award recipients are not split from a truncated CountryFuel read, whose days stay whole";

#[derive(Default)]
pub struct Windows {
    branch: Option<BranchId>,
    hour: Option<i32>,
    epoch: Option<u64>,
    cursor: Option<u64>,
    countries: FastMap<u32, (i32, VecDeque<HourRecord>)>,
    identities: FastMap<u32, (u32, usize)>,
    status_owners: FastMap<usize, u32>,
    reason: Option<&'static str>,
    active_entries: Vec<usize>,
    spill_roots: FastMap<u64, Vec<usize>>,
    completed: FastMap<u32, u64>,
    receipts_scratch: Vec<DayReceipt>,
}
impl Windows {
    pub fn assemble(
        &mut self,
        branch: BranchId,
        hour: i32,
        captured: &Captured,
        tables: &mut [TableInput],
    ) -> io::Result<()> {
        self.observe(branch, hour, captured)?;
        let (rows, complete_fuel) = match &mut tables[TableId::CountryFuel.index()] {
            TableInput::Sampled(TableView::Complete(TableRows::CountryFuel(rows))) => (rows, true),
            TableInput::Sampled(TableView::Truncated {
                rows: TableRows::CountryFuel(rows),
                ..
            }) => (rows, false),
            TableInput::Sampled(TableView::Unavailable { reason }) => {
                tables[TableId::FuelAwardRecipients.index()] =
                    TableInput::Sampled(TableView::Unavailable {
                        reason: reason.clone(),
                    });
                return Ok(());
            }
            _ => {
                tables[TableId::FuelAwardRecipients.index()] =
                    TableInput::Sampled(TableView::Unavailable {
                        reason: "fuel award recipients follow a CountryFuel read".into(),
                    });
                return Ok(());
            }
        };
        let mut recipients: Vec<FuelAwardRecipientRow> = Vec::new();
        for row in rows {
            let history = self.countries.get(&row.country);
            let hours = history.map(|(_, hours)| hours);
            let complete = hours.is_some_and(|hours| {
                hours.len() == 24
                    && hours.iter().enumerate().all(|(index, entry)| {
                        Some(entry.hour) == hour.checked_sub(23 - index as i32)
                    })
            });
            let instance = self
                .identities
                .get(&row.country)
                .map(|&(instance, _)| instance);
            let mut reason = if complete {
                None
            } else {
                self.reason.or(Some(
                    "fuel applied window lacks 24 consecutive updates of this country identity",
                ))
            };
            let mut day = FuelAwardDay::default();
            if let (None, Some(hours)) = (reason, hours) {
                match sum_day_into(
                    hours,
                    row.country,
                    hour,
                    complete_fuel,
                    &mut self.receipts_scratch,
                    &mut recipients,
                )? {
                    Some(summed) => day = summed,
                    None => {
                        DAY_SUM_REFUSALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        reason = Some("fuel applied day sum exceeds its native i64");
                    }
                }
            }
            day.country_instance = instance.unwrap_or_default();
            day.continuity_start_hour = history.map(|(start, _)| *start);
            day.reason = match reason {
                Some(text) if !text.is_empty() => copy_vec(text.as_bytes())?,
                _ => Vec::new(),
            };
            row.awards = Recorded::Value(Retired);
            row.award_day = Recorded::Value(day);
        }
        tables[TableId::FuelAwardRecipients.index()] = if complete_fuel {
            if !recipients
                .windows(2)
                .all(|pair| pair[0].key() <= pair[1].key())
            {
                recipients.sort_unstable_by_key(RowCodec::key);
            }
            TableInput::Sampled(TableView::Complete(TableRows::FuelAwardRecipients(
                recipients,
            )))
        } else {
            TableInput::Sampled(TableView::Unavailable {
                reason: TRUNCATED_RECIPIENTS.into(),
            })
        };
        Ok(())
    }
    fn observe(&mut self, branch: BranchId, hour: i32, captured: &Captured) -> io::Result<()> {
        let discontinuous =
            self.branch != Some(branch) || self.hour.and_then(|h| h.checked_add(1)) != Some(hour);
        self.branch = Some(branch);
        self.hour = Some(hour);
        let Some(Ok((drained, name_len, _))) = captured.drained else {
            self.countries.clear();
            self.identities.clear();
            self.status_owners.clear();
            self.cursor = None;
            self.epoch = None;
            self.reason = Some("fuel award handover unavailable");
            return Ok(());
        };
        let complete = drained.first.checked_add(drained.copied as u64) == Some(drained.cursor)
            && drained.copied == drained.pending
            && name_len <= captured.names.len();
        let continuous = !discontinuous
            && self.epoch == Some(drained.epoch)
            && self.cursor == Some(drained.first);
        self.epoch = Some(drained.epoch);
        self.cursor = Some(drained.cursor);
        if !continuous {
            self.countries.clear();
            self.identities.clear();
            self.status_owners.clear();
            self.reason = Some("fuel award branch or writer boundary has no prior sample");
            return Ok(());
        }
        if !complete {
            self.countries.clear();
            self.identities.clear();
            self.status_owners.clear();
            self.reason = Some("fuel award handover incomplete or overflowed");
            return Ok(());
        }
        self.reason = None;
        self.countries.retain(|_, (_, history)| {
            history
                .back()
                .is_some_and(|last| hour.saturating_sub(last.hour) < 24)
        });
        if self.identities.len() != self.countries.len() {
            self.identities
                .retain(|country, _| self.countries.contains_key(country));
            self.status_owners.retain(|status, country| {
                self.identities
                    .get(country)
                    .is_some_and(|(_, pointer)| pointer == status)
            });
        }
        let entries = captured
            .entries
            .get(..drained.copied)
            .ok_or_else(|| io::Error::other("fuel drain exceeds owned entries"))?;
        let ends = entries
            .iter()
            .filter(|entry| matches!(entry.payload, CompactPayload::Root { .. }))
            .count();
        self.active_entries.clear();
        self.spill_roots.clear();
        self.completed.clear();
        reserve_map(&mut self.completed, ends)?;
        reserve_map(&mut self.countries, ends)?;
        reserve_map(&mut self.identities, ends)?;
        reserve_map(&mut self.status_owners, ends)?;
        let mut active_root: Option<u64> = None;
        for (entry_index, entry) in entries.iter().enumerate() {
            let (country, root_index) = match entry.payload {
                CompactPayload::Reset { status, .. } => {
                    if let Some(country) = self.status_owners.remove(&status) {
                        self.countries.remove(&country);
                        self.identities.remove(&country);
                    }
                    continue;
                }
                CompactPayload::Recipient { .. } => {
                    if active_root == Some(entry.root) {
                        engine_allocation::reserve(&mut self.active_entries, 1)?;
                        self.active_entries.push(entry_index);
                    } else if active_root.is_none() && self.active_entries.is_empty() {
                        active_root = Some(entry.root);
                        engine_allocation::reserve(&mut self.active_entries, 1)?;
                        self.active_entries.push(entry_index);
                    } else {
                        if let Some(prev) = active_root.take() {
                            reserve_map(&mut self.spill_roots, 2)?;
                            let bucket = self.spill_roots.entry(prev).or_default();
                            engine_allocation::reserve(bucket, self.active_entries.len())?;
                            bucket.extend_from_slice(&self.active_entries);
                            self.active_entries.clear();
                        } else {
                            reserve_map(&mut self.spill_roots, 1)?;
                        }
                        let bucket = self.spill_roots.entry(entry.root).or_default();
                        engine_allocation::reserve(bucket, 1)?;
                        bucket.push(entry_index);
                    }
                    continue;
                }
                CompactPayload::Root { country, index } => (country, index as usize),
            };
            let spilled = if !self.spill_roots.is_empty() {
                self.spill_roots.remove(&entry.root)
            } else {
                None
            };
            let use_active = active_root == Some(entry.root);
            if use_active {
                active_root = None;
            }
            let Some(root_data) = captured.roots.get(root_index) else {
                self.countries.remove(&country);
                if use_active {
                    self.active_entries.clear();
                }
                continue;
            };
            let repeated = self.completed.insert(country, entry.root).is_some();
            if repeated || root_data.refused {
                self.countries.remove(&country);
                if use_active {
                    self.active_entries.clear();
                }
                continue;
            }
            let part_len = (if use_active {
                self.active_entries.len()
            } else {
                0
            }) + spilled.as_ref().map_or(0, Vec::len);
            let mut name_bytes = 0_usize;
            let iter_indices = |f: &mut dyn FnMut(usize)| {
                if let Some(spilled) = spilled.as_ref() {
                    for &idx in spilled {
                        f(idx);
                    }
                }
                if use_active {
                    for &idx in &self.active_entries {
                        f(idx);
                    }
                }
            };
            iter_indices(&mut |idx| {
                if let CompactPayload::Recipient {
                    name_start,
                    name_len,
                    ..
                } = entries[idx].payload
                    && name_start != NO_NAME
                {
                    name_bytes = name_bytes.saturating_add(name_len as usize);
                }
            });
            let mut rows = Vec::new();
            let mut names = Vec::new();
            if let Some((_, history)) = self.countries.get_mut(&country)
                && history.len() >= 24
                && history
                    .back()
                    .is_some_and(|old| old.hour.checked_add(1) == Some(hour))
                && let Some(recycled) = history.pop_front()
            {
                rows = recycled.recipients;
                rows.clear();
                names = recycled.names;
                names.clear();
            }
            engine_allocation::reserve(&mut rows, part_len)?;
            engine_allocation::reserve(&mut names, name_bytes)?;
            let mut received = [0_i64; 3];
            let mut valid = true;
            let mut process = |idx: usize| {
                if !valid {
                    return;
                }
                let CompactPayload::Recipient {
                    reference,
                    amount,
                    name_reason: part_name_reason,
                    country: part_country,
                    owner,
                    host,
                    name_start,
                    name_len,
                    kind,
                } = entries[idx].payload
                else {
                    return;
                };
                if part_country != country || kind > 2 {
                    valid = false;
                    return;
                }
                received[kind as usize] = received[kind as usize].wrapping_add(amount);
                let (stored_start, stored_len) = match (name_start != NO_NAME)
                    .then_some((name_start as usize, name_len as usize))
                    .and_then(|(start, len)| {
                        start
                            .checked_add(len)
                            .and_then(|end| captured.names.get(start..end))
                    }) {
                    Some(slice) => {
                        let start = names.len();
                        if let (Ok(start_u32), Ok(len_u32)) =
                            (u32::try_from(start), u32::try_from(slice.len()))
                            && start_u32 != NO_NAME
                        {
                            names.extend_from_slice(slice);
                            (start_u32, len_u32)
                        } else {
                            (NO_NAME, 0)
                        }
                    }
                    None => (NO_NAME, 0),
                };
                let name_reason = part_name_reason.or_else(|| {
                    (kind != 1 && stored_start == NO_NAME)
                        .then_some("fuel recipient stored name not recorded")
                });
                rows.push(CompactRecipient {
                    kind,
                    reference,
                    owner,
                    host,
                    amount_raw: amount,
                    name_start: stored_start,
                    name_len: stored_len,
                    name_reason,
                });
            };
            if let Some(spilled) = spilled.as_ref() {
                for &idx in spilled {
                    process(idx);
                }
            }
            if use_active {
                for &idx in &self.active_entries {
                    process(idx);
                }
                self.active_entries.clear();
            }
            if !valid || received != root_data.settled.received {
                self.countries.remove(&country);
                continue;
            }
            let identity = (root_data.started.country_instance, root_data.started.status);
            let old = self.identities.insert(country, identity);
            if old.map(|(_, status)| status) != Some(identity.1) {
                if let Some((_, status)) = old {
                    self.status_owners.remove(&status);
                }
                self.countries.remove(&country);
            }
            if let Some(old) = self
                .status_owners
                .insert(root_data.started.status, country)
                && old != country
            {
                self.countries.remove(&old);
                self.identities.remove(&old);
            }
            let (start, history) = self
                .countries
                .entry(country)
                .or_insert_with(|| (hour, VecDeque::new()));
            if history
                .back()
                .is_some_and(|old| old.hour.checked_add(1) != Some(hour))
            {
                history.clear();
                *start = hour;
            }
            reserve_history(history)?;
            history.push_back(HourRecord {
                hour,
                gains_raw: root_data.settled.gains,
                own_gain_raw: root_data.settled.own_gain,
                transfers_raw: root_data.settled.transfers,
                consumed_raw: root_data.settled.consumed,
                received_raw: root_data.settled.received,
                recipients: rows,
                names,
            });
            while history.len() > 24 {
                history.pop_front();
            }
        }
        self.active_entries.clear();
        self.spill_roots.clear();
        Ok(())
    }
}
static DAY_SUM_REFUSALS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn day_sum_refusals() -> u64 {
    DAY_SUM_REFUSALS.load(std::sync::atomic::Ordering::Relaxed)
}

fn sum_day_into(
    hours: &VecDeque<HourRecord>,
    country: u32,
    hour: i32,
    split_into_rows: bool,
    receipts: &mut Vec<DayReceipt>,
    out_rows: &mut Vec<FuelAwardRecipientRow>,
) -> io::Result<Option<FuelAwardDay>> {
    let mut gains = [0_i128; 4];
    let mut transfers = [0_i128; 4];
    let mut received = [0_i128; 3];
    let (mut own, mut quantity, mut consumed) = (0_i128, 0_i128, 0_i128);
    let mut total_recipients = 0_usize;
    for entry in hours {
        for (sum, raw) in gains.iter_mut().zip(entry.gains_raw) {
            *sum += i128::from(raw);
        }
        for (sum, raw) in transfers.iter_mut().zip(entry.transfers_raw) {
            *sum += i128::from(raw);
        }
        for (sum, raw) in received.iter_mut().zip(entry.received_raw) {
            *sum += i128::from(raw);
        }
        own += i128::from(entry.own_gain_raw);
        quantity += i128::from(engine_fuel::fuel_awards::quantity(entry.own_gain_raw));
        consumed += i128::from(entry.consumed_raw);
        total_recipients += entry.recipients.len();
    }
    let fit = |sum: i128| i64::try_from(sum).ok();
    let sums = (|| {
        Some((
            [
                fit(gains[0])?,
                fit(gains[1])?,
                fit(gains[2])?,
                fit(gains[3])?,
            ],
            fit(own)?,
            fit(quantity)?,
            [
                fit(transfers[0])?,
                fit(transfers[1])?,
                fit(transfers[2])?,
                fit(transfers[3])?,
            ],
            fit(consumed)?,
            [fit(received[0])?, fit(received[1])?, fit(received[2])?],
        ))
    })();
    let Some((
        gains_raw,
        own_gain_raw,
        own_gain_quantity_raw,
        transfers_raw,
        consumed_raw,
        received_raw,
    )) = sums
    else {
        return Ok(None);
    };
    let last = hours.back().map_or(0, |last| last.hour);
    let last_hour = if last == hour {
        FuelAwardDayHour::Host
    } else {
        FuelAwardDayHour::Stamped(last)
    };
    if total_recipients == 0 {
        return Ok(Some(FuelAwardDay {
            last_hour,
            gains_raw,
            own_gain_raw,
            own_gain_quantity_raw,
            transfers_raw,
            consumed_raw,
            received_raw,
            recipients: Vec::new(),
            ..Default::default()
        }));
    }
    receipts.clear();
    engine_allocation::reserve(receipts, total_recipients)?;
    for (hour_idx, entry) in hours.iter().enumerate() {
        let hour_index = hour_idx as u8;
        for part in &entry.recipients {
            receipts.push(DayReceipt {
                kind: part.kind,
                reference: part.reference,
                owner: part.owner,
                host: part.host,
                hour_index,
                name_start: part.name_start,
                name_len: part.name_len,
                name_reason: part.name_reason,
                hour: entry.hour,
                amount_raw: part.amount_raw,
            });
        }
    }
    receipts.sort_unstable_by(|a, b| a.cmp_identity(b, hours));
    let mut groups = 0_usize;
    let mut can_split = split_into_rows;
    let end_hour = last_hour.at(hour);
    if can_split {
        let mut prev_kr: Option<(u8, u64)> = None;
        let mut occ = 0_u32;
        let mut at = 0;
        while at < receipts.len() {
            let head = receipts[at];
            let mut end = at + 1;
            let mut min_hour = head.hour;
            let mut max_hour = head.hour;
            while end < receipts.len() && head.same_identity(&receipts[end], hours) {
                let h = receipts[end].hour;
                if h < min_hour {
                    min_hour = h;
                }
                if h > max_hour {
                    max_hour = h;
                }
                end += 1;
            }
            groups += 1;
            if let Ok(kind) = u8::try_from(head.kind)
                && kind <= 2
                && min_hour <= max_hour
                && end_hour
                    .checked_sub(min_hour)
                    .is_some_and(|off| (0..=23).contains(&off))
                && end_hour
                    .checked_sub(max_hour)
                    .is_some_and(|off| (0..=23).contains(&off))
            {
                let kr = (kind, head.reference);
                if prev_kr == Some(kr) {
                    occ += 1;
                } else {
                    prev_kr = Some(kr);
                    occ = 0;
                }
                if occ > u32::from(u16::MAX) {
                    can_split = false;
                }
            } else {
                can_split = false;
            }
            at = end;
        }
        if u32::try_from(groups.saturating_sub(1)).is_err() {
            can_split = false;
        }
    } else {
        let mut at = 0;
        while at < receipts.len() {
            let head = receipts[at];
            let mut end = at + 1;
            while end < receipts.len() && head.same_identity(&receipts[end], hours) {
                end += 1;
            }
            groups += 1;
            at = end;
        }
    }
    if can_split {
        let saved_len = out_rows.len();
        engine_allocation::reserve(out_rows, groups)?;
        let mut prev_kr: Option<(u8, u64)> = None;
        let mut occ = 0_u16;
        let mut position = 0_u32;
        let mut at = 0;
        while at < receipts.len() {
            let head = receipts[at];
            let mut end = at + 1;
            let mut amount = i128::from(head.amount_raw);
            let mut first_hour = head.hour;
            let mut last_hour_seen = head.hour;
            while end < receipts.len() && head.same_identity(&receipts[end], hours) {
                let item = receipts[end];
                amount += i128::from(item.amount_raw);
                if item.hour < first_hour {
                    first_hour = item.hour;
                }
                if item.hour > last_hour_seen {
                    last_hour_seen = item.hour;
                }
                end += 1;
            }
            let Ok(amount_raw) = i64::try_from(amount) else {
                out_rows.truncate(saved_len);
                return Ok(None);
            };
            let kind = head.kind as u8;
            let kr = (kind, head.reference);
            if prev_kr == Some(kr) {
                occ += 1;
            } else {
                prev_kr = Some(kr);
                occ = 0;
            }
            let (name_present, name) = match head.name(hours) {
                Some(bytes) => (true, copy_vec(bytes)?),
                None => (false, Vec::new()),
            };
            let name_reason = match head.name_reason {
                Some(text) if !text.is_empty() => copy_vec(text.as_bytes())?,
                _ => Vec::new(),
            };
            out_rows.push(FuelAwardRecipientRow {
                country,
                kind,
                reference: head.reference,
                occurrence: occ,
                position,
                owner: head.owner,
                host: head.host,
                name_present,
                name,
                name_reason,
                first_offset: (end_hour - first_hour) as u8,
                last_offset: (end_hour - last_hour_seen) as u8,
                amount_raw,
            });
            position += 1;
            at = end;
        }
        return Ok(Some(FuelAwardDay {
            last_hour,
            gains_raw,
            own_gain_raw,
            own_gain_quantity_raw,
            transfers_raw,
            consumed_raw,
            received_raw,
            recipients: Vec::new(),
            ..Default::default()
        }));
    }
    let mut recipients = Vec::new();
    engine_allocation::reserve_exact(&mut recipients, groups)?;
    let mut at = 0;
    while at < receipts.len() {
        let head = receipts[at];
        let mut end = at + 1;
        let mut amount = i128::from(head.amount_raw);
        let mut first_hour = head.hour;
        let mut last_hour_seen = head.hour;
        while end < receipts.len() && head.same_identity(&receipts[end], hours) {
            let item = receipts[end];
            amount += i128::from(item.amount_raw);
            if item.hour < first_hour {
                first_hour = item.hour;
            }
            if item.hour > last_hour_seen {
                last_hour_seen = item.hour;
            }
            end += 1;
        }
        let Ok(amount_raw) = i64::try_from(amount) else {
            return Ok(None);
        };
        let name = head.name(hours).map(copy_vec).transpose()?;
        let name_reason = match head.name_reason {
            Some(text) if !text.is_empty() => copy_vec(text.as_bytes())?,
            _ => Vec::new(),
        };
        recipients.push(FuelAwardDayRecipient {
            kind: head.kind,
            reference: head.reference,
            owner: head.owner,
            host: head.host,
            name,
            name_reason,
            first_hour,
            last_hour: last_hour_seen,
            amount_raw,
        });
        at = end;
    }
    Ok(Some(FuelAwardDay {
        last_hour,
        gains_raw,
        own_gain_raw,
        own_gain_quantity_raw,
        transfers_raw,
        consumed_raw,
        received_raw,
        recipients,
        ..Default::default()
    }))
}

fn reserve_history(history: &mut VecDeque<HourRecord>) -> io::Result<()> {
    if history.len() == history.capacity() {
        engine_allocation::allocation_attempt()?;
        history
            .try_reserve(1)
            .map_err(|_| engine_allocation::oom())?;
    }
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
pub fn allocation_failure_history_exercise() -> io::Result<()> {
    reserve_history(&mut VecDeque::new())
}
#[cfg(test)]
#[path = "tables/tests.rs"]
mod tests;
