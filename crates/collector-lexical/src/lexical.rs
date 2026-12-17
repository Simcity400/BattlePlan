
use crate::{
    clock::qpc,
    raw::RawLog,
    read_accounting,
    table_capture::{Arena, CaptureRows, grow_capacity, grow_vec},
    table_conversion::table,
};
use engine_allocation::{copy_vec, owned_vec};
use engine_native_memory::{Memory, cpdx_lexer::{self, TOKEN_NAME_STRIDE}, walk::Outcome};
use replay_data::{rows, rows::TableId, rows::TableRows, rows::tables};
use replay_frame::{frame::TableInput, frame::TableView};

use std::sync::Arc;

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::LexicalTokens];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    pub rows: usize,
    pub text: usize,
}

collector_primitives::capacity_max!(Capacities { rows, text });

impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        _state: usize,
    ) -> Result<(), &'static str> {
        let (rows, bytes) = cpdx_lexer::demand(memory, base)?;
        grow_capacity(&mut self.rows, rows);
        grow_capacity(&mut self.text, bytes);
        Ok(())
    }
}

pub struct Captured {
    rows: CaptureRows<cpdx_lexer::Row>,
    text: Arena<u8>,
    pub raw_mode: bool,
    static_released: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LexicalConversionStats {
    pub hits: u64,
    pub misses: u64,
}

pub struct LexicalConversion<'a> {
    cached: Option<&'a Arc<TableRows>>,
    slice_meta: Option<(replay_frame::frame::BaselineToken, Option<usize>)>,
    stats: &'a mut LexicalConversionStats,
}

impl<'a> LexicalConversion<'a> {
    pub fn new(cached: Option<&'a Arc<TableRows>>, stats: &'a mut LexicalConversionStats) -> Self {
        Self {
            cached,
            slice_meta: None,
            stats,
        }
    }

    pub fn with_slice_meta(
        mut self,
        slice_meta: Option<(replay_frame::frame::BaselineToken, Option<usize>)>,
    ) -> Self {
        self.slice_meta = slice_meta;
        self
    }
}

