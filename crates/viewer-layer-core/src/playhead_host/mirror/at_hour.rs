use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;
use std::io;
use std::sync::{Arc, OnceLock};

use playhead::changes::{Changes, Written};
use recording::{AliveAt, Born, Cell as Read, ColumnAt, Key, LogAt, RawPlane, STATE_ABSENT, STATE_MISSING, STATE_VALUE, Sampled, Scalar, Standing};
use replay_columnar::{manifest::Status, state::Kind, store::Value};
use replay_data::{Hour, rows::TableId, scope::CaptureMode};

use super::{ABSENT, Bits, Cells, Column, Keys, Mirror, mark};

#[derive(Debug, Default)]
pub struct Marks {
    words: Bits,
    rows: Vec<(u32, Key)>,
}

impl Marks {
    fn marked(&self, ordinal: u32) -> bool {
        self.words.get(ordinal as usize)
    }

    fn mark(&mut self, ordinal: u32, key: Key) {
        if !self.words.get(ordinal as usize) {
            self.words.set(ordinal as usize, true);
            self.rows.push((ordinal, key));
        }
    }

    fn clear(&mut self) {
        for &(ordinal, _) in &self.rows {
            self.words.set(ordinal as usize, false);
        }
        self.rows.clear();
    }

    pub fn bytes(&self) -> usize {
        self.words.bytes() + self.rows.capacity() * 20
    }
}

pub struct Touched<'t> {
    pub alive: Option<&'t [u32]>,
    pub columns: Vec<Option<&'t [u32]>>,
}