impl Captured {
    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(capacity.rows),
            text: Arena::new(capacity.text),
            raw_mode: false,
            static_released: false,
        }
    }

    pub fn reset(&mut self) {
        self.rows.reset();
        self.text.reset();
    }

    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes() + self.text.allocated_bytes()
    }

    pub fn release_static(&mut self) {
        if self.static_released {
            self.reset();
            return;
        }
        self.rows.rows = Vec::new();
        self.text.first = Vec::new();
        self.static_released = true;
        self.reset();
    }

    pub fn grow(&mut self, capacity: &mut Capacities) {
        if self.raw_mode {
            return;
        }
        grow_capacity(&mut capacity.rows, self.rows.rows.len());
        capacity.text = capacity
            .text
            .max(self.text.first.len())
            .max(self.text.required);
        if self.static_released
            && !matches!(self.rows.outcome, Outcome::Truncated { .. })
            && self.text.required <= self.text.len
        {
            return;
        }
        self.static_released = false;
        self.rows.grow(&mut capacity.rows);
        grow_vec(&mut self.text.first, capacity.text);
    }

    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
    ) -> [u64; N] {
        {
            let _ = (memory, base, game_state);
            self.reset();
            if !self.raw_mode {
                self.rows.outcome = Outcome::Unavailable {
                    reason: if replay_data::cadence::should_walk(
                        TableId::LexicalTokens,
                        hour,
                        force_full,
                    ) {
                        "lexical acquisition not supplied"
                    } else {
                        replay_data::cadence::SKIPPED_REASON
                    },
                };
            }
            [0; N]
        }
    }


    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome]
    }

    pub fn tables(&self) -> [TableView; N] {
        [match self.source() {
            Ok((outcome, rows, bytes)) => converted(outcome, rows, bytes),
            Err(failure) => failure,
        }]
    }

    pub fn table_inputs(&self, reuse: Option<&mut LexicalConversion<'_>>) -> [TableInput; N] {
        let Some(reuse) = reuse else {
            return self.tables().map(TableInput::Sampled);
        };
        let source = self.source();
        if let Ok((Outcome::Rows { .. }, rows, bytes)) = &source
            && self.text.required == self.text.len
            && let Some(cached) = reuse.cached
            && let Some(previous) = cached.rows::<tables::LexicalTokens>()
        {
            if rows.len() == previous.len()
                && rows
                    .iter()
                    .zip(previous)
                    .enumerate()
                    .all(|(index, (row, prior))| {
                        row.token as usize == index
                            && row.token == prior.token
                            && &bytes[row.text_start..row.text_start + row.text_len]
                                == prior.literal.as_slice()
                    })
            {
                reuse.stats.hits = reuse.stats.hits.saturating_add(1);
                return [TableInput::SharedComplete(Arc::clone(cached))];
            }
            if rows.len() > previous.len()
                && let Some((token, prev_len)) = reuse.slice_meta
                && prev_len.is_none_or(|len| len == previous.len())
                && rows[..previous.len()]
                    .iter()
                    .zip(previous)
                    .enumerate()
                    .all(|(index, (row, prior))| {
                        row.token as usize == index
                            && row.token == prior.token
                            && &bytes[row.text_start..row.text_start + row.text_len]
                                == prior.literal.as_slice()
                    })
                && rows[previous.len()..]
                    .iter()
                    .enumerate()
                    .all(|(offset, row)| row.token as usize == previous.len() + offset)
            {
                let added_slice = &rows[previous.len()..];
                if let Ok((keys, added_rows)) = (|| -> std::io::Result<_> {
                    let mut keys = engine_allocation::vec(added_slice.len())?;
                    let mut added_rows = engine_allocation::vec(added_slice.len())?;
                    for row in added_slice {
                        keys.push(u128::from(row.token));
                        added_rows.push(rows::LexicalTokenRow {
                            token: row.token,
                            literal: copy_vec(&bytes[row.text_start..row.text_start + row.text_len])?,
                        });
                    }
                    Ok((keys, added_rows))
                })() {
                    reuse.stats.hits = reuse.stats.hits.saturating_add(1);
                    return [TableInput::SliceUpdate {
                        token,
                        update: Arc::new(replay_data::sliced::SliceUpdate::keyed(
                            keys,
                            TableRows::LexicalTokens(added_rows),
                        )),
                    }];
                }
            }
        }
        if !matches!(
            self.outcomes()[0],
            Outcome::Unavailable {
                reason: replay_data::cadence::SKIPPED_REASON
            }
        ) {
            reuse.stats.misses = reuse.stats.misses.saturating_add(1);
        }
        [TableInput::Sampled(match source {
            Ok((outcome, rows, bytes)) => converted(outcome, rows, bytes),
            Err(failure) => failure,
        })]
    }

    fn source(&self) -> Result<(Outcome, &[cpdx_lexer::Row], &[u8]), TableView> {
        let outcome = self.outcomes()[0];
        if let Outcome::Unavailable { reason } = outcome {
            return Err(crate::table_conversion::unavailable(reason));
        }
        let rows = self.rows.rows.get(..outcome.len()).ok_or_else(|| {
            crate::table_conversion::unavailable("walker row count exceeds allocated buffer")
        })?;
        let bytes = self.text.first.get(..self.text.len).ok_or_else(|| {
            crate::table_conversion::unavailable("lexical text lies outside captured arena")
        })?;
        if rows.iter().any(|row| {
            row.text_start
                .checked_add(row.text_len)
                .and_then(|end| bytes.get(row.text_start..end))
                .is_none()
        }) {
            return Err(crate::table_conversion::unavailable(
                "lexical text lies outside captured arena",
            ));
        }
        Ok((outcome, rows, bytes))
    }
}

fn converted(outcome: Outcome, source: &[cpdx_lexer::Row], bytes: &[u8]) -> TableView {
    table::<tables::LexicalTokens, _>(outcome, source, |row| rows::LexicalTokenRow {
        token: row.token,
        literal: owned_vec(copy_vec(
            &bytes[row.text_start..row.text_start + row.text_len],
        )),
    })
}

fn elapsed(begin: i64) -> u64 {
    qpc().saturating_sub(begin).max(0) as u64
}

const TABLE_CHUNK: usize = 65536;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Observation {
    #[default]
    Missing,
    Failed,
    Copied(u32),
}

impl Observation {
    fn start(self) -> Option<usize> {
        match self {
            Self::Copied(start) => Some(start as usize),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct WitnessPacket {
    flag: Observation,
    header: Observation,
    again: Observation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HeaderChunk {
    first: usize,
    count: usize,
    bulk: Observation,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct TokenPacket {
    header: Observation,
    terminator: Observation,
    payload: Observation,
}

#[derive(Debug, Default)]
pub struct LexicalJob {
    base: usize,
    bytes: Vec<u8>,
    chunks: Vec<HeaderChunk>,
    tokens: Vec<TokenPacket>,
    before: WitnessPacket,
    after: WitnessPacket,
    spans: usize,
    raw_bytes: u64,
    fault: bool,
    overflowed: bool,
    has_bulk: bool,
    charge: crate::raw_memory::Charge,
}

impl LexicalJob {
    pub fn new() -> Self {
        let mut job = Self::default();
        job.update_charge();
        job
    }

    fn update_charge(&mut self) {
        use crate::raw_memory::{Capacity, vector_bytes};
        self.charge.set(Capacity {
            payload_vectors: vector_bytes(&self.bytes),
            auxiliary_vectors: vector_bytes(&self.tokens) + vector_bytes(&self.chunks),
            ..Capacity::default()
        });
    }

    pub fn has_storage(&self) -> bool {
        self.bytes.capacity() != 0
    }

    pub fn clear(&mut self) {
        self.base = 0;
        self.bytes.clear();
        self.chunks.clear();
        self.tokens.clear();
        self.before = WitnessPacket::default();
        self.after = WitnessPacket::default();
        self.spans = 0;
        self.raw_bytes = 0;
        self.fault = false;
        self.overflowed = false;
        self.has_bulk = false;
    }

    fn failed(&mut self) -> Observation {
        self.spans += 1;
        self.fault = true;
        Observation::Failed
    }

    #[inline]
    fn take(&mut self, memory: &impl Memory, address: usize, len: usize) -> Observation {
        if self.overflowed {
            return Observation::Missing;
        }
        if len == 0 {
            return Observation::Copied(self.bytes.len() as u32);
        }
        if len > u32::MAX as usize {
            self.overflowed = true;
            return Observation::Missing;
        }
        if address == 0
            || address.checked_add(len).is_none()
            || !crate::raw::is_canonical_range(address, len)
        {
            return self.failed();
        }
        let start = self.bytes.len();
        if start
            .checked_add(len)
            .is_none_or(|end| end > u32::MAX as usize)
        {
            self.overflowed = true;
            return Observation::Missing;
        }
        if len > self.bytes.capacity() - start {
            if engine_allocation::reserve(&mut self.bytes, len).is_err() {
                self.overflowed = true;
                return Observation::Missing;
            }
            self.update_charge();
        }
        match len {
            1 => self.bytes.push(0),
            2 => self.bytes.extend_from_slice(&[0; 2]),
            4 => self.bytes.extend_from_slice(&[0; 4]),
            8 => self.bytes.extend_from_slice(&[0; 8]),
            16 => self.bytes.extend_from_slice(&[0; 16]),
            32 => self.bytes.extend_from_slice(&[0; 32]),
            _ => self.bytes.resize(start + len, 0),
        }
        if !memory.copy(address, &mut self.bytes[start..]) {
            self.bytes.truncate(start);
            return self.failed();
        }
        self.spans += 1;
        self.raw_bytes += len as u64;
        Observation::Copied(start as u32)
    }

    fn header(&self, observation: Observation) -> Option<[u8; 32]> {
        let start = observation.start()?;
        self.bytes.get(start..start + 32)?.try_into().ok()
    }

    fn take_payload(&mut self, memory: &impl Memory, address: usize, len: usize) -> Observation {
        if self.overflowed
            || len > u32::MAX as usize
            || address == 0
            || address.checked_add(len).is_none()
            || !crate::raw::is_canonical_range(address, len)
            || len <= self.bytes.capacity() - self.bytes.len()
        {
            return self.take(memory, address, len);
        }
        let start = self.bytes.len();
        if start
            .checked_add(len)
            .is_none_or(|end| end > u32::MAX as usize)
        {
            self.overflowed = true;
            return Observation::Missing;
        }
        let mut scratch = [0u8; 4096];
        for first in (0..len).step_by(scratch.len()) {
            let count = (len - first).min(scratch.len());
            if !memory.copy(address + first, &mut scratch[..count]) {
                self.bytes.truncate(start);
                return self.failed();
            }
            if engine_allocation::reserve(&mut self.bytes, count).is_err() {
                self.overflowed = true;
                return Observation::Missing;
            }
            self.bytes.extend_from_slice(&scratch[..count]);
        }
        self.spans += 1;
        self.raw_bytes += len as u64;
        self.update_charge();
        Observation::Copied(start as u32)
    }

    fn witness(&self, packet: WitnessPacket) -> Option<cpdx_lexer::PreparedWitness> {
        let flag = packet.flag.start()?;
        let again = packet.again.start()?;
        if self.bytes.get(flag..flag + 4)? != [0; 4] || self.bytes.get(again..again + 4)? != [0; 4]
        {
            return None;
        }
        let header = packet.header.start()?;
        cpdx_lexer::PreparedWitness::from_header(
            self.bytes.get(header..header + 64)?.try_into().ok()?,
        )
        .ok()
    }

    fn matching_witnesses(&self) -> Result<cpdx_lexer::PreparedWitness, &'static str> {
        let before = self
            .witness(self.before)
            .ok_or("lexer opening witness unavailable")?;
        let after = self
            .witness(self.after)
            .ok_or("lexer closing witness unavailable")?;
        if before != after {
            return Err("lexer changed during copy");
        }
        Ok(before)
    }

    fn observations(&self, mut visit: impl FnMut(usize, usize, Observation, bool)) {
        let witness =
            |packet: WitnessPacket, visit: &mut dyn FnMut(usize, usize, Observation, bool)| {
                if let Ok(block) = cpdx_lexer::witness_address(self.base) {
                    let writer = block + cpdx_lexer::witness_offset(cpdx_lexer::WRITER_FLAG_RVA);
                    visit(writer, 4, packet.flag, false);
                    visit(block, 64, packet.header, false);
                    visit(writer, 4, packet.again, false);
                }
            };
        witness(self.before, &mut visit);
        if let Some(before) = self.witness(self.before) {
            for chunk in &self.chunks {
                let address = before.table() + chunk.first * TOKEN_NAME_STRIDE;
                visit(address, chunk.count * TOKEN_NAME_STRIDE, chunk.bulk, true);
                let end = (chunk.first + chunk.count).min(self.tokens.len());
                for index in chunk.first..end {
                    let token = self.tokens[index];
                    let address = before.table() + index * TOKEN_NAME_STRIDE;
                    if !matches!(chunk.bulk, Observation::Copied(_)) {
                        visit(address, 32, token.header, false);
                    }
                    let Some(header) = self.header(token.header) else {
                        continue;
                    };
                    let Ok(text) = cpdx_lexer::TokenText::from_header(address, header) else {
                        continue;
                    };
                    visit(text.source() + text.len(), 1, token.terminator, false);
                    visit(text.source(), text.len(), token.payload, false);
                }
            }
        }
        witness(self.after, &mut visit);
    }

    fn reconstruct(&self) -> RawLog<1> {
        let mut log = RawLog::new(self.spans, self.bytes.len());
        if log.bytes.capacity() < self.bytes.len() || log.spans.capacity() < self.spans {
            return log;
        }
        log.bytes.extend_from_slice(&self.bytes);
        self.observations(|addr, len, observation, bulk| {
            let (ok, start) = match observation {
                Observation::Missing => return,
                Observation::Failed => (false, 0),
                Observation::Copied(start) => (true, start),
            };
            log.spans.push(crate::raw::Span {
                addr,
                len: len as u32,
                ok,
                mask: 1,
                start,
                bulk: bulk && ok,
            });
        });
        debug_assert_eq!(log.spans.len(), self.spans);
        log.fault = [self.fault];
        log.raw_bytes = [self.raw_bytes];
        log.has_bulk = self.has_bulk;
        log.overflowed = self.overflowed;
        log
    }

    pub fn note_growth(&self) {
        if !self.overflowed {
            return;
        }
        let mut first_failed = None;
        let mut last = None;
        self.observations(|address, len, observation, _| {
            if observation == Observation::Failed && first_failed.is_none() {
                first_failed = Some((address, len));
            }
            if observation != Observation::Missing {
                last = Some((address, len));
            }
        });
        crate::raw::publish_growth(
            "Lexical",
            crate::raw::Growth::Raw(crate::raw::RawGrowth {
                spans: self.spans,
                span_capacity: self.spans,
                bytes: self.bytes.len(),
                byte_capacity: self.bytes.capacity(),
                faults: crate::raw::Faults::Packet([self.fault]),
                growing: false,
                first_failed_address: first_failed.map(|value| value.0),
                first_failed_length: first_failed.map(|value| value.1),
                first_failed_mask: first_failed.map(|_| 1),
                last_address: last.map(|value| value.0),
                last_length: last.map(|value| value.1),
                last_mask: last.map(|_| 1),
                span_capacity_scope: Some("no span budget; no Span vector in packet"),
                packet_inline_bytes_excluded_from_vector_accounting: Some(
                    std::mem::size_of::<Self>(),
                ),
                refusal: None,
            }),
        );
    }

    fn complete_output_sizes(&self) -> Option<(usize, usize)> {
        if self.fault || self.overflowed {
            return None;
        }
        let before = self.matching_witnesses().ok()?;
        let total = before.maximum() as usize + 1;
        if self.tokens.len() != total {
            return None;
        }
        let table_end = before
            .table()
            .checked_add(total.checked_mul(TOKEN_NAME_STRIDE)?)?;
        let witness = cpdx_lexer::witness_address(self.base).ok()?;
        let writer = witness + cpdx_lexer::witness_offset(cpdx_lexer::WRITER_FLAG_RVA);
        let overlaps = |start: usize, end: usize, other: usize, other_end: usize| {
            start < other_end && other < end
        };
        if overlaps(before.table(), table_end, witness, witness.checked_add(64)?)
            || overlaps(before.table(), table_end, writer, writer.checked_add(4)?)
        {
            return None;
        }
        let mut required = 0usize;
        for (index, packet) in self.tokens.iter().enumerate() {
            let header = self.header(packet.header)?;
            let address = before.table() + index * TOKEN_NAME_STRIDE;
            let text = cpdx_lexer::TokenText::from_header(address, header).ok()?;
            let terminator = packet.terminator.start()?;
            if *self.bytes.get(terminator)? != 0 {
                return None;
            }
            let inline = u64::from_le_bytes(header[24..].try_into().ok()?)
                == engine_native_memory::msvc_string::INLINE_CAPACITY;
            if !inline {
                let end = text.source().checked_add(text.len())?.checked_add(1)?;
                if overlaps(text.source(), end, before.table(), table_end)
                    || overlaps(text.source(), end, witness, witness.checked_add(64)?)
                    || overlaps(text.source(), end, writer, writer.checked_add(4)?)
                {
                    return None;
                }
                if !text.is_empty() {
                    let start = packet.payload.start()?;
                    self.bytes.get(start..start.checked_add(text.len())?)?;
                }
            }
            required = required.checked_add(text.len())?;
        }
        Some((total, required))
    }

    fn decode_complete(
        &self,
        total: usize,
        rows: &mut [cpdx_lexer::Row],
        output: &mut [u8],
    ) -> Option<cpdx_lexer::Walk> {
        let before = self.witness(self.before)?;
        let mut offset = 0;
        for (index, packet) in self.tokens.iter().enumerate() {
            let header = self.header(packet.header)?;
            let address = before.table() + index * TOKEN_NAME_STRIDE;
            let text = cpdx_lexer::TokenText::from_header(address, header).ok()?;
            let inline = u64::from_le_bytes(header[24..].try_into().ok()?)
                == engine_native_memory::msvc_string::INLINE_CAPACITY;
            if !text.is_empty() {
                let start = if inline {
                    packet.header.start()?
                } else {
                    packet.payload.start()?
                };
                output[offset..offset + text.len()]
                    .copy_from_slice(&self.bytes[start..start + text.len()]);
            }
            rows[index] = cpdx_lexer::Row {
                token: index as u32,
                text_start: offset,
                text_len: text.len(),
            };
            offset += text.len();
        }
        Some(cpdx_lexer::Walk {
            outcome: Outcome::Rows { len: total },
            text_len: offset,
            text_required: offset,
        })
    }

    fn fast_decode(
        &self,
        rows: &mut [cpdx_lexer::Row],
        output: &mut [u8],
    ) -> Option<cpdx_lexer::Walk> {
        let (total, required) = self.complete_output_sizes()?;
        if rows.len() < total || output.len() < required {
            return None;
        }
        self.decode_complete(total, rows, output)
    }

    fn decode(
        &self,
        base: usize,
        rows: &mut [cpdx_lexer::Row],
        text: &mut [u8],
    ) -> cpdx_lexer::Walk {
        if base == self.base
            && let Some(walked) = self.fast_decode(rows, text)
        {
            return walked;
        }
        let log = self.reconstruct();
        let recorded = match crate::raw::Recorded::build(&log) {
            Ok(recorded) => recorded,
            Err(reason) => {
                return cpdx_lexer::Walk {
                    outcome: Outcome::Unavailable { reason },
                    text_len: 0,
                    text_required: 0,
                };
            }
        };
        let walked = cpdx_lexer::walk(&recorded, base, rows, text);
        if !matches!(walked.outcome, Outcome::Unavailable { .. })
            && let Err(reason) = self.matching_witnesses()
        {
            return cpdx_lexer::Walk {
                outcome: Outcome::Unavailable { reason },
                text_len: 0,
                text_required: 0,
            };
        }
        walked
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct LexicalCopyReport {
    pub raw_ok: bool,
    pub copy_ticks: [u64; 1],
    pub raw_bytes: [u64; 1],
}

#[derive(Debug, Clone, Copy)]
pub struct LexicalCopyContext {
    pub base: usize,
}

fn copy_witness(
    job: &mut LexicalJob,
    memory: &impl Memory,
    base: usize,
) -> (WitnessPacket, Option<cpdx_lexer::PreparedWitness>) {
    let mut packet = WitnessPacket::default();
    let result = (|| {
        let header_address = cpdx_lexer::witness_address(base).ok()?;
        let writer = header_address + cpdx_lexer::witness_offset(cpdx_lexer::WRITER_FLAG_RVA);
        packet.flag = job.take(memory, writer, 4);
        let flag = packet.flag.start()?;
        if job.bytes[flag..flag + 4] != [0; 4] {
            return None;
        }
        packet.header = job.take(memory, header_address, 64);
        packet.header.start()?;
        packet.again = job.take(memory, writer, 4);
        job.witness(packet)
    })();
    (packet, result)
}

fn copy_token_text(
    job: &mut LexicalJob,
    memory: &impl Memory,
    packet: &mut TokenPacket,
    address: usize,
) -> bool {
    let Some(header) = job.header(packet.header) else {
        return false;
    };
    let Ok(text) = cpdx_lexer::TokenText::from_header(address, header) else {
        return false;
    };
    packet.terminator = job.take(memory, text.source() + text.len(), 1);
    if packet.terminator.start().is_none() {
        return false;
    }
    let inline = u64::from_le_bytes(header[24..].try_into().unwrap())
        == engine_native_memory::msvc_string::INLINE_CAPACITY;
    if !text.is_empty() && !inline {
        packet.payload = job.take_payload(memory, text.source(), text.len());
        if packet.payload.start().is_none() {
            return false;
        }
    }
    true
}

const HEAP_BATCH: usize = 32;
const HEAP_SPANS: usize = HEAP_BATCH * 2;
const HEAP_BATCH_MAX_LEN: usize = 4096;

#[derive(Clone, Copy, Default)]
struct PendingHeap {
    token_index: usize,
    header_address: usize,
    source: usize,
    len: usize,
}

fn flush_heap_batch(
    job: &mut LexicalJob,
    memory: &impl Memory,
    batch: &mut [PendingHeap; HEAP_BATCH],
    count: &mut usize,
) -> bool {
    let n = *count;
    *count = 0;
    if n == 0 {
        return true;
    }
    let mut total_bytes = 0usize;
    let mut span_count = 0usize;
    let mut addresses = [0usize; HEAP_SPANS];
    let mut lengths = [0usize; HEAP_SPANS];
    let mut span_tokens = [0usize; HEAP_SPANS];
    let mut span_is_payload = [false; HEAP_SPANS];
    let mut span_offsets = [0usize; HEAP_SPANS];
    let mut all_valid = !job.overflowed;
    for (entry_index, entry) in batch[..n].iter().enumerate() {
        let Some(term_addr) = entry.source.checked_add(entry.len) else {
            all_valid = false;
            break;
        };
        let Some(copy_len) = entry.len.checked_add(1) else {
            all_valid = false;
            break;
        };
        if entry.source == 0
            || term_addr.checked_add(1).is_none()
            || !crate::raw::is_canonical_range(term_addr, 1)
            || (entry.len != 0 && !crate::raw::is_canonical_range(entry.source, entry.len))
        {
            all_valid = false;
            break;
        }
        let Some(next_total) = total_bytes.checked_add(copy_len) else {
            all_valid = false;
            break;
        };
        addresses[span_count] = term_addr;
        lengths[span_count] = 1;
        span_tokens[span_count] = entry_index;
        span_is_payload[span_count] = false;
        span_offsets[span_count] = total_bytes;
        span_count += 1;
        if entry.len != 0 {
            addresses[span_count] = entry.source;
            lengths[span_count] = entry.len;
            span_tokens[span_count] = entry_index;
            span_is_payload[span_count] = true;
            span_offsets[span_count] = total_bytes + 1;
            span_count += 1;
        }
        total_bytes = next_total;
    }
    let base_len = job.bytes.len();
    let prev_cap = job.bytes.capacity();
    if all_valid
        && base_len
            .checked_add(total_bytes)
            .is_some_and(|end| end <= u32::MAX as usize)
        && engine_allocation::reserve(&mut job.bytes, total_bytes).is_ok()
    {
        if job.bytes.capacity() != prev_cap {
            job.update_charge();
        }
        job.bytes.resize(base_len + total_bytes, 0);
        let mut rest = &mut job.bytes[base_len..];
        let mut destinations: [&mut [u8]; HEAP_SPANS] = std::array::from_fn(|i| {
            let len = lengths[i];
            let (head, tail) = std::mem::take(&mut rest).split_at_mut(len);
            rest = tail;
            head
        });
        let completed = memory.copy_scattered_prefetched(addresses, &mut destinations);
        let completed_spans = completed.min(span_count);
        let mut keep_bytes = base_len;
        for s in 0..completed_spans {
            let entry = &batch[span_tokens[s]];
            let packet = &mut job.tokens[entry.token_index];
            let at = (base_len + span_offsets[s]) as u32;
            if span_is_payload[s] {
                packet.payload = Observation::Copied(at);
            } else {
                packet.terminator = Observation::Copied(at);
            }
            job.spans += 1;
            job.raw_bytes += lengths[s] as u64;
            keep_bytes = base_len + span_offsets[s] + lengths[s];
        }
        if completed_spans == span_count {
            return true;
        }
        let fail_entry = &batch[span_tokens[completed_spans]];
        let packet = &mut job.tokens[fail_entry.token_index];
        if span_is_payload[completed_spans] {
            packet.payload = Observation::Failed;
        } else {
            packet.terminator = Observation::Failed;
        }
        job.spans += 1;
        job.fault = true;
        job.bytes.truncate(keep_bytes);
        job.tokens.truncate(fail_entry.token_index + 1);
        return false;
    }
    for entry in &batch[..n] {
        let mut packet = job.tokens[entry.token_index];
        let complete = copy_token_text(job, memory, &mut packet, entry.header_address);
        job.tokens[entry.token_index] = packet;
        if !complete || job.overflowed {
            job.tokens.truncate(entry.token_index + 1);
            return false;
        }
    }
    true
}

fn copy_pass(memory: &impl Memory, base: usize, job: &mut LexicalJob) {
    let _reads = read_accounting::table(TableId::LexicalTokens);
    job.clear();
    job.base = base;
    let (before, witness) = copy_witness(job, memory, base);
    job.before = before;
    let Some(witness) = witness else { return };
    job.has_bulk = true;
    let total = witness.maximum() as usize + 1;
    let chunks = total.div_ceil(TABLE_CHUNK / TOKEN_NAME_STRIDE);
    if engine_allocation::reserve(&mut job.tokens, total).is_err()
        || engine_allocation::reserve(&mut job.chunks, chunks).is_err()
    {
        job.overflowed = true;
        return;
    }
    job.update_charge();
    let mut heap_batch = [PendingHeap::default(); HEAP_BATCH];
    let mut heap_count = 0usize;
    let mut first = 0;
    while first < total {
        let count = (total - first).min(TABLE_CHUNK / TOKEN_NAME_STRIDE);
        let Some(address) = witness.table().checked_add(first * TOKEN_NAME_STRIDE) else {
            return;
        };
        let bulk = job.take(memory, address, count * TOKEN_NAME_STRIDE);
        job.chunks.push(HeaderChunk { first, count, bulk });
        if bulk == Observation::Missing {
            return;
        }
        for index in 0..count {
            let header_address = address + index * TOKEN_NAME_STRIDE;
            if let Observation::Copied(chunk_start) = bulk {
                let header_start = chunk_start + (index * TOKEN_NAME_STRIDE) as u32;
                let header_obs = Observation::Copied(header_start);
                let Some(header) = job.header(header_obs) else {
                    if !flush_heap_batch(job, memory, &mut heap_batch, &mut heap_count) {
                        return;
                    }
                    job.tokens.push(TokenPacket {
                        header: header_obs,
                        ..Default::default()
                    });
                    return;
                };
                let Ok(text) = cpdx_lexer::TokenText::from_header(header_address, header) else {
                    if !flush_heap_batch(job, memory, &mut heap_batch, &mut heap_count) {
                        return;
                    }
                    job.tokens.push(TokenPacket {
                        header: header_obs,
                        ..Default::default()
                    });
                    return;
                };
                let inline = u64::from_le_bytes(header[24..].try_into().unwrap())
                    == engine_native_memory::msvc_string::INLINE_CAPACITY;
                if inline || text.len() <= HEAP_BATCH_MAX_LEN {
                    let token_index = job.tokens.len();
                    job.tokens.push(TokenPacket {
                        header: header_obs,
                        ..Default::default()
                    });
                    heap_batch[heap_count] = PendingHeap {
                        token_index,
                        header_address,
                        source: if inline {
                            text.source() + text.len()
                        } else {
                            text.source()
                        },
                        len: if inline { 0 } else { text.len() },
                    };
                    heap_count += 1;
                    if heap_count == HEAP_BATCH
                        && !flush_heap_batch(job, memory, &mut heap_batch, &mut heap_count)
                    {
                        return;
                    }
                    continue;
                }
                if !flush_heap_batch(job, memory, &mut heap_batch, &mut heap_count) {
                    return;
                }
                let mut packet = TokenPacket {
                    header: header_obs,
                    ..Default::default()
                };
                let complete = copy_token_text(job, memory, &mut packet, header_address);
                job.tokens.push(packet);
                if !complete || job.overflowed {
                    return;
                }
                continue;
            }
            if !flush_heap_batch(job, memory, &mut heap_batch, &mut heap_count) {
                return;
            }
            let header = job.take(memory, header_address, 32);
            let mut packet = TokenPacket {
                header,
                ..Default::default()
            };
            let complete = copy_token_text(job, memory, &mut packet, header_address);
            job.tokens.push(packet);
            if !complete || job.overflowed {
                return;
            }
        }
        if !flush_heap_batch(job, memory, &mut heap_batch, &mut heap_count) {
            return;
        }
        first += count;
    }
    job.after = copy_witness(job, memory, base).0;
}

pub fn copy_lexical_refresh(
    memory: &impl Memory,
    ctx: LexicalCopyContext,
    job: &mut LexicalJob,
) -> LexicalCopyReport {
    let started = qpc();
    copy_pass(memory, ctx.base, job);
    job.update_charge();
    LexicalCopyReport {
        raw_ok: !job.overflowed,
        copy_ticks: [elapsed(started)],
        raw_bytes: [job.raw_bytes],
    }
}

impl Captured {
    pub fn fail_lexical_capture(&mut self, reason: &'static str) {
        self.rows.outcome = Outcome::Unavailable { reason };
        self.raw_mode = false;
    }

    pub fn decode_lexical_payload(
        &mut self,
        base: usize,
        job: &LexicalJob,
        decode_ticks: &mut [u64; 1],
    ) {
        let started = qpc();
        let complete = (base == job.base)
            .then(|| job.complete_output_sizes())
            .flatten();
        let (rows, text) = complete.unwrap_or((job.tokens.len(), job.bytes.len()));
        let rows_capacity = rows.max(self.rows.rows.len());
        let text_capacity = text.max(self.text.first.len());
        self.static_released = false;
        if engine_allocation::resize_default(&mut self.rows.rows, rows_capacity).is_err()
            || engine_allocation::resize_default(&mut self.text.first, text_capacity).is_err()
        {
            self.fail_lexical_capture("collector allocation failed");
            decode_ticks[0] += elapsed(started);
            return;
        }
        let walked = if complete.is_some() {
            job.decode_complete(rows, &mut self.rows.rows, &mut self.text.first)
                .expect("validated complete lexical packet")
        } else {
            job.decode(base, &mut self.rows.rows, &mut self.text.first)
        };
        self.rows.outcome = walked.outcome;
        self.text.len = walked.text_len;
        self.text.required = walked.text_required;
        decode_ticks[0] += elapsed(started);
        self.raw_mode = false;
    }
}