impl<'t> Touched<'t> {
    pub fn of(alive: &'t AliveAt<'_>, columns: &'t [ColumnAt<'_>], since: Hour) -> Self {
        Self { alive: alive.keys.touched_since(since), columns: columns.iter().map(|column| column.values.touched_since(since)).collect() }
    }

    pub fn all(columns: usize) -> Self {
        Self { alive: None, columns: vec![None; columns] }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visited {
    pub rows: u64,
    pub cells: u64,
    pub held: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Number,
    Text,
    List,
}

fn shape(kind: Option<Kind>) -> Shape {
    match kind {
        Some(Kind::Bytes) => Shape::Text,
        Some(Kind::U32List | Kind::U64List | Kind::Opaque) => Shape::List,
        _ => Shape::Number,
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TextPage {
    base: u32,
    bytes: Box<[u8]>,
    ends: Box<[u32]>,
}

impl TextPage {
    fn get(&self, id: u32) -> Option<&[u8]> {
        let local = id.checked_sub(self.base)? as usize;
        let end = *self.ends.get(local)? as usize;
        let start = local.checked_sub(1).map_or(0, |prev| self.ends[prev] as usize);
        Some(&self.bytes[start..end])
    }

    fn end_id(&self) -> u32 {
        self.base + self.ends.len() as u32
    }

    fn bytes(&self) -> usize {
        self.bytes.len() + self.ends.len() * 4
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MirrorTexts {
    pages: Vec<Arc<TextPage>>,
    extra: HashMap<u32, Box<[u8]>, Keys>,
    extra_bytes: usize,
}

impl MirrorTexts {
    fn page_get(&self, id: u32) -> Option<&[u8]> {
        if let Some(first) = self.pages.first()
            && id < first.end_id()
        {
            return first.get(id);
        }
        let idx = self.pages.partition_point(|page| page.end_id() <= id);
        self.pages.get(idx).and_then(|page| page.get(id))
    }

    pub(crate) fn get(&self, id: u32) -> Option<&[u8]> {
        if !self.extra.is_empty()
            && let Some(text) = self.extra.get(&id)
        {
            return Some(&text[..]);
        }
        self.page_get(id)
    }

    pub(crate) fn contains_key(&self, id: &u32) -> bool {
        (!self.extra.is_empty() && self.extra.contains_key(id)) || self.page_get(*id).is_some()
    }

    pub(crate) fn insert(&mut self, id: u32, text: &[u8]) {
        if self.extra.get(&id).is_some_and(|held| &held[..] == text) {
            return;
        }
        if !self.extra.contains_key(&id) && self.page_get(id) == Some(text) {
            return;
        }
        self.extra_bytes += text.len() + 40;
        if let Some(held) = self.extra.insert(id, text.into()) {
            self.extra_bytes -= held.len() + 40;
        }
    }

    pub(crate) fn sync_from(&mut self, pages: &[Arc<TextPage>]) {
        if self.pages.len() == pages.len()
            && self.pages.iter().zip(pages).all(|(a, b)| Arc::ptr_eq(a, b))
            && self.extra.is_empty()
        {
            return;
        }
        self.pages.clear();
        self.pages.extend(pages.iter().cloned());
        self.extra.clear();
        self.extra_bytes = 0;
    }

    pub(crate) fn first_page_id(&self) -> usize {
        self.pages.first().map_or(0, |page| Arc::as_ptr(page) as usize)
    }

    pub(crate) fn clear(&mut self) {
        self.pages.clear();
        self.extra.clear();
        self.extra_bytes = 0;
    }

    pub(crate) fn bytes(&self) -> usize {
        self.extra_bytes + self.pages.capacity() * std::mem::size_of::<Arc<TextPage>>()
    }

}

const EMPTY_SLOT: u32 = u32::MAX;

#[derive(Debug, Default)]
pub struct Names {
    pages: Vec<Arc<TextPage>>,
    pending_base: u32,
    pending_bytes: Vec<u8>,
    pending_ends: Vec<u32>,
    hasher: Keys,
    slots: Vec<u32>,
}

impl Names {
    fn len(&self) -> usize {
        self.pending_base as usize + self.pending_ends.len()
    }

    fn get(&self, id: u32) -> Option<&[u8]> {
        if id >= self.pending_base {
            let local = (id - self.pending_base) as usize;
            let end = *self.pending_ends.get(local)? as usize;
            let start = local.checked_sub(1).map_or(0, |prev| self.pending_ends[prev] as usize);
            return Some(&self.pending_bytes[start..end]);
        }
        if let Some(first) = self.pages.first()
            && id < first.end_id()
        {
            return first.get(id);
        }
        let idx = self.pages.partition_point(|page| page.end_id() <= id);
        self.pages.get(idx).and_then(|page| page.get(id))
    }

    fn grow(&mut self) {
        let new_cap = (self.slots.len() * 2).max(64);
        let mask = new_cap - 1;
        let mut next = vec![EMPTY_SLOT; new_cap];
        for &id in &self.slots {
            if id == EMPTY_SLOT {
                continue;
            }
            let bytes = self.get(id).expect("interned id");
            let mut at = (self.hasher.hash_one(bytes) as usize) & mask;
            while next[at] != EMPTY_SLOT {
                at = (at + 1) & mask;
            }
            next[at] = id;
        }
        self.slots = next;
    }

    pub fn id(&mut self, text: &[u8]) -> u32 {
        let len = self.len();
        if (len + 1) * 10 >= self.slots.len() * 7 {
            self.grow();
        }
        let mask = self.slots.len() - 1;
        let mut at = (self.hasher.hash_one(text) as usize) & mask;
        loop {
            let slot = self.slots[at];
            if slot == EMPTY_SLOT {
                break;
            }
            if self.get(slot) == Some(text) {
                return slot;
            }
            at = (at + 1) & mask;
        }
        let id = u32::try_from(len).expect("interned text count fits in u32");
        self.pending_bytes.extend_from_slice(text);
        self.pending_ends.push(u32::try_from(self.pending_bytes.len()).expect("pending text bytes fit in u32"));
        self.slots[at] = id;
        id
    }

    pub fn find(&self, text: &[u8]) -> Option<u32> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut at = (self.hasher.hash_one(text) as usize) & mask;
        loop {
            let slot = self.slots[at];
            if slot == EMPTY_SLOT {
                return None;
            }
            if self.get(slot) == Some(text) {
                return Some(slot);
            }
            at = (at + 1) & mask;
        }
    }

    pub(crate) fn pages(&self) -> &[Arc<TextPage>] {
        &self.pages
    }

    pub(crate) fn seal(&mut self) -> &[Arc<TextPage>] {
        if !self.pending_ends.is_empty() {
            let bytes = std::mem::take(&mut self.pending_bytes).into_boxed_slice();
            let ends = std::mem::take(&mut self.pending_ends).into_boxed_slice();
            let base = self.pending_base;
            self.pending_base = base + ends.len() as u32;
            self.pages.push(Arc::new(TextPage { base, bytes, ends }));
        }
        &self.pages
    }

    pub fn bytes(&self) -> usize {
        self.pages.iter().map(|page| page.bytes()).sum::<usize>()
            + self.pending_bytes.capacity()
            + self.pending_ends.capacity() * 4
            + self.slots.capacity() * 4
    }
}

fn bits(scalar: &Scalar<'_>) -> u64 {
    match *scalar {
        Scalar::Int(value) => value as u64,
        Scalar::Uint(value) => value,
        Scalar::Bool(value) => u64::from(value),
        Scalar::Bytes(_) => 0,
    }
}

pub(crate) fn sampled_hour(sampled: Option<Sampled>) -> Option<Hour> {
    sampled.and_then(|sampled| match sampled {
        Sampled::Hour(hour) => Some(hour),
        Sampled::Unread => None,
        Sampled::PerOwner { at, .. } => Some(at),
    })
}

impl Mirror {
    pub(crate) fn at_hour(table: TableId, kinds: &[Kind], columns: &[usize], watched: &[usize], keyed: bool, capture: Option<CaptureMode>) -> Self {
        let mut position = vec![ABSENT; kinds.len()];
        let mut held = Vec::with_capacity(columns.len());
        for &index in columns.iter().filter(|&&index| index < kinds.len()) {
            if position[index] != ABSENT {
                continue;
            }
            position[index] = held.len() as u16;
            held.push(Column::new(index, kinds[index]));
        }
        let text = held.iter().any(|column| column.named);
        let watched = watched.iter().copied().filter(|&column| position.get(column) == Some(&ABSENT)).collect();
        Self {
            table: table.index(),
            columns: held,
            position,
            watched,
            live: Bits::default(),
            keys: keyed.then(Vec::new),
            keymap: None,
            index: OnceLock::new(),
            text,
            texts: MirrorTexts::default(),
            status: (Status::NotRecorded, None),
            reason: None,
            capture,
            format: replay_data::FORMAT_VERSION,
            head: None,
            gap: false,
            refused: 0,
            rows_from: None,
        }
    }

    pub(crate) fn held_columns(&self) -> impl Iterator<Item = usize> + '_ {
        self.columns.iter().map(|column| column.index)
    }

    pub(crate) fn covers_columns(&self, kinds: &[Kind], columns: &[usize], keyed: bool) -> bool {
        (!keyed || self.keys.is_some())
            && columns
                .iter()
                .copied()
                .filter(|&col| col < kinds.len())
                .all(|col| self.position.get(col).is_some_and(|&pos| pos != ABSENT))
    }

    pub(crate) fn shrink_to(&mut self, kinds: &[Kind], columns: &[usize], watched: &[usize], keyed: bool) {
        let mut keep = vec![false; self.position.len()];
        for &col in columns.iter().filter(|&&col| col < kinds.len()) {
            keep[col] = true;
        }
        self.columns.retain(|col| keep.get(col.index).copied().unwrap_or(false));
        if self.columns.is_empty() {
            self.status.1 = None;
        }
        self.position.fill(ABSENT);
        for (pos, col) in self.columns.iter().enumerate() {
            self.position[col.index] = pos as u16;
        }
        self.text = self.columns.iter().any(|col| kinds[col.index] == Kind::Bytes);
        if !self.text {
            self.texts.clear();
        }
        self.watched = watched.iter().copied().filter(|&col| self.position.get(col) == Some(&ABSENT)).collect();
        if !keyed {
            self.keys = None;
            self.index.take();
        }
    }

    fn empty_rows(&mut self) {
        self.rows_from = None;
        self.live.0.iter_mut().for_each(|word| *word = 0);
        self.keymap = None;
        self.index.take();
    }

    pub(crate) fn set_keymap(&mut self, keymap: recording::KeyMapRef) {
        self.keymap = Some(keymap);
    }

    pub(crate) fn fill_gap(&mut self, hour: Hour) {
        self.empty_rows();
        (self.gap, self.head, self.reason) = (true, Some(hour), None);
    }

    pub(crate) fn fill_refused(&mut self, why: &str, hour: Hour, names: &mut Names) {
        self.empty_rows();
        let reason = names.id(why.as_bytes());
        (self.gap, self.head) = (false, Some(hour));
        self.status = (Status::Unavailable { reason }, None);
        self.reason = Some((reason, why.into()));
    }

    fn fill_standing(&mut self, standing: &Standing, sampled: Option<Hour>, names: &mut Names) {
        let status = match standing {
            Standing::Complete => Status::Complete,
            Standing::Truncated { missing } => Status::Truncated { missing: *missing },
            Standing::NotRecorded(_) => Status::NotRecorded,
            Standing::Unavailable(why) | Standing::Withheld(why) => {
                let reason = names.id(why.as_bytes());
                if self.reason.as_ref().is_none_or(|(held, _)| *held != reason) {
                    self.reason = Some((reason, Box::from(&**why)));
                }
                Status::Unavailable { reason }
            }
        };
        if !matches!(status, Status::Unavailable { .. }) {
            self.reason = None;
        }
        self.status = (status, sampled);
    }

    pub(crate) fn fill_standing_in(&mut self, standing: &Standing, hour: Hour, names: &mut Names) -> Option<Hour> {
        let from = self.rows_from.filter(|_| !self.gap);
        if from.is_none() {
            self.empty_rows();
        }
        self.fill_standing(standing, None, names);
        (self.gap, self.head) = (false, Some(hour));
        from
    }

    pub(crate) fn steps_from(&self) -> bool {
        !self.gap && self.head.is_some() && matches!(self.status.0, Status::Complete | Status::NotRecorded | Status::Unavailable { .. })
    }

    pub(crate) fn set_head(&mut self, hour: Hour) {
        self.head = Some(hour);
    }

    pub(crate) fn reached(&mut self, hour: Hour) {
        if !self.gap && self.status.0 == Status::Complete {
            self.rows_from = Some(hour);
        }
    }

    pub(crate) fn stands_as(&self, standing: &Standing, names: &mut Names) -> bool {
        match (standing, self.status.0) {
            (Standing::Complete, Status::Complete) | (Standing::NotRecorded(_), Status::NotRecorded) => true,
            (Standing::Unavailable(why) | Standing::Withheld(why), Status::Unavailable { reason }) => names.id(why.as_bytes()) == reason,
            _ => false,
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the table's kinds, its answers at the hour, what each lane move touched, the span and the shared text and mark tables are one step")]
    pub(crate) fn step_shared(
        &self,
        kinds: &[Kind],
        alive: &AliveAt<'_>,
        columns: &[ColumnAt<'_>],
        touched: &Touched<'_>,
        from: Hour,
        hour: Hour,
        same_stretch: bool,
        names: &std::sync::RwLock<Names>,
        marks: &mut Marks,
    ) -> io::Result<(Changes, Visited)> {
        self.step_with(kinds, alive, columns, touched, from, hour, same_stretch, marks, StepNames::Shared(names))
    }

    #[expect(clippy::too_many_arguments, reason = "the table's kinds, its answers at the hour, what each lane move touched, the span and the text and mark tables are one step")]
    pub(crate) fn step(&self, kinds: &[Kind], alive: &AliveAt<'_>, columns: &[ColumnAt<'_>], touched: &Touched<'_>, from: Hour, hour: Hour, same_stretch: bool, names: &mut Names, marks: &mut Marks) -> io::Result<(Changes, Visited)> {
        self.step_with(kinds, alive, columns, touched, from, hour, same_stretch, marks, StepNames::Exclusive(names))
    }

    #[expect(clippy::too_many_arguments, reason = "the table's kinds, its answers at the hour, what each lane move touched, the span and the text and mark tables are one step")]
    fn step_with(
        &self,
        kinds: &[Kind],
        alive: &AliveAt<'_>,
        columns: &[ColumnAt<'_>],
        touched: &Touched<'_>,
        from: Hour,
        hour: Hour,
        same_stretch: bool,
        marks: &mut Marks,
        mut step_names: StepNames<'_>,
    ) -> io::Result<(Changes, Visited)> {
        let mut made = Changes::made(self.table, hour);
        let mut visited = Visited { held: self.live.count() as u64, ..Visited::default() };
        if !matches!(alive.standing, Standing::Complete) {
            return Ok((made, visited));
        }
        if columns.len() != self.columns.len() || touched.columns.len() != columns.len() {
            return Err(io::Error::other(format!("{:?} was answered {} columns for the {} it holds", self.table(), columns.len(), self.columns.len())));
        }
        if !same_stretch && self.keymap.is_none() && self.keys.is_none() {
            return Err(io::Error::other("cross-stretch step requires a prior keymap"));
        }
        let sampled = sampled_hour(columns.first().and_then(|column| column.sampled));
        if sampled != self.status.1 {
            made.restate(self.status.0, sampled);
        }
        marks.clear();
        let slots = alive.keys.ordinals().max(self.live.0.len() * 64) as u32;
        let backward = hour < from;
        let old_key_of = |ordinal: u32| -> Option<Key> {
            self.keys
                .as_ref()
                .and_then(|k| k.get(ordinal as usize).copied())
                .or_else(|| self.keymap.as_ref().and_then(|km| km.key(ordinal)))
        };
        let liveness = |ordinal: u32, made: &mut Changes, marks: &mut Marks| {
            let now = alive.keys.born(ordinal);
            let was = self.live.get(ordinal as usize);
            let key = alive.keys.key(ordinal);
            match (was, now, key) {
                (false, Some(_), Some(key)) => {
                    made.born(hour, ordinal, key);
                    marks.mark(ordinal, key);
                }
                (true, None, _) => {
                    if let Some(old_k) = old_key_of(ordinal).or(key) {
                        made.died(hour, ordinal, old_k);
                    }
                }
                (true, Some(Born::At(at)), Some(key)) if same_stretch && !backward && at > from => {
                    made.died(hour, ordinal, old_key_of(ordinal).unwrap_or(key));
                    made.born(hour, ordinal, key);
                    marks.mark(ordinal, key);
                }
                (true, Some(_), Some(key)) if (!same_stretch || backward) && old_key_of(ordinal).is_some_and(|old_k| old_k != key) => {
                    made.died(hour, ordinal, old_key_of(ordinal).unwrap_or(key));
                    made.born(hour, ordinal, key);
                    marks.mark(ordinal, key);
                }
                _ => {}
            }
        };
        match touched.alive {
            Some(ordinals) => {
                let mut seen: Vec<u32> = ordinals.to_vec();
                seen.sort_unstable();
                seen.dedup();
                visited.rows += seen.len() as u64;
                for ordinal in seen {
                    liveness(ordinal, &mut made, marks);
                }
            }
            None => {
                visited.rows += u64::from(slots);
                let total_u32 = slots as usize;
                let new_km = alive.keys.key_map();
                let same_key_prefix = if self.keys.is_none() {
                    self.keymap.as_ref().map_or(0, |km| km.same_keys_prefix(&new_km))
                } else {
                    0
                };
                if let Some(st) = alive.keys.raw_states()
                    && (!same_stretch || backward || alive.keys.raw_born_u32().is_some() || alive.keys.raw_born_u64().is_some())
                {
                    let fast_n = total_u32.min(st.len());
                    let live_words = &self.live.0;
                    let born32 = alive.keys.raw_born_u32();
                    let born64 = alive.keys.raw_born_u64();
                    let opened = alive.keys.opened();
                    let old_keys = self.keys.as_deref();
                    let mut at = 0usize;
                    while at + 8 <= fast_n {
                        let word = live_words.get(at >> 6).copied().unwrap_or(0);
                        let byte = ((word >> (at & 63)) & 0xFF) as u8;
                        let s8 = &st[at..at + 8];
                        if byte == 0 {
                            if s8[0] != STATE_VALUE
                                && s8[1] != STATE_VALUE
                                && s8[2] != STATE_VALUE
                                && s8[3] != STATE_VALUE
                                && s8[4] != STATE_VALUE
                                && s8[5] != STATE_VALUE
                                && s8[6] != STATE_VALUE
                                && s8[7] != STATE_VALUE
                            {
                                at += 8;
                                continue;
                            }
                        } else if byte == 0xFF && s8 == [STATE_VALUE; 8] {
                            if same_stretch && !backward {
                                let no_reborn = if let Some(b32) = born32
                                    && b32.len() >= at + 8
                                {
                                    b32[at..at + 8].iter().all(|&w| {
                                        let h = w as i32;
                                        h <= opened || h <= from
                                    })
                                } else if let Some(b64) = born64
                                    && b64.len() >= at + 8
                                {
                                    b64[at..at + 8].iter().all(|&w| {
                                        let h = w as u32 as i32;
                                        h <= opened || h <= from
                                    })
                                } else {
                                    false
                                };
                                if no_reborn {
                                    at += 8;
                                    continue;
                                }
                            } else if at + 8 <= same_key_prefix {
                                at += 8;
                                continue;
                            } else if let Some(ok) = old_keys
                                && ok.len() >= at + 8
                                && new_km.matches_keys_8(at, &ok[at..at + 8])
                            {
                                at += 8;
                                continue;
                            }
                        }
                        for ord in at..at + 8 {
                            liveness(ord as u32, &mut made, marks);
                        }
                        at += 8;
                    }
                    for ord in at..total_u32 {
                        liveness(ord as u32, &mut made, marks);
                    }
                } else {
                    for ordinal in 0..slots {
                        liveness(ordinal, &mut made, marks);
                    }
                }
            }
        }
        let total_ord = alive.keys.ordinals();
        for ((column, answer), touched) in self.columns.iter().zip(columns).zip(&touched.columns) {
            let shape = shape(kinds.get(column.index).copied());
            let mut written = Written::made(column.index, kinds.get(column.index).copied().unwrap_or(Kind::U64));
            if shape == Shape::Text {
                let mut needs_write: Vec<u32> = Vec::new();
                let mut wrote_any_ro = false;
                let mut check_ro = |names: &Names| -> io::Result<()> {
                    let check_one = |visited: &mut Visited, written: &mut Written, wrote_any_ro: &mut bool, needs_write: &mut Vec<u32>, ordinal: u32, compare: bool| -> io::Result<()> {
                        visited.cells += 1;
                        let cell = answer.values.at(ordinal);
                        match &cell {
                            Read::Value(Scalar::Bytes(bytes)) => {
                                let at = ordinal as usize;
                                if compare
                                    && at < column.cells.len()
                                    && column.standing(at).is_none()
                                    && names.get(column.cells.raw(at) as u32) == Some(bytes.as_ref())
                                {
                                    return Ok(());
                                }
                                if let Some(id) = names.find(bytes.as_ref()) {
                                    written.put(ordinal, Value::Text(id))?;
                                    *wrote_any_ro = true;
                                } else {
                                    needs_write.push(ordinal);
                                }
                            }
                            Read::Value(scalar) => {
                                let value = Value::Number(bits(scalar));
                                if !(compare && column.holds(ordinal as usize, &value)) {
                                    written.put(ordinal, value)?;
                                }
                            }
                            Read::Missing(_) => {
                                if !(compare && column.holds(ordinal as usize, &Value::Missing)) {
                                    written.put(ordinal, Value::Missing)?;
                                }
                            }
                            Read::Unrecorded | Read::Absent => {
                                if !(compare && column.holds(ordinal as usize, &Value::Unrecorded)) {
                                    written.put(ordinal, Value::Unrecorded)?;
                                }
                            }
                        }
                        Ok(())
                    };
                    for &(ordinal, _) in &marks.rows {
                        check_one(&mut visited, &mut written, &mut wrote_any_ro, &mut needs_write, ordinal, false)?;
                    }
                    let live = |ordinal: u32| alive.keys.born(ordinal).is_some() && !marks.marked(ordinal);
                    match touched {
                        Some(ordinals) => {
                            let mut seen: Vec<u32> = ordinals.iter().copied().filter(|&ordinal| live(ordinal)).collect();
                            seen.sort_unstable();
                            seen.dedup();
                            for ordinal in seen {
                                check_one(&mut visited, &mut written, &mut wrote_any_ro, &mut needs_write, ordinal, true)?;
                            }
                        }
                        None => {
                            if column.missing.is_none()
                                && column.unrecorded.is_none()
                                && !answer.values.has_read_mask()
                                && let Some(RawPlane::Bytes(raw)) = answer.values.raw_plane()
                            {
                                let n = total_ord.min(column.cells.len());
                                let alive_states = alive.keys.raw_states();
                                let no_marks = marks.rows.is_empty();
                                visited.cells += n as u64;
                                if let (Cells::W4(held_ids), Some(alive_st)) = (&column.cells, alive_states)
                                    && alive_st.len() >= n
                                {
                                    for at in 0..n {
                                        if alive_st[at] != STATE_VALUE || (!no_marks && marks.marked(at as u32)) {
                                            continue;
                                        }
                                        let ordinal = at as u32;
                                        match raw.state(at) {
                                            STATE_VALUE => {
                                                let bytes = raw.bytes(at);
                                                if names.get(held_ids[at]) == Some(bytes) {
                                                    continue;
                                                }
                                                if let Some(id) = names.find(bytes) {
                                                    written.put(ordinal, Value::Text(id))?;
                                                    wrote_any_ro = true;
                                                } else {
                                                    needs_write.push(ordinal);
                                                }
                                            }
                                            STATE_MISSING => written.put(ordinal, Value::Missing)?,
                                            _ => written.put(ordinal, Value::Unrecorded)?,
                                        }
                                    }
                                } else {
                                    for at in 0..n {
                                        let ordinal = at as u32;
                                        if !live(ordinal) {
                                            continue;
                                        }
                                        match raw.state(at) {
                                            STATE_VALUE => {
                                                let bytes = raw.bytes(at);
                                                if names.get(column.cells.raw(at) as u32) == Some(bytes) {
                                                    continue;
                                                }
                                                if let Some(id) = names.find(bytes) {
                                                    written.put(ordinal, Value::Text(id))?;
                                                    wrote_any_ro = true;
                                                } else {
                                                    needs_write.push(ordinal);
                                                }
                                            }
                                            STATE_MISSING => written.put(ordinal, Value::Missing)?,
                                            _ => written.put(ordinal, Value::Unrecorded)?,
                                        }
                                    }
                                }
                                for at in n..total_ord {
                                    let ordinal = at as u32;
                                    if live(ordinal) {
                                        check_one(&mut visited, &mut written, &mut wrote_any_ro, &mut needs_write, ordinal, true)?;
                                    }
                                }
                            } else {
                                for ordinal in (0..total_ord as u32).filter(|&ordinal| live(ordinal)) {
                                    check_one(&mut visited, &mut written, &mut wrote_any_ro, &mut needs_write, ordinal, true)?;
                                }
                            }
                        }
                    }
                    if needs_write.is_empty() {
                        if wrote_any_ro || !written.is_empty() {
                            write_column(&mut made, written.clone(), shape, names);
                        } else {
                            made.written(written.clone());
                        }
                    }
                    Ok(())
                };
                match &mut step_names {
                    StepNames::Shared(lock) => {
                        {
                            let guard = lock.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                            check_ro(&guard)?;
                        }
                        if !needs_write.is_empty() {
                            let mut guard = lock.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                            for ordinal in needs_write {
                                if let Read::Value(Scalar::Bytes(bytes)) = answer.values.at(ordinal) {
                                    let id = guard.id(bytes.as_ref());
                                    written.put(ordinal, Value::Text(id))?;
                                }
                            }
                            let _ = guard.seal();
                            write_column(&mut made, written, shape, &guard);
                        }
                    }
                    StepNames::Exclusive(names) => {
                        check_ro(names)?;
                        if !needs_write.is_empty() {
                            for ordinal in needs_write {
                                if let Read::Value(Scalar::Bytes(bytes)) = answer.values.at(ordinal) {
                                    let id = names.id(bytes.as_ref());
                                    written.put(ordinal, Value::Text(id))?;
                                }
                            }
                            write_column(&mut made, written, shape, names);
                        }
                    }
                }
                continue;
            }
            let put_one = |visited: &mut Visited, written: &mut Written, ordinal: u32, compare: bool| -> io::Result<()> {
                visited.cells += 1;
                let cell = answer.values.at(ordinal);
                let value = match (&cell, shape) {
                    (Read::Value(Scalar::Bytes(bytes)), Shape::List) => Value::List(&bytes[..]),
                    (Read::Value(Scalar::Bytes(_)), Shape::Number) => Value::Unrecorded,
                    (Read::Value(_), Shape::List) => Value::List(&[]),
                    (Read::Value(scalar), _) => Value::Number(bits(scalar)),
                    (Read::Missing(_), _) => Value::Missing,
                    (Read::Unrecorded | Read::Absent, _) => Value::Unrecorded,
                };
                if !(compare && column.holds(ordinal as usize, &value)) {
                    written.put(ordinal, value)?;
                }
                Ok(())
            };
            for &(ordinal, _) in &marks.rows {
                put_one(&mut visited, &mut written, ordinal, false)?;
            }
            let live = |ordinal: u32| alive.keys.born(ordinal).is_some() && !marks.marked(ordinal);
            match touched {
                Some(ordinals) => {
                    let mut seen: Vec<u32> = ordinals.iter().copied().filter(|&ordinal| live(ordinal)).collect();
                    seen.sort_unstable();
                    seen.dedup();
                    for ordinal in seen {
                        put_one(&mut visited, &mut written, ordinal, true)?;
                    }
                }
                None => {
                    let mut fast_done = false;
                    if shape == Shape::List
                        && !answer.values.has_read_mask()
                        && let (Cells::Lists(held_lists), Some(RawPlane::Bytes(raw))) = (&column.cells, answer.values.raw_plane())
                    {
                        let n = total_ord.min(held_lists.len());
                        let has_standing = column.missing.is_some() || column.unrecorded.is_some();
                        let alive_states = alive.keys.raw_states();
                        let no_marks = marks.rows.is_empty();
                        visited.cells += n as u64;
                        for at in 0..n {
                            let s = raw.state(at);
                            if s == STATE_VALUE
                                && (!has_standing || column.standing(at).is_none())
                                && held_lists[at].as_slice() == raw.bytes(at)
                            {
                                continue;
                            }
                            let is_live = if let Some(st) = alive_states
                                && at < st.len()
                            {
                                st[at] == STATE_VALUE && (no_marks || !marks.marked(at as u32))
                            } else {
                                live(at as u32)
                            };
                            if !is_live {
                                continue;
                            }
                            let ordinal = at as u32;
                            match s {
                                STATE_VALUE => written.put(ordinal, Value::List(raw.bytes(at)))?,
                                STATE_MISSING => {
                                    if !has_standing || column.standing(at) != Some(super::Cell::Missing) {
                                        written.put(ordinal, Value::Missing)?;
                                    }
                                }
                                _ => {
                                    if !has_standing || column.standing(at) != Some(super::Cell::Unrecorded) {
                                        written.put(ordinal, Value::Unrecorded)?;
                                    }
                                }
                            }
                        }
                        for at in n..total_ord {
                            let ordinal = at as u32;
                            if live(ordinal) {
                                put_one(&mut visited, &mut written, ordinal, true)?;
                            }
                        }
                        fast_done = true;
                    }
                    if !fast_done
                        && shape == Shape::Number
                        && !answer.values.has_read_mask()
                        && let Some(raw) = answer.values.raw_plane()
                    {
                        let n = total_ord.min(column.cells.len());
                        let has_standing = column.missing.is_some() || column.unrecorded.is_some();
                        let alive_states = alive.keys.raw_states();
                        let no_marks = marks.rows.is_empty();
                        let fast_live = |at: usize| -> bool {
                            if let Some(st) = alive_states
                                && at < st.len()
                            {
                                st[at] == STATE_VALUE && (no_marks || !marks.marked(at as u32))
                            } else {
                                live(at as u32)
                            }
                        };
                        match (&column.cells, raw) {
                            (Cells::W1(held), RawPlane::U8 { states, values, is_bool }) if states.len() >= n && values.len() >= n => {
                                visited.cells += n as u64;
                                let mut at = 0usize;
                                if !has_standing && !is_bool {
                                    while at + 8 <= n {
                                        if states[at..at + 8] == [STATE_VALUE; 8] && held[at..at + 8] == values[at..at + 8] {
                                            at += 8;
                                            continue;
                                        }
                                        let end = at + 8;
                                        while at < end {
                                            let s = states[at];
                                            let v = values[at];
                                            if !(s == STATE_VALUE && held[at] == v) && fast_live(at) {
                                                let ordinal = at as u32;
                                                match s {
                                                    STATE_VALUE => written.put(ordinal, Value::Number(u64::from(v)))?,
                                                    STATE_MISSING => written.put(ordinal, Value::Missing)?,
                                                    _ => written.put(ordinal, Value::Unrecorded)?,
                                                }
                                            }
                                            at += 1;
                                        }
                                    }
                                }
                                while at < n {
                                    let s = states[at];
                                    let v = if is_bool { u8::from(values[at] != 0) } else { values[at] };
                                    if !(s == STATE_VALUE && held[at] == v && (!has_standing || column.standing(at).is_none())) && fast_live(at) {
                                        let ordinal = at as u32;
                                        match s {
                                            STATE_VALUE => written.put(ordinal, Value::Number(u64::from(v)))?,
                                            STATE_MISSING => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Missing) {
                                                    written.put(ordinal, Value::Missing)?;
                                                }
                                            }
                                            _ => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Unrecorded) {
                                                    written.put(ordinal, Value::Unrecorded)?;
                                                }
                                            }
                                        }
                                    }
                                    at += 1;
                                }
                                for at in n..total_ord {
                                    let ordinal = at as u32;
                                    if live(ordinal) {
                                        put_one(&mut visited, &mut written, ordinal, true)?;
                                    }
                                }
                                fast_done = true;
                            }
                            (Cells::W2(held), RawPlane::U16 { states, values }) if states.len() >= n && values.len() >= n => {
                                visited.cells += n as u64;
                                let mut at = 0usize;
                                if !has_standing {
                                    while at + 8 <= n {
                                        if states[at..at + 8] == [STATE_VALUE; 8] && held[at..at + 8] == values[at..at + 8] {
                                            at += 8;
                                            continue;
                                        }
                                        let end = at + 8;
                                        while at < end {
                                            let s = states[at];
                                            let v = values[at];
                                            if !(s == STATE_VALUE && held[at] == v) && fast_live(at) {
                                                let ordinal = at as u32;
                                                match s {
                                                    STATE_VALUE => written.put(ordinal, Value::Number(u64::from(v)))?,
                                                    STATE_MISSING => written.put(ordinal, Value::Missing)?,
                                                    _ => written.put(ordinal, Value::Unrecorded)?,
                                                }
                                            }
                                            at += 1;
                                        }
                                    }
                                }
                                while at < n {
                                    let s = states[at];
                                    let v = values[at];
                                    if !(s == STATE_VALUE && held[at] == v && (!has_standing || column.standing(at).is_none())) && fast_live(at) {
                                        let ordinal = at as u32;
                                        match s {
                                            STATE_VALUE => written.put(ordinal, Value::Number(u64::from(v)))?,
                                            STATE_MISSING => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Missing) {
                                                    written.put(ordinal, Value::Missing)?;
                                                }
                                            }
                                            _ => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Unrecorded) {
                                                    written.put(ordinal, Value::Unrecorded)?;
                                                }
                                            }
                                        }
                                    }
                                    at += 1;
                                }
                                for at in n..total_ord {
                                    let ordinal = at as u32;
                                    if live(ordinal) {
                                        put_one(&mut visited, &mut written, ordinal, true)?;
                                    }
                                }
                                fast_done = true;
                            }
                            (Cells::W4(held), RawPlane::U32 { states, values }) if states.len() >= n && values.len() >= n => {
                                visited.cells += n as u64;
                                let mut at = 0usize;
                                if !has_standing {
                                    while at + 8 <= n {
                                        if states[at..at + 8] == [STATE_VALUE; 8] && held[at..at + 8] == values[at..at + 8] {
                                            at += 8;
                                            continue;
                                        }
                                        let end = at + 8;
                                        while at < end {
                                            let s = states[at];
                                            let v = values[at];
                                            if !(s == STATE_VALUE && held[at] == v) && fast_live(at) {
                                                let ordinal = at as u32;
                                                match s {
                                                    STATE_VALUE => written.put(ordinal, Value::Number(u64::from(v)))?,
                                                    STATE_MISSING => written.put(ordinal, Value::Missing)?,
                                                    _ => written.put(ordinal, Value::Unrecorded)?,
                                                }
                                            }
                                            at += 1;
                                        }
                                    }
                                }
                                while at < n {
                                    let s = states[at];
                                    let v = values[at];
                                    if !(s == STATE_VALUE && held[at] == v && (!has_standing || column.standing(at).is_none())) && fast_live(at) {
                                        let ordinal = at as u32;
                                        match s {
                                            STATE_VALUE => written.put(ordinal, Value::Number(u64::from(v)))?,
                                            STATE_MISSING => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Missing) {
                                                    written.put(ordinal, Value::Missing)?;
                                                }
                                            }
                                            _ => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Unrecorded) {
                                                    written.put(ordinal, Value::Unrecorded)?;
                                                }
                                            }
                                        }
                                    }
                                    at += 1;
                                }
                                for at in n..total_ord {
                                    let ordinal = at as u32;
                                    if live(ordinal) {
                                        put_one(&mut visited, &mut written, ordinal, true)?;
                                    }
                                }
                                fast_done = true;
                            }
                            (Cells::W8(held), RawPlane::U64 { states, values }) if states.len() >= n && values.len() >= n => {
                                visited.cells += n as u64;
                                let mut at = 0usize;
                                if !has_standing {
                                    while at + 8 <= n {
                                        if states[at..at + 8] == [STATE_VALUE; 8] && held[at..at + 8] == values[at..at + 8] {
                                            at += 8;
                                            continue;
                                        }
                                        let end = at + 8;
                                        while at < end {
                                            let s = states[at];
                                            let v = values[at];
                                            if !(s == STATE_VALUE && held[at] == v) && fast_live(at) {
                                                let ordinal = at as u32;
                                                match s {
                                                    STATE_VALUE => written.put(ordinal, Value::Number(v))?,
                                                    STATE_MISSING => written.put(ordinal, Value::Missing)?,
                                                    _ => written.put(ordinal, Value::Unrecorded)?,
                                                }
                                            }
                                            at += 1;
                                        }
                                    }
                                }
                                while at < n {
                                    let s = states[at];
                                    let v = values[at];
                                    if !(s == STATE_VALUE && held[at] == v && (!has_standing || column.standing(at).is_none())) && fast_live(at) {
                                        let ordinal = at as u32;
                                        match s {
                                            STATE_VALUE => written.put(ordinal, Value::Number(v))?,
                                            STATE_MISSING => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Missing) {
                                                    written.put(ordinal, Value::Missing)?;
                                                }
                                            }
                                            _ => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Unrecorded) {
                                                    written.put(ordinal, Value::Unrecorded)?;
                                                }
                                            }
                                        }
                                    }
                                    at += 1;
                                }
                                for at in n..total_ord {
                                    let ordinal = at as u32;
                                    if live(ordinal) {
                                        put_one(&mut visited, &mut written, ordinal, true)?;
                                    }
                                }
                                fast_done = true;
                            }
                            (Cells::W4(held), RawPlane::Opt32 { states, values }) if states.len() >= n && values.len() >= n => {
                                visited.cells += n as u64;
                                let mut at = 0usize;
                                if !has_standing {
                                    while at + 8 <= n {
                                        if states[at..at + 8] == [STATE_VALUE; 8]
                                            && held[at] == values[at] as u32
                                            && held[at + 1] == values[at + 1] as u32
                                            && held[at + 2] == values[at + 2] as u32
                                            && held[at + 3] == values[at + 3] as u32
                                            && held[at + 4] == values[at + 4] as u32
                                            && held[at + 5] == values[at + 5] as u32
                                            && held[at + 6] == values[at + 6] as u32
                                            && held[at + 7] == values[at + 7] as u32
                                        {
                                            at += 8;
                                            continue;
                                        }
                                        let end = at + 8;
                                        while at < end {
                                            let s = states[at];
                                            let v = values[at] as u32;
                                            if !(s == STATE_VALUE && held[at] == v) && fast_live(at) {
                                                let ordinal = at as u32;
                                                match s {
                                                    STATE_VALUE => written.put(ordinal, Value::Number(u64::from(v)))?,
                                                    STATE_MISSING => written.put(ordinal, Value::Missing)?,
                                                    _ => written.put(ordinal, Value::Unrecorded)?,
                                                }
                                            }
                                            at += 1;
                                        }
                                    }
                                }
                                while at < n {
                                    let s = states[at];
                                    let v = values[at] as u32;
                                    if !(s == STATE_VALUE && held[at] == v && (!has_standing || column.standing(at).is_none())) && fast_live(at) {
                                        let ordinal = at as u32;
                                        match s {
                                            STATE_VALUE => written.put(ordinal, Value::Number(u64::from(v)))?,
                                            STATE_MISSING => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Missing) {
                                                    written.put(ordinal, Value::Missing)?;
                                                }
                                            }
                                            _ => {
                                                if !has_standing || column.standing(at) != Some(super::Cell::Unrecorded) {
                                                    written.put(ordinal, Value::Unrecorded)?;
                                                }
                                            }
                                        }
                                    }
                                    at += 1;
                                }
                                for at in n..total_ord {
                                    let ordinal = at as u32;
                                    if live(ordinal) {
                                        put_one(&mut visited, &mut written, ordinal, true)?;
                                    }
                                }
                                fast_done = true;
                            }
                            _ => {}
                        }
                    }
                    if !fast_done {
                        for ordinal in (0..total_ord as u32).filter(|&ordinal| live(ordinal)) {
                            put_one(&mut visited, &mut written, ordinal, true)?;
                        }
                    }
                }
            }
            made.written(written);
        }
        Ok((made, visited))
    }

    pub(crate) fn unchanged_since(&self, alive: &AliveAt<'_>, columns: &[ColumnAt<'_>], since: Hour, names: &mut Names) -> bool {
        if !self.steps_from() || !self.stands_as(&alive.standing, names) {
            return false;
        }
        if !matches!(alive.standing, Standing::Complete) {
            return true;
        }
        if columns.len() != self.columns.len() {
            return false;
        }
        if sampled_hour(columns.first().and_then(|column| column.sampled)) != self.status.1 {
            return false;
        }
        alive.keys.touched_since(since) == Some(&[][..]) && columns.iter().all(|column| column.values.touched_since(since) == Some(&[][..]))
    }

    pub(crate) fn step_from_events(&self, kinds: &[Kind], alive: &AliveAt<'_>, columns: &[ColumnAt<'_>], from: Hour, names: &mut Names) -> io::Result<Option<Vec<Changes>>> {
        if !matches!(alive.standing, Standing::Complete) {
            return Ok(Some(Vec::new()));
        }
        if columns.len() != self.columns.len() {
            return Err(io::Error::other(format!("{:?} was answered {} columns for the {} it holds", self.table(), columns.len(), self.columns.len())));
        }
        let Some(alive_ev) = alive.keys.events_since(from) else { return Ok(None) };
        let mut col_evs = Vec::with_capacity(columns.len());
        for column in columns {
            let Some(ev) = column.values.events_since(from) else { return Ok(None) };
            col_evs.push(ev);
        }
        if alive_ev.is_empty() && col_evs.iter().all(recording::ColumnEvents::is_empty) {
            return Ok(Some(Vec::new()));
        }
        let shapes: Vec<Shape> = self.columns.iter().map(|column| shape(kinds.get(column.index).copied())).collect();
        let mut alive_ev = alive_ev.peekable();
        let mut col_evs: Vec<_> = col_evs.into_iter().map(Iterator::peekable).collect();
        let mut live_state: HashMap<u32, bool, Keys> = HashMap::default();
        let mut col_state: Vec<HashMap<u32, HeldVal, Keys>> = (0..self.columns.len()).map(|_| HashMap::default()).collect();
        let mut hours = Vec::new();
        let mut alive_at: Vec<(u32, Option<Born>)> = Vec::new();
        let mut born_now: Vec<u32> = Vec::new();
        let mut cols_at: Vec<Vec<(u32, HeldVal)>> = (0..self.columns.len()).map(|_| Vec::new()).collect();
        loop {
            let mut next_hour = alive_ev.peek().map(|&(hour, ..)| hour);
            for ev in &mut col_evs {
                if let Some(&(hour, ..)) = ev.peek() {
                    next_hour = Some(next_hour.map_or(hour, |held| held.min(hour)));
                }
            }
            let Some(hour) = next_hour else { break };
            let mut made = Changes::made(self.table, hour);
            alive_at.clear();
            while let Some(&(ev_hour, ord, born)) = alive_ev.peek() {
                if ev_hour != hour {
                    break;
                }
                alive_ev.next();
                alive_at.push((ord, born));
            }
            dedup_last(&mut alive_at);
            born_now.clear();
            let mut changed = false;
            for &(ord, born) in &alive_at {
                let was = *live_state.entry(ord).or_insert_with(|| self.live.get(ord as usize));
                let key = alive.keys.key(ord);
                match (was, born, key) {
                    (false, Some(_), Some(key)) => {
                        made.born(hour, ord, key);
                        born_now.push(ord);
                        live_state.insert(ord, true);
                        changed = true;
                    }
                    (true, None, Some(key)) => {
                        made.died(hour, ord, key);
                        live_state.insert(ord, false);
                        changed = true;
                    }
                    (true, Some(Born::At(at)), Some(key)) if at == hour => {
                        made.died(hour, ord, key);
                        made.born(hour, ord, key);
                        born_now.push(ord);
                        live_state.insert(ord, true);
                        changed = true;
                    }
                    _ => {}
                }
            }
            for (ci, ((column, answer), ev)) in self.columns.iter().zip(columns).zip(&mut col_evs).enumerate() {
                let shape = shapes[ci];
                let mask = column.cells.mask();
                let batch = &mut cols_at[ci];
                batch.clear();
                while let Some(&(ev_hour, ..)) = ev.peek() {
                    if ev_hour != hour {
                        break;
                    }
                    let (_, ord, cell) = ev.next().expect("peeked");
                    let held = cell_to_held(&cell, shape, mask, names);
                    batch.push((ord, held));
                }
                dedup_last(batch);
                let mut written = Written::made(column.index, kinds.get(column.index).copied().unwrap_or(Kind::U64));
                let mut prevs: Vec<(u32, Option<HeldVal>, HeldVal)> = Vec::with_capacity(batch.len());
                for (ord, val) in batch.drain(..) {
                    let prev = col_state[ci].insert(ord, val.clone());
                    prevs.push((ord, prev, val));
                }
                for &ord in &born_now {
                    let val = if let Some(held) = col_state[ci].get(&ord) {
                        held.clone()
                    } else {
                        if ev.clone().any(|(_, future_ord, _)| future_ord == ord) {
                            return Ok(None);
                        }
                        let held = cell_to_held(&answer.values.at(ord), shape, mask, names);
                        col_state[ci].insert(ord, held.clone());
                        held
                    };
                    write_held(&mut written, ord, &val)?;
                }
                for (ord, prev, val) in prevs {
                    if born_now.binary_search(&ord).is_ok() {
                        continue;
                    }
                    let is_live = live_state.get(&ord).copied().unwrap_or_else(|| self.live.get(ord as usize));
                    if !is_live {
                        continue;
                    }
                    let before = prev.unwrap_or_else(|| column_held(column, shape, ord as usize));
                    if before != val {
                        write_held(&mut written, ord, &val)?;
                    }
                }
                if !written.is_empty() {
                    changed = true;
                }
                write_column(&mut made, written, shape, names);
            }
            if changed {
                hours.push(made);
            }
        }
        Ok(Some(hours))
    }

    pub(crate) fn moved_from_events(
        &self,
        alive: &AliveAt<'_>,
        province_col: usize,
        province: &ColumnAt<'_>,
        from: Hour,
        unit: impl Fn(u64) -> viewer_runtime::unit_handle::Unit,
        into: &mut viewer_unit_reads::counter_move::MovedHours,
    ) -> bool {
        if !matches!(alive.standing, Standing::Complete) {
            return false;
        }
        let Some(alive_ev) = alive.keys.events_since(from) else { return false };
        let Some(prov_ev) = province.values.events_since(from) else { return false };
        if prov_ev.is_empty() {
            return true;
        }
        let Some(column) = self.columns.iter().find(|column| column.index == province_col) else { return false };
        let mask = column.cells.mask();
        let mut prior_alive: HashMap<u32, Option<Born>, Keys> = HashMap::default();
        let mut lived: HashMap<u32, Vec<(Hour, bool)>, Keys> = HashMap::default();
        for (hour, ord, born) in alive_ev {
            let changed = match prior_alive.get(&ord) {
                Some(prev) => *prev != born,
                None => {
                    let was = self.live.get(ord as usize);
                    match (was, born) {
                        (false, None) => false,
                        (false, Some(_)) | (true, None) => true,
                        (true, Some(Born::BeforeStretch)) => false,
                        (true, Some(Born::At(at))) => at > from,
                    }
                }
            };
            prior_alive.insert(ord, born);
            if changed {
                lived.entry(ord).or_default().push((hour, born.is_some()));
            }
        }
        let mut prior_prov: HashMap<u32, HeldVal, Keys> = HashMap::default();
        for (hour, ord, cell) in prov_ev {
            let val = match &cell {
                Read::Value(Scalar::Bytes(_)) => HeldVal::Unrecorded,
                Read::Value(scalar) => HeldVal::Number(bits(scalar) & mask),
                Read::Missing(_) => HeldVal::Missing,
                Read::Unrecorded | Read::Absent => HeldVal::Unrecorded,
            };
            if lived.get(&ord).is_some_and(|changes| !super::super::at_hour::lived_through(changes, hour)) {
                prior_prov.insert(ord, val);
                continue;
            }
            if !self.live.get(ord as usize) && !prior_prov.contains_key(&ord) && matches!(cell, Read::Value(_)) {
                return false;
            }
            let prev = prior_prov.entry(ord).or_insert_with(|| column_held(column, Shape::Number, ord as usize));
            if *prev == val {
                continue;
            }
            *prev = val;
            if let Read::Value(scalar) = cell
                && let Some(number) = scalar.number()
                && let Some(key) = province.values.key(ord)
            {
                into.note(unit(key as u64), hour, number as u32);
            }
        }
        true
    }

    pub(crate) fn fill(&mut self, kinds: &[Kind], alive: &AliveAt<'_>, columns: &[ColumnAt<'_>], hour: Hour, names: &mut Names) {
        let sampled = sampled_hour(columns.first().and_then(|column| column.sampled));
        self.fill_standing(&alive.standing, sampled, names);
        let _ = self.fill_cells(kinds, alive, columns, hour, NamesAccess::Mut(names), None);
    }

    pub(crate) fn can_patch_readonly(&self, alive: &AliveAt<'_>, columns: &[ColumnAt<'_>], prev_hour: Hour) -> bool {
        if self.gap
            || self.head != Some(prev_hour)
            || !self.steps_from()
            || !matches!(alive.standing, Standing::Complete)
            || self.status.0 != Status::Complete
            || self.reason.is_some()
            || columns.len() != self.columns.len()
            || columns.first().is_some_and(|c| c.values.has_read_mask())
        {
            return false;
        }
        let Some(alive_touched) = alive.keys.touched_since(prev_hour) else { return false };
        let mut total_touched = alive_touched.len();
        for column in columns {
            let Some(touched) = column.values.touched_since(prev_hour) else { return false };
            total_touched += touched.len();
        }
        let slots = alive.keys.ordinals();
        slots > 0
            && total_touched <= 4096
            && total_touched * 4 < slots
            && self.keys.as_ref().is_none_or(|keys| keys.len() <= slots)
            && self.columns.iter().all(|c| c.cells.len() <= slots)
    }

    pub(crate) fn try_patch_readonly(
        &mut self,
        kinds: &[Kind],
        alive: &AliveAt<'_>,
        columns: &[ColumnAt<'_>],
        prev_hour: Hour,
        hour: Hour,
        names: &Names,
    ) -> Option<PendingFill> {
        if self.gap
            || self.head != Some(prev_hour)
            || !self.steps_from()
            || !matches!(alive.standing, Standing::Complete)
            || self.status.0 != Status::Complete
            || self.reason.is_some()
            || columns.len() != self.columns.len()
            || columns.first().is_some_and(|c| c.values.has_read_mask())
        {
            return None;
        }
        let alive_touched = alive.keys.touched_since(prev_hour)?;
        let mut col_touched: Vec<&[u32]> = Vec::with_capacity(columns.len());
        let mut total_touched = alive_touched.len();
        for column in columns {
            let touched = column.values.touched_since(prev_hour)?;
            total_touched += touched.len();
            col_touched.push(touched);
        }
        let slots = alive.keys.ordinals();
        if slots == 0
            || total_touched > 4096
            || total_touched * 4 >= slots
            || self.keys.as_ref().is_some_and(|keys| keys.len() > slots)
            || self.columns.iter().any(|c| c.cells.len() > slots)
        {
            return None;
        }
        let sampled = sampled_hour(columns.first().and_then(|column| column.sampled));
        self.status = (Status::Complete, sampled);
        (self.gap, self.head, self.rows_from) = (false, Some(hour), Some(hour));
        self.keymap = Some(alive.keys.key_map());
        let words = slots.div_ceil(64);
        if self.live.0.len() < words {
            self.live.0.resize(words, 0);
        }
        if let Some(keys) = &mut self.keys
            && keys.len() < slots
        {
            keys.resize(slots, 0);
        }
        let mut born_live: Vec<u32> = Vec::with_capacity(alive_touched.len());
        if !alive_touched.is_empty() {
            for &ordinal in alive_touched {
                let at = ordinal as usize;
                if at < slots && alive.keys.born(ordinal).is_some() {
                    self.live.set(at, true);
                    if let Some(keys) = &mut self.keys {
                        keys[at] = alive.keys.key(ordinal).unwrap_or(0);
                    }
                    born_live.push(ordinal);
                } else {
                    if at < self.live.0.len() * 64 {
                        self.live.set(at, false);
                    }
                    if let Some(keys) = &mut self.keys
                        && at < keys.len()
                    {
                        keys[at] = 0;
                    }
                }
            }
            self.index.take();
        }
        let Mirror { columns: held, live, texts, .. } = self;
        let mut pending_texts: Vec<(usize, Vec<u32>)> = Vec::new();
        for (col_pos, ((column, answer), touched)) in held.iter_mut().zip(columns).zip(col_touched).enumerate() {
            column.cells.grow(slots);
            if touched.is_empty() && born_live.is_empty() {
                continue;
            }
            let text = kinds.get(column.index) == Some(&Kind::Bytes);
            let Column { cells, missing, unrecorded, lists, .. } = column;
            let clear_flags = |missing: &mut Option<Bits>, unrecorded: &mut Option<Bits>, at: usize| {
                if let Some(bits) = missing
                    && at < bits.0.len() * 64
                {
                    bits.set(at, false);
                }
                if let Some(bits) = unrecorded
                    && at < bits.0.len() * 64
                {
                    bits.set(at, false);
                }
            };
            if text {
                let mut needs_intern: Vec<u32> = Vec::new();
                let mut any_text = false;
                let empty_id = names.find(&[]);
                if let Some(RawPlane::Bytes(raw)) = answer.values.raw_plane() {
                    for &ordinal in touched.iter().chain(&born_live) {
                        let at = ordinal as usize;
                        if !live.get(at) {
                            continue;
                        }
                        clear_flags(missing, unrecorded, at);
                        match raw.state(at) {
                            STATE_VALUE => {
                                any_text = true;
                                let bytes = raw.bytes(at);
                                if bytes.is_empty()
                                    && let Some(id) = empty_id
                                {
                                    cells.put(at, u64::from(id));
                                } else if let Some(id) = names.find(bytes) {
                                    cells.put(at, u64::from(id));
                                } else {
                                    needs_intern.push(ordinal);
                                }
                            }
                            STATE_MISSING => mark(missing, at, true),
                            _ => mark(unrecorded, at, true),
                        }
                    }
                } else {
                    for &ordinal in touched.iter().chain(&born_live) {
                        let at = ordinal as usize;
                        if !live.get(at) {
                            continue;
                        }
                        clear_flags(missing, unrecorded, at);
                        match &answer.values.at(ordinal) {
                            Read::Value(Scalar::Bytes(bytes)) => {
                                any_text = true;
                                if let Some(id) = names.find(bytes.as_ref()) {
                                    cells.put(at, u64::from(id));
                                } else {
                                    needs_intern.push(ordinal);
                                }
                            }
                            Read::Value(scalar) => cells.put(at, bits(scalar)),
                            Read::Missing(_) => mark(missing, at, true),
                            Read::Unrecorded | Read::Absent => mark(unrecorded, at, true),
                        }
                    }
                }
                if any_text && needs_intern.is_empty() {
                    texts.sync_from(names.pages());
                }
                if !needs_intern.is_empty() {
                    needs_intern.sort_unstable();
                    needs_intern.dedup();
                    pending_texts.push((col_pos, needs_intern));
                }
            } else {
                for &ordinal in touched.iter().chain(&born_live) {
                    let at = ordinal as usize;
                    if !live.get(at) {
                        continue;
                    }
                    clear_flags(missing, unrecorded, at);
                    match &answer.values.at(ordinal) {
                        Read::Value(Scalar::Bytes(bytes)) => {
                            if let Cells::Lists(held_lists) = cells {
                                let cell = &mut held_lists[at];
                                *lists -= cell.capacity();
                                cell.clear();
                                cell.extend_from_slice(bytes.as_ref());
                                *lists += cell.capacity();
                            }
                        }
                        Read::Value(scalar) => cells.put(at, bits(scalar)),
                        Read::Missing(_) => mark(missing, at, true),
                        Read::Unrecorded | Read::Absent => mark(unrecorded, at, true),
                    }
                }
            }
        }
        Some(PendingFill {
            standing: None,
            text_slots: pending_texts,
        })
    }

    pub(crate) fn fill_readonly_with_prev(
        &mut self,
        kinds: &[Kind],
        alive: &AliveAt<'_>,
        columns: &[ColumnAt<'_>],
        hour: Hour,
        names: &Names,
        prev: Option<&Mirror>,
    ) -> PendingFill {
        let sampled = sampled_hour(columns.first().and_then(|column| column.sampled));
        let pending_standing = match &alive.standing {
            Standing::Complete => {
                self.status = (Status::Complete, sampled);
                self.reason = None;
                None
            }
            Standing::Truncated { missing } => {
                self.status = (Status::Truncated { missing: *missing }, sampled);
                self.reason = None;
                None
            }
            Standing::NotRecorded(_) => {
                self.status = (Status::NotRecorded, sampled);
                self.reason = None;
                None
            }
            Standing::Unavailable(why) | Standing::Withheld(why) => {
                if let Some(reason) = names.find(why.as_bytes()) {
                    if self.reason.as_ref().is_none_or(|(held, _)| *held != reason) {
                        self.reason = Some((reason, Box::from(&**why)));
                    }
                    self.status = (Status::Unavailable { reason }, sampled);
                    None
                } else {
                    Some((alive.standing.clone(), sampled))
                }
            }
        };
        let text_slots = self.fill_cells(kinds, alive, columns, hour, NamesAccess::ReadOnly(names), prev);
        PendingFill {
            standing: pending_standing,
            text_slots,
        }
    }

    pub(crate) fn finish_fill(&mut self, pending: PendingFill, columns: &[ColumnAt<'_>], names: &mut Names) -> bool {
        if let Some((standing, sampled)) = pending.standing {
            self.fill_standing(&standing, sampled, names);
        }
        let had_texts = !pending.text_slots.is_empty();
        for (col_pos, slots) in pending.text_slots {
            let column = &mut self.columns[col_pos];
            let answer = &columns[col_pos];
            if let Some(RawPlane::Bytes(raw)) = answer.values.raw_plane() {
                for slot in slots {
                    let at = slot as usize;
                    let id = names.id(raw.bytes(at));
                    column.cells.put(at, u64::from(id));
                }
            } else {
                let mut put = Put { column, text: true, names };
                for slot in slots {
                    put.cell(slot as usize, &answer.values.at(slot));
                }
            }
        }
        had_texts
    }

    pub(crate) fn sync_texts(&mut self, pages: &[Arc<TextPage>]) {
        self.texts.sync_from(pages);
    }

    fn fill_cells(
        &mut self,
        kinds: &[Kind],
        alive: &AliveAt<'_>,
        columns: &[ColumnAt<'_>],
        hour: Hour,
        mut names_access: NamesAccess<'_>,
        prev: Option<&Mirror>,
    ) -> Vec<(usize, Vec<u32>)> {
        (self.gap, self.head, self.rows_from) = (false, Some(hour), Some(hour));
        self.keymap = Some(alive.keys.key_map());
        let slots = alive.keys.ordinals();
        let words = slots.div_ceil(64);
        self.live.0.clear();
        self.live.0.resize(words, 0);
        let no_read_mask = columns.first().is_none_or(|column| !column.values.has_read_mask());
        if no_read_mask
            && let Some(states) = alive.keys.raw_states()
        {
            let full = slots / 64;
            for wi in 0..full {
                let chunk = &states[wi * 64..(wi + 1) * 64];
                let mut w = 0u64;
                for (b, &st) in chunk.iter().enumerate() {
                    w |= u64::from(st == STATE_VALUE) << b;
                }
                self.live.0[wi] = w;
            }
            if slots > full * 64 {
                let mut w = 0u64;
                for (b, &st) in states[full * 64..slots].iter().enumerate() {
                    w |= u64::from(st == STATE_VALUE) << b;
                }
                self.live.0[full] = w;
            }
        } else {
            let unread = |ordinal: u32| columns.first().is_some_and(|column| !column.values.read(ordinal));
            for ordinal in 0..slots {
                if alive.keys.born(ordinal as u32).is_some() && !unread(ordinal as u32) {
                    self.live.set(ordinal, true);
                }
            }
        }
        if let Some(keys) = &mut self.keys {
            keys.clear();
            keys.resize(slots, 0);
            alive.keys.fill_live_keys(&self.live.0, keys);
            self.index.take();
        }
        let Mirror { columns: held, live, texts, .. } = self;
        let mut pending_texts: Vec<(usize, Vec<u32>)> = Vec::new();
        for (col_pos, (column, answer)) in held.iter_mut().zip(columns).enumerate() {
            let text = kinds.get(column.index) == Some(&Kind::Bytes);
            let prev_len = column.cells.len();
            column.cells.grow(slots);
            for bits in [&mut column.missing, &mut column.unrecorded].into_iter().flatten() {
                bits.0.iter_mut().for_each(|word| *word = 0);
            }
            if text {
                let mut needs_intern: Vec<u32> = Vec::new();
                if let Some(RawPlane::Bytes(raw)) = answer.values.raw_plane() {
                    let Column { index: col_index, cells, missing, unrecorded, .. } = &mut *column;
                    let col_index = *col_index;
                    match &mut names_access {
                        NamesAccess::ReadOnly(guard) => {
                            let empty_id = guard.find(&[]);
                            let mut any_text = false;
                            if let Cells::W4(dst) = &mut *cells {
                                let prev_w4: Option<&[u32]> = prev
                                    .and_then(|p| p.columns.get(col_pos))
                                    .filter(|pc| pc.index == col_index)
                                    .and_then(|pc| match &pc.cells {
                                        Cells::W4(v) => Some(v.as_slice()),
                                        _ => None,
                                    });
                                if slots >= 16_384 {
                                    let live_words = live.0.as_slice();
                                    let chunk_len = ((slots / 8).div_ceil(64) * 64).max(2048);
                                    let parts = viewer_runtime::parallel::map_slice_mut(
                                        &mut dst[..slots],
                                        chunk_len,
                                        |start, sub| {
                                            let mut local_any = false;
                                            let mut local_intern: Vec<u32> = Vec::new();
                                            let mut local_missing: Vec<usize> = Vec::new();
                                            let mut local_unrecorded: Vec<usize> = Vec::new();
                                            let end = start + sub.len();
                                            let first_word = start >> 6;
                                            let last_word = end.div_ceil(64).min(live_words.len());
                                            for wi in first_word..last_word {
                                                let mut w = live_words[wi];
                                                while w != 0 {
                                                    let bit = w.trailing_zeros() as usize;
                                                    w &= w - 1;
                                                    let at = (wi << 6) + bit;
                                                    if at < start || at >= end {
                                                        continue;
                                                    }
                                                    let local = at - start;
                                                    match raw.state(at) {
                                                        STATE_VALUE => {
                                                            local_any = true;
                                                            let bytes = raw.bytes(at);
                                                            if bytes.is_empty()
                                                                && let Some(id) = empty_id
                                                            {
                                                                sub[local] = id;
                                                            } else if at < prev_len && guard.get(sub[local]) == Some(bytes) {
                                                            } else if let Some(&prev_id) = prev_w4.and_then(|p| p.get(at))
                                                                && guard.get(prev_id) == Some(bytes)
                                                            {
                                                                sub[local] = prev_id;
                                                            } else if let Some(id) = guard.find(bytes) {
                                                                sub[local] = id;
                                                            } else {
                                                                local_intern.push(at as u32);
                                                            }
                                                        }
                                                        STATE_MISSING => local_missing.push(at),
                                                        _ => local_unrecorded.push(at),
                                                    }
                                                }
                                            }
                                            (local_any, local_intern, local_missing, local_unrecorded)
                                        },
                                    );
                                    for (local_any, local_intern, local_missing, local_unrecorded) in parts {
                                        any_text |= local_any;
                                        needs_intern.extend(local_intern);
                                        for at in local_missing {
                                            mark(missing, at, true);
                                        }
                                        for at in local_unrecorded {
                                            mark(unrecorded, at, true);
                                        }
                                    }
                                } else {
                                    for slot in live.ones() {
                                        let at = slot as usize;
                                        match raw.state(at) {
                                            STATE_VALUE => {
                                                any_text = true;
                                                let bytes = raw.bytes(at);
                                                if bytes.is_empty()
                                                    && let Some(id) = empty_id
                                                {
                                                    dst[at] = id;
                                                } else if at < prev_len && guard.get(dst[at]) == Some(bytes) {
                                                } else if let Some(&prev_id) = prev_w4.and_then(|p| p.get(at))
                                                    && guard.get(prev_id) == Some(bytes)
                                                {
                                                    dst[at] = prev_id;
                                                } else if let Some(id) = guard.find(bytes) {
                                                    dst[at] = id;
                                                } else {
                                                    needs_intern.push(slot);
                                                }
                                            }
                                            STATE_MISSING => mark(missing, at, true),
                                            _ => mark(unrecorded, at, true),
                                        }
                                    }
                                }
                            } else {
                                for slot in live.ones() {
                                    let at = slot as usize;
                                    match raw.state(at) {
                                        STATE_VALUE => {
                                            any_text = true;
                                            let bytes = raw.bytes(at);
                                            if let Some(id) = guard.find(bytes) {
                                                cells.put(at, u64::from(id));
                                            } else {
                                                needs_intern.push(slot);
                                            }
                                        }
                                        STATE_MISSING => mark(missing, at, true),
                                        _ => mark(unrecorded, at, true),
                                    }
                                }
                            }
                            if any_text && needs_intern.is_empty() {
                                texts.sync_from(guard.pages());
                            }
                        }
                        NamesAccess::Mut(names) => {
                            let empty_id = names.find(&[]);
                            if let Cells::W4(dst) = &mut *cells {
                                for slot in live.ones() {
                                    let at = slot as usize;
                                    match raw.state(at) {
                                        STATE_VALUE => {
                                            let bytes = raw.bytes(at);
                                            if bytes.is_empty()
                                                && let Some(id) = empty_id
                                            {
                                                dst[at] = id;
                                            } else if at < prev_len && names.get(dst[at]) == Some(bytes) {
                                            } else {
                                                dst[at] = names.id(bytes);
                                            }
                                        }
                                        STATE_MISSING => mark(missing, at, true),
                                        _ => mark(unrecorded, at, true),
                                    }
                                }
                            } else {
                                for slot in live.ones() {
                                    let at = slot as usize;
                                    match raw.state(at) {
                                        STATE_VALUE => {
                                            let id = names.id(raw.bytes(at));
                                            cells.put(at, u64::from(id));
                                        }
                                        STATE_MISSING => mark(missing, at, true),
                                        _ => mark(unrecorded, at, true),
                                    }
                                }
                            }
                            texts.sync_from(names.seal());
                        }
                    }
                    if !needs_intern.is_empty() {
                        pending_texts.push((col_pos, needs_intern));
                    }
                } else {
                    {
                        let Column { cells, missing, unrecorded, .. } = &mut *column;
                        match &mut names_access {
                            NamesAccess::ReadOnly(guard) => {
                                let mut any_text = false;
                                for slot in live.ones() {
                                    let at = slot as usize;
                                    match &answer.values.at(slot) {
                                        Read::Value(Scalar::Bytes(bytes)) => {
                                            any_text = true;
                                            if let Some(id) = guard.find(bytes.as_ref()) {
                                                cells.put(at, u64::from(id));
                                            } else {
                                                needs_intern.push(slot);
                                            }
                                        }
                                        Read::Value(scalar) => cells.put(at, bits(scalar)),
                                        Read::Missing(_) => mark(missing, at, true),
                                        Read::Unrecorded | Read::Absent => mark(unrecorded, at, true),
                                    }
                                }
                                if any_text && needs_intern.is_empty() {
                                    texts.sync_from(guard.pages());
                                }
                            }
                            NamesAccess::Mut(names) => {
                                let mut put = Put { column, text: true, names };
                                for slot in live.ones() {
                                    put.cell(slot as usize, &answer.values.at(slot));
                                }
                                texts.sync_from(names.seal());
                            }
                        }
                    }
                    if !needs_intern.is_empty() {
                        pending_texts.push((col_pos, needs_intern));
                    }
                }
            } else {
                let Column { cells, missing, unrecorded, lists, .. } = column;
                let mut fast_done = false;
                if let Some(raw) = answer.values.raw_plane() {
                    match (&mut *cells, raw) {
                        (Cells::W1(dst), RawPlane::U8 { states, values, is_bool }) => {
                            let n = slots.min(values.len());
                            if is_bool {
                                for (d, &s) in dst[..n].iter_mut().zip(&values[..n]) {
                                    *d = u8::from(s != 0);
                                }
                            } else {
                                dst[..n].copy_from_slice(&values[..n]);
                            }
                            mark_non_value_states(live, states, missing, unrecorded);
                            fast_done = true;
                        }
                        (Cells::W2(dst), RawPlane::U16 { states, values }) => {
                            let n = slots.min(values.len());
                            dst[..n].copy_from_slice(&values[..n]);
                            mark_non_value_states(live, states, missing, unrecorded);
                            fast_done = true;
                        }
                        (Cells::W4(dst), RawPlane::U32 { states, values }) => {
                            let n = slots.min(values.len());
                            dst[..n].copy_from_slice(&values[..n]);
                            mark_non_value_states(live, states, missing, unrecorded);
                            fast_done = true;
                        }
                        (Cells::W8(dst), RawPlane::U64 { states, values }) => {
                            let n = slots.min(values.len());
                            dst[..n].copy_from_slice(&values[..n]);
                            mark_non_value_states(live, states, missing, unrecorded);
                            fast_done = true;
                        }
                        (Cells::W4(dst), RawPlane::Opt32 { states, values }) => {
                            let n = slots.min(values.len());
                            for (d, &s) in dst[..n].iter_mut().zip(&values[..n]) {
                                *d = s as u32;
                            }
                            mark_non_value_states(live, states, missing, unrecorded);
                            fast_done = true;
                        }
                        (Cells::Lists(held), RawPlane::Bytes(raw)) => {
                            for slot in live.ones() {
                                let at = slot as usize;
                                match raw.state(at) {
                                    STATE_VALUE => {
                                        let bytes = raw.bytes(at);
                                        let cell = &mut held[at];
                                        *lists -= cell.capacity();
                                        cell.clear();
                                        cell.extend_from_slice(bytes);
                                        *lists += cell.capacity();
                                    }
                                    STATE_MISSING => mark(missing, at, true),
                                    _ => mark(unrecorded, at, true),
                                }
                            }
                            fast_done = true;
                        }
                        _ => {}
                    }
                }
                if !fast_done {
                    for slot in live.ones() {
                        let at = slot as usize;
                        match &answer.values.at(slot) {
                            Read::Value(scalar) => match (&mut *cells, scalar) {
                                (Cells::Lists(held), Scalar::Bytes(bytes)) => {
                                    let cell = &mut held[at];
                                    *lists -= cell.capacity();
                                    cell.clear();
                                    cell.extend_from_slice(bytes);
                                    *lists += cell.capacity();
                                }
                                (Cells::Lists(held), _) => held[at].clear(),
                                (_, Scalar::Bytes(_)) => mark(unrecorded, at, true),
                                (cells, scalar) => cells.put(at, bits(scalar)),
                            },
                            Read::Missing(_) => mark(missing, at, true),
                            Read::Unrecorded | Read::Absent => mark(unrecorded, at, true),
                        }
                    }
                }
            }
        }
        pending_texts
    }

    pub(crate) fn fill_log(&mut self, kinds: &[Kind], log: &LogAt, hour: Hour, names: &mut Names) {
        self.fill_standing(&log.standing, None, names);
        (self.gap, self.head, self.rows_from) = (false, Some(hour), Some(hour));
        let slots = log.rows.len();
        self.live.0.clear();
        self.live.0.resize(slots.div_ceil(64), 0);
        for slot in 0..slots {
            self.live.set(slot, true);
        }
        if let Some(keys) = &mut self.keys {
            keys.clear();
            keys.extend(log.rows.iter().map(|row| row.key));
            self.index.take();
        }
        let Mirror { columns: held, texts, text: has_text, .. } = self;
        for column in held.iter_mut() {
            let text = kinds.get(column.index) == Some(&Kind::Bytes);
            let at = column.index;
            column.cells.grow(slots);
            for bits in [&mut column.missing, &mut column.unrecorded].into_iter().flatten() {
                bits.0.iter_mut().for_each(|word| *word = 0);
            }
            let mut put = Put { column, text, names: &mut *names };
            for slot in 0..slots {
                put.cell(slot, log.cells.get(slot * log.columns + at).unwrap_or(&Read::Unrecorded));
            }
        }
        if *has_text {
            texts.sync_from(names.seal());
        }
    }
}

#[derive(Default)]
pub(crate) struct PendingFill {
    standing: Option<(Standing, Option<Hour>)>,
    text_slots: Vec<(usize, Vec<u32>)>,
}

impl PendingFill {
    pub(crate) fn is_empty(&self) -> bool {
        self.standing.is_none() && self.text_slots.is_empty()
    }
}

enum NamesAccess<'a> {
    Mut(&'a mut Names),
    ReadOnly(&'a Names),
}

enum StepNames<'a> {
    Shared(&'a std::sync::RwLock<Names>),
    Exclusive(&'a mut Names),
}

#[inline]
fn mark_non_value_states(live: &Bits, states: &[u8], missing: &mut Option<Bits>, unrecorded: &mut Option<Bits>) {
    for (wi, &word) in live.0.iter().enumerate() {
        if word == 0 {
            continue;
        }
        let base = wi * 64;
        if base + 64 <= states.len() {
            let chunk = &states[base..base + 64];
            let mut any_non_zero = 0u64;
            for i in 0..8 {
                let off = i * 8;
                any_non_zero |= u64::from_ne_bytes([
                    chunk[off],
                    chunk[off + 1],
                    chunk[off + 2],
                    chunk[off + 3],
                    chunk[off + 4],
                    chunk[off + 5],
                    chunk[off + 6],
                    chunk[off + 7],
                ]);
            }
            if any_non_zero == 0 {
                continue;
            }
        }
        let mut left = word;
        while left != 0 {
            let bit = left.trailing_zeros() as usize;
            left &= left - 1;
            let at = base + bit;
            match states.get(at).copied().unwrap_or(STATE_ABSENT) {
                STATE_VALUE => {}
                STATE_MISSING => mark(missing, at, true),
                _ => mark(unrecorded, at, true),
            }
        }
    }
}

struct Put<'a> {
    column: &'a mut Column,
    text: bool,
    names: &'a mut Names,
}

impl Put<'_> {
    fn cell(&mut self, at: usize, read: &Read<'_>) {
        let Column { cells, missing, unrecorded, lists, .. } = &mut *self.column;
        match read {
            Read::Value(scalar) => match (&mut *cells, scalar) {
                (Cells::Lists(held), Scalar::Bytes(bytes)) => {
                    let cell = &mut held[at];
                    *lists -= cell.capacity();
                    cell.clear();
                    cell.extend_from_slice(bytes);
                    *lists += cell.capacity();
                }
                (Cells::Lists(held), _) => held[at].clear(),
                (cells, Scalar::Bytes(bytes)) if self.text => {
                    let id = self.names.id(bytes);
                    cells.put(at, u64::from(id));
                }
                (_, Scalar::Bytes(_)) => mark(unrecorded, at, true),
                (cells, scalar) => cells.put(at, bits(scalar)),
            },
            Read::Missing(_) => mark(missing, at, true),
            Read::Unrecorded | Read::Absent => mark(unrecorded, at, true),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum HeldVal {
    Number(u64),
    Text(u32),
    List(Vec<u8>),
    Missing,
    Unrecorded,
}

fn dedup_last<T>(items: &mut Vec<(u32, T)>) {
    if items.len() <= 1 {
        return;
    }
    let mut indexed: Vec<(u32, usize, T)> = items.drain(..).enumerate().map(|(seq, (ord, val))| (ord, seq, val)).collect();
    indexed.sort_unstable_by_key(|&(ord, seq, _)| (ord, seq));
    let mut out: Option<(u32, T)> = None;
    for (ord, _, val) in indexed {
        if let Some((held_ord, held_val)) = out.as_mut()
            && *held_ord == ord
        {
            *held_val = val;
        } else if let Some(prev) = out.replace((ord, val)) {
            items.push(prev);
        }
    }
    if let Some(last) = out {
        items.push(last);
    }
}

fn column_held(column: &Column, shape: Shape, slot: usize) -> HeldVal {
    if slot >= column.cells.len() {
        return HeldVal::Unrecorded;
    }
    match column.standing(slot) {
        Some(super::Cell::Missing) => HeldVal::Missing,
        Some(_) => HeldVal::Unrecorded,
        None => match (&column.cells, shape) {
            (Cells::Lists(cells), _) => HeldVal::List(cells[slot].clone()),
            (_, Shape::Text) => HeldVal::Text(column.cells.raw(slot) as u32),
            _ => HeldVal::Number(column.cells.raw(slot)),
        },
    }
}

fn cell_to_held(cell: &Read<'_>, shape: Shape, mask: u64, names: &mut Names) -> HeldVal {
    match (cell, shape) {
        (Read::Value(Scalar::Bytes(bytes)), Shape::Text) => HeldVal::Text(names.id(bytes)),
        (Read::Value(Scalar::Bytes(bytes)), Shape::List) => HeldVal::List(bytes.as_ref().to_vec()),
        (Read::Value(Scalar::Bytes(_)), Shape::Number) => HeldVal::Unrecorded,
        (Read::Value(_), Shape::List) => HeldVal::List(Vec::new()),
        (Read::Value(scalar), _) => HeldVal::Number(bits(scalar) & mask),
        (Read::Missing(_), _) => HeldVal::Missing,
        (Read::Unrecorded | Read::Absent, _) => HeldVal::Unrecorded,
    }
}

fn write_column(made: &mut Changes, written: Written, shape: Shape, names: &Names) {
    if shape == Shape::Text {
        let mut sent = HashSet::<_, Keys>::default();
        for (_, value) in written.values() {
            if let Value::Text(id) = value && sent.insert(id) {
                made.name(id, names.get(id).expect("interned text"));
            }
        }
    }
    made.written(written);
}

fn write_held(written: &mut Written, ordinal: u32, held: &HeldVal) -> io::Result<()> {
    match held {
        HeldVal::Number(bits) => written.put(ordinal, Value::Number(*bits)),
        HeldVal::Text(id) => written.put(ordinal, Value::Text(*id)),
        HeldVal::List(bytes) => written.put(ordinal, Value::List(bytes)),
        HeldVal::Missing => written.put(ordinal, Value::Missing),
        HeldVal::Unrecorded => written.put(ordinal, Value::Unrecorded),
    }
}
